//! WASAPI capture: whole desktop, desktop minus programs, single programs, microphones.

use crate::buffer::{Packet, ReplayBuffer};
use crate::config::{Source, Track};
use crate::mixer::{samples_to_hns, Cursor, TrackMixer, RATE};
use crate::mp4::AAC_FRAME;
use crate::process::Processes;
use crate::winutil::{init_com, now, take_string};
use anyhow::{anyhow, bail, Context, Result};
use serde::Serialize;
use std::collections::{BTreeSet, HashMap};
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::Duration;
use windows::core::{implement, Interface, Ref, HRESULT, HSTRING, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
use windows::Win32::System::Com::StructuredStorage::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::System::Variant::VT_BLOB;

pub const AAC_BITRATE: u32 = 160_000;
/// How long to wait for late packets before a stretch of audio is final.
const LATENCY: i64 = 1_500_000;
/// Samples of start-up delay the Microsoft AAC encoder adds.
const AAC_PRIMING: i64 = 1024;

// ---------------------------------------------------------------- devices

#[derive(Serialize)]
pub struct InputDevice {
    pub id: String,
    pub name: String,
}

fn enumerator() -> Result<IMMDeviceEnumerator> {
    Ok(unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? })
}

pub fn input_devices() -> Result<Vec<InputDevice>> {
    init_com();
    let mut out = Vec::new();
    unsafe {
        let list = enumerator()?.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        for i in 0..list.GetCount()? {
            let dev = list.Item(i)?;
            let id = take_string(dev.GetId()?);
            let name = dev
                .OpenPropertyStore(STGM_READ)
                .and_then(|s| s.GetValue(&PKEY_Device_FriendlyName))
                .map(|v| v.to_string())
                .unwrap_or_else(|_| id.clone());
            out.push(InputDevice { id, name });
        }
    }
    Ok(out)
}

/// Process ids that currently have an audio stream open on any output device.
fn audio_pids() -> Result<BTreeSet<u32>> {
    let mut out = BTreeSet::new();
    unsafe {
        let list = enumerator()?.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for i in 0..list.GetCount()? {
            let Ok(mgr) = list.Item(i)?.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                continue;
            };
            let Ok(sessions) = mgr.GetSessionEnumerator() else { continue };
            for s in 0..sessions.GetCount()? {
                let pid = sessions
                    .GetSession(s)
                    .and_then(|c| c.cast::<IAudioSessionControl2>())
                    .and_then(|c| c.GetProcessId());
                if let Ok(pid) = pid {
                    if pid != 0 {
                        out.insert(pid);
                    }
                }
            }
        }
    }
    Ok(out)
}

/// Programs using audio right now, for the picker in settings.
pub fn audio_apps() -> Result<Vec<String>> {
    init_com();
    let ps = Processes::snapshot();
    let mut names: Vec<String> = audio_pids()?
        .into_iter()
        .filter_map(|p| ps.name(p).map(str::to_owned))
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    Ok(names)
}

// ---------------------------------------------------------------- one capture stream

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Stream {
    /// A process and its children.
    Only(u32),
    /// Everything except a process and its children.
    Without(u32),
    /// A microphone, by endpoint id.
    Input { device: String, mono: bool },
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Activated(mpsc::Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> windows::core::Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

fn open_process_loopback(pid: u32, mode: PROCESS_LOOPBACK_MODE) -> Result<IAudioClient> {
    let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: mode,
            },
        },
    };
    // ManuallyDrop: dropping a PROPVARIANT would try to free our stack memory.
    let prop = ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: PROPVARIANT_0_0_0 {
                    blob: BLOB {
                        cbSize: size_of_val(&params) as u32,
                        pBlobData: &mut params as *mut _ as *mut u8,
                    },
                },
            }),
        },
    });
    unsafe {
        let (tx, rx) = mpsc::channel();
        let handler: IActivateAudioInterfaceCompletionHandler = Activated(tx).into();
        let op = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&*prop),
            &handler,
        )?;
        rx.recv_timeout(Duration::from_secs(5)).context("Windows did not open the audio stream")?;
        let (mut hr, mut unk) = (HRESULT(0), None);
        op.GetActivateResult(&mut hr, &mut unk)?;
        hr.ok()?;
        Ok(unk.ok_or_else(|| anyhow!("no audio client"))?.cast()?)
    }
}

struct Event(HANDLE);
impl Drop for Event {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn run_stream(stream: &Stream, mixer: &TrackMixer, stop: &AtomicBool) -> Result<()> {
    let mut flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
        | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
        | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    let mut downmix = false;
    let client = match stream {
        Stream::Only(pid) => open_process_loopback(*pid, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE)?,
        Stream::Without(pid) => open_process_loopback(*pid, PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE)?,
        Stream::Input { device, mono } => unsafe {
            downmix = *mono;
            enumerator()?.GetDevice(&HSTRING::from(device.as_str()))?.Activate(CLSCTX_ALL, None)?
        },
    };
    if !matches!(stream, Stream::Input { .. }) {
        flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
    }
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
        nChannels: 2,
        nSamplesPerSec: RATE as u32,
        nAvgBytesPerSec: RATE as u32 * 8,
        nBlockAlign: 8,
        wBitsPerSample: 32,
        cbSize: 0,
    };
    unsafe {
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 1_000_000, 0, &format, None)?;
        let event = Event(CreateEventW(None, false, false, PCWSTR::null())?);
        client.SetEventHandle(event.0)?;
        let capture: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        let mut cursor = Cursor::default();
        while !stop.load(Ordering::Relaxed) {
            // Loopback streams go quiet when nothing plays, so a timeout is normal.
            if WaitForSingleObject(event.0, 100) != WAIT_OBJECT_0 {
                capture.GetNextPacketSize()?; // notices unplugged devices
                continue;
            }
            while capture.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags, mut time) = (std::ptr::null_mut(), 0, 0, 0u64);
                capture.GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut time))?;
                let length = samples_to_hns(frames as i64);
                let clock = now();
                let mut time = time as i64;
                if flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0 || (clock - time).abs() > 10_000_000 {
                    time = clock - length;
                }
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 == 0 && !data.is_null() {
                    let samples = std::slice::from_raw_parts(data as *const [f32; 2], frames as usize);
                    mixer.write(&mut cursor, time, samples, downmix);
                } else {
                    cursor = Cursor::default();
                }
                capture.ReleaseBuffer(frames)?;
            }
        }
        client.Stop()?;
    }
    Ok(())
}

// ---------------------------------------------------------------- matching streams to running programs

struct Running {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

/// Which streams a source needs, given what is running at the moment.
fn wanted(source: &Source, ps: &Processes) -> Result<Vec<Stream>> {
    Ok(match source {
        Source::App { apps } => ps.roots(apps).into_iter().map(Stream::Only).collect(),
        Source::Desktop { exclude } => match ps.roots(exclude)[..] {
            // Nothing to leave out except ourselves, so clip previews aren't recorded.
            [] => vec![Stream::Without(std::process::id())],
            [pid] => vec![Stream::Without(pid)],
            // Windows can only exclude one program per stream. With several, capture
            // each remaining program on its own instead.
            _ => {
                let pids: BTreeSet<u32> = audio_pids()?
                    .into_iter()
                    .filter(|&p| !ps.is(p, exclude) && !ps.ancestors(p).any(|a| ps.is(a, exclude)))
                    .collect();
                pids.iter()
                    .filter(|&&p| !ps.ancestors(p).any(|a| pids.contains(&a)))
                    .map(|&p| Stream::Only(p))
                    .collect()
            }
        },
        Source::Input { device, mono } => {
            let device = match device {
                Some(d) => d.clone(),
                None => unsafe { take_string(enumerator()?.GetDefaultAudioEndpoint(eCapture, eConsole)?.GetId()?) },
            };
            vec![Stream::Input { device, mono: *mono }]
        }
    })
}

/// Starts and stops streams as programs and devices come and go.
fn supervise(tracks: Vec<(Vec<Source>, Arc<TrackMixer>)>, stop: Arc<AtomicBool>) {
    init_com();
    let mut running: HashMap<(usize, usize, Stream), Running> = HashMap::new();
    while !stop.load(Ordering::Relaxed) {
        let ps = Processes::snapshot();
        running.retain(|_, r| !r.thread.is_finished());
        for (t, (sources, mixer)) in tracks.iter().enumerate() {
            for (s, source) in sources.iter().enumerate() {
                // If this fails, for example with no microphone plugged in, try again next time.
                let wanted = wanted(source, &ps).unwrap_or_default();
                for (key, r) in &running {
                    if key.0 == t && key.1 == s && !wanted.contains(&key.2) {
                        r.stop.store(true, Ordering::Relaxed);
                    }
                }
                for stream in wanted {
                    running.entry((t, s, stream.clone())).or_insert_with(|| {
                        let (mixer, stop) = (mixer.clone(), Arc::new(AtomicBool::new(false)));
                        let flag = stop.clone();
                        let thread = std::thread::spawn(move || {
                            init_com();
                            if let Err(e) = run_stream(&stream, &mixer, &flag) {
                                eprintln!("audio stream {stream:?}: {e:#}");
                            }
                        });
                        Running { stop, thread }
                    });
                }
            }
        }
        for _ in 0..10 {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    for r in running.values() {
        r.stop.store(true, Ordering::Relaxed);
    }
    for (_, r) in running {
        let _ = r.thread.join();
    }
}

// ---------------------------------------------------------------- AAC

struct AacEncoder {
    mft: IMFTransform,
    fed: i64,
}

impl AacEncoder {
    fn new() -> Result<Self> {
        unsafe {
            let mft: IMFTransform = CoCreateInstance(&AACMFTEncoder, None, CLSCTX_INPROC_SERVER)?;
            let common = |subtype| -> Result<IMFMediaType> {
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                t.SetGUID(&MF_MT_SUBTYPE, subtype)?;
                t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE as u32)?;
                t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                Ok(t)
            };
            let input = common(&MFAudioFormat_PCM)?;
            input.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
            input.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE as u32 * 4)?;
            let output = common(&MFAudioFormat_AAC)?;
            output.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, AAC_BITRATE / 8)?;
            mft.SetInputType(0, &input, 0)?;
            mft.SetOutputType(0, &output, 0)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            Ok(Self { mft, fed: 0 })
        }
    }

    fn encode(&mut self, pcm: &[[i16; 2]], mut emit: impl FnMut(Vec<u8>)) -> Result<()> {
        let bytes = size_of_val(pcm);
        unsafe {
            let buf = MFCreateMemoryBuffer(bytes as u32)?;
            let mut p = std::ptr::null_mut();
            buf.Lock(&mut p, None, None)?;
            std::ptr::copy_nonoverlapping(pcm.as_ptr() as *const u8, p, bytes);
            buf.Unlock()?;
            buf.SetCurrentLength(bytes as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buf)?;
            sample.SetSampleTime(samples_to_hns(self.fed))?;
            sample.SetSampleDuration(samples_to_hns(pcm.len() as i64))?;
            self.fed += pcm.len() as i64;
            self.mft.ProcessInput(0, &sample, 0)?;
            loop {
                let sample = MFCreateSample()?;
                sample.AddBuffer(&MFCreateMemoryBuffer(8192)?)?;
                let mut out = [MFT_OUTPUT_DATA_BUFFER {
                    pSample: ManuallyDrop::new(Some(sample)),
                    ..Default::default()
                }];
                let mut status = 0;
                let res = self.mft.ProcessOutput(0, &mut out, &mut status);
                let sample = ManuallyDrop::take(&mut out[0].pSample);
                ManuallyDrop::drop(&mut out[0].pEvents);
                match res {
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                    r => r?,
                }
                emit(sample_bytes(&sample.context("no AAC output")?)?);
            }
        }
    }
}

pub fn sample_bytes(sample: &IMFSample) -> Result<Vec<u8>> {
    unsafe {
        let buf = sample.ConvertToContiguousBuffer()?;
        let (mut p, mut len) = (std::ptr::null_mut(), 0);
        buf.Lock(&mut p, None, Some(&mut len))?;
        let v = std::slice::from_raw_parts(p, len as usize).to_vec();
        buf.Unlock()?;
        Ok(v)
    }
}

// ---------------------------------------------------------------- public entry point

pub struct AudioCapture {
    pub mixers: Vec<Arc<TrackMixer>>,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl AudioCapture {
    pub fn start(
        tracks: &[Track],
        epoch: i64,
        buffer: Arc<ReplayBuffer>,
        failed: impl Fn(anyhow::Error) + Send + 'static,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let mixers: Vec<_> = tracks.iter().map(|t| Arc::new(TrackMixer::new(epoch, t.volume))).collect();
        let sources = tracks.iter().map(|t| t.sources.clone()).zip(mixers.clone()).collect();
        let (s1, s2, m) = (stop.clone(), stop.clone(), mixers.clone());
        let threads = vec![
            std::thread::spawn(move || supervise(sources, s1)),
            std::thread::spawn(move || {
                init_com();
                if let Err(e) = encode_loop(&m, epoch, &buffer, &s2) {
                    failed(e.context("audio"));
                }
            }),
        ];
        Self { mixers, stop, threads }
    }
}

impl Drop for AudioCapture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

fn encode_loop(mixers: &[Arc<TrackMixer>], epoch: i64, buffer: &ReplayBuffer, stop: &AtomicBool) -> Result<()> {
    let mut encoders = Vec::new();
    for _ in mixers {
        encoders.push((AacEncoder::new()?, 0i64));
    }
    let mut pcm = [[0i16; 2]; AAC_FRAME as usize];
    let mut last = now();
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(10));
        let t = now();
        if t - last > 5 * crate::buffer::HNS {
            bail!("the PC was asleep");
        }
        last = t;
        for (i, (mixer, (enc, count))) in mixers.iter().zip(&mut encoders).enumerate() {
            while mixer.read(t - LATENCY, &mut pcm) {
                enc.encode(&pcm, |data| {
                    let pts = epoch + samples_to_hns(*count * AAC_FRAME - AAC_PRIMING);
                    *count += 1;
                    buffer.push_audio(i, Packet { data: data.into(), pts, key: true });
                })?;
            }
        }
    }
    Ok(())
}
