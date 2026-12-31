//! Updates from GitHub releases: check, download, verify, then swap the exe.
//!
//! Requests go through the curl.exe that ships with Windows 10 and 11. While the
//! repository is private GitHub answers 404, so we then try the `gh` command line
//! tool, which works for people who are signed in and have access.

use crate::winutil::{exe_dir, CREATE_NO_WINDOW};
use anyhow::{anyhow, bail, Context, Result};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const REPO: &str = "zacwm/replayer";
const ASSET: &str = "replayer.exe";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, Serialize)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub size: u64,
    #[serde(skip)]
    sha256: String,
    #[serde(skip)]
    tag: String,
    #[serde(skip)]
    use_gh: bool,
}

fn version(tag: &str) -> Option<[u32; 3]> {
    let mut parts = tag.strip_prefix('v').unwrap_or(tag).split('.').map(|p| p.parse().ok());
    let v = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(v)
}

fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut c = Command::new(program);
    c.creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    c
}

pub fn curl() -> Command {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let mut c = command(PathBuf::from(root).join("System32\\curl.exe"));
    c.args(["-sS", "-L", "--proto", "=https", "--proto-redir", "=https", "-A", "Replayer", "--connect-timeout", "15"]);
    c
}

/// The latest release if it is newer than this copy, or `None` if we are up to date.
pub fn check() -> Result<Option<Release>> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let out = curl()
        .args(["--max-time", "30", "-H", "Accept: application/vnd.github+json", "-w", "\n%{http_code}", &url])
        .output()
        .context("Can't run curl.exe")?;
    if !out.status.success() {
        bail!("Can't reach GitHub. {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let (body, code) = text.rsplit_once('\n').unwrap_or(("", &text));
    let (json, use_gh) = match code.trim() {
        "200" => (body.to_owned(), false),
        "404" => (check_with_gh()?, true),
        "403" | "429" => bail!("GitHub is limiting requests from this network. Try again in an hour."),
        other => bail!("GitHub answered with error {other}"),
    };
    parse(&serde_json::from_str(&json).context("GitHub sent an unexpected answer")?, use_gh)
}

fn check_with_gh() -> Result<String> {
    let private = "The releases are private, and this PC has no GitHub access to them";
    let out = command("gh")
        .args(["api", &format!("repos/{REPO}/releases/latest")])
        .output()
        .map_err(|_| anyhow!("{private}"))?;
    if !out.status.success() {
        bail!("{private}");
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn parse(v: &Value, use_gh: bool) -> Result<Option<Release>> {
    let tag = v["tag_name"].as_str().unwrap_or_default();
    let found = version(tag).with_context(|| format!("The latest release has an unusual version, \"{tag}\""))?;
    if found <= version(CURRENT).context("this copy has no valid version")? {
        return Ok(None);
    }
    let asset = v["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|a| a["name"] == ASSET))
        .with_context(|| format!("Version {tag} has no {ASSET}"))?;
    let sha256 = asset["digest"]
        .as_str()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|d| d.len() == 64)
        .with_context(|| format!("Version {tag} has no checksum, so it can't be verified"))?;
    let [a, b, c] = found;
    Ok(Some(Release {
        version: format!("{a}.{b}.{c}"),
        notes: v["body"].as_str().unwrap_or_default().trim().to_owned(),
        size: asset["size"].as_u64().unwrap_or(0),
        sha256: sha256.to_lowercase(),
        tag: tag.to_owned(),
        use_gh,
    }))
}

/// Download next to the running exe and check it. Returns the new file.
pub fn download(r: &Release, progress: impl Fn(f64)) -> Result<PathBuf> {
    let dest = exe_dir().join("replayer.new.exe");
    std::fs::File::create(&dest).context("Replayer can't write to its own folder. Move it somewhere else, or download the update yourself")?;
    let result = fetch(r, &dest, progress).and_then(|_| verify(&dest, r));
    if result.is_err() {
        let _ = std::fs::remove_file(&dest);
    }
    result.map(|_| dest)
}

fn fetch(r: &Release, dest: &Path, progress: impl Fn(f64)) -> Result<()> {
    let mut c = if r.use_gh {
        let mut c = command("gh");
        c.args(["release", "download", &r.tag, "--repo", REPO, "--pattern", ASSET, "--clobber", "--output"]).arg(dest);
        c
    } else {
        // Built here, not taken from the answer, so it can only point at our repository.
        let url = format!("https://github.com/{REPO}/releases/download/{}/{ASSET}", r.tag);
        let mut c = curl();
        c.args(["--fail", "--max-time", "900", &url, "-o"]).arg(dest);
        c
    };
    let mut child = c.stdout(Stdio::null()).spawn().context("Can't start the download")?;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        let have = std::fs::metadata(dest).map_or(0, |m| m.len());
        progress(have as f64 / r.size.max(1) as f64);
        std::thread::sleep(Duration::from_millis(200));
    };
    if !status.success() {
        let mut why = String::new();
        if let Some(mut e) = child.stderr.take() {
            let _ = e.read_to_string(&mut why);
        }
        bail!("The download failed. {}", why.trim());
    }
    progress(1.0);
    Ok(())
}

fn verify(file: &Path, r: &Release) -> Result<()> {
    let data = std::fs::read(file)?;
    let sum: String = Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect();
    if sum != r.sha256 || !data.starts_with(b"MZ") {
        bail!("The download doesn't match the release, so it was deleted");
    }
    Ok(())
}

fn old_exe() -> PathBuf {
    exe_dir().join("replayer.old.exe")
}

/// Put the new exe in place and start it. The caller must then exit.
/// Windows lets a running exe be renamed, but not overwritten.
pub fn swap_and_start(new: &Path) -> Result<()> {
    let exe = std::env::current_exe()?;
    let old = old_exe();
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&exe, &old).context("Can't replace the running app")?;
    let started = std::fs::rename(new, &exe)
        .and_then(|_| Command::new(&exe).args(["--replaces", &std::process::id().to_string()]).spawn());
    if let Err(e) = started {
        // Go back to the version that works.
        let _ = std::fs::remove_file(&exe);
        std::fs::rename(&old, &exe)?;
        return Err(e).context("Can't start the new version");
    }
    Ok(())
}

/// Runs first thing at start-up: after an update, wait for the old copy to close
/// (only one may run at a time), then delete it.
pub fn finish() {
    let args: Vec<String> = std::env::args().collect();
    let replaces = args.iter().position(|a| a == "--replaces").and_then(|i| args.get(i + 1)?.parse::<u32>().ok());
    if let Some(pid) = replaces {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
                WaitForSingleObject(h, 20_000);
                let _ = CloseHandle(h);
            }
        }
    }
    let _ = std::fs::remove_file(old_exe());
    if replaces.is_some() {
        record_version();
    }
}

/// If the installer put this copy here, show the new version in Windows' app list.
fn record_version() {
    use windows::core::{w, PCWSTR};
    use windows::Win32::System::Registry::*;
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Replayer");
    let mut buf = [0u16; 1024];
    let mut size = size_of_val(&buf) as u32;
    unsafe {
        let found = RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            w!("InstallLocation"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as _),
            Some(&mut size),
        );
        let installed = crate::winutil::from_wide(&buf);
        // A portable copy elsewhere must not change the installed one's entry.
        let same = |a: &Path, b: &Path| matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b);
        if found.is_err() || !same(Path::new(installed.trim_matches('"')), &exe_dir()) {
            return;
        }
        let version = crate::winutil::wide(CURRENT);
        let _ = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key,
            PCWSTR(w!("DisplayVersion").0),
            REG_SZ.0,
            Some(version.as_ptr() as _),
            size_of_val(&version[..]) as u32,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, digest: Value) -> Value {
        serde_json::json!({
            "tag_name": tag,
            "body": "Notes\n",
            "assets": [{"name": "other.zip"}, {"name": ASSET, "size": 5, "digest": digest}]
        })
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(version("v0.10.0") > version("0.9.9"));
        for bad in ["", "v1", "1.2", "1.2.3.4", "1.2.x", "v1.2.3-beta"] {
            assert_eq!(version(bad), None, "{bad}");
        }
    }

    #[test]
    fn offers_only_newer_releases() {
        let sum = Value::from(format!("sha256:{}", "a".repeat(64)));
        let r = parse(&release("v999.0.1", sum.clone()), false).unwrap().unwrap();
        assert_eq!((r.version.as_str(), r.size, r.notes.as_str()), ("999.0.1", 5, "Notes"));
        assert!(parse(&release("v0.0.1", sum.clone()), false).unwrap().is_none());
        assert!(parse(&release(CURRENT, sum), false).unwrap().is_none());
    }

    #[test]
    fn refuses_a_release_it_cannot_verify() {
        assert!(parse(&release("v999.0.0", Value::Null), false).is_err());
        assert!(parse(&serde_json::json!({"tag_name": "v999.0.0", "assets": []}), false).is_err());
    }
}
