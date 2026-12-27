//! KTSR sound banks. Short sounds are in the bank itself, long ones in a
//! second file next to it.

use super::blowfish::Blowfish;
use super::ka1a::{self, Layout};
use crate::audio::Sound;
use crate::bytes::Bytes;
use anyhow::{Context, Result, bail, ensure};
use rayon::prelude::*;

/// Banks and streams have a header of their own in front.
const OUTER: usize = 16;
const HEAD: usize = 64;
const SOUND: u32 = 0x70CB_CCC5;
/// The two kinds of descriptions: of streams and of sounds in the bank
const STREAMED: u32 = 0xD71F_3A79;
const STORED: [u32; 2] = [0xE96F_D86A, 0x2EB6_CA6F];

pub struct Entry {
    /// Hash of the name
    pub id: u32,
    /// Empty if the bank does not contain it
    pub name: String,
    /// Place in the bank
    pub at: usize,
}

/// The part of a file after the outer header, up to its size.
fn inner<'a>(d: &'a [u8], magic: &[u8]) -> Result<&'a [u8]> {
    ensure!(d.magic(magic) && d.get(OUTER..).is_some_and(|d| d.magic(b"KTSR")), "keine Tondatei");
    Ok(&d[OUTER..])
}

/// All sounds of a bank.
pub fn list(bank: &[u8]) -> Result<Vec<Entry>> {
    let d = inner(bank, b"ASRS")?;
    let (key, mut at, mut out) = (d.u32_at(12)?, HEAD, Vec::new());
    while at + 8 <= d.len() {
        let size = d.u32_at(at + 4)? as usize;
        if size < 8 {
            break;
        }
        if d.u32_at(at)? == SOUND {
            let name = match d.u32_at(at + 24)? as usize {
                0 => String::new(),
                n => name(d.get(at + n..).unwrap_or(&[]), (d.u32_at(at + 12)? & 8 != 0).then_some(key)),
            };
            out.push(Entry { id: d.u32_at(at + 8)?, name, at });
        }
        at += size;
    }
    Ok(out)
}

/// Names are mixed with random numbers that start with the number of the game.
fn name(d: &[u8], key: Option<u32>) -> String {
    let mut seed = key.unwrap_or(0);
    let next = |b: &u8| {
        seed = seed.wrapping_mul(0x3_43FD).wrapping_add(0x26_9EC3);
        if key.is_some() { b ^ (seed >> 16) as u8 } else { *b }
    };
    let text: Vec<u8> = d.iter().take(255).map(next).take_while(|b| *b != 0).collect();
    String::from_utf8_lossy(&text).into_owned()
}

/// Decodes the sound at a place of the bank.
pub fn load(bank: &[u8], stream: Option<&[u8]>, at: usize) -> Result<Sound> {
    let d = inner(bank, b"ASRS")?;
    ensure!(d.u32_at(at)? == SOUND, "kein Ton an dieser Stelle");
    let d = d.sub(at, d.u32_at(at + 4)? as usize)?;
    let info = d.get(d.u32_at(d.u32_at(20)? as usize)? as usize..).context("Beschreibung fehlt")?;
    match info.u32_at(0)? {
        STREAMED => streamed(stream.context("Die Datei mit den langen Tönen fehlt")?, info),
        k if STORED.contains(&k) => stored(info),
        k => bail!("Tonart {k:08x} wird nicht unterstützt"),
    }
}

fn check(channels: usize, rate: u32) -> Result<()> {
    ensure!((1..=16).contains(&channels) && (1000..=192_000).contains(&rate), "unplausible Angaben zum Ton");
    Ok(())
}

fn finish(channels: Vec<Vec<f32>>, rate: u32, length: usize, format: &str) -> Sound {
    let n = channels.iter().map(Vec::len).min().unwrap_or(0).min(length);
    let samples = (0..n).flat_map(|i| channels.iter().map(move |c| c[i])).collect();
    Sound { channels: channels.len() as u16, rate, samples, format: format.into() }
}

fn stored(d: &[u8]) -> Result<Sound> {
    let (channels, coded, rate, length) = (d.u32_at(12)? as usize, d.u8_at(16)?, d.u32_at(20)?, d.u32_at(24)? as usize);
    check(channels, rate)?;
    let head = d.get(d.u32_at(40)? as usize..).context("Angaben fehlen")?;
    let (starts, sizes) = (d.u32_at(48)? as usize, d.u32_at(52)? as usize);
    let part = |c: usize| d.sub(d.u32_at(starts + 4 * c)? as usize, d.u32_at(sizes + 4 * c)? as usize);
    let data = (0..channels).map(part).collect::<Result<Vec<_>>>()?;
    let (list, format) = match coded {
        0 => {
            let size = head.u16_at(2)? as usize;
            (data.iter().map(|d| adpcm(d, size)).collect::<Result<_>>()?, "MS ADPCM")
        }
        1 => {
            let layout = Layout::new(head.i32_at(0)?)?;
            (data.iter().map(|d| ka1a::decode(&layout, d.chunks_exact(layout.size))).collect::<Result<_>>()?, "KA1A")
        }
        c => bail!("Tonformat {c} wird nicht unterstützt"),
    };
    Ok(finish(list, rate, length, format))
}

fn streamed(stream: &[u8], info: &[u8]) -> Result<Sound> {
    let d = inner(stream, b"TSRS")?;
    let mut data = d.sub(info.u32_at(52)? as usize, info.u32_at(56)? as usize)?.to_vec();
    // The header has the length of the key and the key.
    let key = d.sub(33, d.u8_at(32)? as usize)?;
    if !key.is_empty() {
        Blowfish::new(key).decrypt(&mut data);
    }
    ensure!(data.magic(b"KA1A"), "Dieses Tonformat wird nicht unterstützt");
    let channels = (data.u32_at(8)? as usize).saturating_mul(data.u32_at(12)? as usize);
    let (rate, length, layout) = (data.u32_at(16)?, data.u32_at(20)? as usize, Layout::new(data.i32_at(32)?)?);
    check(channels, rate)?;
    let frames: Vec<&[u8]> = data.get(40..).unwrap_or(&[]).chunks_exact(layout.size).collect();
    let list = (0..channels).into_par_iter().map(|c| ka1a::decode(&layout, frames.iter().skip(c).step_by(channels).copied()));
    Ok(finish(list.collect::<Result<_>>()?, rate, length, "KA1A"))
}

/// Microsoft ADPCM, one channel in frames of `size` bytes
fn adpcm(d: &[u8], size: usize) -> Result<Vec<f32>> {
    const STEPS: [i32; 16] = [230, 230, 230, 230, 307, 409, 512, 614, 768, 614, 512, 409, 307, 230, 230, 230];
    const FACTORS: [[i32; 2]; 7] = [[256, 0], [512, -256], [0, 0], [192, 64], [240, 0], [460, -208], [392, -232]];
    ensure!(size > 7, "unplausible Größe der Tonblöcke");
    let mut out = Vec::new();
    for f in d.chunks(size).filter(|f| f.len() >= 7) {
        let factors = FACTORS.get(f[0] as usize).context("beschädigter Tonblock")?;
        let (mut step, mut last, mut before) = (f.i16_at(1)? as i32, f.i16_at(3)? as i32, f.i16_at(5)? as i32);
        out.extend([before, last].map(|v| v as f32 / 32768.0));
        for code in f[7..].iter().flat_map(|b| [b >> 4, b & 15]) {
            let change = (code as i32 ^ 8) - 8;
            let v = ((last * factors[0] + before * factors[1]) >> 8) + change * step;
            (before, last) = (last, v.clamp(-32768, 32767));
            step = ((step * STEPS[code as usize]) >> 8).clamp(16, 1 << 20);
            out.push(last as f32 / 32768.0);
        }
    }
    Ok(out)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn words(list: &[u32]) -> Vec<u8> {
        list.iter().flat_map(|n| n.to_le_bytes()).collect()
    }

    fn file(magic: &[u8], key: &[u8], content: &[u8]) -> Vec<u8> {
        let mut head = [b"KTSR", &words(&[0, 0, 5])[..]].concat();
        head.resize(32, 0);
        head.push(key.len() as u8);
        head.extend(key);
        head.resize(HEAD, 0);
        [magic, &[0; 12], &head, content].concat()
    }

    /// A sound with the given description
    fn sound(id: u32, name: &[u8], info: &[u8]) -> Vec<u8> {
        let start = 32 + name.len() + 1;
        let size = (start + info.len()) as u32;
        [&words(&[SOUND, size, id, 0, 1, 28, 32, start as u32])[..], name, &[0], info].concat()
    }

    /// A bank with one sound of ADPCM frames
    pub fn bank(id: u32, name: &[u8]) -> Vec<u8> {
        let frame = [0u8, 16, 0, 0x00, 0x20, 0x00, 0x10, 0x11];
        // Kind, channels, format, rate, length, places of the details, the
        // start and the size, followed by these
        let mut info = words(&[STORED[0], 0, 0, 1, 0, 32000, 4, 0, u32::MAX, 0, 56, 4, 60, 64]);
        info.extend(words(&[8 << 16 | 4, 68, 8]));
        info.extend(frame);
        file(b"ASRS", &[], &sound(id, name, &info))
    }

    #[test]
    fn sounds_are_listed_and_decoded() {
        let b = bank(7, b"SE_X");
        let l = list(&b).unwrap();
        assert_eq!((l.len(), l[0].id, l[0].name.as_str()), (1, 7, "SE_X"));
        let s = load(&b, None, l[0].at).unwrap();
        assert_eq!((s.channels, s.rate, s.format.as_str()), (1, 32000, "MS ADPCM"));
        // Two samples of the header, two that go on from the last one.
        assert_eq!(s.samples.iter().map(|v| v * 32768.0).collect::<Vec<_>>(), [4096.0, 8192.0, 8208.0, 8224.0]);
    }

    #[test]
    fn streams_are_decrypted() {
        let layout = Layout::new(0).unwrap();
        let mut data = [b"KA1A", &words(&[0, 2, 1, 48000, 600, 0, 0, 0, 0])[..]].concat();
        (0..6).for_each(|_| data.extend(ka1a::tests::frame(&layout, 3, 100)));
        data.resize(data.len().next_multiple_of(8), 0);
        let size = data.len() as u32;
        Blowfish::new(b"secret").encrypt(&mut data);
        let mut stream = file(b"TSRS", b"secret", &[0; 16]);
        stream.extend(&data);
        let mut info = words(&[STREAMED]);
        info.resize(52, 0);
        info.extend(words(&[HEAD as u32 + 16, size]));
        let b = file(b"ASRS", &[], &sound(1, b"BGM", &info));
        let s = load(&b, Some(&stream), HEAD).unwrap();
        // The third frame of each channel is cut off at the length.
        assert_eq!((s.channels, s.rate, s.samples.len()), (2, 48000, 1200));
        assert!(s.samples.iter().any(|v| v.abs() > 0.01));
        assert!(load(&b, None, HEAD).is_err() && load(&b, Some(&stream), 0).is_err());
    }

    #[test]
    fn names_are_unmixed() {
        let mut seed = 5u32;
        let mixed: Vec<u8> = b"SE_A\0".iter().map(|b| { seed = seed.wrapping_mul(0x3_43FD).wrapping_add(0x26_9EC3); b ^ (seed >> 16) as u8 }).collect();
        assert_eq!((name(&mixed, Some(5)), name(b"SE_A\0x", None)), ("SE_A".into(), "SE_A".into()));
    }

    #[test]
    fn damaged_banks_are_no_crash() {
        let b = bank(7, b"SE_X");
        for n in 0..b.len() {
            let _ = list(&b[..n]);
            assert!(load(&b[..n], None, HEAD).is_err(), "{n}");
        }
        for i in 16..b.len() {
            let mut b = b.clone();
            b[i] = 0xFF;
            let _ = list(&b);
            let _ = load(&b, None, HEAD);
        }
    }
}
