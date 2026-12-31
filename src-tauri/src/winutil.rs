//! Small Windows helpers shared by the capture modules.

use std::path::PathBuf;
use windows::core::PWSTR;
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

/// Stops helper programs from flashing a console window.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Marks a COM object as safe to hand to another thread. Only wrap objects whose
/// documentation says they are free-threaded (or that we protect ourselves).
pub struct Shared<T>(pub T);
unsafe impl<T> Send for Shared<T> {}
unsafe impl<T> Sync for Shared<T> {}

/// Current QPC time in 100 ns units, the clock WASAPI and Graphics Capture use too.
pub fn now() -> i64 {
    static FREQ: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    let freq = *FREQ.get_or_init(|| {
        let mut f = 0;
        let _ = unsafe { QueryPerformanceFrequency(&mut f) };
        f.max(1)
    });
    let mut t = 0;
    let _ = unsafe { QueryPerformanceCounter(&mut t) };
    (t as i128 * 10_000_000 / freq as i128) as i64
}

/// Join the multithreaded COM apartment on this thread.
pub fn init_com() {
    // Never balanced with CoUninitialize: these threads end only after dropping
    // their COM objects, and the process-wide apartment should stay alive.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
}

/// Take ownership of a string Windows allocated with CoTaskMemAlloc.
pub fn take_string(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn from_wide(s: &[u16]) -> String {
    let n = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..n])
}

/// Our folder in `%APPDATA%` or `%LOCALAPPDATA%`.
pub fn data_dir(var: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(exe_dir).join("Replayer")
}

pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Into::into))
        .unwrap_or_default()
}
