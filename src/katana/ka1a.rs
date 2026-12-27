//! KA1A, the sound codec of Koei Tecmo: every channel is a list of frames with
//! a few strong frequencies each. Layout and tables follow the documentation
//! in the decoder of the vgmstream project (bnnm, Kelebek1, AceKombat).

use crate::bytes::Bytes;
use anyhow::{Context, Result};
use std::f64::consts::PI;
use std::sync::OnceLock;

/// Samples per frame
const FRAME: usize = 512;
/// The lowest frequencies are all stored, the higher ones in groups of which
/// only some are.
const DIRECT: usize = 40;
const GROUPS: usize = 13;
/// First frequency of every group and the bits for a place in it
const STARTS: [usize; GROUPS] = [40, 50, 60, 70, 80, 100, 120, 140, 170, 200, 240, 300, 390];
const BITS: [usize; GROUPS] = [4, 4, 4, 4, 5, 5, 5, 5, 5, 6, 6, 7, 7];
/// Values per group for every quality
const COUNTS: [[usize; GROUPS]; 11] = [
    [3; GROUPS],
    [5, 5, 5, 5, 3, 3, 3, 3, 3, 3, 3, 3, 3],
    [5, 5, 5, 5, 5, 5, 5, 5, 5, 3, 3, 3, 3],
    [5; GROUPS],
    [7, 7, 7, 7, 7, 7, 7, 5, 5, 5, 5, 5, 5],
    [7; GROUPS],
    [6; GROUPS],
    [7; GROUPS],
    [8; GROUPS],
    [9; GROUPS],
    [10; GROUPS],
];
/// Values that some frames take from the high for the low groups
const MOVED: [usize; 11] = [0, 0, 0, 2, 2, 2, 4, 3, 2, 1, 0];
/// Up to this quality most values are small multiples of another one.
const COARSE: usize = 5;

pub struct Layout {
    quality: usize,
    /// Bytes for the places
    places: usize,
    /// Bytes of a frame of one channel
    pub size: usize,
}

impl Layout {
    /// `mode` is the quality from -5 to 5.
    pub fn new(mode: i32) -> Result<Self> {
        let quality = usize::try_from(mode.saturating_add(5)).ok().filter(|q| *q < COUNTS.len()).context("unbekannte Tonqualität")?;
        let counts = COUNTS[quality];
        let places = counts.iter().zip(BITS).map(|(n, b)| n * b).sum::<usize>().div_ceil(8);
        let all: usize = counts.iter().sum();
        let values = if quality > COARSE { DIRECT + all } else { DIRECT + GROUPS + (all - GROUPS).div_ceil(2) };
        Ok(Self { quality, places, size: 4 + places + values })
    }

    /// Reads the frequencies of a frame.
    fn unpack(&self, frame: &[u8], out: &mut [f32; FRAME]) -> Result<()> {
        out.fill(0.0);
        let scale = frame.f32_at(0)?;
        let mut counts = COUNTS[self.quality];
        // The sign tells that the low groups have more values.
        if scale < 0.0 {
            counts[..4].iter_mut().for_each(|n| *n += MOVED[self.quality]);
            counts[9..].iter_mut().for_each(|n| *n -= MOVED[self.quality]);
        }
        let (places, codes) = (frame.sub(4, self.places)?, frame.get(4 + self.places..).unwrap_or(&[]));
        let (first, rest) = (codes.sub(0, DIRECT + GROUPS)?, &codes[DIRECT + GROUPS..]);
        let value = |code: u8| match code as i8 {
            0 => 0.0,
            c => ((c.unsigned_abs() as f32 - 127.0) / 8.0).exp2() * scale.abs() * c.signum() as f32,
        };
        out.iter_mut().zip(&first[..DIRECT]).for_each(|(o, c)| *o = value(*c));
        let (mut bit, mut next) = (0, 0);
        for g in 0..GROUPS {
            let main = value(first[DIRECT + g]);
            for i in 0..counts[g] {
                let v = if i == 0 {
                    main
                } else if self.quality > COARSE {
                    next += 1;
                    value(rest.u8_at(next - 1)?)
                } else {
                    next += 1;
                    let code = rest.u8_at((next - 1) / 2)? >> (4 * ((next - 1) % 2)) & 15;
                    (code as f32 / 7.0 - 1.0) * main
                };
                let two = places[bit / 8] as usize | (*places.get(bit / 8 + 1).unwrap_or(&0) as usize) << 8;
                let place = two >> (bit % 8) & ((1 << BITS[g]) - 1);
                bit += BITS[g];
                if let Some(o) = out.get_mut(STARTS[g] + place) {
                    *o = v;
                }
            }
        }
        Ok(())
    }
}

struct Tables {
    /// Fades the end of a frame into the next one
    window: Vec<f32>,
    /// Factors before and after the transform
    turn: Vec<[f32; 2]>,
    roots: Vec<[f32; 2]>,
}

const HALF: usize = FRAME / 2;

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| {
        // A Kaiser-Bessel window with alpha 4
        let bessel = |x: f64| (1..40).fold((1.0, 1.0), |(sum, t), k| { let t = t * (x / 2.0 / k as f64).powi(2); (sum + t, t) }).0;
        let part = |i: usize| bessel(4.0 * PI * (1.0 - (2.0 * i as f64 / FRAME as f64 - 1.0).powi(2)).sqrt());
        let all: f64 = (0..=FRAME).map(part).sum();
        let mut sum = 0.0;
        let window = (0..FRAME).map(|i| { sum += part(i); (sum / all).sqrt() as f32 }).collect();
        let point = |angle: f64| [angle.cos() as f32, -angle.sin() as f32];
        Tables {
            window,
            turn: (0..HALF).map(|i| point(PI * (i as f64 + 0.125) / FRAME as f64)).collect(),
            roots: (0..HALF / 2).map(|i| point(2.0 * PI * i as f64 / HALF as f64)).collect(),
        }
    })
}

fn times(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] * b[0] - a[1] * b[1], a[0] * b[1] + a[1] * b[0]]
}

/// Discrete cosine transform (type IV) through a complex one of half the size
fn transform(t: &Tables, x: &mut [f32; FRAME]) {
    let mut z = [[0.0; 2]; HALF];
    for i in 0..HALF {
        z[(i as u8).reverse_bits() as usize] = times([x[2 * i], x[FRAME - 1 - 2 * i]], t.turn[i]);
    }
    let mut size = 1;
    while size < HALF {
        for block in z.chunks_exact_mut(2 * size) {
            let (a, b) = block.split_at_mut(size);
            for (i, (a, b)) in a.iter_mut().zip(b).enumerate() {
                let v = times(*b, t.roots[i * (HALF / 2 / size)]);
                *b = [a[0] - v[0], a[1] - v[1]];
                *a = [a[0] + v[0], a[1] + v[1]];
            }
        }
        size *= 2;
    }
    for i in 0..HALF {
        let v = times(z[i], t.turn[i]);
        x[2 * i] = v[0] / FRAME as f32;
        x[FRAME - 1 - 2 * i] = -v[1] / FRAME as f32;
    }
}

/// Decodes one channel. The first frame only prepares the second one.
pub fn decode<'a>(layout: &Layout, frames: impl Iterator<Item = &'a [u8]>) -> Result<Vec<f32>> {
    let t = tables();
    let (mut x, mut end, mut out) = ([0.0; FRAME], [0.0; FRAME], Vec::new());
    for (n, frame) in frames.enumerate() {
        layout.unpack(frame, &mut x)?;
        transform(t, &mut x);
        // The transform gives the middle, the outer parts mirror it.
        if n > 0 {
            let start = |i: usize| if i < HALF { x[HALF + i] } else { -x[FRAME + HALF - 1 - i] };
            out.extend((0..FRAME).map(|i| end[i] + start(i) * t.window[i]));
        }
        for (i, e) in end.iter_mut().enumerate() {
            let v = if i < HALF { -x[HALF - 1 - i] } else { -x[i - HALF] };
            *e = v * t.window[FRAME - 1 - i];
        }
    }
    Ok(out)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A frame with one frequency
    pub fn frame(layout: &Layout, place: usize, code: i8) -> Vec<u8> {
        let mut d = vec![0; layout.size];
        d[..4].copy_from_slice(&1000f32.to_le_bytes());
        d[4 + layout.places + place] = code as u8;
        d
    }

    #[test]
    fn sizes_match_the_documentation() {
        let sizes: Vec<usize> = (-5..=5).map(|m| Layout::new(m).unwrap().size).collect();
        assert_eq!(sizes, [0x60, 0x68, 0x73, 0x7D, 0x8C, 0x9B, 0xAD, 0xC2, 0xD7, 0xED, 0x102]);
        assert!(Layout::new(6).is_err() && Layout::new(-6).is_err() && Layout::new(i32::MAX).is_err());
    }

    #[test]
    fn a_frequency_becomes_a_steady_tone() {
        let l = Layout::new(4).unwrap();
        let f = frame(&l, 10, 127);
        // The phase moves on from frame to frame, so the sign changes.
        let mut other = f.clone();
        other[4 + l.places + 10] = -127i8 as u8;
        let list: Vec<&[u8]> = [&f, &f, &other, &other, &f, &f].iter().map(|f| &f[..]).collect();
        let out = decode(&l, list.into_iter()).unwrap();
        assert_eq!(out.len(), 5 * FRAME);
        let crossings = out.windows(2).filter(|w| w[0] * w[1] < 0.0).count();
        assert!((48..=57).contains(&crossings), "{crossings}");
        assert!(out.iter().all(|v| v.abs() < 4.1) && out.iter().any(|v| *v > 1.5));
    }

    #[test]
    fn the_transform_is_a_cosine_transform() {
        let mut x: [f32; FRAME] = std::array::from_fn(|i| ((i * 37 + 11) % 101) as f32 - 50.0);
        let old = x;
        transform(tables(), &mut x);
        for n in [0, 1, 100, 255, 256, 511] {
            let sum: f64 = old.iter().enumerate().map(|(k, v)| *v as f64 * (PI / FRAME as f64 * (n as f64 + 0.5) * (k as f64 + 0.5)).cos()).sum();
            assert!((sum / FRAME as f64 - x[n] as f64).abs() < 1e-3, "{n}");
        }
        let w = &tables().window;
        assert!((0..FRAME).all(|i| (w[i].powi(2) + w[FRAME - 1 - i].powi(2) - 1.0).abs() < 1e-5));
        assert!((w[64] - 0.039920855).abs() < 1e-6);
    }

    #[test]
    fn places_are_read_from_a_stream_of_bits() {
        for mode in [-5, 0, 1, 5] {
            let l = Layout::new(mode).unwrap();
            let mut d = vec![0xFF; l.size];
            d[..4].copy_from_slice(&(-1f32).to_le_bytes());
            // Every group only uses its last place.
            let mut x = [0.0; FRAME];
            l.unpack(&d, &mut x).unwrap();
            assert_eq!(x.iter().filter(|v| **v != 0.0).count(), 40 + 12, "{mode}");
            assert!(l.unpack(&d[..l.size - 1], &mut x).is_err());
        }
    }
}
