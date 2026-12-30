//! Places audio from any number of devices onto one shared timeline.
//!
//! Every source delivers packets stamped with the system clock. Mixing by timestamp
//! keeps tracks in sync with the video, and silence simply is where nothing was written.

use parking_lot::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

pub const RATE: i64 = 48_000;
/// Two seconds of stereo audio.
const RING: i64 = RATE * 2;
/// Clock error below this is ignored, above `JUMP` the source is re-placed.
const DRIFT: i64 = RATE / 200;
const JUMP: i64 = RATE / 20;

pub fn hns_to_samples(hns: i64) -> i64 {
    hns * 3 / 625
}
pub fn samples_to_hns(n: i64) -> i64 {
    n * 625 / 3
}

pub struct TrackMixer {
    epoch: i64,
    ring: Mutex<Ring>,
    volume: AtomicU32,
    peak: AtomicU32,
}

struct Ring {
    data: Vec<[f32; 2]>,
    /// First sample that has not been read yet.
    read: i64,
}

/// Where one source's next sample belongs. `None` until its first packet.
#[derive(Default)]
pub struct Cursor(Option<i64>);

impl TrackMixer {
    pub fn new(epoch: i64, volume: f32) -> Self {
        Self {
            epoch,
            ring: Mutex::new(Ring { data: vec![[0.0; 2]; RING as usize], read: 0 }),
            volume: AtomicU32::new(volume.to_bits()),
            peak: AtomicU32::new(0),
        }
    }

    pub fn set_volume(&self, v: f32) {
        self.volume.store(v.to_bits(), Ordering::Relaxed);
    }

    /// Loudest sample since the last call, for the level meters.
    pub fn take_peak(&self) -> f32 {
        f32::from_bits(self.peak.swap(0, Ordering::Relaxed))
    }

    /// Add stereo frames captured at `time`.
    pub fn write(&self, cursor: &mut Cursor, time: i64, frames: &[[f32; 2]], mono: bool) {
        let stamped = hns_to_samples(time - self.epoch);
        let mut frames = frames;
        let mut repeat = None;
        let pos = match cursor.0 {
            Some(next) if (stamped - next).abs() <= JUMP => {
                // Sound cards run slightly fast or slow. Nudge by one sample per
                // packet, which is inaudible, instead of letting the error build up.
                if stamped - next > DRIFT {
                    repeat = frames.first().copied();
                } else if next - stamped > DRIFT && !frames.is_empty() {
                    frames = &frames[1..];
                }
                next
            }
            _ => stamped,
        };
        let mut ring = self.ring.lock();
        let read = ring.read;
        let mut at = pos;
        for f in repeat.iter().chain(frames) {
            if at >= read && at < read + RING {
                let f = if mono { [(f[0] + f[1]) * 0.5; 2] } else { *f };
                let slot = &mut ring.data[(at % RING) as usize];
                slot[0] += f[0];
                slot[1] += f[1];
            }
            at += 1;
        }
        cursor.0 = Some(at);
    }

    /// Read the next `out.len()` frames as 16-bit audio, if `until` has passed them.
    pub fn read(&self, until: i64, out: &mut [[i16; 2]]) -> bool {
        let volume = f32::from_bits(self.volume.load(Ordering::Relaxed));
        let mut ring = self.ring.lock();
        if ring.read + out.len() as i64 > hns_to_samples(until - self.epoch) {
            return false;
        }
        let mut peak = 0f32;
        for (i, o) in out.iter_mut().enumerate() {
            let slot = ((ring.read + i as i64) % RING) as usize;
            let f = std::mem::take(&mut ring.data[slot]);
            for c in 0..2 {
                let v = f[c] * volume;
                peak = peak.max(v.abs());
                o[c] = (v.clamp(-1.0, 1.0) * 32767.0) as i16;
            }
        }
        ring.read += out.len() as i64;
        drop(ring);
        // Positive floats order the same as their bits.
        self.peak.fetch_max(peak.to_bits(), Ordering::Relaxed);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(m: &TrackMixer, n: usize) -> Vec<[i16; 2]> {
        let mut out = vec![[0; 2]; n];
        assert!(m.read(i64::MAX / 4, &mut out));
        out
    }

    #[test]
    fn mixes_by_timestamp_and_fills_gaps_with_silence() {
        let m = TrackMixer::new(1000, 1.0);
        let (mut a, mut b) = (Cursor::default(), Cursor::default());
        m.write(&mut a, 1000, &[[0.25; 2]; 480], false);
        m.write(&mut b, 1000 + samples_to_hns(240), &[[0.25; 2]; 480], false);
        let out = read(&m, 1000);
        assert_eq!(out[100][0], 8191);
        assert_eq!(out[300][0], 16383);
        assert_eq!(out[600][0], 8191);
        assert_eq!(out[900][0], 0);
    }

    #[test]
    fn jittery_timestamps_stay_seamless() {
        let m = TrackMixer::new(0, 1.0);
        let mut c = Cursor::default();
        for i in 0..100 {
            let jitter = if i % 2 == 0 { 0 } else { 100 };
            m.write(&mut c, samples_to_hns(i * 480 + jitter) + 10, &[[0.5; 2]; 480], false);
        }
        assert!(read(&m, 48_000).iter().all(|f| f[0] == 16383));
    }

    #[test]
    fn slow_device_clock_does_not_drift_away() {
        // A device running 0.1% slow: each packet is stamped slightly later.
        let m = TrackMixer::new(0, 1.0);
        let mut c = Cursor::default();
        let mut out = vec![[0; 2]; 480];
        for i in 0..20_000i64 {
            let t = i * 480 + i * 480 / 1000;
            m.write(&mut c, samples_to_hns(t) + 10, &[[0.5; 2]; 480], false);
            assert!((c.0.unwrap() - 480 - t).abs() <= DRIFT + 2);
            m.read(samples_to_hns(t), &mut out);
        }
    }

    #[test]
    fn reads_only_what_is_due() {
        let m = TrackMixer::new(0, 1.0);
        let mut out = [[0; 2]; 1024];
        assert!(!m.read(samples_to_hns(1023), &mut out));
        assert!(m.read(samples_to_hns(1025), &mut out));
    }
}
