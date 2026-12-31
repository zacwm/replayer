//! A small MP4 writer: one video track plus any number of named AAC tracks.
//! The index goes at the front, so clips start instantly when streamed or shared.

use crate::buffer::{Packet, Snapshot, HNS};
use crate::config::Codec;
use anyhow::{bail, Result};
use std::io::{BufWriter, Write};
use std::path::Path;

const VIDEO_SCALE: i64 = 90_000;
const AUDIO_SCALE: i64 = 48_000;
const MOVIE_SCALE: i64 = 48_000;
pub const AAC_FRAME: i64 = 1024;
/// AAC-LC, 48 kHz, stereo.
const AAC_CONFIG: [u8; 2] = [0x11, 0x90];

struct Chunk {
    first: usize,
    count: usize,
    offset: u64,
}

struct Trak<'a> {
    packets: &'a [Packet],
    chunks: Vec<Chunk>,
    kind: Kind<'a>,
}

enum Kind<'a> {
    Video(&'a crate::buffer::VideoFormat),
    Audio { name: &'a str, bitrate: u32, skip: i64, first: bool },
}

/// Metadata key for the exe name of the program that was in front when the clip was saved.
pub const EXE_KEY: &str = "replayer_exe";

pub fn write(path: &Path, snap: &Snapshot, names: &[String], audio_bitrate: u32, exe: Option<&str>) -> Result<()> {
    let Some(start) = snap.video.first().map(|p| p.pts) else {
        bail!("nothing recorded yet");
    };
    let frame = HNS / snap.format.fps as i64;
    let end = snap.video.last().unwrap().pts + frame;

    let mut traks = vec![Trak {
        packets: &snap.video,
        chunks: vec![],
        kind: Kind::Video(&snap.format),
    }];
    for (i, all) in snap.audio.iter().enumerate() {
        // One packet of lead-in, which the edit list below hides again.
        let from = all.partition_point(|p| p.pts <= start).saturating_sub(2);
        let to = all.partition_point(|p| p.pts < end);
        let packets = &all[from.min(to)..to];
        let Some(first) = packets.first() else { continue };
        traks.push(Trak {
            packets,
            chunks: vec![],
            kind: Kind::Audio {
                name: names.get(i).map_or("Audio", |s| s.as_str()),
                bitrate: audio_bitrate,
                skip: (start - first.pts) * AUDIO_SCALE / HNS,
                first: traks.len() == 1,
            },
        });
    }

    // Interleave in half-second chunks so players can stream without seeking.
    let mut order = Vec::new();
    let mut size = 0u64;
    let mut next = vec![0usize; traks.len()];
    let mut t = start;
    while next.iter().zip(&traks).any(|(&n, k)| n < k.packets.len()) {
        t += HNS / 2;
        for (i, trak) in traks.iter_mut().enumerate() {
            let first = next[i];
            let count = trak.packets[first..].partition_point(|p| p.pts < t);
            if count > 0 {
                trak.chunks.push(Chunk { first, count, offset: size });
                size += trak.packets[first..first + count].iter().map(|p| p.data.len() as u64).sum::<u64>();
                order.push((i, first, count));
                next[i] += count;
            }
        }
    }

    let mut ftyp = Vec::new();
    boxed(&mut ftyp, b"ftyp", |b| {
        b.extend(b"isom");
        b.extend(0x200u32.to_be_bytes());
        b.extend(b"isomiso6mp41");
        if snap.format.codec == Codec::Av1 {
            b.extend(b"av01");
        }
    });
    // Offsets are always 64-bit, so moov's size doesn't depend on their values.
    let data_at = |moov: usize| (ftyp.len() + moov + 16) as u64;
    let moov_len = moov(&traks, start, end, 0, exe).len();
    let moov = moov(&traks, start, end, data_at(moov_len), exe);

    let mut f = BufWriter::with_capacity(4 << 20, std::fs::File::create(path)?);
    f.write_all(&ftyp)?;
    f.write_all(&moov)?;
    f.write_all(&1u32.to_be_bytes())?;
    f.write_all(b"mdat")?;
    f.write_all(&(size + 16).to_be_bytes())?;
    for (i, first, count) in order {
        for p in &traks[i].packets[first..first + count] {
            f.write_all(&p.data)?;
        }
    }
    f.into_inner().map_err(|e| e.into_error())?.sync_all()?;
    Ok(())
}

fn boxed(out: &mut Vec<u8>, name: &[u8; 4], body: impl FnOnce(&mut Vec<u8>)) {
    let at = out.len();
    out.extend([0; 4]);
    out.extend(name);
    body(out);
    let len = (out.len() - at) as u32;
    out[at..at + 4].copy_from_slice(&len.to_be_bytes());
}

fn u16s(b: &mut Vec<u8>, v: &[u16]) {
    v.iter().for_each(|x| b.extend(x.to_be_bytes()));
}
fn u32s(b: &mut Vec<u8>, v: &[u32]) {
    v.iter().for_each(|x| b.extend(x.to_be_bytes()));
}
const MATRIX: [u32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000];

fn moov(traks: &[Trak], start: i64, end: i64, base: u64, exe: Option<&str>) -> Vec<u8> {
    let movie_len = ((end - start) * MOVIE_SCALE / HNS) as u32;
    let mut out = Vec::new();
    boxed(&mut out, b"moov", |b| {
        boxed(b, b"mvhd", |b| {
            u32s(b, &[0, 0, 0, MOVIE_SCALE as u32, movie_len, 0x10000, 0x0100_0000, 0, 0]);
            u32s(b, &MATRIX);
            u32s(b, &[0, 0, 0, 0, 0, 0, traks.len() as u32 + 1]);
        });
        for (i, t) in traks.iter().enumerate() {
            trak(b, t, i as u32 + 1, movie_len, start, end, base);
        }
        if let Some(exe) = exe {
            tag(b, EXE_KEY, exe);
        }
    });
    out
}

/// One text tag, laid out the way ffmpeg writes and reads custom tags.
fn tag(b: &mut Vec<u8>, key: &str, value: &str) {
    boxed(b, b"udta", |b| {
        boxed(b, b"meta", |b| {
            u32s(b, &[0]);
            boxed(b, b"hdlr", |b| {
                u32s(b, &[0, 0]);
                b.extend(b"mdta");
                u32s(b, &[0, 0, 0]);
                b.push(0);
            });
            boxed(b, b"keys", |b| {
                u32s(b, &[0, 1]);
                boxed(b, b"mdta", |b| b.extend(key.as_bytes()));
            });
            boxed(b, b"ilst", |b| {
                // This box is named after the key's number.
                boxed(b, &1u32.to_be_bytes(), |b| {
                    boxed(b, b"data", |b| {
                        u32s(b, &[1, 0]); // UTF-8 text
                        b.extend(value.as_bytes());
                    })
                })
            });
        })
    });
}

fn trak(b: &mut Vec<u8>, t: &Trak, id: u32, movie_len: u32, start: i64, end: i64, base: u64) {
    // Rounding each timestamp (not each duration) keeps long clips from drifting.
    let durations: Vec<u32> = match t.kind {
        Kind::Video(_) => {
            let ticks = |pts: i64| (pts - start) * VIDEO_SCALE / HNS;
            let next = t.packets.iter().skip(1).map(|p| p.pts).chain([end]);
            t.packets.iter().zip(next).map(|(p, n)| (ticks(n) - ticks(p.pts)).max(1) as u32).collect()
        }
        Kind::Audio { .. } => vec![AAC_FRAME as u32; t.packets.len()],
    };
    let media_len: u32 = durations.iter().sum();
    let (scale, handler, name) = match &t.kind {
        Kind::Video(_) => (VIDEO_SCALE as u32, b"vide", "Video"),
        Kind::Audio { name, .. } => (AUDIO_SCALE as u32, b"soun", *name),
    };

    boxed(b, b"trak", |b| {
        boxed(b, b"tkhd", |b| {
            // Like ffmpeg: only the first audio track is on by default in simple players.
            let on = matches!(t.kind, Kind::Video(_) | Kind::Audio { first: true, .. });
            u32s(b, &[if on { 3 } else { 2 }, 0, 0, id, 0, movie_len, 0, 0]);
            let audio = matches!(t.kind, Kind::Audio { .. });
            u16s(b, &[0, audio as u16, if audio { 0x100 } else { 0 }, 0]);
            u32s(b, &MATRIX);
            match &t.kind {
                Kind::Video(f) => u32s(b, &[f.width << 16, f.height << 16]),
                _ => u32s(b, &[0, 0]),
            }
        });
        if let Kind::Audio { skip, .. } = t.kind {
            boxed(b, b"edts", |b| {
                boxed(b, b"elst", |b| {
                    if skip >= 0 {
                        u32s(b, &[0, 1, movie_len, skip as u32, 0x10000]);
                    } else {
                        // Audio began after the first frame: pad with an empty edit.
                        let gap = (-skip) as u32; // audio and movie time scales match
                        u32s(b, &[0, 2, gap, u32::MAX, 0x10000, movie_len.saturating_sub(gap), 0, 0x10000]);
                    }
                })
            });
        }
        boxed(b, b"mdia", |b| {
            boxed(b, b"mdhd", |b| {
                u32s(b, &[0, 0, 0, scale, media_len]);
                u16s(b, &[0x55c4, 0]);
            });
            boxed(b, b"hdlr", |b| {
                u32s(b, &[0, 0]);
                b.extend(handler);
                u32s(b, &[0, 0, 0]);
                b.extend(name.replace('\0', "").as_bytes());
                b.push(0);
            });
            boxed(b, b"minf", |b| {
                match t.kind {
                    Kind::Video(_) => boxed(b, b"vmhd", |b| u32s(b, &[1, 0, 0])),
                    _ => boxed(b, b"smhd", |b| u32s(b, &[0, 0])),
                }
                boxed(b, b"dinf", |b| {
                    boxed(b, b"dref", |b| {
                        u32s(b, &[0, 1]);
                        boxed(b, b"url ", |b| u32s(b, &[1]));
                    })
                });
                boxed(b, b"stbl", |b| stbl(b, t, &durations, base));
            });
        });
        if let Kind::Audio { name, .. } = &t.kind {
            boxed(b, b"udta", |b| boxed(b, b"name", |b| b.extend(name.as_bytes())));
        }
    });
}

fn stbl(b: &mut Vec<u8>, t: &Trak, durations: &[u32], base: u64) {
    boxed(b, b"stsd", |b| {
        u32s(b, &[0, 1]);
        match &t.kind {
            Kind::Video(f) => {
                let (entry, config) = match f.codec {
                    Codec::H264 => (b"avc1", b"avcC"),
                    Codec::Hevc => (b"hvc1", b"hvcC"),
                    Codec::Av1 => (b"av01", b"av1C"),
                };
                boxed(b, entry, |b| {
                    u32s(b, &[0, 1, 0, 0, 0, 0]);
                    u16s(b, &[f.width as u16, f.height as u16]);
                    u32s(b, &[0x48_0000, 0x48_0000, 0]);
                    u16s(b, &[1]);
                    b.extend([0; 32]);
                    u16s(b, &[24, 0xffff]);
                    boxed(b, config, |b| b.extend(&f.config));
                    boxed(b, b"colr", |b| {
                        b.extend(b"nclx");
                        u16s(b, &[1, 1, 1]);
                        b.push(0);
                    });
                });
            }
            Kind::Audio { bitrate, .. } => boxed(b, b"mp4a", |b| {
                u32s(b, &[0, 1, 0, 0]);
                u16s(b, &[2, 16, 0, 0]);
                u32s(b, &[(AUDIO_SCALE as u32) << 16]);
                boxed(b, b"esds", |b| {
                    u32s(b, &[0]);
                    b.extend([3, 25, 0, 0, 0]); // ES descriptor
                    b.extend([4, 17, 0x40, 0x15, 0, 0, 0]); // decoder: AAC
                    u32s(b, &[*bitrate, *bitrate]);
                    b.extend([5, 2]);
                    b.extend(AAC_CONFIG);
                    b.extend([6, 1, 2]);
                });
            }),
        }
    });
    boxed(b, b"stts", |b| {
        let mut runs: Vec<[u32; 2]> = Vec::new();
        for &d in durations {
            match runs.last_mut() {
                Some([n, v]) if *v == d => *n += 1,
                _ => runs.push([1, d]),
            }
        }
        u32s(b, &[0, runs.len() as u32]);
        runs.iter().for_each(|r| u32s(b, r));
    });
    if let Kind::Video(_) = t.kind {
        boxed(b, b"stss", |b| {
            let keys: Vec<u32> = (1..).zip(t.packets).filter(|(_, p)| p.key).map(|(i, _)| i).collect();
            u32s(b, &[0, keys.len() as u32]);
            u32s(b, &keys);
        });
    }
    boxed(b, b"stsc", |b| {
        let mut runs: Vec<[u32; 3]> = Vec::new();
        for (i, c) in (1..).zip(&t.chunks) {
            if runs.last().is_none_or(|r| r[1] != c.count as u32) {
                runs.push([i, c.count as u32, 1]);
            }
        }
        u32s(b, &[0, runs.len() as u32]);
        runs.iter().for_each(|r| u32s(b, r));
    });
    boxed(b, b"stsz", |b| {
        u32s(b, &[0, 0, t.packets.len() as u32]);
        t.packets.iter().for_each(|p| u32s(b, &[p.data.len() as u32]));
    });
    boxed(b, b"co64", |b| {
        debug_assert_eq!(t.chunks.iter().map(|c| c.count).sum::<usize>(), t.packets.len());
        debug_assert!(t.chunks.windows(2).all(|c| c[0].first + c[0].count == c[1].first));
        u32s(b, &[0, t.chunks.len() as u32]);
        t.chunks.iter().for_each(|c| b.extend((base + c.offset).to_be_bytes()));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_has_the_layout_ffmpeg_reads() {
        let mut b = Vec::new();
        tag(&mut b, EXE_KEY, "game.exe");
        let expected = b"\0\0\0\x81udta\0\0\0\x79meta\0\0\0\0\
            \0\0\0\x21hdlr\0\0\0\0\0\0\0\0mdta\0\0\0\0\0\0\0\0\0\0\0\0\0\
            \0\0\0\x24keys\0\0\0\0\0\0\0\x01\0\0\0\x14mdtareplayer_exe\
            \0\0\0\x28ilst\0\0\0\x20\0\0\0\x01\0\0\0\x18data\0\0\0\x01\0\0\0\0game.exe";
        assert_eq!(b, expected);
    }
}
