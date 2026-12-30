//! Hardware video encoding through Media Foundation, which covers NVENC, AMF and Quick Sync.

use crate::audio::sample_bytes;
use crate::bitstream;
use crate::buffer::{Packet, ReplayBuffer, VideoFormat};
use crate::config::Codec;
use crate::winutil::{init_com, take_string, Shared};
use anyhow::{anyhow, bail, Context, Result};
use parking_lot::{Condvar, Mutex};
use std::mem::ManuallyDrop;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;
use windows::core::{Interface, GUID};
use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Variant::*;

fn subtype(codec: Codec) -> GUID {
    match codec {
        Codec::H264 => MFVideoFormat_H264,
        Codec::Hevc => MFVideoFormat_HEVC,
        Codec::Av1 => MFVideoFormat_AV1,
    }
}

fn find(codec: Codec, adapter: LUID) -> Result<Vec<IMFActivate>> {
    let out = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: subtype(codec) };
    let mut found = Vec::new();
    unsafe {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 1)?;
        let attrs = attrs.context("no attributes")?;
        let luid = std::slice::from_raw_parts(&adapter as *const _ as *const u8, size_of::<LUID>());
        attrs.SetBlob(&MFT_ENUM_ADAPTER_LUID, luid)?;
        let (mut list, mut n) = (std::ptr::null_mut(), 0);
        MFTEnum2(
            MFT_CATEGORY_VIDEO_ENCODER,
            MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
            None,
            Some(&out),
            &attrs,
            &mut list,
            &mut n,
        )?;
        if !list.is_null() {
            for i in 0..n as usize {
                found.extend(std::ptr::read(list.add(i)));
            }
            CoTaskMemFree(Some(list as _));
        }
    }
    Ok(found)
}

/// Codecs this graphics card can encode.
pub fn supported(adapter: LUID) -> Vec<Codec> {
    [Codec::H264, Codec::Hevc, Codec::Av1]
        .into_iter()
        .filter(|&c| find(c, adapter).is_ok_and(|v| !v.is_empty()))
        .collect()
}

#[derive(Clone, Copy)]
pub struct Settings {
    pub codec: Codec,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_kbps: u32,
}

#[derive(Default)]
struct Flow {
    /// Frames the encoder has asked for and not received yet.
    wants: u32,
    done: bool,
}

pub struct VideoEncoder {
    mft: IMFTransform,
    allocator: IMFVideoSampleAllocatorEx,
    flow: Arc<(Mutex<Flow>, Condvar)>,
    thread: Option<JoinHandle<()>>,
    pub name: String,
}

fn pack(a: u32, b: u32) -> u64 {
    (a as u64) << 32 | b as u64
}

fn video_type(subtype: &GUID, s: &Settings) -> Result<IMFMediaType> {
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, pack(s.width, s.height))?;
        t.SetUINT64(&MF_MT_FRAME_RATE, pack(s.fps, 1))?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
        t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
        t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
        t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
        Ok(t)
    }
}

fn number(v: u32) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                vt: VT_UI4,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: VARIANT_0_0_0 { ulVal: v },
            }),
        },
    }
}

impl VideoEncoder {
    pub fn start(
        device: &ID3D11Device,
        adapter: LUID,
        s: Settings,
        buffer: Arc<ReplayBuffer>,
        failed: impl Fn(anyhow::Error) + Send + 'static,
    ) -> Result<Self> {
        let activate = find(s.codec, adapter)?
            .into_iter()
            .next()
            .ok_or_else(|| anyhow!("this graphics card has no hardware {:?} encoder", s.codec))?;
        unsafe {
            let mut name = Default::default();
            let mut len = 0;
            let _ = activate.GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut name, &mut len);
            let name = take_string(name);

            let mft: IMFTransform = activate.ActivateObject()?;
            mft.GetAttributes()?.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;

            let (mut token, mut manager) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.context("no device manager")?;
            manager.ResetDevice(device, token)?;
            mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize)?;

            let api: ICodecAPI = mft.cast()?;
            // Encoders ignore what they don't support, so failures here are fine.
            let set = |key: &GUID, v: u32| {
                let _ = api.SetValue(key, &number(v));
            };
            let bits = s.bitrate_kbps * 1000;
            set(&CODECAPI_AVEncCommonRateControlMode, eAVEncCommonRateControlMode_PeakConstrainedVBR.0 as u32);
            set(&CODECAPI_AVEncCommonMeanBitRate, bits);
            set(&CODECAPI_AVEncCommonMaxBitRate, bits + bits / 2);
            // One keyframe a second: precise buffer length and quick scrubbing.
            set(&CODECAPI_AVEncMPVGOPSize, s.fps);
            set(&CODECAPI_AVEncMPVDefaultBPictureCount, 0);

            let output = video_type(&subtype(s.codec), &s)?;
            output.SetUINT32(&MF_MT_AVG_BITRATE, bits)?;
            if s.codec == Codec::H264 {
                output.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
            }
            mft.SetOutputType(0, &output, 0).context("the encoder rejected this size or bitrate")?;
            let input = video_type(&MFVideoFormat_NV12, &s)?;
            mft.SetInputType(0, &input, 0).context("the encoder rejected the input format")?;

            let mut raw = std::ptr::null_mut();
            MFCreateVideoSampleAllocatorEx(&IMFVideoSampleAllocatorEx::IID, &mut raw)?;
            let allocator = IMFVideoSampleAllocatorEx::from_raw(raw);
            allocator.SetDirectXManager(&manager)?;
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 2)?;
            let attrs = attrs.context("no attributes")?;
            attrs.SetUINT32(&MF_SA_D3D11_BINDFLAGS, (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32)?;
            attrs.SetUINT32(&MF_SA_D3D11_USAGE, D3D11_USAGE_DEFAULT.0 as u32)?;
            allocator.InitializeSampleAllocatorEx(4, 24, &attrs, &input)?;

            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;

            let flow = Arc::new((Mutex::new(Flow::default()), Condvar::new()));
            let (shared, f) = (Shared(mft.clone()), flow.clone());
            let thread = std::thread::spawn(move || {
                let shared = shared;
                init_com();
                let result = output_loop(&shared.0, s, &buffer, &f);
                f.0.lock().done = true;
                f.1.notify_all();
                if let Err(e) = result {
                    failed(e.context("video encoder"));
                }
            });
            Ok(Self { mft, allocator, flow, thread: Some(thread), name })
        }
    }

    /// A blank NV12 frame from the pool.
    pub fn frame(&self) -> Result<(IMFSample, ID3D11Texture2D, u32)> {
        unsafe {
            let sample = self.allocator.AllocateSample()?;
            let buf: IMFDXGIBuffer = sample.GetBufferByIndex(0)?.cast()?;
            let mut raw = std::ptr::null_mut();
            buf.GetResource(&ID3D11Texture2D::IID, &mut raw)?;
            Ok((sample, ID3D11Texture2D::from_raw(raw), buf.GetSubresourceIndex()?))
        }
    }

    /// Wait until the encoder can take a frame. False means it is too busy.
    pub fn ready(&self, timeout: Duration) -> bool {
        let mut f = self.flow.0.lock();
        self.flow.1.wait_while_for(&mut f, |f| f.wants == 0 && !f.done, timeout);
        f.wants > 0 && !f.done
    }

    pub fn submit(&self, sample: &IMFSample, pts: i64, duration: i64) -> Result<()> {
        unsafe {
            sample.SetSampleTime(pts)?;
            sample.SetSampleDuration(duration)?;
            self.flow.0.lock().wants -= 1;
            self.mft.ProcessInput(0, sample, 0)?;
        }
        Ok(())
    }
}

impl Drop for VideoEncoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0);
            {
                let mut f = self.flow.0.lock();
                self.flow.1.wait_while_for(&mut f, |f| !f.done, Duration::from_secs(1));
            }
            // Also unblocks the output thread if the driver never finished draining.
            if let Ok(s) = self.mft.cast::<IMFShutdown>() {
                let _ = s.Shutdown();
            }
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn output_loop(mft: &IMFTransform, s: Settings, buffer: &ReplayBuffer, flow: &(Mutex<Flow>, Condvar)) -> Result<()> {
    let events: IMFMediaEventGenerator = mft.cast()?;
    loop {
        let event = match unsafe { events.GetEvent(MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(0)) } {
            Ok(e) => e,
            Err(e) if e.code() == MF_E_SHUTDOWN => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        let kind = unsafe { event.GetType()? };
        if kind == METransformNeedInput.0 as u32 {
            flow.0.lock().wants += 1;
            flow.1.notify_all();
        } else if kind == METransformHaveOutput.0 as u32 {
            if let Some(sample) = take_output(mft)? {
                push(&sample, mft, s, buffer)?;
            }
        } else if kind == METransformDrainComplete.0 as u32 {
            return Ok(());
        } else if kind == MEError.0 as u32 {
            bail!("the graphics driver reported {:?}", unsafe { event.GetStatus()? });
        }
    }
}

fn take_output(mft: &IMFTransform) -> Result<Option<IMFSample>> {
    unsafe {
        let info = mft.GetOutputStreamInfo(0)?;
        let provides = MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0;
        let own = if info.dwFlags & provides as u32 == 0 {
            let sample = MFCreateSample()?;
            sample.AddBuffer(&MFCreateMemoryBuffer(info.cbSize)?)?;
            Some(sample)
        } else {
            None
        };
        let mut out = [MFT_OUTPUT_DATA_BUFFER { pSample: ManuallyDrop::new(own), ..Default::default() }];
        let mut status = 0;
        let res = mft.ProcessOutput(0, &mut out, &mut status);
        let sample = ManuallyDrop::take(&mut out[0].pSample);
        ManuallyDrop::drop(&mut out[0].pEvents);
        match res {
            Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                mft.SetOutputType(0, &mft.GetOutputAvailableType(0, 0)?, 0)?;
                Ok(None)
            }
            r => {
                r?;
                Ok(sample)
            }
        }
    }
}

fn push(sample: &IMFSample, mft: &IMFTransform, s: Settings, buffer: &ReplayBuffer) -> Result<()> {
    let data = sample_bytes(sample)?;
    let key = unsafe { sample.GetUINT32(&MFSampleExtension_CleanPoint) }.unwrap_or(0) != 0;
    if !buffer.has_format() {
        if !key {
            return Ok(());
        }
        // Headers are normally inside the keyframe, otherwise in the output type.
        let config = bitstream::codec_config(s.codec, &data)
            .or_else(|| {
                let (mut p, mut n) = (std::ptr::null_mut(), 0);
                unsafe {
                    let t = mft.GetOutputCurrentType(0).ok()?;
                    t.GetAllocatedBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut p, &mut n).ok()?;
                    let blob = std::slice::from_raw_parts(p, n as usize).to_vec();
                    CoTaskMemFree(Some(p as _));
                    bitstream::codec_config(s.codec, &blob)
                }
            })
            .context("the encoder sent no stream header")?;
        buffer.set_format(VideoFormat { codec: s.codec, width: s.width, height: s.height, fps: s.fps, config });
    }
    let pts = unsafe { sample.GetSampleTime()? };
    buffer.push_video(Packet { data: bitstream::to_sample(s.codec, &data).into(), pts, key });
    Ok(())
}
