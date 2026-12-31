//! Monitor capture. Windows Graphics Capture delivers each frame, the GPU scales it and
//! converts its color, and the encoder compresses it. Frames stay in graphics memory, so
//! nothing copies them through the CPU.

use crate::buffer::{ReplayBuffer, HNS};
use crate::config::{Codec, Config};
use crate::encoder::{self, VideoEncoder};
use crate::monitor::{self, Monitor};
use crate::winutil::{init_com, now};
use anyhow::{anyhow, bail, Context, Result};
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::Duration;
use windows::core::{s, Interface};
use windows::Graphics::Capture::*;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{HMODULE, LUID, RECT};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::Threading::*;
use windows::Win32::System::WinRT::Direct3D11::*;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;

/// The graphics card a monitor is plugged into. Capturing on that card avoids copies.
fn adapter_for(monitor: &Monitor) -> Result<(IDXGIAdapter1, LUID)> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        let mut first = None;
        for i in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(i) else { break };
            let luid = adapter.GetDesc1()?.AdapterLuid;
            for o in 0.. {
                let Ok(output) = adapter.EnumOutputs(o) else { break };
                if output.GetDesc()?.Monitor.0 as isize == monitor.handle {
                    return Ok((adapter, luid));
                }
            }
            first.get_or_insert((adapter, luid));
        }
        first.context("no graphics card found")
    }
}

pub fn supported_codecs(monitor: Option<&str>) -> Vec<Codec> {
    init_com();
    monitor::find(monitor)
        .and_then(|m| adapter_for(&m).ok())
        .map(|(_, luid)| encoder::supported(luid))
        .unwrap_or_default()
}

pub struct VideoInfo {
    pub encoder: String,
    pub width: u32,
    pub height: u32,
    pub hdr: bool,
}

pub struct VideoCapture {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    pub info: VideoInfo,
}

impl VideoCapture {
    /// Returns once capture is set up, or with the reason it couldn't be.
    pub fn start(
        cfg: &Config,
        buffer: Arc<ReplayBuffer>,
        failed: impl Fn(anyhow::Error) + Send + Sync + 'static,
    ) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let (cfg, flag, failed) = (cfg.clone(), stop.clone(), Arc::new(failed));
        let thread = std::thread::spawn(move || {
            init_com();
            let f = failed.clone();
            match Pipeline::new(&cfg, buffer, move |e| f(e)) {
                Ok((mut p, info)) => {
                    let _ = tx.send(Ok(info));
                    if let Err(e) = p.run(&flag) {
                        failed(e.context("screen capture"));
                    }
                }
                Err(e) => {
                    let _ = tx.send(Err(e));
                }
            }
        });
        let info = rx.recv().map_err(|_| anyhow!("screen capture crashed while starting"))??;
        Ok(Self { stop, thread: Some(thread), info })
    }
}

impl Drop for VideoCapture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct Pipeline {
    monitor: Monitor,
    fps: u32,
    context: ID3D11DeviceContext,
    rt_device: IDirect3DDevice,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    pool_size: SizeInt32,
    format: DirectXPixelFormat,
    /// Held so its texture isn't reused while it is still the newest picture.
    frame: Option<(Direct3D11CaptureFrame, ID3D11Texture2D)>,
    tonemap: Option<Tonemap>,
    scaler: Scaler,
    encoder: VideoEncoder,
}

impl Pipeline {
    fn new(
        cfg: &Config,
        buffer: Arc<ReplayBuffer>,
        failed: impl Fn(anyhow::Error) + Send + 'static,
    ) -> Result<(Self, VideoInfo)> {
        let monitor = monitor::find(cfg.monitor.as_deref()).context("no monitor found")?;
        let fps = cfg.fps.unwrap_or(monitor.fps);
        let (adapter, luid) = adapter_for(&monitor)?;
        unsafe {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let (device, context) = (device.context("no device")?, context.context("no context")?);
            // The encoder uses the device from its own threads.
            let _ = device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            let dxgi: IDXGIDevice = device.cast()?;
            // Ask to go ahead of games on a fully loaded GPU, as OBS does.
            let _ = dxgi.SetGPUThreadPriority(7);
            let rt_device: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()?;

            let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
            let item: GraphicsCaptureItem = interop
                .CreateForMonitor(HMONITOR(monitor.handle as _))
                .context("Windows refused to capture this monitor")?;
            let pool_size = item.Size()?;
            let format = if monitor.hdr {
                DirectXPixelFormat::R16G16B16A16Float
            } else {
                DirectXPixelFormat::B8G8R8A8UIntNormalized
            };
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&rt_device, format, 3, pool_size)?;
            let session = pool.CreateCaptureSession(&item)?;
            // These are missing on older Windows versions, where the defaults will do.
            let _ = session.SetIsBorderRequired(false);
            let _ = session.SetIsCursorCaptureEnabled(cfg.show_cursor);
            let _ = session.SetMinUpdateInterval(windows::Foundation::TimeSpan { duration: HNS / 2 / fps as i64 });

            let (width, height) = output_size(&monitor, cfg.height);
            let scaler = Scaler::new(&device, &context, width, height, fps)?;
            let tonemap = monitor
                .hdr
                .then(|| Tonemap::new(&device, monitor.sdr_white))
                .transpose()?;
            let settings =
                encoder::Settings { codec: cfg.codec, width, height, fps, bitrate_kbps: cfg.bitrate_kbps };
            let encoder = VideoEncoder::start(&device, luid, settings, buffer, failed)?;
            session.StartCapture()?;
            let info = VideoInfo { encoder: encoder.name.clone(), width, height, hdr: monitor.hdr };
            let me = Self {
                monitor,
                fps,
                context,
                rt_device,
                pool,
                session,
                pool_size,
                format,
                frame: None,
                tonemap,
                scaler,
                encoder,
            };
            Ok((me, info))
        }
    }

    /// Emit frames at a steady rate, repeating the last picture if nothing changed.
    fn run(&mut self, stop: &AtomicBool) -> Result<()> {
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
            timeBeginPeriod(1);
        }
        let result = self.frames(stop);
        unsafe { timeEndPeriod(1) };
        result
    }

    fn frames(&mut self, stop: &AtomicBool) -> Result<()> {
        let start = now();
        let fps = self.fps as i64;
        let time = move |n: i64| start + n * HNS / fps;
        let mut n = 0i64;
        let mut checked = start;
        while !stop.load(Ordering::Relaxed) {
            let t = now();
            let due = time(n);
            if t < due {
                std::thread::sleep(Duration::from_nanos((due - t) as u64 * 100));
            } else if t - due > 5 * HNS {
                bail!("the PC was asleep");
            } else if t - due > HNS / 10 {
                n = (t - start) * fps / HNS; // stalled: skip what we missed
            }
            if t - checked > HNS {
                checked = t;
                self.check_monitor()?;
            }
            self.latest_frame()?;
            let pts = time(n);
            n += 1;
            if self.frame.is_some() && self.encoder.ready(Duration::from_millis(50)) {
                self.encode(pts, time(n) - pts)?;
            }
        }
        Ok(())
    }

    /// Restart if HDR was toggled or the monitor went away.
    fn check_monitor(&self) -> Result<()> {
        let m = monitor::list().into_iter().find(|m| m.id == self.monitor.id);
        match m {
            None => bail!("the monitor was disconnected"),
            Some(m) if m.hdr != self.monitor.hdr || m.sdr_white != self.monitor.sdr_white => {
                bail!("display settings changed")
            }
            Some(m) if m.handle != self.monitor.handle => bail!("display layout changed"),
            _ => Ok(()),
        }
    }

    fn latest_frame(&mut self) -> Result<()> {
        // An empty pool comes back as an error; only the newest frame matters.
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            let size = frame.ContentSize()?;
            if size.Width != self.pool_size.Width || size.Height != self.pool_size.Height {
                // A game changed the resolution. The clip keeps its own size.
                self.frame = None;
                self.pool_size = size;
                drop(frame);
                self.pool.Recreate(&self.rt_device, self.format, 3, size)?;
                return Ok(());
            }
            let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
            let texture: ID3D11Texture2D = unsafe { access.GetInterface()? };
            self.frame = Some((frame, texture));
        }
        Ok(())
    }

    fn encode(&mut self, pts: i64, duration: i64) -> Result<()> {
        let (_, texture) = self.frame.as_ref().unwrap();
        let (sample, target, index) = self.encoder.frame()?;
        let source = match &mut self.tonemap {
            Some(t) => t.apply(&self.context, texture)?,
            None => texture.clone(),
        };
        self.scaler.convert(&source, &target, index)?;
        self.encoder.submit(&sample, pts, duration)
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        self.frame = None;
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

fn output_size(m: &Monitor, height: Option<u32>) -> (u32, u32) {
    let h = height.unwrap_or(m.height).min(m.height).max(2) & !1;
    let w = (m.width as u64 * h as u64 / m.height.max(1) as u64) as u32;
    (w.max(2) & !1, h)
}

/// RGB to NV12 (what encoders take) with scaling, done by the GPU's video unit.
struct Scaler {
    device: ID3D11VideoDevice,
    context: ID3D11VideoContext1,
    width: u32,
    height: u32,
    fps: u32,
    processor: Option<Processor>,
}

struct Processor {
    source: (u32, u32),
    list: ID3D11VideoProcessorEnumerator,
    vp: ID3D11VideoProcessor,
}

impl Scaler {
    fn new(device: &ID3D11Device, context: &ID3D11DeviceContext, width: u32, height: u32, fps: u32) -> Result<Self> {
        Ok(Self { device: device.cast()?, context: context.cast()?, width, height, fps, processor: None })
    }

    fn setup(&mut self, source: (u32, u32)) -> Result<()> {
        let rate = DXGI_RATIONAL { Numerator: self.fps, Denominator: 1 };
        let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: source.0,
            InputHeight: source.1,
            OutputFrameRate: rate,
            OutputWidth: self.width,
            OutputHeight: self.height,
            Usage: D3D11_VIDEO_USAGE_OPTIMAL_QUALITY,
        };
        unsafe {
            let list = self.device.CreateVideoProcessorEnumerator(&desc)?;
            let vp = self.device.CreateVideoProcessor(&list, 0)?;
            let c = &self.context;
            c.VideoProcessorSetStreamFrameFormat(&vp, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            c.VideoProcessorSetStreamColorSpace1(&vp, 0, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
            c.VideoProcessorSetOutputColorSpace1(&vp, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709);
            // Fit inside the clip, with black bars if the shape differs.
            let scale = (self.width as f64 / source.0 as f64).min(self.height as f64 / source.1 as f64);
            let w = ((source.0 as f64 * scale).round() as i32).min(self.width as i32);
            let h = ((source.1 as f64 * scale).round() as i32).min(self.height as i32);
            let (x, y) = ((self.width as i32 - w) / 2, (self.height as i32 - h) / 2);
            let rect = RECT { left: x, top: y, right: x + w, bottom: y + h };
            c.VideoProcessorSetStreamDestRect(&vp, 0, true, Some(&rect));
            self.processor = Some(Processor { source, list, vp });
        }
        Ok(())
    }

    fn convert(&mut self, source: &ID3D11Texture2D, target: &ID3D11Texture2D, index: u32) -> Result<()> {
        unsafe {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            source.GetDesc(&mut desc);
            let size = (desc.Width, desc.Height);
            if self.processor.as_ref().is_none_or(|p| p.source != size) {
                self.setup(size)?;
            }
            let p = self.processor.as_ref().unwrap();
            let (mut input, mut output) = (None, None);
            let input_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                FourCC: 0,
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                ..Default::default()
            };
            self.device.CreateVideoProcessorInputView(source, &p.list, &input_desc, Some(&mut input))?;
            let output_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2DARRAY,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                    Texture2DArray: D3D11_TEX2D_ARRAY_VPOV { MipSlice: 0, FirstArraySlice: index, ArraySize: 1 },
                },
            };
            self.device.CreateVideoProcessorOutputView(target, &p.list, &output_desc, Some(&mut output))?;
            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                pInputSurface: ManuallyDrop::new(input),
                ..Default::default()
            };
            let result = self.context.VideoProcessorBlt(&p.vp, &output.unwrap(), 0, std::slice::from_ref(&stream));
            ManuallyDrop::drop(&mut stream.pInputSurface);
            Ok(result?)
        }
    }
}

/// Converts an HDR desktop to normal range, so clips don't look washed out.
struct Tonemap {
    device: ID3D11Device,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    constants: ID3D11Buffer,
    target: Option<(ID3D11Texture2D, ID3D11RenderTargetView, u32, u32)>,
}

const SHADER: &str = r#"
cbuffer C : register(b0) { float white; float3 pad; };
Texture2D<float4> src : register(t0);
float4 vs(uint i : SV_VertexID) : SV_Position {
    return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0, 1);
}
float4 ps(float4 p : SV_Position) : SV_Target {
    // scRGB: linear light, 1.0 = 80 nits. Rescale so normal white is 1.0.
    float3 c = max(src.Load(int3(p.xy, 0)).rgb / white, 0);
    // Leave ordinary colors alone and compress highlights into the last 10%.
    const float knee = 0.9;
    float m = max(c.r, max(c.g, c.b));
    if (m > knee) {
        float t = (m - knee) / (1 - knee);
        c *= (knee + (1 - knee) * t / (1 + t)) / m;
    }
    c = c <= 0.0031308 ? c * 12.92 : 1.055 * pow(c, 1 / 2.4) - 0.055;
    return float4(c, 1);
}
"#;

fn compile(entry: windows::core::PCSTR, target: windows::core::PCSTR) -> Result<Vec<u8>> {
    unsafe {
        let mut blob = None;
        D3DCompile(SHADER.as_ptr() as _, SHADER.len(), None, None, None, entry, target, 0, 0, &mut blob, None)?;
        let blob = blob.context("empty shader")?;
        Ok(std::slice::from_raw_parts(blob.GetBufferPointer() as *const u8, blob.GetBufferSize()).to_vec())
    }
}

impl Tonemap {
    fn new(device: &ID3D11Device, white: f32) -> Result<Self> {
        unsafe {
            let (mut vs, mut ps, mut constants) = (None, None, None);
            device.CreateVertexShader(&compile(s!("vs"), s!("vs_5_0"))?, None, Some(&mut vs))?;
            device.CreatePixelShader(&compile(s!("ps"), s!("ps_5_0"))?, None, Some(&mut ps))?;
            let values = [white, 0.0, 0.0, 0.0];
            let desc = D3D11_BUFFER_DESC {
                ByteWidth: 16,
                Usage: D3D11_USAGE_IMMUTABLE,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                ..Default::default()
            };
            let data = D3D11_SUBRESOURCE_DATA { pSysMem: values.as_ptr() as _, ..Default::default() };
            device.CreateBuffer(&desc, Some(&data), Some(&mut constants))?;
            Ok(Self {
                device: device.clone(),
                vs: vs.unwrap(),
                ps: ps.unwrap(),
                constants: constants.unwrap(),
                target: None,
            })
        }
    }

    fn apply(&mut self, c: &ID3D11DeviceContext, source: &ID3D11Texture2D) -> Result<ID3D11Texture2D> {
        unsafe {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            source.GetDesc(&mut desc);
            let (w, h) = (desc.Width, desc.Height);
            if self.target.as_ref().is_none_or(|t| (t.2, t.3) != (w, h)) {
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: w,
                    Height: h,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                    ..Default::default()
                };
                let (mut tex, mut view) = (None, None);
                self.device.CreateTexture2D(&desc, None, Some(&mut tex))?;
                let tex = tex.unwrap();
                self.device.CreateRenderTargetView(&tex, None, Some(&mut view))?;
                self.target = Some((tex, view.unwrap(), w, h));
            }
            let (tex, view, ..) = self.target.as_ref().unwrap();
            let mut input = None;
            self.device.CreateShaderResourceView(source, None, Some(&mut input))?;
            c.OMSetRenderTargets(Some(&[Some(view.clone())]), None);
            let port = D3D11_VIEWPORT { Width: w as f32, Height: h as f32, MaxDepth: 1.0, ..Default::default() };
            c.RSSetViewports(Some(&[port]));
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetShader(&self.vs, None);
            c.PSSetShader(&self.ps, None);
            c.PSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
            c.PSSetShaderResources(0, Some(&[input]));
            c.Draw(3, 0);
            c.PSSetShaderResources(0, Some(&[None]));
            c.OMSetRenderTargets(Some(&[None]), None);
            Ok(tex.clone())
        }
    }
}
