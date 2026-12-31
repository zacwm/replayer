//! Game catalogs: lists on the web that say which game an exe belongs to.
//!
//! A catalog is a JSON array of games. Other fields are ignored:
//! `[{"name": "Some Game", "executables": [{"name": "bin/game.exe", "os": "win32"}]}]`
//!
//! Each one is fetched every so often. What we need of it is stored in
//! `%LOCALAPPDATA%\Replayer\catalogs`, so naming a clip never waits for the network.

use crate::config::Catalog;
use crate::winutil::data_dir;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const MAX_BYTES: &str = "67108864";

#[derive(Deserialize)]
struct Game {
    name: String,
    #[serde(default)]
    executables: Vec<Executable>,
}

#[derive(Deserialize)]
struct Executable {
    name: String,
    os: String,
    #[serde(default)]
    arguments: Option<String>,
}

/// What we keep of a catalog.
#[derive(Default, Serialize, Deserialize)]
struct Stored {
    /// Lets the server answer "nothing changed" instead of sending it all again.
    etag: Option<String>,
    /// Game names by exe, in lower case, with any folders the catalog gives: `bin/game.exe`.
    games: HashMap<String, String>,
}

/// What the settings page shows about a stored catalog.
#[derive(Serialize)]
pub struct Info {
    /// Number of exe names it knows.
    pub programs: usize,
    /// Seconds since the last sync.
    pub age: u64,
}

fn folder() -> PathBuf {
    data_dir("LOCALAPPDATA").join("catalogs")
}

fn file(url: &str) -> PathBuf {
    let hash: String = Sha256::digest(url.as_bytes()).iter().take(16).map(|b| format!("{b:02x}")).collect();
    folder().join(hash + ".json")
}

fn load(path: &Path) -> Option<Stored> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Time since the last sync. `None` if there was none.
fn age(path: &Path) -> Option<Duration> {
    let synced = path.metadata().ok()?.modified().ok()?;
    // If the clock was set back, sync again.
    SystemTime::now().duration_since(synced).ok()
}

pub fn info(url: &str) -> Option<Info> {
    let path = file(url);
    Some(Info { programs: load(&path)?.games.len(), age: age(&path)?.as_secs() })
}

pub fn is_due(url: &str, every: Duration) -> bool {
    age(&file(url)).is_none_or(|a| a >= every)
}

/// The game this exe belongs to, from the first catalog that knows it.
/// `exe` is a full path, or only a name if Windows won't tell us more.
pub fn find(catalogs: &[Catalog], exe: &str) -> Option<String> {
    catalogs.iter().filter(|c| c.enabled).find_map(|c| lookup(&load(&file(&c.url))?.games, exe).cloned())
}

fn lookup<'a>(games: &'a HashMap<String, String>, exe: &str) -> Option<&'a String> {
    let path = exe.to_lowercase().replace('\\', "/");
    // Longest first, because `some game/game.exe` says more than `game.exe`.
    std::iter::successors(Some(path.as_str()), |p| p.split_once('/').map(|(_, rest)| rest)).find_map(|p| games.get(p))
}

fn parse(json: &[u8]) -> Result<HashMap<String, String>> {
    let list: Vec<Game> = serde_json::from_slice(json).context("This is not a game catalog")?;
    let mut games = HashMap::new();
    for game in list {
        for exe in game.executables {
            // Some exes only mean this game when started with certain arguments, such as
            // `javaw.exe`. We don't know the arguments, so leave those to the window title.
            if exe.os == "win32" && exe.arguments.is_none_or(|a| a.is_empty()) {
                let name = exe.name.trim_start_matches('>').to_lowercase().replace('\\', "/");
                games.entry(name).or_insert_with(|| game.name.clone());
            }
        }
    }
    if games.is_empty() {
        bail!("This catalog lists no Windows games");
    }
    Ok(games)
}

/// Status, etag and body of the last response in what `curl -D -` printed.
/// Redirects and proxies put the headers of earlier responses in front.
fn split_response(mut out: &[u8]) -> (u16, Option<String>, &[u8]) {
    let (mut status, mut etag) = (0, None);
    while out.starts_with(b"HTTP/") {
        let Some(end) = out.windows(4).position(|w| w == b"\r\n\r\n") else { break };
        let head = String::from_utf8_lossy(&out[..end]);
        status = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
        etag = head
            .lines()
            .filter_map(|l| l.split_once(':'))
            .find(|(key, _)| key.eq_ignore_ascii_case("etag"))
            .map(|(_, value)| value.trim().to_owned());
        out = &out[end + 4..];
    }
    (status, etag, out)
}

/// Fetch a catalog and store it. If that fails, the copy we have stays in use.
pub fn sync(url: &str) -> Result<()> {
    if !url.starts_with("https://") {
        bail!("The address must start with https://");
    }
    let path = file(url);
    let old = load(&path);
    let mut c = crate::update::curl();
    c.args(["--compressed", "--globoff", "--max-time", "120", "--max-filesize", MAX_BYTES, "-D", "-"]);
    if let Some(etag) = old.as_ref().and_then(|o| o.etag.as_ref()) {
        c.args(["-H", &format!("If-None-Match: {etag}")]);
    }
    let out = c.arg(url).output().context("Can't run curl.exe")?;
    if !out.status.success() {
        bail!("Can't reach this catalog. {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    let new = match (split_response(&out.stdout), old) {
        ((200, etag, body), _) => Stored { etag, games: parse(body)? },
        ((304, ..), Some(old)) => old,
        ((status, ..), _) => bail!("The server answered with error {status}"),
    };
    // Written even if nothing changed, because the file's date is the time of the last sync.
    std::fs::create_dir_all(folder())?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec(&new)?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

/// Delete the stored copies of catalogs that were removed.
pub fn clean_up(catalogs: &[Catalog]) {
    let keep: Vec<PathBuf> = catalogs.iter().map(|c| file(&c.url)).collect();
    for entry in std::fs::read_dir(folder()).into_iter().flatten().flatten() {
        if !keep.contains(&entry.path()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_most_specific_exe() {
        let games = parse(
            br#"[
                {"name": "Plain", "executables": [{"name": "game.exe", "os": "win32"}], "extra": 1},
                {"name": "Deep", "executables": [{"name": "Deep/Game.exe", "os": "win32", "arguments": null}]},
                {"name": "Exact", "executables": [{"name": ">exact.exe", "os": "win32"}]},
                {"name": "Second", "executables": [{"name": "game.exe", "os": "win32"}]},
                {"name": "Mac", "executables": [{"name": "mac.app", "os": "darwin"}]},
                {"name": "Java", "executables": [{"name": ">javaw.exe", "os": "win32", "arguments": "Main"}]},
                {"name": "None"}
            ]"#,
        )
        .unwrap();
        let f = |exe| lookup(&games, exe).map(String::as_str);
        assert_eq!(f("C:\\Games\\Deep\\GAME.exe"), Some("Deep"));
        assert_eq!(f("C:\\Games\\Other\\game.exe"), Some("Plain"));
        assert_eq!(f("game.exe"), Some("Plain"));
        assert_eq!(f("D:\\exact.exe"), Some("Exact"));
        for unknown in ["C:\\Games\\mygame.exe", "C:\\javaw.exe", "mac.app", ""] {
            assert_eq!(f(unknown), None, "{unknown}");
        }
    }

    #[test]
    fn refuses_what_is_not_a_catalog() {
        for bad in ["", "<html>", "{}", "[]", r#"[{"name": "x"}]"#, r#"[{"executables": []}]"#] {
            assert!(parse(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn reads_the_last_response() {
        let out = b"HTTP/1.1 301 Moved\r\nETag: \"a\"\r\n\r\nHTTP/2 200 \r\netag: W/\"b\"\r\n\r\n[1]";
        assert_eq!(split_response(out), (200, Some("W/\"b\"".into()), &b"[1]"[..]));
        assert_eq!(split_response(b"HTTP/2 304 \r\nx: y\r\n\r\n"), (304, None, &b""[..]));
        assert_eq!(split_response(b"junk"), (0, None, &b"junk"[..]));
    }
}
