//! Headless check of the capture engine:
//! `cargo run --example record -- <seconds> <settings.json>`
//! The settings file has the same format as the app's own and may be partial.

use replayer_lib::{config::Config, engine::Engine, monitor, video};
use std::time::Duration;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let secs: u64 = args[1].parse()?;
    let engine = Engine::new(Config::load(args[2].as_ref())?, true)?;
    for m in monitor::list() {
        println!("monitor {} {}x{}@{} primary={} hdr={} white={}", m.name, m.width, m.height, m.fps, m.primary, m.hdr, m.sdr_white);
    }
    println!("codecs {:?}", video::supported_codecs(None));
    for _ in 0..secs {
        std::thread::sleep(Duration::from_secs(1));
        let s = engine.status();
        println!(
            "{} {} {}x{} {:.1}s {}KB {:.3?}",
            s.state,
            s.error.or(s.encoder).unwrap_or_default(),
            s.width,
            s.height,
            s.buffered_secs,
            s.buffered_bytes / 1024,
            s.levels
        );
    }
    println!("saved {}", engine.save()?.display());
    engine.set_enabled(false);
    println!("stopped cleanly");
    Ok(())
}
