//! CTR sound files: streams (BCSTM), waves (CWAV) and archives holding them.

use crate::audio::Sound;
use crate::bytes::Bytes;
use anyhow::{Context, Result, bail};

pub fn decode(d: &[u8]) -> Result<Sound> {
    match d.get(..4) {
        Some(b"CSTM") => stream(d),
        Some(b"CWAV") => wave(d),
        _ => bail!("unknown sound file"),
    }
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
    fn dsp_without_prediction_scales_nibbles() {
        let mut ch = Channel { coefficients: [0; 16], samples: Vec::new() };
        samples(&[0x04, 0x1F, 0, 0, 0, 0, 0, 0], 2, 3, &mut [0; 2], &mut ch).unwrap();
        assert_eq!(ch.samples, [16.0 / 32768.0, -16.0 / 32768.0, 0.0]);
    }
}
