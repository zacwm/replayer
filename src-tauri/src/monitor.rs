//! Listing monitors with their real names, HDR state and a stable id.

use crate::config::clamp_fps;
use crate::winutil::from_wide;
use serde::Serialize;
use windows::core::BOOL;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{ERROR_SUCCESS, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::*;

#[derive(Clone, Debug, Serialize)]
pub struct Monitor {
    /// Device path; unlike `\\.\DISPLAY1` it stays the same across reboots.
    pub id: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// Its refresh rate, within what we can record.
    pub fps: u32,
    pub primary: bool,
    pub hdr: bool,
    /// Brightness of SDR white, where 1.0 is 80 nits. Only meaningful with HDR on.
    #[serde(skip)]
    pub sdr_white: f32,
    #[serde(skip)]
    pub handle: isize,
}

pub fn list() -> Vec<Monitor> {
    unsafe extern "system" fn add(h: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
        let out = unsafe { &mut *(out.0 as *mut Vec<Monitor>) };
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if unsafe { GetMonitorInfoW(h, &mut info as *mut _ as *mut MONITORINFO) }.as_bool() {
            let r = info.monitorInfo.rcMonitor;
            let gdi = from_wide(&info.szDevice);
            out.push(Monitor {
                id: gdi.clone(),
                name: gdi,
                width: (r.right - r.left) as u32,
                height: (r.bottom - r.top) as u32,
                fps: 60,
                primary: info.monitorInfo.dwFlags & 1 != 0,
                hdr: false,
                sdr_white: 1.0,
                handle: h.0 as isize,
            });
        }
        true.into()
    }
    let mut out: Vec<Monitor> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut out as *mut _ as isize));
        add_details(&mut out);
    }
    out
}

unsafe fn add_details(monitors: &mut [Monitor]) {
    let (mut np, mut nm) = (0, 0);
    if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm) != ERROR_SUCCESS {
        return;
    }
    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
    if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None)
        != ERROR_SUCCESS
    {
        return;
    }
    for path in &paths[..np as usize] {
        let header = |kind, size: usize, target: bool| DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: kind,
            size: size as u32,
            adapterId: if target { path.targetInfo.adapterId } else { path.sourceInfo.adapterId },
            id: if target { path.targetInfo.id } else { path.sourceInfo.id },
        };
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
        source.header = header(DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, size_of_val(&source), false);
        if DisplayConfigGetDeviceInfo(&mut source.header) != 0 {
            continue;
        }
        let gdi = from_wide(&source.viewGdiDeviceName);
        let Some(m) = monitors.iter_mut().find(|m| m.id == gdi) else { continue };
        let rate = path.targetInfo.refreshRate;
        if rate.Numerator > 0 && rate.Denominator > 0 {
            // Rounded, because 60 Hz monitors often run at 59.94.
            m.fps = clamp_fps((rate.Numerator as f64 / rate.Denominator as f64).round() as u32);
        }

        let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
        target.header = header(DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, size_of_val(&target), true);
        if DisplayConfigGetDeviceInfo(&mut target.header) == 0 {
            let (id, name) = (from_wide(&target.monitorDevicePath), from_wide(&target.monitorFriendlyDeviceName));
            if !id.is_empty() {
                m.id = id;
            }
            if !name.is_empty() {
                m.name = name;
            }
        }
        let mut color = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO::default();
        color.header = header(DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO, size_of_val(&color), true);
        if DisplayConfigGetDeviceInfo(&mut color.header) == 0 {
            m.hdr = color.Anonymous.value & 2 != 0; // advancedColorEnabled
        }
        let mut white = DISPLAYCONFIG_SDR_WHITE_LEVEL::default();
        white.header = header(DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, size_of_val(&white), true);
        if DisplayConfigGetDeviceInfo(&mut white.header) == 0 && white.SDRWhiteLevel > 0 {
            m.sdr_white = white.SDRWhiteLevel as f32 / 1000.0;
        }
    }
}

/// The chosen monitor, or the primary one if it isn't connected.
pub fn find(id: Option<&str>) -> Option<Monitor> {
    let all = list();
    all.iter()
        .find(|m| Some(m.id.as_str()) == id)
        .or_else(|| all.iter().find(|m| m.primary))
        .or_else(|| all.first())
        .cloned()
}
