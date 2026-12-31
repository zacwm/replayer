//! The clip library: listing, thumbnails, preparing playback, and trimming.
//! Uses ffmpeg for everything here; recording itself doesn't need it.

use crate::mp4::EXE_KEY;
use crate::winutil::CREATE_NO_WINDOW;
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::hash::{Hash, Hasher};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::os::windows::{fs::MetadataExt, process::CommandExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::UNIX_EPOCH;

const VIDEO_EXTENSIONS: [&str; 5] = ["mp4", "mkv", "mov", "webm", "m4v"];
/// 16-bit stereo.
const FRAME_BYTES: u64 = 4;

/// Prefer a copy shipped next to the app, then whatever is on PATH.
fn tool(name: &str) -> Command {
    let local = crate::winutil::exe_dir().join(format!("{name}.exe"));
    let mut c = if local.exists() { Command::new(local) } else { Command::new(name) };
    c.creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null());
    c
}

fn run(mut c: Command) -> Result<Vec<u8>> {
    let out = c.output().map_err(missing_tool)?;
    if !out.status.success() {
        bail!("{}", last_line(&out.stderr));
    }
    Ok(out.stdout)
}

fn missing_tool(e: std::io::Error) -> anyhow::Error {
    if e.kind() == std::io::ErrorKind::NotFound {
        anyhow!("Replayer can't find ffmpeg. Install it and add it to your PATH, or put ffmpeg.exe and ffprobe.exe next to Replayer.")
    } else {
        e.into()
    }
}

fn last_line(b: &[u8]) -> String {
    let s = String::from_utf8_lossy(b);
    s.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("ffmpeg failed").trim().to_string()
}

// ---------------------------------------------------------------- library

#[derive(Serialize)]
pub struct Clip {
    pub path: PathBuf,
    pub name: String,
    /// Relative to the clips folder, with "/" between levels. Empty for clips outside any folder.
    pub folder: String,
    pub size: u64,
    /// Milliseconds since 1970.
    pub modified: u64,
}

#[derive(Default, Serialize)]
pub struct Library {
    /// Newest first.
    pub clips: Vec<Clip>,
    /// Every folder inside the clips folder, empty ones too, written like `Clip::folder`.
    pub folders: Vec<String>,
}

pub fn list(root: &Path) -> Library {
    let mut out = Library::default();
    scan(root, root, 0, &mut out);
    out.clips.sort_by_key(|c| std::cmp::Reverse(c.modified));
    out
}

fn relative(root: &Path, dir: &Path) -> String {
    let levels = dir.strip_prefix(root).unwrap_or(Path::new("")).iter();
    levels.map(|l| l.to_string_lossy()).collect::<Vec<_>>().join("/")
}

fn scan(root: &Path, dir: &Path, depth: u32, out: &mut Library) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let (path, Ok(meta)) = (e.path(), e.metadata()) else { continue };
        if meta.is_dir() {
            // Hidden system folders, such as the Recycle Bin if the clips folder is a whole drive.
            let system = meta.file_attributes() & 6 == 6;
            if (depth as usize) < DEPTH && !system {
                out.folders.push(relative(root, &path));
                scan(root, &path, depth + 1, out);
            }
            continue;
        }
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if !VIDEO_EXTENSIONS.contains(&ext.as_str()) {
            continue;
        }
        out.clips.push(Clip {
            name: path.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
            folder: relative(root, dir),
            size: meta.len(),
            modified: modified(&meta),
            path,
        });
    }
}

/// How many folders deep `list` looks.
const DEPTH: usize = 8;

/// The full path of an existing folder, given the way `Clip::folder` is written.
fn folder_path(root: &Path, folder: &str) -> Result<PathBuf> {
    let inside = Path::new(folder).components().all(|c| matches!(c, std::path::Component::Normal(_)));
    let path = if folder.is_empty() { root.to_path_buf() } else { root.join(folder) };
    if !inside || !path.is_dir() {
        bail!("The folder \"{folder}\" no longer exists");
    }
    Ok(path)
}

/// Where a folder called `name` would go inside `parent`.
fn place(root: &Path, parent: &str, name: &str) -> Result<PathBuf> {
    let name = crate::game::clean(name, 80).context("Windows doesn't allow that folder name")?;
    if parent.split('/').filter(|p| !p.is_empty()).count() >= DEPTH {
        bail!("Folders can only go {DEPTH} levels deep");
    }
    Ok(folder_path(root, parent)?.join(name))
}

/// Make a folder and return its path, written like `Clip::folder`.
pub fn create_folder(root: &Path, parent: &str, name: &str) -> Result<String> {
    std::fs::create_dir_all(root).with_context(|| format!("Can't create {}", root.display()))?;
    let path = place(root, parent, name)?;
    if path.exists() {
        bail!("\"{}\" already exists there", path.file_name().unwrap_or_default().display());
    }
    std::fs::create_dir(&path).context("Can't create the folder")?;
    Ok(relative(root, &path))
}

/// Move a folder into `parent` and call it `name`. Returns its new path.
pub fn move_folder(root: &Path, folder: &str, parent: &str, name: &str) -> Result<String> {
    if folder.is_empty() {
        bail!("The clips folder itself can't be moved here");
    }
    let (from, to) = (folder_path(root, folder)?, place(root, parent, name)?);
    if folder_path(root, parent)?.canonicalize()?.starts_with(from.canonicalize()?) {
        bail!("A folder can't go inside itself");
    }
    // The same folder "exists" when only the capitals change.
    if to.exists() && !same_file(&from, &to) {
        bail!("\"{}\" already exists there", to.file_name().unwrap_or_default().display());
    }
    std::fs::rename(&from, &to).context("Can't move the folder. Something inside it may be open")?;
    Ok(relative(root, &to))
}

/// Move clips into a folder. A clip gets a number if its name is taken, so nothing is replaced.
pub fn move_clips(root: &Path, paths: &[PathBuf], folder: &str) -> Result<()> {
    let dir = folder_path(root, folder)?;
    let errors: Vec<_> = paths.iter().filter_map(|p| move_clip(root, p, &dir).err()).collect();
    match errors.first() {
        None => Ok(()),
        Some(e) if paths.len() == 1 => bail!("{e:#}"),
        Some(e) => bail!("{} of {} clips could not be moved: {e:#}", errors.len(), paths.len()),
    }
}

fn move_clip(root: &Path, path: &Path, dir: &Path) -> Result<()> {
    let full = path.canonicalize().with_context(|| format!("{} no longer exists", path.display()))?;
    if !full.starts_with(root.canonicalize()?) || !full.is_file() {
        bail!("That file is not in the clips folder");
    }
    if full.parent() == Some(dir.canonicalize()?.as_path()) {
        return Ok(());
    }
    let part = |p: Option<&std::ffi::OsStr>| p.unwrap_or_default().to_string_lossy().into_owned();
    let to = crate::engine::free_path(dir, &part(path.file_stem()), &part(path.extension()));
    std::fs::rename(path, to).with_context(|| format!("Can't move {}", part(path.file_name())))
}

/// Move a folder and everything in it to the Recycle Bin.
pub fn recycle_folder(root: &Path, folder: &str) -> Result<()> {
    let path = folder_path(root, folder)?;
    if same_file(&path, root) {
        bail!("The clips folder itself can't be deleted here");
    }
    recycle(&path, root)
}

fn modified(m: &std::fs::Metadata) -> u64 {
    m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64)
}

/// Identifies one version of one file, for cache names.
fn cache_key(path: &Path) -> Result<String> {
    let meta = std::fs::metadata(path).with_context(|| format!("{} no longer exists", path.display()))?;
    let mut h = std::hash::DefaultHasher::new();
    (path, meta.len(), modified(&meta)).hash(&mut h);
    Ok(format!("{:016x}", h.finish()))
}

struct Probe {
    duration: f64,
    codec: String,
    width: u32,
    height: u32,
    fps: f64,
    bitrate: u64,
    tracks: Vec<String>,
    exe: Option<String>,
}

fn probe(path: &Path) -> Result<Probe> {
    let mut c = tool("ffprobe");
    c.args(["-v", "error", "-show_format", "-show_streams", "-of", "json"]).arg(path);
    parse_probe(&serde_json::from_slice(&run(c)?)?)
}

fn parse_probe(v: &Value) -> Result<Probe> {
    let number = |v: &Value| v.as_str().and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0);
    let streams = v["streams"].as_array().context("This is not a video file")?;
    let of = |kind: &'static str| streams.iter().filter(move |s| s["codec_type"] == kind);
    let video = of("video").next().context("This file has no video")?;
    let fps = video["avg_frame_rate"]
        .as_str()
        .and_then(|r| r.split_once('/'))
        .and_then(|(a, b)| Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok()?))
        .filter(|f| f.is_finite() && *f > 0.0)
        .unwrap_or(60.0);
    let tracks = (1..)
        .zip(of("audio"))
        .map(|(i, s)| {
            let tags = &s["tags"];
            ["title", "name", "handler_name"]
                .iter()
                .filter_map(|k| tags[k].as_str())
                .find(|t| !t.is_empty() && *t != "SoundHandler")
                .map_or_else(|| format!("Track {i}"), str::to_owned)
        })
        .collect();
    // MKV files store tag names in capitals.
    let tags = v["format"]["tags"].as_object();
    let exe = tags.and_then(|t| t.iter().find(|(k, _)| k.eq_ignore_ascii_case(EXE_KEY))?.1.as_str());
    Ok(Probe {
        duration: number(&v["format"]["duration"]),
        codec: video["codec_name"].as_str().unwrap_or("h264").into(),
        width: video["width"].as_u64().unwrap_or(0) as u32,
        height: video["height"].as_u64().unwrap_or(0) as u32,
        fps,
        bitrate: number(&v["format"]["bit_rate"]) as u64,
        tracks,
        exe: exe.map(str::to_owned),
    })
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Meta {
    pub duration: f64,
    pub thumb: PathBuf,
}

/// Length and thumbnail, made once per clip.
pub fn meta(path: &Path, cache: &Path) -> Result<Meta> {
    let dir = cache.join("thumbs");
    let key = cache_key(path)?;
    let (info, thumb) = (dir.join(format!("{key}.json")), dir.join(format!("{key}.jpg")));
    if let Some(m) = std::fs::read(&info).ok().and_then(|b| serde_json::from_slice::<Meta>(&b).ok()) {
        if m.thumb.exists() {
            return Ok(m);
        }
    }
    std::fs::create_dir_all(&dir)?;
    let duration = probe(path)?.duration;
    let mut c = tool("ffmpeg");
    // The end of a replay is the part worth seeing.
    c.args(["-v", "error", "-y", "-ss", &format!("{:.2}", (duration - 5.0).max(duration / 2.0))]);
    c.arg("-i").arg(path);
    c.args(["-frames:v", "1", "-vf", "scale=480:-2", "-q:v", "4"]).arg(&thumb);
    run(c)?;
    let m = Meta { duration, thumb };
    std::fs::write(&info, serde_json::to_vec(&m)?)?;
    Ok(m)
}

// ---------------------------------------------------------------- playback

#[derive(Serialize)]
pub struct OpenTrack {
    pub name: String,
    /// Loudness outline for the timeline, 0-255.
    pub peaks: Vec<u8>,
}

#[derive(Serialize)]
pub struct OpenClip {
    /// Names the cached audio in later `pcm` calls.
    pub key: String,
    /// The file the player should show.
    pub video: PathBuf,
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub codec: String,
    /// The program that was in front when the clip was saved, if the file says.
    pub exe: Option<String>,
    pub tracks: Vec<OpenTrack>,
}

/// Browsers play only one audio track per video, so unpack every track to raw audio
/// that the page can mix itself. MKV files also get a quick, lossless MP4 wrapper.
pub fn open(path: &Path, cache: &Path) -> Result<OpenClip> {
    let key = cache_key(path)?;
    let root = cache.join("preview");
    let dir = root.join(&key);
    let p = probe(path)?;
    let native = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4") || e.eq_ignore_ascii_case("webm"));
    let video = if native { path.to_path_buf() } else { dir.join("video.mp4") };
    let done = dir.join("done");
    if !done.exists() {
        // Raw audio takes about 11.5 MB a minute per track, so keep only the open clip.
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&dir)?;
        if !native || !p.tracks.is_empty() {
            let mut c = tool("ffmpeg");
            c.args(["-v", "error", "-y", "-i"]).arg(path);
            if !native {
                c.args(["-map", "0:v:0", "-c", "copy"]).arg(&video);
            }
            for i in 0..p.tracks.len() {
                c.args(["-map", &format!("0:a:{i}"), "-af", "aresample=async=1:first_pts=0"]);
                c.args(["-ac", "2", "-ar", "48000", "-f", "s16le"]).arg(pcm_path(&dir, i));
            }
            run(c)?;
        }
        std::fs::write(&done, "")?;
    }
    let tracks = p
        .tracks
        .into_iter()
        .enumerate()
        .map(|(i, name)| Ok(OpenTrack { name, peaks: peaks(&pcm_path(&dir, i), 6000)? }))
        .collect::<Result<_>>()?;
    Ok(OpenClip {
        key,
        video,
        duration: p.duration,
        width: p.width,
        height: p.height,
        fps: p.fps,
        codec: p.codec,
        exe: p.exe,
        tracks,
    })
}

fn pcm_path(dir: &Path, track: usize) -> PathBuf {
    dir.join(format!("{track}.pcm"))
}

fn peaks(path: &Path, buckets: u64) -> Result<Vec<u8>> {
    let file = std::fs::File::open(path)?;
    let frames = file.metadata()?.len() / FRAME_BYTES;
    let mut r = BufReader::with_capacity(1 << 20, file);
    let mut out = Vec::with_capacity(buckets as usize);
    let mut buf = Vec::new();
    for i in 0..buckets {
        let n = (i + 1) * frames / buckets - i * frames / buckets;
        buf.resize((n * FRAME_BYTES) as usize, 0);
        r.read_exact(&mut buf)?;
        let max = buf.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs()).max();
        // The square root makes quiet speech visible next to loud games.
        out.push(((max.unwrap_or(0) as f32 / 32768.0).sqrt() * 255.0) as u8);
    }
    Ok(out)
}

/// Raw 48 kHz stereo audio, `count` frames starting at frame `start`.
pub fn pcm(cache: &Path, key: &str, track: usize, start: u64, count: u64) -> Result<Vec<u8>> {
    if !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("The clip's audio key is not valid");
    }
    let mut f = std::fs::File::open(pcm_path(&cache.join("preview").join(key), track))?;
    f.seek(SeekFrom::Start(start * FRAME_BYTES))?;
    let mut out = Vec::new();
    f.take(count.min(48_000 * 30) * FRAME_BYTES).read_to_end(&mut out)?;
    Ok(out)
}

// ---------------------------------------------------------------- trimming

#[derive(Clone, Deserialize)]
pub struct ExportTrack {
    pub index: usize,
    pub name: String,
    pub volume: f32,
}

#[derive(Clone, Deserialize)]
pub struct Export {
    pub source: PathBuf,
    pub output: PathBuf,
    pub start: f64,
    pub end: f64,
    pub tracks: Vec<ExportTrack>,
    /// Mix the chosen tracks into one, for sites that play only the first.
    pub merge: bool,
    /// Copy the video untouched. Instant, but can only start on a keyframe.
    pub lossless: bool,
}

/// Everything after the input for the audio side of an export.
fn audio_args(e: &Export) -> Vec<String> {
    let mut a: Vec<String> = Vec::new();
    let mut add = |s: &[&str]| a.extend(s.iter().map(|s| s.to_string()));
    if e.tracks.is_empty() {
        return a;
    }
    let changed = e.tracks.iter().any(|t| (t.volume - 1.0).abs() > 0.001);
    let merge = e.merge && e.tracks.len() > 1;
    if merge || changed {
        let mut graph = String::new();
        for (i, t) in e.tracks.iter().enumerate() {
            graph += &format!("[0:a:{}]volume={:.3}[a{i}];", t.index, t.volume.clamp(0.0, 4.0));
        }
        if merge {
            for i in 0..e.tracks.len() {
                graph += &format!("[a{i}]");
            }
            graph += &format!("amix=inputs={}:normalize=0:duration=longest,alimiter=limit=0.98[mix]", e.tracks.len());
        }
        add(&["-filter_complex", graph.trim_end_matches(';')]);
    }
    if merge {
        add(&["-map", "[mix]", "-metadata:s:a:0", "title=Audio", "-metadata:s:a:0", "handler_name=Audio"]);
    } else {
        for (i, t) in e.tracks.iter().enumerate() {
            let map = if changed { format!("[a{i}]") } else { format!("0:a:{}", t.index) };
            let key = format!("-metadata:s:a:{i}");
            add(&["-map", &map, &key, &format!("title={}", t.name), &key, &format!("handler_name={}", t.name)]);
        }
    }
    if e.lossless && !merge && !changed {
        add(&["-c:a", "copy"]);
    } else {
        add(&["-c:a", "aac", "-b:a", "192k"]);
    }
    a
}

/// Encoders to try for an exact cut, fastest first, at a quality close to the original.
fn video_encoders(codec: &str, bitrate: u64) -> Vec<Vec<String>> {
    let (family, software, nv, crf) = match codec {
        "hevc" => ("hevc", ["libx265", "-preset", "fast"], "24", "22"),
        "av1" => ("av1", ["libsvtav1", "-preset", "8"], "28", "28"),
        _ => ("h264", ["libx264", "-preset", "veryfast"], "21", "20"),
    };
    let rate = format!("{}", (bitrate * 3 / 2).max(8_000_000));
    let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    vec![
        v(&[&format!("{family}_nvenc"), "-preset", "p5", "-rc", "vbr", "-cq", nv, "-b:v", "0"]),
        v(&[&format!("{family}_amf"), "-quality", "quality", "-b:v", &rate]),
        v(&[&format!("{family}_qsv"), "-b:v", &rate]),
        [v(&software), v(&["-crf", crf])].concat(),
    ]
}

/// The last keyframe at or before `t`.
fn keyframe_before(path: &Path, t: f64) -> Result<f64> {
    let mut c = tool("ffprobe");
    c.args(["-v", "error", "-select_streams", "v:0", "-read_intervals", &format!("{t:.4}%+#1")]);
    c.args(["-show_entries", "packet=pts_time", "-of", "csv=p=0"]).arg(path);
    let out = String::from_utf8_lossy(&run(c)?).into_owned();
    let first = out.split(['\n', ',']).find_map(|s| s.trim().parse::<f64>().ok());
    Ok(first.filter(|&k| k <= t).unwrap_or(t).max(0.0))
}

/// Trim a clip. `started` receives the process so the caller can cancel it.
pub fn export(e: &Export, progress: impl Fn(f64), started: impl Fn(Option<Child>) -> bool, finish: impl Fn() -> Option<Child>) -> Result<()> {
    if e.end - e.start < 0.05 {
        bail!("The selection is too short");
    }
    if same_file(&e.source, &e.output) {
        bail!("Choose a different name, so the original clip is kept");
    }
    let p = probe(&e.source)?;
    let start = if e.lossless { keyframe_before(&e.source, e.start)? } else { e.start };
    let length = e.end - start;
    let ext = e.output.extension().map(|x| x.to_string_lossy().into_owned()).unwrap_or("mp4".into());
    // Write beside the target, then rename, so a failed trim never leaves a broken clip.
    let tmp = e.output.with_extension(format!("part.{ext}"));
    let attempts = if e.lossless { vec![vec!["copy".to_string()]] } else { video_encoders(&p.codec, p.bitrate) };
    let mut error = anyhow!("No video encoder is available");
    for video in attempts {
        let mut c = tool("ffmpeg");
        c.args(["-v", "error", "-nostats", "-progress", "pipe:1", "-y", "-ss", &format!("{start:.4}")]);
        c.arg("-i").arg(&e.source).args(["-t", &format!("{length:.4}")]);
        c.args(audio_args(e)).args(["-map", "0:v:0", "-c:v"]).args(&video);
        if p.codec == "hevc" {
            c.args(["-tag:v", "hvc1"]);
        }
        c.args(["-map_metadata", "0", "-movflags"]);
        if p.exe.is_some() {
            // ffmpeg drops tags it doesn't know unless asked. Then it also copies these
            // three, which describe the old file.
            c.arg("+faststart+use_metadata_tags");
            c.args(["major_brand=", "minor_version=", "compatible_brands="].iter().flat_map(|t| ["-metadata", t]));
        } else {
            c.arg("+faststart");
        }
        c.arg(&tmp);
        let mut child = c.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(missing_tool)?;
        let (out, mut err) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
        let errors = std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = err.read_to_end(&mut b);
            b
        });
        if !started(Some(child)) {
            bail!("Another trim is still running");
        }
        for line in BufReader::new(out).lines().map_while(|l| l.ok()) {
            if let Some(us) = line.strip_prefix("out_time_us=").and_then(|v| v.parse::<f64>().ok()) {
                progress((us / 1e6 / length).clamp(0.0, 1.0));
            }
        }
        // The process is gone from the slot if the user cancelled.
        let Some(mut child) = finish() else {
            let _ = errors.join();
            let _ = std::fs::remove_file(&tmp);
            bail!("Cancelled");
        };
        let ok = child.wait()?.success();
        let stderr = errors.join().unwrap_or_default();
        if ok {
            std::fs::rename(&tmp, &e.output).context("Can't write the trimmed clip there")?;
            return Ok(());
        }
        error = anyhow!("{}", last_line(&stderr));
    }
    let _ = std::fs::remove_file(&tmp);
    Err(error)
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Move clips to the Recycle Bin. One that fails doesn't stop the rest.
pub fn recycle_all(paths: &[PathBuf], root: &Path) -> Result<()> {
    let one = |p: &PathBuf| {
        if !p.is_file() {
            bail!("{} no longer exists", p.display());
        }
        recycle(p, root)
    };
    let errors: Vec<_> = paths.iter().filter_map(|p| one(p).err()).collect();
    match errors.first() {
        None => Ok(()),
        Some(e) if paths.len() == 1 => bail!("{e:#}"),
        Some(e) => bail!("{} of {} clips could not be deleted: {e:#}", errors.len(), paths.len()),
    }
}

fn recycle(path: &Path, root: &Path) -> Result<()> {
    use windows::Win32::UI::Shell::*;
    let (full, root) = (path.canonicalize()?, root.canonicalize()?);
    if !full.starts_with(&root) || full == root {
        bail!("That is not in the clips folder");
    }
    // The list must end with two zeros.
    let mut from = crate::winutil::wide(&path.to_string_lossy());
    from.push(0);
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: windows::core::PCWSTR(from.as_ptr()),
        // Warns instead of deleting for good if the drive has no Recycle Bin.
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_WANTNUKEWARNING).0 as u16,
        ..Default::default()
    };
    let code = unsafe { SHFileOperationW(&mut op) };
    if code != 0 || op.fAnyOperationsAborted.as_bool() {
        bail!("Windows could not move it to the Recycle Bin");
    }
    Ok(())
}

pub fn reveal(path: &Path) -> Result<()> {
    Command::new("explorer").raw_arg(format!("/select,\"{}\"", path.display())).spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn export_with(volumes: &[f32], merge: bool, lossless: bool) -> String {
        let tracks = volumes
            .iter()
            .enumerate()
            .map(|(index, &volume)| ExportTrack { index, name: format!("T{index}"), volume })
            .collect();
        let e = Export { source: "a".into(), output: "b".into(), start: 0.0, end: 1.0, tracks, merge, lossless };
        audio_args(&e).join(" ")
    }

    #[test]
    fn untouched_tracks_are_copied_and_named() {
        let a = export_with(&[1.0, 1.0], false, true);
        assert!(a.contains("-map 0:a:1") && a.contains("title=T1") && a.ends_with("-c:a copy"), "{a}");
    }

    #[test]
    fn merging_and_volume_use_one_filter_graph() {
        let a = export_with(&[1.0, 0.5], true, true);
        assert!(a.contains("[0:a:1]volume=0.500[a1];[a0][a1]amix=inputs=2"), "{a}");
        assert!(a.contains("-map [mix]") && a.ends_with("-c:a aac -b:a 192k"));
        let b = export_with(&[2.0], true, false);
        assert!(!b.contains("amix") && b.contains("-filter_complex [0:a:0]volume=2.000[a0] -map [a0]"), "{b}");
        assert_eq!(export_with(&[], true, true), "");
    }

    #[test]
    fn folders_can_be_managed_without_losing_clips() {
        let base = std::env::temp_dir().join(format!("replayer-test-{}", std::process::id()));
        let root = base.join("clips");
        assert_eq!(create_folder(&root, "", "Games").unwrap(), "Games");
        assert_eq!(create_folder(&root, "Games", " osu?! ").unwrap(), "Games/osu!");
        assert!(create_folder(&root, "", "games").is_err(), "already there");
        assert!(create_folder(&root, "..", "out").is_err() && create_folder(&root, "", "???").is_err());
        assert_eq!(create_folder(&root, "", "..\\out").unwrap(), "..out");

        let write = |p: &str, text: &str| std::fs::write(root.join(p), text).unwrap();
        write("a.mp4", "first");
        write("Games/a.mp4", "second");
        std::fs::write(base.join("outside.mp4"), "x").unwrap();
        move_clips(&root, &[root.join("a.mp4"), root.join("Games/a.mp4")], "Games").unwrap();
        let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap();
        assert_eq!((read("Games/a.mp4"), read("Games/a (2).mp4")), ("second".into(), "first".into()));
        assert!(move_clips(&root, &[base.join("outside.mp4")], "Games").is_err());
        assert!(move_clips(&root, &[root.join("Games/a.mp4")], "Gone").is_err());

        assert!(move_folder(&root, "Games", "Games/osu!", "Games").is_err(), "inside itself");
        assert!(move_folder(&root, "Games", "Games", "x").is_err() && move_folder(&root, "", "", "x").is_err());
        assert!(move_folder(&root, "Games", "", "..out").is_err(), "taken");
        assert_eq!(move_folder(&root, "Games", "", "GAMES").unwrap(), "GAMES");
        assert_eq!(move_folder(&root, "GAMES/osu!", "", "osu!").unwrap(), "osu!");
        assert_eq!(move_folder(&root, "GAMES", "osu!", "Old").unwrap(), "osu!/Old");
        assert!(recycle_folder(&root, "").is_err() && recycle_folder(&root, "../clips").is_err());

        let mut found = list(&root);
        found.folders.sort();
        assert_eq!(found.folders, ["..out", "osu!", "osu!/Old"]);
        assert_eq!(found.clips.iter().filter(|c| c.folder == "osu!/Old").count(), 2);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn reads_probe_output() {
        let p = parse_probe(&serde_json::json!({
            "format": {"duration": "12.5", "bit_rate": "1000", "tags": {"REPLAYER_EXE": "game.exe"}},
            "streams": [
                {"codec_type": "video", "codec_name": "av1", "width": 2560, "height": 1440, "avg_frame_rate": "60/1"},
                {"codec_type": "audio", "tags": {"title": "Discord Only"}},
                {"codec_type": "audio", "tags": {"handler_name": "SoundHandler"}}
            ]
        }))
        .unwrap();
        assert_eq!(p.exe.as_deref(), Some("game.exe"));
        assert_eq!((p.duration, p.fps, p.tracks), (12.5, 60.0, vec!["Discord Only".to_string(), "Track 2".into()]));
    }
}
