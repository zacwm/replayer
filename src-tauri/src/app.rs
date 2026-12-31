//! The desktop app: tray icon, window, and the commands the page can call.

use crate::config::{Codec, Config, Hotkey};
use crate::engine::{Engine, Status};
use crate::hotkey::{self, Hotkeys};
use crate::winutil::data_dir;
use crate::{audio, catalog, clips, monitor, update, video};
use anyhow::Context;
use parking_lot::Mutex;
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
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
    update: Mutex<Option<update::Release>>,
    updating: AtomicBool,
    /// When and why the last sync of a catalog failed, by address. Locked separately from
    /// `syncing`, so the settings page never waits for the network.
    catalog_errors: Mutex<HashMap<String, (Instant, String)>>,
    /// Held while catalogs sync, so that only one thread does it.
    syncing: Mutex<()>,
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
    /// Nothing has been saved yet, so the page should show the setup.
    first_run: bool,
}

#[tauri::command]
fn get_settings(handle: AppHandle, app: State<App>) -> Settings {
    let config = app.engine.config();
    Settings {
        hotkey_label: hotkey::label(&config.hotkey),
        autostart: handle.autolaunch().is_enabled().unwrap_or(false),
        first_run: !app.config_path.exists(),
        config,
    }
}

#[tauri::command]
async fn set_config(handle: AppHandle, config: Config) -> Reply<()> {
    blocking(move || apply_config(&handle, config)).await
}

fn apply_config(handle: &AppHandle, config: Config) -> anyhow::Result<()> {
    let app = handle.state::<App>();
    let config = config.sanitized();
    config.save(&app.config_path)?;
    allow_files(handle, &config);
    app.hotkeys.set(config.hotkey);
    app.engine.set_config(config);
    // Fetch a catalog as soon as it is added.
    let handle = handle.clone();
    std::thread::spawn(move || sync_catalogs(&handle, false));
    Ok(())
}

/// Save the choices from the first launch, then start recording.
/// Settings are written last, so if anything fails the setup stays open.
#[tauri::command]
async fn finish_setup(handle: AppHandle, config: Config, autostart: bool) -> Reply<()> {
    blocking(move || {
        if !config.clips_dir.is_absolute() {
            anyhow::bail!("Choose a full folder path, such as D:\\Clips");
        }
        std::fs::create_dir_all(&config.clips_dir)
            .with_context(|| format!("Replayer can't use {}", config.clips_dir.display()))?;
        let auto = handle.autolaunch();
        if auto.is_enabled().unwrap_or(false) != autostart {
            if autostart { auto.enable() } else { auto.disable() }
                .context("Windows refused to change the start-up setting")?;
        }
        apply_config(&handle, config)?;
        handle.state::<App>().engine.set_enabled(true);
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
async fn list_clips(handle: AppHandle) -> Reply<clips::Library> {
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
async fn create_folder(handle: AppHandle, parent: String, name: String) -> Reply<String> {
    blocking(move || clips::create_folder(&handle.state::<App>().engine.config().clips_dir, &parent, &name)).await
}

#[tauri::command]
async fn move_folder(handle: AppHandle, folder: String, parent: String, name: String) -> Reply<String> {
    blocking(move || clips::move_folder(&handle.state::<App>().engine.config().clips_dir, &folder, &parent, &name)).await
}

#[tauri::command]
async fn delete_folder(handle: AppHandle, folder: String) -> Reply<()> {
    blocking(move || clips::recycle_folder(&handle.state::<App>().engine.config().clips_dir, &folder)).await
}

#[tauri::command]
async fn move_clips(handle: AppHandle, paths: Vec<PathBuf>, folder: String) -> Reply<()> {
    blocking(move || clips::move_clips(&handle.state::<App>().engine.config().clips_dir, &paths, &folder)).await
}

#[tauri::command]
fn reveal_clip(path: PathBuf) -> Reply<()> {
    clips::reveal(&path).map_err(text)
}

// ---------------------------------------------------------------- updates

#[derive(Serialize)]
struct UpdateState {
    current: &'static str,
    release: Option<update::Release>,
}

#[tauri::command]
fn update_state(app: State<App>) -> UpdateState {
    UpdateState { current: update::CURRENT, release: app.update.lock().clone() }
}

fn look_for_update(handle: &AppHandle) -> anyhow::Result<()> {
    let found = update::check()?;
    *handle.state::<App>().update.lock() = found;
    let _ = handle.emit("update-checked", ());
    Ok(())
}

#[tauri::command]
async fn check_update(handle: AppHandle) -> Reply<()> {
    blocking(move || look_for_update(&handle)).await
}

/// Download the update, then restart into it. Only ever runs when the user asks.
#[tauri::command]
async fn install_update(handle: AppHandle) -> Reply<()> {
    blocking(move || {
        let app = handle.state::<App>();
        let release = app.update.lock().clone().ok_or_else(|| anyhow::anyhow!("There is no update to install"))?;
        if app.updating.swap(true, Ordering::SeqCst) {
            anyhow::bail!("The update is already being installed");
        }
        let result = update::download(&release, |p| {
            let _ = handle.emit("update-progress", p);
        })
        .and_then(|new| {
            // Don't cut off a clip or a trim that is being written.
            while app.saving.load(Ordering::SeqCst) || app.export.lock().is_some() {
                std::thread::sleep(Duration::from_millis(100));
            }
            update::swap_and_start(&new)
        });
        app.updating.store(false, Ordering::SeqCst);
        result?;
        handle.exit(0);
        Ok(())
    })
    .await
}

/// Look shortly after start-up and then every six hours.
fn watch_for_updates(handle: AppHandle) {
    if cfg!(debug_assertions) {
        return; // updating would replace a developer's own build
    }
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(10));
        loop {
            if handle.state::<App>().engine.config().check_for_updates {
                if let Err(e) = look_for_update(&handle) {
                    eprintln!("update check: {e:#}");
                }
            }
            std::thread::sleep(Duration::from_secs(6 * 3600));
        }
    });
}

// ---------------------------------------------------------------- game catalogs

/// How long to wait after a failed sync, unless the catalogs sync more often than this.
const RETRY: Duration = Duration::from_secs(5 * 60);

#[derive(Serialize)]
struct CatalogState {
    url: String,
    info: Option<catalog::Info>,
    error: Option<String>,
}

#[tauri::command]
async fn catalog_states(handle: AppHandle) -> Reply<Vec<CatalogState>> {
    blocking(move || {
        let app = handle.state::<App>();
        let errors = app.catalog_errors.lock().clone();
        let state = |url: String| CatalogState { info: catalog::info(&url), error: errors.get(&url).map(|e| e.1.clone()), url };
        Ok(app.engine.config().catalogs.into_iter().map(|c| state(c.url)).collect())
    })
    .await
}

#[tauri::command]
async fn sync_now(handle: AppHandle) -> Reply<()> {
    blocking(move || {
        sync_catalogs(&handle, true);
        Ok(())
    })
    .await
}

/// Fetch the enabled catalogs that are due, or with `all`, every enabled one.
fn sync_catalogs(handle: &AppHandle, all: bool) {
    let app = handle.state::<App>();
    let _only_one = app.syncing.lock();
    let config = app.engine.config();
    // Before the setup is finished the user hasn't agreed to anything yet.
    if !app.config_path.exists() || !config.names_games() {
        return;
    }
    let every = config.sync_every.duration();
    let due = |url: &str| {
        let failed = app.catalog_errors.lock().get(url).map(|e| e.0.elapsed());
        catalog::is_due(url, every) && failed.is_none_or(|ago| ago >= every.min(RETRY))
    };
    for c in config.catalogs.iter().filter(|c| c.enabled && (all || due(&c.url))) {
        let result = catalog::sync(&c.url);
        let mut errors = app.catalog_errors.lock();
        match result {
            Ok(()) => errors.remove(&c.url),
            Err(e) => errors.insert(c.url.clone(), (Instant::now(), text(e))),
        };
        drop(errors);
        let _ = handle.emit("catalog-synced", ());
    }
    catalog::clean_up(&app.engine.config().catalogs);
}

/// Look often, so short intervals are kept and a sync missed while the PC slept is made up
/// soon. When nothing is due this only reads the date of each stored file.
fn watch_catalogs(handle: AppHandle) {
    std::thread::spawn(move || loop {
        sync_catalogs(&handle, false);
        std::thread::sleep(Duration::from_secs(10));
    });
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
            // Tauri's own handler for dropped files stops the page from using drag and drop.
            .disable_drag_drop_handler()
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
    let toggle = MenuItem::with_id(handle, "toggle", "Pause or resume replay", true, None::<&str>)?;
    let quit = MenuItem::with_id(handle, "quit", "Quit", true, None::<&str>)?;
    let line = PredefinedMenuItem::separator(handle)?;
    let menu = Menu::with_items(handle, &[&open, &save_item, &toggle, &line, &quit])?;
    let mut tray = TrayIconBuilder::with_id("tray")
        .tooltip("Replayer")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|h, e| match e.id().as_ref() {
            "open" => show_window(h),
            // Until the setup is finished, nothing may start recording.
            "save" | "toggle" if !h.state::<App>().config_path.exists() => show_window(h),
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
    update::finish();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|h, _, _| show_window(h)))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::init(Default::default(), Some(vec!["--minimized"])))
        .invoke_handler(tauri::generate_handler![
            status,
            get_settings,
            set_config,
            finish_setup,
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
            create_folder,
            move_folder,
            delete_folder,
            move_clips,
            reveal_clip,
            update_state,
            check_update,
            install_update,
            catalog_states,
            sync_now
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            let config_path = data_dir("APPDATA").join("config.json");
            let config = load_config(&config_path);
            // Record nothing, and ignore the shortcut, until the setup is finished.
            let first_run = !config_path.exists();
            let hotkey = if first_run { Hotkey::default() } else { config.hotkey };
            let h = handle.clone();
            let hotkeys = Hotkeys::start(hotkey, move || save(&h));
            app.manage(App {
                engine: Engine::new(config.clone(), !first_run)?,
                hotkeys,
                config_path,
                cache: data_dir("LOCALAPPDATA").join("cache"),
                saving: AtomicBool::new(false),
                export: Mutex::new(None),
                update: Mutex::new(None),
                updating: AtomicBool::new(false),
                catalog_errors: Mutex::new(HashMap::new()),
                syncing: Mutex::new(()),
            });
            allow_files(&handle, &config);
            build_tray(&handle)?;
            watch_for_updates(handle.clone());
            watch_catalogs(handle.clone());
            if first_run || !std::env::args().any(|a| a == "--minimized") {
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
