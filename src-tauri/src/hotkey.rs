//! Global hotkey by polling key state, the same way OBS does it.
//!
//! RegisterHotKey would only fire when the modifiers match exactly, so holding
//! Shift to sprint would block an F-key. Here, extra held keys don't matter.

use crate::config::Hotkey;
use parking_lot::Mutex;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Default)]
struct Inner {
    hotkey: Hotkey,
    /// Set while the settings page waits for the user to press a new shortcut.
    paused: bool,
}

#[derive(Clone, Default)]
pub struct Hotkeys(Arc<Mutex<Inner>>);

fn down(vk: u16) -> bool {
    unsafe { GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0 }
}

fn held(h: &Hotkey) -> bool {
    h.vk != 0
        && down(h.vk)
        && (!h.ctrl || down(VK_CONTROL.0))
        && (!h.alt || down(VK_MENU.0))
        && (!h.shift || down(VK_SHIFT.0))
}

impl Hotkeys {
    pub fn start(hotkey: Hotkey, pressed: impl Fn() + Send + 'static) -> Self {
        let me = Self(Arc::new(Mutex::new(Inner { hotkey, paused: false })));
        let inner = me.0.clone();
        std::thread::spawn(move || {
            let mut was = true; // ignore a key already held at start-up
            loop {
                std::thread::sleep(Duration::from_millis(10));
                let (hotkey, paused) = {
                    let i = inner.lock();
                    (i.hotkey, i.paused)
                };
                let is = held(&hotkey);
                if is && !was && !paused {
                    pressed();
                }
                was = is || paused;
            }
        });
        me
    }

    pub fn set(&self, hotkey: Hotkey) {
        self.0.lock().hotkey = hotkey;
    }

    /// Wait for the user to press a shortcut. `None` if they press Escape or time out.
    pub fn record(&self) -> Option<Hotkey> {
        self.0.lock().paused = true;
        let result = record();
        // Wait for release, so choosing a shortcut doesn't also save a clip.
        if let Some(h) = result {
            let t = Instant::now();
            while down(h.vk) && t.elapsed() < Duration::from_secs(3) {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        self.0.lock().paused = false;
        result
    }
}

fn record() -> Option<Hotkey> {
    // Modifiers and the main mouse buttons can't be the key itself.
    let usable = |vk: u16| {
        !matches!(vk, 0x01 | 0x02 | 0x10..=0x12 | 0x5b | 0x5c | 0xa0..=0xa5 | 0x07 | 0x0a | 0x0b | 0x5e)
    };
    let mut before: Vec<bool> = (0..=0xfe).map(down).collect();
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(10));
        for vk in 0..=0xfeu16 {
            let is = down(vk);
            if is && !before[vk as usize] && usable(vk) {
                if vk == VK_ESCAPE.0 {
                    return None;
                }
                return Some(Hotkey { ctrl: down(VK_CONTROL.0), alt: down(VK_MENU.0), shift: down(VK_SHIFT.0), vk });
            }
            before[vk as usize] = is;
        }
    }
    None
}

pub fn label(h: &Hotkey) -> String {
    if h.vk == 0 {
        return "Not set".into();
    }
    let key = match h.vk {
        0x04 => "Middle mouse".into(),
        0x05 => "Mouse 4".into(),
        0x06 => "Mouse 5".into(),
        0x70..=0x87 => format!("F{}", h.vk - 0x6f),
        0x30..=0x39 | 0x41..=0x5a => (h.vk as u8 as char).to_string(),
        0x60..=0x69 => format!("Num {}", h.vk - 0x60),
        vk => unsafe {
            let mut scan = MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC_EX);
            // These share scan codes with the number pad unless marked "extended".
            if matches!(vk, 0x21..=0x28 | 0x2d | 0x2e | 0x6f | 0x90) {
                scan |= 0xe000;
            }
            let extended = scan & 0xff00 != 0;
            let param = ((scan & 0xff) << 16 | (extended as u32) << 24) as i32;
            let mut buf = [0u16; 64];
            let n = GetKeyNameTextW(param, &mut buf);
            if n > 0 { String::from_utf16_lossy(&buf[..n as usize]) } else { format!("Key {vk}") }
        },
    };
    let mut out = String::new();
    for (on, name) in [(h.ctrl, "Ctrl + "), (h.alt, "Alt + "), (h.shift, "Shift + ")] {
        if on {
            out += name;
        }
    }
    out + &key
}
