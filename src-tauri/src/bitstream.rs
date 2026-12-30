//! Turns raw encoder output into MP4-ready samples plus a codec config box.

use crate::config::Codec;

/// Split an Annex B stream (00 00 01 start codes) into NAL units.
fn nals(data: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i + 2] > 1 {
            i += 3;
        } else if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push(i);
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut out = Vec::with_capacity(starts.len());
    for (n, &s) in starts.iter().enumerate() {
        let end = starts.get(n + 1).copied().unwrap_or(data.len());
        let mut nal = &data[s + 3..end];
        while let [rest @ .., 0] = nal {
            nal = rest;
        }
        if !nal.is_empty() {
            out.push(nal);
        }
    }
    out
}

fn nal_type(codec: Codec, nal: &[u8]) -> u8 {
    match codec {
        Codec::H264 => nal[0] & 0x1f,
        _ => (nal[0] >> 1) & 0x3f,
    }
}

fn is_parameter_set(codec: Codec, t: u8) -> bool {
    match codec {
        Codec::H264 => t == 7 || t == 8,
        _ => (32..=34).contains(&t),
    }
}

/// An encoded frame in the layout MP4 wants.
pub fn to_sample(codec: Codec, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 16);
    if codec == Codec::Av1 {
        for obu in obus(data) {
            // Temporal delimiters are not allowed inside MP4 samples.
            if obu.kind != 2 {
                out.extend_from_slice(obu.raw);
            }
        }
    } else {
        for nal in nals(data) {
            let t = nal_type(codec, nal);
            let delimiter = if codec == Codec::H264 { 9 } else { 35 };
            if t != delimiter && !is_parameter_set(codec, t) {
                out.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                out.extend_from_slice(nal);
            }
        }
    }
    out
}

/// Build the avcC / hvcC / av1C body from a keyframe (or the encoder's header blob).
pub fn codec_config(codec: Codec, data: &[u8]) -> Option<Vec<u8>> {
    match codec {
        Codec::H264 => avcc(data),
        Codec::Hevc => hvcc(data),
        Codec::Av1 => av1c(data),
    }
}

fn avcc(data: &[u8]) -> Option<Vec<u8>> {
    let nals = nals(data);
    let find = |t| nals.iter().find(|n| n[0] & 0x1f == t).copied();
    let (sps, pps) = (find(7)?, find(8)?);
    if sps.len() < 4 {
        return None;
    }
    let mut v = vec![1, sps[1], sps[2], sps[3], 0xff, 0xe1];
    v.extend((sps.len() as u16).to_be_bytes());
    v.extend(sps);
    v.push(1);
    v.extend((pps.len() as u16).to_be_bytes());
    v.extend(pps);
    if matches!(sps[1], 100 | 110 | 122 | 144) {
        v.extend([0xfd, 0xf8, 0xf8, 0]); // 4:2:0, 8 bit
    }
    Some(v)
}

fn hvcc(data: &[u8]) -> Option<Vec<u8>> {
    let nals = nals(data);
    let find = |t| nals.iter().find(|n| (n[0] >> 1) & 0x3f == t).copied();
    let sets = [(32u8, find(32)?), (33, find(33)?), (34, find(34)?)];
    // Undo emulation prevention to read the fixed-position profile fields.
    let mut sps: Vec<u8> = Vec::new();
    let mut zeros = 0;
    for &b in sets[1].1 {
        if b == 3 && zeros >= 2 {
            zeros = 0;
            continue;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        sps.push(b);
    }
    if sps.len() < 15 {
        return None;
    }
    let mut v = vec![1];
    v.extend(&sps[3..15]);
    let layers = ((sps[2] >> 1) & 7) + 1;
    v.extend([0xf0, 0, 0xfc, 0xfd, 0xf8, 0xf8, 0, 0]);
    v.push((layers << 3) | ((sps[2] & 1) << 2) | 3);
    v.push(3);
    for (t, nal) in sets {
        v.extend([0x80 | t, 0, 1]);
        v.extend((nal.len() as u16).to_be_bytes());
        v.extend(nal);
    }
    Some(v)
}

struct Obu<'a> {
    kind: u8,
    raw: &'a [u8],
    payload: &'a [u8],
}

fn obus(mut data: &[u8]) -> Vec<Obu<'_>> {
    let mut out = Vec::new();
    while !data.is_empty() {
        let kind = (data[0] >> 3) & 15;
        let mut pos = 1 + (data[0] >> 2 & 1) as usize;
        let mut len = 0usize;
        if data[0] & 2 != 0 {
            let mut shift = 0;
            loop {
                let Some(&b) = data.get(pos) else { return out };
                pos += 1;
                len |= ((b & 0x7f) as usize) << shift;
                shift += 7;
                if b & 0x80 == 0 || shift > 28 {
                    break;
                }
            }
        } else {
            len = data.len().saturating_sub(pos);
        }
        let end = (pos + len).min(data.len());
        out.push(Obu { kind, raw: &data[..end], payload: &data[pos.min(end)..end] });
        data = &data[end..];
    }
    out
}

struct Bits<'a>(&'a [u8], usize);
impl Bits<'_> {
    fn get(&mut self, n: usize) -> Option<u32> {
        let mut v = 0;
        for _ in 0..n {
            let byte = *self.0.get(self.1 / 8)?;
            v = v << 1 | (byte >> (7 - self.1 % 8) & 1) as u32;
            self.1 += 1;
        }
        Some(v)
    }
}

fn av1c(data: &[u8]) -> Option<Vec<u8>> {
    let obus = obus(data);
    let seq = obus.iter().find(|o| o.kind == 1)?;
    let mut b = Bits(seq.payload, 0);
    let profile = b.get(3)?;
    b.get(1)?;
    let (level, tier);
    if b.get(1)? == 1 {
        level = b.get(5)?;
        tier = 0;
    } else {
        if b.get(1)? == 1 {
            b.get(32)?;
            b.get(32)?;
            if b.get(1)? == 1 {
                // uvlc(num_ticks_per_picture_minus_1)
                let mut zeros = 0;
                while b.get(1)? == 0 {
                    zeros += 1;
                }
                b.get(zeros)?;
            }
            if b.get(1)? == 1 {
                b.get(32)?;
                b.get(15)?;
            }
        }
        b.get(1 + 5 + 12)?;
        level = b.get(5)?;
        tier = if level > 7 { b.get(1)? } else { 0 };
    }
    // 8-bit 4:2:0, which is all we ever feed the encoder.
    let mut v = vec![0x81, (profile << 5 | level) as u8, (tier << 7) as u8 | 0x0c, 0];
    v.extend(seq.raw);
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn h264_becomes_length_prefixed_without_parameter_sets() {
        let s = [
            0, 0, 0, 1, 9, 0x10, 0, 0, 0, 1, 0x67, 100, 0, 51, 0xac, 0, 0, 1, 0x68, 0xee, 0, 0, 1, 0x65, 1, 2, 3,
        ];
        assert_eq!(to_sample(Codec::H264, &s), [0, 0, 0, 4, 0x65, 1, 2, 3]);
        let c = codec_config(Codec::H264, &s).unwrap();
        assert_eq!(&c[..8], [1, 100, 0, 51, 0xff, 0xe1, 0, 5]);
    }

    #[test]
    fn hevc_config_skips_emulation_prevention() {
        // SPS whose profile bytes contain an escaped 00 00 03 00.
        let sps = [0x42, 1, 1, 1, 0x60, 0, 0, 3, 0, 0x90, 0, 0, 3, 0, 0, 3, 0, 0x99, 0xa0];
        let mut s = vec![0, 0, 1, 0x40, 1, 7, 0, 0, 1];
        s.extend(sps);
        s.extend([0, 0, 1, 0x44, 1, 9]);
        let c = codec_config(Codec::Hevc, &s).unwrap();
        assert_eq!(&c[1..13], [1, 0x60, 0, 0, 0, 0x90, 0, 0, 0, 0, 0, 0x99]);
    }

    #[test]
    fn av1_drops_temporal_delimiter() {
        let s = [0x12, 0, 0x0a, 1, 0xaa, 0x32, 2, 5, 6];
        assert_eq!(to_sample(Codec::Av1, &s), [0x0a, 1, 0xaa, 0x32, 2, 5, 6]);
    }
}
