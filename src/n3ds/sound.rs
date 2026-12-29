//! CTR sound files: streams (BCSTM), waves (CWAV) and archives holding them.

use crate::audio::Sound;
use crate::bytes::Bytes;
use anyhow::{Context, Result, bail};
use std::collections::HashMap;

pub fn decode(d: &[u8]) -> Result<Sound> {
    match d.get(..4) {
        Some(b"CSTM") => stream(d),
        Some(b"CWAV") => wave(d),
        _ if is_aac(d) => aac(d),
        _ => bail!("unknown sound file"),
    }
}

/// Length of the ADTS frame at a place, with its header
fn frame(d: &[u8], at: usize) -> Option<usize> {
    let h = d.get(at..at + 7)?;
    let len = (h[3] as usize & 3) << 11 | (h[4] as usize) << 3 | h[5] as usize >> 5;
    (h[0] == 0xFF && h[1] & 0xF6 == 0xF0 && len > 9).then_some(len)
}

/// Music of X and Y: AAC in ADTS frames without anything around them
pub fn is_aac(d: &[u8]) -> bool {
    frame(d, 0).is_some_and(|n| n == d.len() || frame(d, n).is_some())
}

/// The decoder only knows frames without a checksum, so those are taken out.
fn without_checksums(d: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(d.len());
    let mut at = 0;
    while let Some(n) = frame(d, at) {
        let Some(f) = d.get(at..at + n) else { break };
        at += n;
        if f[1] & 1 != 0 {
            out.extend(f);
            continue;
        }
        let n = n - 2;
        let mut head: [u8; 7] = std::array::from_fn(|i| f[i]);
        head[1] |= 1;
        head[3] = head[3] & !3 | (n >> 11) as u8;
        head[4] = (n >> 3) as u8;
        head[5] = head[5] & 0x1F | (n << 5) as u8;
        out.extend(head);
        out.extend(&f[9..]);
    }
    out
}

fn aac(d: &[u8]) -> Result<Sound> {
    use rodio::Source;
    let sound = rodio::Decoder::builder().with_data(std::io::Cursor::new(without_checksums(d))).with_hint("aac").build().context("AAC")?;
    let (channels, rate) = (sound.channels().get(), sound.sample_rate().get());
    Ok(Sound { channels, rate, samples: sound.collect(), format: "AAC (ADTS)".into() })
}

/// Positions and sizes of all waves inside an archive of any kind.
pub fn waves(d: &[u8]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut p = 0;
    while p + 0x40 <= d.len() {
        if d[p..].starts_with(b"CWAV\xFF\xFE") {
            let n = d.u32_at(p + 12).unwrap_or(0) as usize;
            if n >= 0x40 && p + n <= d.len() {
                out.push((p, n));
                p += n.next_multiple_of(4);
                continue;
            }
        }
        p += 4;
    }
    out
}

/// Names of the waves in a CSAR by their position. Waves have none of their
/// own, but every bank does and lists the waves it plays.
pub fn names(d: &[u8]) -> Result<HashMap<usize, String>> {
    let strings = block(d, b"STRG")? + 8;
    let table = strings + d.u32_at(strings + 4)? as usize;
    let string = |i: usize| -> Result<String> {
        let e = table + 4 + 12 * i;
        d.fixed_str(table + d.u32_at(e + 4)? as usize, d.u32_at(e + 8)? as usize)
    };
    let info = block(d, b"INFO")? + 8;
    // Positions of the entries of one of the lists
    let list = |kind: u32| -> Result<Vec<usize>> {
        let i = (0..8).find(|i| d.u32_at(info + 8 * i).is_ok_and(|k| k == kind)).context("list missing")?;
        let base = info + d.u32_at(info + 8 * i + 4)? as usize;
        (0..d.u32_at(base)? as usize).map(|i| Ok(base + d.u32_at(base + 8 + 8 * i)? as usize)).collect()
    };
    let (banks, archives, files) = (list(0x2101)?, list(0x2103)?, list(0x2106)?);
    let start = block(d, b"FILE")? + 8;
    let file = |i: usize| -> Result<(usize, usize)> {
        let e = *files.get(i).context("file")?;
        let at = e + d.u32_at(e + 4)? as usize;
        if d.u32_at(e)? != 0x220C || d.u32_at(at + 4)? == u32::MAX {
            bail!("file is stored elsewhere");
        }
        Ok((start + d.u32_at(at + 4)? as usize, d.u32_at(at + 8)? as usize))
    };
    let inside: Vec<Vec<usize>> = archives
        .iter()
        .map(|&e| {
            let (at, n) = file(d.u32_at(e)? as usize)?;
            Ok(waves(d.sub(at, n)?).into_iter().map(|w| at + w.0).collect())
        })
        .map(|w: Result<_>| w.unwrap_or_default())
        .collect();
    let mut out = HashMap::new();
    for e in banks {
        let Ok((at, _)) = file(d.u32_at(e)? as usize) else { continue };
        // The first flag says that there is a name.
        if d.get(at..at + 4) != Some(b"CBNK") || d.u32_at(e + 12)? & 1 == 0 {
            continue;
        }
        let name = string(d.u32_at(e + 16)? as usize)?;
        let info = at + d.u32_at(at + 0x18)? as usize + 8;
        let list = info + d.u32_at(info + 4)? as usize;
        for i in 0..d.u32_at(list)? as usize {
            let (archive, index) = (d.u32_at(list + 4 + 8 * i)? & 0xFF_FFFF, d.u32_at(list + 8 + 8 * i)?);
            if let Some(&w) = inside.get(archive as usize).and_then(|a| a.get(index as usize)) {
                out.entry(w).or_insert_with(|| name.trim_start_matches("BANK_").to_owned());
            }
        }
    }
    Ok(out)
}

/// Name of each sound of a CSAR by its number, and the file it streams, if it
/// is one of the songs next to the archive
pub fn songs(d: &[u8]) -> Result<Vec<(String, Option<String>)>> {
    // The seventh generation has no names.
    let table = block(d, b"STRG").ok().map(|b| b + 8).map(|s| Ok::<_, anyhow::Error>(s + d.u32_at(s + 4)? as usize)).transpose()?;
    let count = table.map_or(Ok(usize::MAX), |t| d.u32_at(t).map(|n| n as usize))?;
    let string = |i: usize| -> Result<String> {
        let table = table.context("names")?;
        let e = table + 4 + 12 * i;
        Ok(d.fixed_str(table + d.u32_at(e + 4)? as usize, d.u32_at(e + 8)? as usize)?)
    };
    let info = block(d, b"INFO")? + 8;
    let list = |kind: u32| -> Result<Vec<usize>> {
        let i = (0..8).find(|i| d.u32_at(info + 8 * i).is_ok_and(|k| k == kind)).context("list missing")?;
        let base = info + d.u32_at(info + 8 * i + 4)? as usize;
        (0..d.u32_at(base)? as usize).map(|i| Ok(base + d.u32_at(base + 8 + 8 * i)? as usize)).collect()
    };
    let (sounds, files) = (list(0x2100)?, list(0x2106)?);
    let outside = |e: usize| -> Option<String> {
        let file = *files.get(d.u32_at(e).ok()? as usize)?;
        // A stream whose file is stored elsewhere, with its name
        (d.u32_at(e + 12).ok()? == 0x2201 && d.u32_at(file).ok()? == 0x220D).then(|| d.fixed_str(file + d.u32_at(file + 4).ok()? as usize, 64).ok())?
    };
    Ok(sounds.iter().enumerate().filter(|(i, _)| *i < count).map(|(i, e)| (string(i).unwrap_or_default(), outside(*e))).collect())
}

/// Position of a block listed in the common file header.
fn block(d: &[u8], magic: &[u8]) -> Result<usize> {
    (0..d.u16_at(16)? as usize)
        .filter_map(|i| d.u32_at(0x14 + 12 * i + 4).ok().map(|v| v as usize))
        .find(|&p| d.get(p..p + 4) == Some(magic))
        .context("sound block missing")
}

struct Channel {
    coefficients: [i16; 16],
    samples: Vec<f32>,
}

fn coefficients(d: &[u8], p: usize) -> Result<[i16; 16]> {
    let mut c = [0; 16];
    for (i, v) in c.iter_mut().enumerate() {
        *v = d.i16_at(p + 2 * i)?;
    }
    Ok(c)
}

fn wave(d: &[u8]) -> Result<Sound> {
    let info = block(d, b"INFO")? + 8;
    let data = block(d, b"DATA")? + 8;
    let (codec, rate, frames) = (d.u8_at(info)?, d.u32_at(info + 4)?, d.u32_at(info + 12)? as usize);
    let table = info + 20;
    let mut channels = Vec::new();
    for i in 0..d.u32_at(table)?.min(8) as usize {
        let c = table + d.u32_at(table + 8 + 8 * i)? as usize;
        let start = data + d.u32_at(c + 4)? as usize;
        let mut ch = Channel { coefficients: [0; 16], samples: Vec::with_capacity(frames) };
        if codec == 2 {
            ch.coefficients = coefficients(d, c + d.u32_at(c + 12)? as usize)?;
        }
        samples(d.get(start..).unwrap_or(&[]), codec, frames, &mut [0; 2], &mut ch)?;
        channels.push(ch);
    }
    finish(channels, rate, codec, "CWAV")
}

fn stream(d: &[u8]) -> Result<Sound> {
    let info = block(d, b"INFO")? + 8;
    let data = block(d, b"DATA")? + 0x20;
    let s = info + d.u32_at(info + 4)? as usize;
    let (codec, count, rate) = (d.u8_at(s)?, d.u8_at(s + 2)? as usize, d.u32_at(s + 4)?);
    let blocks = d.u32_at(s + 16)? as usize;
    let (size, frames) = (d.u32_at(s + 20)? as usize, d.u32_at(s + 24)? as usize);
    let (last_frames, last_size) = (d.u32_at(s + 32)? as usize, d.u32_at(s + 36)? as usize);
    let table = info + d.u32_at(info + 20)? as usize;
    let mut channels = Vec::new();
    for i in 0..count.min(8) {
        let mut ch = Channel { coefficients: [0; 16], samples: Vec::new() };
        if codec == 2 {
            let c = table + d.u32_at(table + 8 + 8 * i)? as usize;
            ch.coefficients = coefficients(d, c + d.u32_at(c + 4)? as usize)?;
        }
        channels.push(ch);
    }
    let n = channels.len();
    let mut history = vec![[0i32; 2]; n];
    for b in 0..blocks {
        let last = b + 1 == blocks;
        let (step, frames) = if last { (last_size, last_frames) } else { (size, frames) };
        for (i, ch) in channels.iter_mut().enumerate() {
            let at = data + b * size * n + i * step;
            samples(d.get(at..).unwrap_or(&[]), codec, frames, &mut history[i], ch)?;
        }
    }
    finish(channels, rate, codec, "BCSTM")
}

fn finish(channels: Vec<Channel>, rate: u32, codec: u8, kind: &str) -> Result<Sound> {
    if channels.is_empty() || rate == 0 {
        bail!("sound without channels");
    }
    let n = channels.iter().map(|c| c.samples.len()).min().unwrap_or(0);
    let samples = (0..n).flat_map(|i| channels.iter().map(move |c| c.samples[i])).collect();
    let codec = ["PCM8", "PCM16", "DSP-ADPCM", "IMA-ADPCM"].get(codec as usize).unwrap_or(&"?");
    Ok(Sound { channels: channels.len() as u16, rate, samples, format: format!("{kind} {codec}") })
}

fn samples(d: &[u8], codec: u8, frames: usize, history: &mut [i32; 2], ch: &mut Channel) -> Result<()> {
    match codec {
        0 => ch.samples.extend(d.iter().take(frames).map(|&b| b as i8 as f32 / 128.0)),
        1 => {
            let pcm = d.chunks_exact(2).take(frames).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0);
            ch.samples.extend(pcm);
        }
        2 => {
            // Frames of one header byte and 14 four-bit samples.
            let end = ch.samples.len() + frames;
            for f in d.chunks(8) {
                let (scale, k) = (1i32 << (f[0] & 15), (f[0] >> 4 & 7) as usize);
                let (c1, c2) = (ch.coefficients[2 * k] as i32, ch.coefficients[2 * k + 1] as i32);
                for i in 0..14.min(2 * (f.len() - 1)) {
                    if ch.samples.len() >= end {
                        return Ok(());
                    }
                    let b = f[1 + i / 2];
                    let n = if i % 2 == 0 { b as i8 >> 4 } else { (b << 4) as i8 >> 4 } as i32;
                    let s = (((n * scale) << 11) + 1024 + c1 * history[0] + c2 * history[1]) >> 11;
                    let s = s.clamp(-32768, 32767);
                    *history = [s, history[0]];
                    ch.samples.push(s as f32 / 32768.0);
                }
            }
        }
        c => bail!("Audioformat {c} wird nicht unterstützt"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_are_taken_out_of_frames() {
        // Header with a checksum, 9 bytes, then the frame itself
        let make = |body: &[u8]| {
            let n = 9 + body.len();
            [&[0xFF, 0xF0, 0x4C, 0x80 | (n >> 11) as u8, (n >> 3) as u8, (n << 5) as u8 | 0x1F, 0xFC, 0xAA, 0xBB][..], body].concat()
        };
        let d = [make(&[1; 300]), make(&[2; 5])].concat();
        assert!(is_aac(&d) && !is_aac(&d[1..]) && !is_aac(b"CWAV"));
        let out = without_checksums(&d);
        assert_eq!((out.len(), frame(&out, 0), frame(&out, 307)), (d.len() - 4, Some(307), Some(12)));
        assert_eq!((&out[..3], out[7], out[307 + 7]), (&[0xFF, 0xF1, 0x4C][..], 1, 2));
    }

    #[test]
    fn dsp_without_prediction_scales_nibbles() {
        let mut ch = Channel { coefficients: [0; 16], samples: Vec::new() };
        samples(&[0x04, 0x1F, 0, 0, 0, 0, 0, 0], 2, 3, &mut [0; 2], &mut ch).unwrap();
        assert_eq!(ch.samples, [16.0 / 32768.0, -16.0 / 32768.0, 0.0]);
    }
}
