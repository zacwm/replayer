//! Picks the folder a clip belongs in. For a fullscreen window that is the user's rule
//! for its title, else the name a game catalog has for its exe, else the title itself.
//! For anything else it is "Desktop".

use crate::config::{FolderRule, CLIP_NAME};
use crate::process::{self, Processes};
use crate::winutil::from_wide;
use windows::core::w;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const DESKTOP: &str = "Desktop";

/// Title of the window in front, if it is fullscreen or borderless.
pub fn current_title() -> Option<String> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() || !is_fullscreen(hwnd) {
            return None;
        }
        // The desktop itself also covers the whole screen.
        let mut class = [0u16; 64];
        GetClassNameW(hwnd, &mut class);
        if matches!(from_wide(&class).as_str(), "Progman" | "WorkerW" | "XamlExplorerHostIslandWindow") {
            return None;
        }
        let mut buf = [0u16; 256];
        let n = GetWindowTextW(hwnd, &mut buf);
        (n > 0).then(|| from_wide(&buf))
    }
}

/// Full path of the program in front, or only its exe name if Windows won't tell us more.
/// `None` if that is Replayer.
pub fn current_exe() -> Option<String> {
    let pid_of = |w| {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(w, Some(&mut pid)) };
        pid
    };
    let window = unsafe { GetForegroundWindow() };
    let pid = pid_of(window);
    if pid == 0 || pid == std::process::id() {
        return None;
    }
    let processes = Processes::snapshot();
    let path = |pid| process::path(pid).or_else(|| processes.name(pid).map(Into::into));
    let name = processes.name(pid)?;
    if name.eq_ignore_ascii_case("ApplicationFrameHost.exe") {
        // Windows draws the frame of Microsoft Store apps. The app itself is the window inside.
        let inner = unsafe { FindWindowExW(Some(window), None, w!("Windows.UI.Core.CoreWindow"), None) };
        if let Some(app) = inner.ok().and_then(|w| path(pid_of(w))) {
            return Some(app);
        }
    }
    path(pid)
}

unsafe fn is_fullscreen(hwnd: HWND) -> bool {
    let mut w = RECT::default();
    if GetWindowRect(hwnd, &mut w).is_err() {
        return false;
    }
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    if !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY), &mut info).as_bool() {
        return false;
    }
    let m = info.rcMonitor;
    ((w.right - w.left) - (m.right - m.left)).abs() <= 3 && ((w.bottom - w.top) - (m.bottom - m.top)).abs() <= 3
}

/// `known` looks the game up in the catalogs. It only runs if no rule matches.
pub fn folder_for(title: Option<&str>, rules: &[FolderRule], known: impl FnOnce() -> Option<String>) -> String {
    let Some(title) = title else { return DESKTOP.into() };
    let lower = title.to_lowercase();
    let rule = rules.iter().find(|r| !r.contains.is_empty() && lower.contains(&r.contains.to_lowercase()));
    let name = rule.map(|r| r.folder.clone()).or_else(known).unwrap_or_else(|| title.into());
    clean(&name, 80).unwrap_or_else(|| DESKTOP.into())
}

/// Fill in a clip name format such as "{game} {date}". `now` is the date and the time.
/// Falls back to the default format if nothing usable is left.
pub fn file_name(format: &str, game: &str, exe: Option<&str>, now: [&str; 2]) -> String {
    // No exe means Replayer itself was in front.
    let program = exe.map_or("Replayer", |e| e.rsplit_once('.').map_or(e, |(name, _)| name));
    // The game comes last, so a window title can't bring in parts of its own.
    let fill = |f: &str| {
        f.replace("{date}", now[0]).replace("{time}", now[1]).replace("{program}", program).replace("{game}", game)
    };
    clean(&fill(format), 120).unwrap_or_else(|| fill(CLIP_NAME))
}

/// Remove what Windows doesn't allow in a file name. `None` if nothing usable is left.
pub fn clean(name: &str, max: usize) -> Option<String> {
    let clean: String = name
        .chars()
        .filter(|c| !c.is_control() && !r#"<>:"/\|?*™®©"#.contains(*c))
        .take(max)
        .collect();
    // Windows drops trailing dots and spaces, and forbids old device names.
    let clean = clean.trim().trim_end_matches(['.', ' ']);
    let device = ["CON", "PRN", "AUX", "NUL"].iter().any(|d| d.eq_ignore_ascii_case(clean));
    (!clean.is_empty() && !device).then(|| clean.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders() {
        let rules = crate::config::Config::default().folder_rules;
        let f = |t| folder_for(Some(t), &rules, || None);
        assert_eq!(folder_for(None, &rules, || Some("Game".into())), "Desktop");
        assert_eq!(f("Minecraft 1.21.10"), "Minecraft");
        assert_eq!(f("Inbox - Google Chrome"), "Desktop");
        assert_eq!(f("Baldur's Gate™ 3: Act 1"), "Baldur's Gate 3 Act 1");
        assert_eq!(f("..\\..\\evil"), "....evil");
        assert_eq!(f("..."), "Desktop");
        assert_eq!(f("nul"), "Desktop");

        let known = |t, name: &str| folder_for(Some(t), &rules, || Some(name.into()));
        assert_eq!(known("Some Game (DX12) 60 fps", "Some Game™"), "Some Game");
        assert_eq!(known("Minecraft 1.21.10", "Other"), "Minecraft");
        assert_eq!(known("Some Game", "..\\..\\evil"), "....evil");
    }

    #[test]
    fn file_names() {
        let f = |format, exe| file_name(format, "osu!", exe, ["2026-12-31", "18-05-09"]);
        assert_eq!(f(CLIP_NAME, None), "Replay_2026-12-31_18-05-09");
        assert_eq!(f("{game} {program} {date}", Some("osu!.exe")), "osu! osu! 2026-12-31");
        assert_eq!(f("{program}", None), "Replayer");
        assert_eq!(f("..\\{game}/{time}: a?", None), "..osu!18-05-09 a");
        assert_eq!(f("???", None), "Replay_2026-12-31_18-05-09");
        assert_eq!(file_name("{game}", "{date}", None, ["a", "b"]), "{date}");
    }
}
