//! The desktop app: tray icon, window, and the commands the page can call.

use crate::config::{Codec, Config, Hotkey};
use crate::engine::{Engine, Status};
use crate::hotkey::{self, Hotkeys};
use crate::{audio, clips, monitor, video};
use parking_lot::Mutex;
use serde::Serialize;
use std::path::PathBuf;
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_autostart::ManagerExt;

struct App {
    engine: Engine,
    hotkeys: Hotkeys,
    config_path: PathBuf,
    cache: PathBuf,
    saving: AtomicBool,
    export: Mutex<Option<Child>>,
}

type Reply<T> = Result<T, String>;

fn text(e: impl Into<anyhow::Error>) -> String {
    format!("{:#}", e.into())
}

/// Run slow work off the UI thread.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> anyhow::Result<T> + Send + 'static) -> Reply<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(text)?.map_err(text)
}

// ---------------------------------------------------------------- commands

#[tauri::command]
fn status(app: State<App>) -> Status {
    app.engine.status()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    config: Config,
    hotkey_label: String,
    autostart: bool,
}

#[tauri::command]
fn get_settings(handle: AppHandle, app: State<App>) -> Settings {
    let config = app.engine.config();
    Settings {
        hotkey_label: hotkey::label(&config.hotkey),
        autostart: handle.autolaunch().is_enabled().unwrap_or(false),
        config,
    }
}

#[tauri::command]
async fn set_config(handle: AppHandle, config: Config) -> Reply<()> {
    blocking(move || {
        let app = handle.state::<App>();
        let config = config.sanitized();
        config.save(&app.config_path)?;
        allow_files(&handle, &config);
        app.hotkeys.set(config.hotkey);
        app.engine.set_config(config);
        Ok(())
    })
    .await
}

#[tauri::command]
fn set_autostart(handle: AppHandle, on: bool) -> Reply<()> {
    let auto = handle.autolaunch();
    if on { auto.enable() } else { auto.disable() }.map_err(text)
}

#[derive(Serialize)]
struct Devices {
    monitors: Vec<monitor::Monitor>,
    inputs: Vec<audio::InputDevice>,
    apps: Vec<String>,
    codecs: Vec<Codec>,
}

#[tauri::command]
async fn devices(monitor: Option<String>) -> Reply<Devices> {
    blocking(move || {
        Ok(Devices {
            monitors: monitor::list(),
            inputs: audio::input_devices().unwrap_or_default(),
            apps: audio::audio_apps().unwrap_or_default(),
            codecs: video::supported_codecs(monitor.as_deref()),
        })
    })
    .await
}

#[derive(Serialize)]
struct Recorded {
    hotkey: Hotkey,
    label: String,
}

#[tauri::command]
async fn record_hotkey(handle: AppHandle) -> Reply<Option<Recorded>> {
    blocking(move || {
        let h = handle.state::<App>().hotkeys.record();
        Ok(h.map(|hotkey| Recorded { label: hotkey::label(&hotkey), hotkey }))
    })
    .await
}

#[tauri::command]
async fn set_enabled(handle: AppHandle, on: bool) -> Reply<()> {
    blocking(move || {
        handle.state::<App>().engine.set_enabled(on);
        Ok(())
    })
    .await
}

#[tauri::command]
fn save_replay(handle: AppHandle) {
    save(&handle);
}

#[tauri::command]
async fn list_clips(handle: AppHandle) -> Reply<Vec<clips::Clip>> {
    blocking(move || Ok(clips::list(&handle.state::<App>().engine.config().clips_dir))).await
}

#[tauri::command]
async fn clip_meta(handle: AppHandle, path: PathBuf) -> Reply<clips::Meta> {
    blocking(move || clips::meta(&path, &handle.state::<App>().cache)).await
}

#[tauri::command]
async fn open_clip(handle: AppHandle, path: PathBuf) -> Reply<clips::OpenClip> {
    blocking(move || clips::open(&path, &handle.state::<App>().cache)).await
}

#[tauri::command]
async fn read_pcm(handle: AppHandle, key: String, track: usize, start: u64, count: u64) -> Reply<tauri::ipc::Response> {
    blocking(move || {
        clips::pcm(&handle.state::<App>().cache, &key, track, start, count).map(tauri::ipc::Response::new)
    })
    .await
}

#[tauri::command]
async fn export_clip(handle: AppHandle, job: clips::Export) -> Reply<()> {
    blocking(move || {
        let app = handle.state::<App>();
        clips::export(
            &job,
            |p| {
                let _ = handle.emit("export-progress", p);
            },
            |child| {
                let mut slot = app.export.lock();
                if slot.is_some() {
                    if let Some(mut c) = child {
                        let _ = c.kill();
                    }
                    return false;
                }
                *slot = child;
                true
            },
            || app.export.lock().take(),
        )
    })
    .await
}

#[tauri::command]
fn cancel_export(app: State<App>) {
    if let Some(mut c) = app.export.lock().take() {
        let _ = c.kill();
        let _ = c.wait();
    }
}

#[tauri::command]
async fn delete_clips(handle: AppHandle, paths: Vec<PathBuf>) -> Reply<()> {
    blocking(move || clips::recycle_all(&paths, &handle.state::<App>().engine.config().clips_dir)).await
}

#[tauri::command]
fn reveal_clip(path: PathBuf) -> Reply<()> {
    clips::reveal(&path).map_err(text)
}

// ---------------------------------------------------------------- saving

fn save(handle: &AppHandle) {
    let handle = handle.clone();
    std::thread::spawn(move || {
        let app = handle.state::<App>();
        if app.saving.swap(true, Ordering::SeqCst) {
            return; // the key was pressed twice
        }
        let result = app.engine.save();
        app.saving.store(false, Ordering::SeqCst);
        let sound = app.engine.config().play_sound;
        match result {
            Ok(path) => {
                if sound {
                    play_saved();
                }
                let _ = handle.emit("clip-saved", path);
            }
            Err(e) => {
                if sound {
                    use windows::Win32::System::Diagnostics::Debug::MessageBeep;
                    use windows::Win32::UI::WindowsAndMessaging::MB_ICONERROR;
                    let _ = unsafe { MessageBeep(MB_ICONERROR) };
                }
                let _ = handle.emit("save-failed", text(e));
            }
        }
    });
}

fn play_saved() {
    use windows::Win32::Media::Audio::*;
    static SOUND: &[u8] = include_bytes!("../sounds/replay-saved.wav");
    let _ = unsafe {
        PlaySoundW(
            windows::core::PCWSTR(SOUND.as_ptr() as _),
            None,
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        )
    };
}

// ---------------------------------------------------------------- window and tray

/// Let the page load videos from the clips folder and our cache, and nothing else.
fn allow_files(handle: &AppHandle, cfg: &Config) {
    let scope = handle.asset_protocol_scope();
    let _ = scope.allow_directory(&cfg.clips_dir, true);
    let _ = scope.allow_directory(&handle.state::<App>().cache, true);
}

fn show_window(handle: &AppHandle) {
    let handle = handle.clone();
    // Creating a window inside an event handler can deadlock on Windows.
    std::thread::spawn(move || {
        if let Some(w) = handle.get_webview_window("main") {
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
            return;
        }
        let window = WebviewWindowBuilder::new(&handle, "main", WebviewUrl::App("index.html".into()))
            .title("Replayer")
            .inner_size(1240.0, 820.0)
            .min_inner_size(920.0, 620.0)
            .theme(Some(tauri::Theme::Dark))
            .background_color(tauri::window::Color(16, 17, 21, 255))
            .center()
            .build();
        if let Err(e) = window {
            eprintln!("could not open the window: {e}");
        }
    });
}

fn build_tray(handle: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(handle, "open", "Open Replayer", true, None::<&str>)?;
    let save_item = MenuItem::with_id(handle, "save", "Save replay", true, None::<&str>)?;
    let toggle = MenuItem::with_id(handle, "toggle", "Pause / resume replay", true, None::<&str>)?;
    let quit = MenuItem::with_id(handle, "quit", "Quit", true, None::<&str>)?;
    let line = PredefinedMenuItem::separator(handle)?;
    let menu = Menu::with_items(handle, &[&open, &save_item, &toggle, &line, &quit])?;
    let mut tray = TrayIconBuilder::with_id("tray")
        .tooltip("Replayer")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|h, e| match e.id().as_ref() {
            "open" => show_window(h),
            "save" => save(h),
            "toggle" => {
                let h = h.clone();
                std::thread::spawn(move || {
                    let engine = &h.state::<App>().engine;
                    engine.set_enabled(engine.status().state == "stopped");
                });
            }
            "quit" => h.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                show_window(tray.app_handle());
            }
        });
    if let Some(icon) = handle.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(handle)?;
    Ok(())
}

fn load_config(path: &std::path::Path) -> Config {
    if !path.exists() {
        return Config::default();
    }
    Config::load(path).unwrap_or_else(|e| {
        // Keep the unreadable file so nothing the user set up is lost.
        eprintln!("{e:#}");
        let _ = std::fs::rename(path, path.with_extension("broken.json"));
        Config::default()
    })
}

pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|h, _, _| show_window(h)))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::init(Default::default(), Some(vec!["--minimized"])))
        .invoke_handler(tauri::generate_handler![
            status,
            get_settings,
            set_config,
            set_autostart,
            devices,
            record_hotkey,
            set_enabled,
            save_replay,
            list_clips,
            clip_meta,
            open_clip,
            read_pcm,
            export_clip,
            cancel_export,
            delete_clips,
            reveal_clip
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            let config_path = dir("APPDATA").join("config.json");
            let config = load_config(&config_path);
            let h = handle.clone();
            let hotkeys = Hotkeys::start(config.hotkey, move || save(&h));
            app.manage(App {
                engine: Engine::new(config.clone())?,
                hotkeys,
                config_path,
                cache: dir("LOCALAPPDATA").join("cache"),
                saving: AtomicBool::new(false),
                export: Mutex::new(None),
            });
            allow_files(&handle, &config);
            build_tray(&handle)?;
            if !std::env::args().any(|a| a == "--minimized") {
                show_window(&handle);
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("Replayer could not start");
    app.run(|handle, event| match event {
        // Closing the window frees its memory; recording carries on in the tray.
        RunEvent::ExitRequested { api, code: None, .. } => api.prevent_exit(),
        RunEvent::Exit => {
            let app = handle.state::<App>();
            app.engine.set_enabled(false);
            if let Some(mut c) = app.export.lock().take() {
                let _ = c.kill();
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        _ => {}
    });
}

fn dir(var: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(crate::winutil::exe_dir).join("Replayer")
}
