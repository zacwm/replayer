//! Owns the running capture, restarts it when something breaks, and saves clips.

use crate::audio::{AudioCapture, AAC_BITRATE};
use crate::buffer::ReplayBuffer;
use crate::config::Config;
use crate::video::VideoCapture;
use crate::winutil::now;
use crate::{catalog, game, mp4};
use anyhow::{bail, Context, Result};
use parking_lot::Mutex;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use std::time::Duration;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::Media::MediaFoundation::{MFStartup, MFSTARTUP_FULL, MF_VERSION};

struct Session {
    // Dropped in this order: stop producing before the buffer goes away.
    _video: VideoCapture,
    audio: AudioCapture,
    buffer: Arc<ReplayBuffer>,
    failed: mpsc::Receiver<anyhow::Error>,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// "running", "stopped" or "error"
    pub state: &'static str,
    pub error: Option<String>,
    pub encoder: Option<String>,
    pub width: u32,
    pub height: u32,
    pub hdr: bool,
    pub buffered_secs: f64,
    pub buffered_bytes: usize,
    pub levels: Vec<f32>,
}

struct State {
    cfg: Config,
    enabled: bool,
    session: Option<Session>,
    status: Status,
}

#[derive(Clone)]
pub struct Engine {
    state: Arc<Mutex<State>>,
    wake: mpsc::Sender<()>,
}

/// Do these settings need capture to restart (which empties the buffer)?
fn needs_restart(a: &Config, b: &Config) -> bool {
    let sources = |c: &Config| c.tracks.iter().map(|t| t.sources.clone()).collect::<Vec<_>>();
    a.monitor != b.monitor
        || a.fps != b.fps
        || a.height != b.height
        || a.codec != b.codec
        || a.bitrate_kbps != b.bitrate_kbps
        || a.show_cursor != b.show_cursor
        || sources(a) != sources(b)
}

impl Engine {
    /// With `enabled` false, nothing is captured until `set_enabled(true)`.
    pub fn new(cfg: Config, enabled: bool) -> Result<Self> {
        // Without this, Windows reports scaled-down monitor sizes. Fails harmlessly if
        // the app window already set it.
        let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL) }.context("Media Foundation is not available")?;
        let (wake, rx) = mpsc::channel();
        let state = Arc::new(Mutex::new(State {
            cfg,
            enabled,
            session: None,
            status: Status { state: "stopped", ..Default::default() },
        }));
        let s = state.clone();
        std::thread::spawn(move || supervise(s, rx));
        Ok(Self { state, wake })
    }

    pub fn config(&self) -> Config {
        self.state.lock().cfg.clone()
    }

    pub fn set_config(&self, cfg: Config) {
        let mut s = self.state.lock();
        let restart = needs_restart(&s.cfg, &cfg);
        s.cfg = cfg;
        let old = if restart { s.session.take() } else { None };
        if let Some(live) = &s.session {
            live.buffer.set_length(s.cfg.buffer_secs);
            for (m, t) in live.audio.mixers.iter().zip(&s.cfg.tracks) {
                m.set_volume(t.volume);
            }
        }
        drop(s);
        drop(old);
        let _ = self.wake.send(());
    }

    pub fn set_enabled(&self, on: bool) {
        let mut s = self.state.lock();
        s.enabled = on;
        let old = if on { None } else { s.session.take() };
        if !on {
            s.status = Status { state: "stopped", ..Default::default() };
        }
        drop(s);
        drop(old);
        let _ = self.wake.send(());
    }

    pub fn status(&self) -> Status {
        let s = self.state.lock();
        let mut status = s.status.clone();
        if let Some(live) = &s.session {
            (status.buffered_secs, status.buffered_bytes) = live.buffer.stats();
            status.buffered_secs = status.buffered_secs.min(s.cfg.buffer_secs as f64);
            status.levels = live.audio.mixers.iter().map(|m| m.take_peak()).collect();
        }
        status
    }

    /// Write the buffer to a new clip and return its path.
    pub fn save(&self) -> Result<PathBuf> {
        let pressed = now();
        let folder_title = game::current_title();
        let program = game::current_exe();
        let exe = program.as_deref().and_then(|p| p.rsplit('\\').next());
        let (cfg, buffer) = {
            let s = self.state.lock();
            let Some(live) = &s.session else { bail!("Replay is not running") };
            (s.cfg.clone(), live.buffer.clone())
        };
        // Audio reaches the buffer slightly later than video. Let it catch up, then
        // end the clip at the moment the key was pressed.
        std::thread::sleep(Duration::from_millis(250));
        let snap = buffer.snapshot(pressed).context("Nothing is recorded yet. Try again in a few seconds")?;
        if cfg.clear_after_save {
            buffer.clear();
        }
        let mut dir = cfg.clips_dir.clone();
        let known = || catalog::find(&cfg.catalogs, program.as_deref()?);
        let folder = game::folder_for(folder_title.as_deref(), &cfg.folder_rules, known);
        if cfg.sort_by_game {
            dir.push(&folder);
        }
        std::fs::create_dir_all(&dir).with_context(|| format!("Can't create {}", dir.display()))?;
        let time = chrono::Local::now();
        let (day, clock) = (time.format("%Y-%m-%d").to_string(), time.format("%H-%M-%S").to_string());
        let stem = game::file_name(&cfg.clip_name, &folder, exe, [&day, &clock]);
        let path = free_path(&dir, &stem, "mp4");
        let names: Vec<String> = cfg.tracks.iter().map(|t| t.name.clone()).collect();
        let tmp = path.with_extension("mp4.part");
        if let Err(e) = mp4::write(&tmp, &snap, &names, AAC_BITRATE, exe.filter(|_| cfg.store_exe)) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e.context(format!("Can't save to {}", dir.display())));
        }
        std::fs::rename(&tmp, &path)?;
        Ok(path)
    }
}

/// `stem.ext`, or `stem (2).ext` and so on if that's taken.
pub fn free_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let mut path = dir.join(format!("{stem}.{ext}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{stem} ({n}).{ext}"));
        n += 1;
    }
    path
}

fn supervise(state: Arc<Mutex<State>>, wake: mpsc::Receiver<()>) {
    loop {
        // Has the running session broken?
        let broken = {
            let mut s = state.lock();
            let error = s.session.as_ref().and_then(|l| l.failed.try_recv().ok());
            error.map(|e| (e, s.session.take()))
        };
        let mut wait = Duration::from_millis(500);
        if let Some((e, old)) = broken {
            eprintln!("capture stopped: {e:#}");
            drop(old);
            let mut s = state.lock();
            if s.enabled {
                s.status = Status { state: "error", error: Some(format!("{e:#}")), ..Default::default() };
            }
        }
        let start = {
            let s = state.lock();
            (s.enabled && s.session.is_none()).then(|| s.cfg.clone())
        };
        if let Some(cfg) = start {
            let result = open(&cfg);
            let mut s = state.lock();
            match result {
                // Settings may have changed while we were starting.
                Ok(_) if !s.enabled || needs_restart(&cfg, &s.cfg) => {
                    drop(s);
                    drop(result);
                    continue;
                }
                Ok(session) => {
                    let info = &session._video.info;
                    s.status = Status {
                        state: "running",
                        encoder: Some(info.encoder.clone()),
                        width: info.width,
                        height: info.height,
                        hdr: info.hdr,
                        ..Default::default()
                    };
                    s.session = Some(session);
                }
                Err(e) => {
                    s.status = Status { state: "error", error: Some(format!("{e:#}")), ..Default::default() };
                    wait = Duration::from_secs(3);
                }
            }
        }
        if let Err(mpsc::RecvTimeoutError::Disconnected) = wake.recv_timeout(wait) {
            return;
        }
    }
}

fn open(cfg: &Config) -> Result<Session> {
    let buffer = Arc::new(ReplayBuffer::new(cfg.tracks.len(), cfg.buffer_secs));
    let (tx, failed) = mpsc::channel();
    let tx2 = tx.clone();
    let video = VideoCapture::start(cfg, buffer.clone(), move |e| {
        let _ = tx.send(e);
    })?;
    let audio = AudioCapture::start(&cfg.tracks, now(), buffer.clone(), move |e| {
        let _ = tx2.send(e);
    });
    Ok(Session { _video: video, audio, buffer, failed })
}
