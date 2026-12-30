//! The in-memory replay buffer: encoded packets for the last N seconds.

use crate::config::Codec;
use parking_lot::Mutex;
use std::collections::VecDeque;
use std::sync::Arc;

/// Timestamps are QPC time in 100 ns units, shared by video and audio.
pub const HNS: i64 = 10_000_000;

#[derive(Clone)]
pub struct Packet {
    pub data: Arc<[u8]>,
    pub pts: i64,
    pub key: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VideoFormat {
    pub codec: Codec,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Body of the avcC / hvcC / av1C box.
    pub config: Vec<u8>,
}

#[derive(Clone)]
pub struct Snapshot {
    pub format: VideoFormat,
    pub video: Vec<Packet>,
    pub audio: Vec<Vec<Packet>>,
}

struct Inner {
    format: Option<VideoFormat>,
    video: VecDeque<Packet>,
    audio: Vec<VecDeque<Packet>>,
    bytes: usize,
    max: i64,
}

pub struct ReplayBuffer(Mutex<Inner>);

impl ReplayBuffer {
    pub fn new(audio_tracks: usize, secs: u32) -> Self {
        Self(Mutex::new(Inner {
            format: None,
            video: VecDeque::new(),
            audio: vec![VecDeque::new(); audio_tracks],
            bytes: 0,
            max: secs as i64 * HNS,
        }))
    }

    pub fn set_length(&self, secs: u32) {
        self.0.lock().max = secs as i64 * HNS;
    }

    pub fn set_format(&self, format: VideoFormat) {
        self.0.lock().format = Some(format);
    }

    pub fn has_format(&self) -> bool {
        self.0.lock().format.is_some()
    }

    pub fn push_video(&self, p: Packet) {
        let mut b = self.0.lock();
        // Playback can only start on a keyframe.
        if b.video.is_empty() && !p.key {
            return;
        }
        let key = p.key;
        b.bytes += p.data.len();
        b.video.push_back(p);
        if key {
            b.trim();
        }
    }

    pub fn push_audio(&self, track: usize, p: Packet) {
        let mut b = self.0.lock();
        b.bytes += p.data.len();
        b.audio[track].push_back(p);
        if b.video.is_empty() {
            b.trim_audio();
        }
    }

    /// Seconds of video held, and the memory it takes.
    pub fn stats(&self) -> (f64, usize) {
        let b = self.0.lock();
        let secs = match (b.video.front(), b.video.back()) {
            (Some(a), Some(z)) => (z.pts - a.pts) as f64 / HNS as f64,
            _ => 0.0,
        };
        (secs, b.bytes)
    }

    /// Packets are reference counted, so this is cheap even for a long buffer.
    /// Frames after `until` are left out.
    pub fn snapshot(&self, until: i64) -> Option<Snapshot> {
        let b = self.0.lock();
        let count = b.video.partition_point(|p| p.pts <= until);
        if count < 2 {
            return None;
        }
        Some(Snapshot {
            format: b.format.clone()?,
            video: b.video.iter().take(count).cloned().collect(),
            audio: b.audio.iter().map(|t| t.iter().cloned().collect()).collect(),
        })
    }

    /// Start over from the latest keyframe, so the next clip doesn't repeat this one.
    pub fn clear(&self) {
        let mut b = self.0.lock();
        if let Some(i) = b.video.iter().rposition(|p| p.key) {
            b.drop_video(i);
            b.trim_audio();
        }
    }
}

impl Inner {
    fn drop_video(&mut self, n: usize) {
        for p in self.video.drain(..n) {
            self.bytes -= p.data.len();
        }
    }

    fn trim(&mut self) {
        let newest = self.video.back().map_or(0, |p| p.pts);
        // Drop whole groups of pictures while what remains still covers the full length.
        while let Some(i) = self.video.iter().skip(1).position(|p| p.key) {
            if newest - self.video[i + 1].pts < self.max {
                break;
            }
            self.drop_video(i + 1);
        }
        self.trim_audio();
    }

    fn trim_audio(&mut self) {
        // Keep a little before the first frame: AAC needs the previous packet to decode.
        let newest = self.audio.iter().filter_map(|t| t.back()).map(|p| p.pts).max();
        let start = match self.video.front() {
            Some(p) => p.pts - HNS / 5,
            None => newest.unwrap_or(0) - 2 * HNS,
        };
        for t in &mut self.audio {
            while t.front().is_some_and(|p| p.pts < start) {
                self.bytes -= t.pop_front().unwrap().data.len();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkt(ms: i64, key: bool) -> Packet {
        Packet { data: vec![0u8; 10].into(), pts: ms * 10_000, key }
    }

    fn filled(secs: u32, total_ms: i64) -> ReplayBuffer {
        let b = ReplayBuffer::new(1, secs);
        b.set_format(VideoFormat { codec: Codec::H264, width: 2, height: 2, fps: 10, config: vec![] });
        for ms in (0..total_ms).step_by(100) {
            b.push_video(pkt(ms, ms % 1000 == 0));
            b.push_audio(0, pkt(ms, true));
        }
        b
    }

    #[test]
    fn keeps_at_least_the_requested_length() {
        let s = filled(5, 20_000).snapshot(i64::MAX).unwrap();
        assert!(s.video[0].key);
        let len = s.video.last().unwrap().pts - s.video[0].pts;
        assert!((5 * HNS..7 * HNS).contains(&len), "{len}");
        assert!(s.audio[0][0].pts >= s.video[0].pts - HNS / 5);
    }

    #[test]
    fn clear_restarts_at_last_keyframe_and_counts_bytes() {
        let b = filled(5, 20_000);
        b.clear();
        let s = b.snapshot(i64::MAX).unwrap();
        assert!(s.video[0].key);
        assert_eq!(s.video.len(), 10);
        assert_eq!(b.stats().1, (s.video.len() + s.audio[0].len()) * 10);
    }

    #[test]
    fn never_starts_on_a_delta_frame() {
        let b = ReplayBuffer::new(0, 5);
        b.push_video(pkt(0, false));
        assert_eq!(b.stats(), (0.0, 0));
    }
}
