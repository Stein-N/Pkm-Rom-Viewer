//! WAV files with Microsoft's ADPCM, the sounds of the Poké Ball Plus.

use crate::audio::Sound;
use crate::bytes::Bytes;
use anyhow::{Result, bail, ensure};

const STEPS: [i32; 16] = [230, 230, 230, 230, 307, 409, 512, 614, 768, 614, 512, 409, 307, 230, 230, 230];
const FACTORS: [(i32, i32); 7] = [(256, 0), (512, -256), (0, 0), (192, 64), (240, 0), (460, -208), (392, -232)];

pub fn decode(d: &[u8]) -> Result<Sound> {
    ensure!(d.magic(b"RIFF"), "keine WAV-Datei");
    let (mut format, mut data) = (0, &d[..0]);
    let mut p = 12;
    while p + 8 <= d.len() {
        let n = d.u32_at(p + 4)? as usize;
        match &d[p..p + 4] {
            b"fmt " => format = p + 8,
            b"data" => data = &d[p + 8..(p + 8 + n).min(d.len())],
            _ => {}
        }
        p += 8 + n + n % 2;
    }
    ensure!(format > 0, "WAV-Datei ohne Format");
    let (codec, channels, rate) = (d.u16_at(format)?, d.u16_at(format + 2)?, d.u32_at(format + 4)?);
    let align = d.u16_at(format + 12)? as usize;
    ensure!((1..=2).contains(&channels) && rate > 0 && align > 7 * channels as usize, "unbekannte WAV-Datei");
    let samples = match codec {
        1 => data.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b) as f32 / 32768.0).collect(),
        2 => data.chunks(align).map(|b| block(b, channels as usize)).collect::<Vec<_>>().concat(),
        c => bail!("Audioformat {c:#06x} wird nicht unterstützt"),
    };
    Ok(Sound { channels, rate, samples, format: if codec == 1 { "PCM".into() } else { "MS-ADPCM".into() } })
}

fn block(b: &[u8], channels: usize) -> Vec<f32> {
    let head = 7 * channels;
    if b.len() < head {
        return Vec::new();
    }
    let word = |i: usize| i16::from_le_bytes([b[i], b[i + 1]]) as i32;
    let mut out = Vec::with_capacity((b.len() - head) * 2 + 2 * channels);
    let factors: Vec<(i32, i32)> = (0..channels).map(|c| FACTORS[(b[c] % 7) as usize]).collect();
    let mut step: Vec<i32> = (0..channels).map(|c| word(channels + 2 * c)).collect();
    let mut last: Vec<[i32; 2]> = (0..channels).map(|c| [word(3 * channels + 2 * c), word(5 * channels + 2 * c)]).collect();
    for k in [1, 0] {
        out.extend(last.iter().map(|l| l[k] as f32 / 32768.0));
    }
    let nibbles = b[head..].iter().flat_map(|b| [b >> 4, b & 15]);
    for (i, n) in nibbles.enumerate() {
        let c = i % channels;
        let signed = if n > 7 { n as i32 - 16 } else { n as i32 };
        let guess = (last[c][0] * factors[c].0 + last[c][1] * factors[c].1) >> 8;
        let v = (guess + signed.wrapping_mul(step[c])).clamp(-32768, 32767);
        step[c] = ((step[c].wrapping_mul(STEPS[n as usize])) >> 8).clamp(16, 1 << 20);
        last[c] = [v, last[c][0]];
        out.push(v as f32 / 32768.0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_continues_from_its_first_samples() {
        // Prediction repeats the last sample, the nibbles add steps of 16.
        let out = block(&[0, 16, 0, 100, 0, 50, 0, 0x01, 0xF0], 1);
        let out: Vec<i32> = out.iter().map(|v| (v * 32768.0) as i32).collect();
        assert_eq!(out, [50, 100, 100, 116, 100, 100]);
        assert!(block(&[0; 3], 1).is_empty() && decode(b"RIFF").is_err());
    }
}
