//! User settings, stored as JSON in `%APPDATA%\Replayer\config.json`.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    H264,
    Hevc,
    Av1,
}

/// Where a track's audio comes from. A track can mix several of these.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Source {
    /// Everything the PC plays, minus the listed programs (`Discord.exe`).
    Desktop {
        #[serde(default)]
        exclude: Vec<String>,
    },
    /// Only the listed programs.
    App {
        #[serde(default)]
        apps: Vec<String>,
    },
    /// A microphone or line input. `None` follows the Windows default.
    Input {
        #[serde(default)]
        device: Option<String>,
        /// Mix both channels to the center. Audio interfaces often put a mic on one side.
        #[serde(default)]
        mono: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub name: String,
    #[serde(default = "one")]
    pub volume: f32,
    #[serde(default)]
    pub sources: Vec<Source>,
}

fn one() -> f32 {
    1.0
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Windows virtual-key code. 0 means "not set".
    pub vk: u16,
}

/// How clips are named unless the user changes it.
pub const CLIP_NAME: &str = "Replay_{date}_{time}";

/// Clips whose window title contains `contains` go into `folder`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FolderRule {
    pub contains: String,
    pub folder: String,
}

const DEFAULT_CATALOG: &str = "https://discord.com/api/v9/applications/detectable";

/// A list of games and their exe names. See `catalog.rs` for the format.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Catalog {
    pub url: String,
    pub enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    Minutes,
    Hours,
    Days,
}

/// A length of time, kept the way the user wrote it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Interval {
    pub count: u32,
    pub unit: Unit,
}

impl Interval {
    pub fn duration(self) -> Duration {
        let secs = match self.unit {
            Unit::Minutes => 60,
            Unit::Hours => 3600,
            Unit::Days => 86400,
        };
        Duration::from_secs(self.count as u64 * secs)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub clips_dir: PathBuf,
    /// File name without the extension. `game::file_name` lists the parts it can use.
    pub clip_name: String,
    /// Write the exe name of the program in front into each new clip.
    pub store_exe: bool,
    pub buffer_secs: u32,
    /// Monitor device path. `None` follows the primary monitor.
    pub monitor: Option<String>,
    /// `None` follows the monitor.
    pub fps: Option<u32>,
    /// Output height; the width follows the monitor's shape. `None` keeps native size.
    pub height: Option<u32>,
    pub codec: Codec,
    pub bitrate_kbps: u32,
    pub show_cursor: bool,
    pub tracks: Vec<Track>,
    pub hotkey: Hotkey,
    pub sort_by_game: bool,
    /// These win over the catalogs.
    pub folder_rules: Vec<FolderRule>,
    /// The first one that knows a game names it.
    pub catalogs: Vec<Catalog>,
    /// How often the catalogs are fetched.
    pub sync_every: Interval,
    pub clear_after_save: bool,
    pub play_sound: bool,
    pub check_for_updates: bool,
}

impl Default for Config {
    fn default() -> Self {
        let videos = std::env::var_os("USERPROFILE")
            .map(|p| PathBuf::from(p).join("Videos"))
            .unwrap_or_else(|| PathBuf::from("."));
        let rule = |contains: &str, folder: &str| FolderRule {
            contains: contains.into(),
            folder: folder.into(),
        };
        Self {
            clips_dir: videos.join("Replayer"),
            clip_name: CLIP_NAME.into(),
            store_exe: true,
            buffer_secs: 120,
            monitor: None,
            fps: Some(60),
            height: None,
            codec: Codec::H264,
            bitrate_kbps: 20_000,
            show_cursor: true,
            tracks: vec![
                Track {
                    name: "Desktop Audio".into(),
                    volume: 1.0,
                    sources: vec![Source::Desktop {
                        exclude: vec!["Discord.exe".into()],
                    }],
                },
                Track {
                    name: "Discord".into(),
                    volume: 1.0,
                    sources: vec![Source::App {
                        apps: vec!["Discord.exe".into()],
                    }],
                },
                Track {
                    name: "Microphone".into(),
                    volume: 1.0,
                    sources: vec![Source::Input {
                        device: None,
                        mono: false,
                    }],
                },
            ],
            // Alt+F10, the shortcut ShadowPlay uses.
            hotkey: Hotkey {
                alt: true,
                vk: 0x79,
                ..Default::default()
            },
            sort_by_game: true,
            // Same list as the Better Replays script.
            folder_rules: vec![
                rule("Minecraft", "Minecraft"),
                rule("Rocket League", "Rocket League"),
                rule("osu!", "osu!"),
                rule("Google Chrome", "Desktop"),
                rule("Discord", "Desktop"),
                rule("Stremio", "Desktop"),
                rule("VLC", "Desktop"),
            ],
            catalogs: vec![Catalog { url: DEFAULT_CATALOG.into(), enabled: true }],
            sync_every: Interval { count: 1, unit: Unit::Hours },
            clear_after_save: true,
            play_sound: true,
            check_for_updates: true,
        }
    }
}

/// Keep a frame rate within what we can record.
pub fn clamp_fps(fps: u32) -> u32 {
    fps.clamp(24, 240)
}

impl Config {
    /// Clamp values that would otherwise make capture fail or use all the memory.
    pub fn sanitized(mut self) -> Self {
        self.buffer_secs = self.buffer_secs.clamp(10, 1800);
        self.fps = self.fps.map(clamp_fps);
        self.bitrate_kbps = self.bitrate_kbps.clamp(1_000, 200_000);
        self.height = self.height.map(|h| h.clamp(360, 4320) & !1);
        if self.clip_name.trim().is_empty() {
            self.clip_name = CLIP_NAME.into();
        }
        for c in &mut self.catalogs {
            c.url = c.url.trim().into();
        }
        self.catalogs.retain(|c| !c.url.is_empty());
        self.sync_every.count = self.sync_every.count.clamp(1, 999);
        self.tracks.truncate(8);
        for t in &mut self.tracks {
            t.volume = if t.volume.is_finite() {
                t.volume.clamp(0.0, 4.0)
            } else {
                1.0
            };
        }
        self
    }

    /// Do any settings use the name of the game?
    pub fn names_games(&self) -> bool {
        self.sort_by_game || self.clip_name.contains("{game}")
    }

    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)?;
        let cfg: Config = serde_json::from_str(&text)
            .with_context(|| format!("{} is not a valid settings file", path.display()))?;
        Ok(cfg.sanitized())
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // Write then rename, so a crash can't leave a half-written file.
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_rate() {
        let load = |json| serde_json::from_str::<Config>(json).unwrap().sanitized().fps;
        assert_eq!(load("{}"), Some(60));
        assert_eq!(load(r#"{"fps": 144}"#), Some(144));
        assert_eq!(load(r#"{"fps": 1000}"#), Some(240));
        assert_eq!(load(r#"{"fps": null}"#), None);
    }

    #[test]
    fn sync_interval() {
        let load = |json| serde_json::from_str::<Config>(json).unwrap().sanitized().sync_every.duration().as_secs();
        assert_eq!(load("{}"), 3600);
        assert_eq!(load(r#"{"syncEvery": {"count": 30, "unit": "minutes"}}"#), 30 * 60);
        assert_eq!(load(r#"{"syncEvery": {"count": 2, "unit": "days"}}"#), 2 * 86400);
        assert_eq!(load(r#"{"syncEvery": {"count": 0, "unit": "minutes"}}"#), 60);
    }
}
