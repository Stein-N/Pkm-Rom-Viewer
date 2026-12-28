//! Packed pictures of Pokémon and trainers.

use super::rom::{Canvas, Palette};
use anyhow::{Context, Result, bail, ensure};

/// Tiles of a picture, column by column, with its size in tiles
pub struct Pic {
    pub w: usize,
    pub h: usize,
    pub tiles: Vec<u8>,
}

impl Pic {
    pub fn draw(&self, palette: &Palette) -> Canvas {
        let mut c = Canvas::new(8 * self.w, 8 * self.h);
        for (i, t) in self.tiles.chunks_exact(16).take(self.w * self.h).enumerate() {
            c.tile(t, (i / self.h * 8, i % self.h * 8), palette, false, false);
        }
        c
    }
}

struct Bits<'a> {
    d: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> Result<usize> {
        let b = *self.d.get(self.at / 8).context("the picture ends early")?;
        self.at += 1;
        Ok((b >> (7 - (self.at - 1) % 8) & 1) as usize)
    }

    fn number(&mut self, bits: usize) -> Result<usize> {
        (0..bits).try_fold(0, |v, _| Ok(v << 1 | self.bit()?))
    }

    /// One of the two bit planes: runs of empty pairs of bits between others
    fn plane(&mut self, w: usize, h: usize) -> Result<Vec<u8>> {
        let (rows, count) = (8 * h, w * 8 * h * 4);
        let mut pairs = Vec::with_capacity(count);
        let mut empty = self.bit()? == 0;
        while pairs.len() < count {
            if empty {
                let mut bits = 1;
                while self.bit()? == 1 {
                    bits += 1;
                    ensure!(bits < 16, "the picture is damaged");
                }
                let run = (1 << bits) - 1 + self.number(bits)?;
                pairs.resize((pairs.len() + run).min(count), 0);
            } else {
                loop {
                    let p = self.number(2)? as u8;
                    if p == 0 {
                        break;
                    }
                    pairs.push(p);
                    if pairs.len() == count {
                        break;
                    }
                }
            }
            empty = !empty;
        }
        // The pairs run down columns that are two pixels wide.
        let mut out = vec![0; w * rows];
        for (i, p) in pairs.into_iter().enumerate() {
            let (column, y) = (i / rows, i % rows);
            out[column / 4 * rows + y] |= p << (6 - 2 * (column % 4));
        }
        Ok(out)
    }
}

/// Bits say where a row changes its value.
fn integrate(plane: &mut [u8], h: usize) {
    let rows = 8 * h;
    for y in 0..rows {
        let mut last = 0;
        for b in plane.iter_mut().skip(y).step_by(rows) {
            let mut out = 0;
            for i in (0..8).rev() {
                last ^= *b >> i & 1;
                out |= last << i;
            }
            *b = out;
        }
    }
}

/// Pictures of the first generation
pub fn first(d: &[u8]) -> Result<Pic> {
    let mut b = Bits { d, at: 0 };
    let (w, h) = (b.number(4)?, b.number(4)?);
    ensure!((1..=15).contains(&w) && (1..=15).contains(&h), "no picture");
    let second_first = b.bit()? == 1;
    let mut one = b.plane(w, h)?;
    let mode = if b.bit()? == 0 { 1 } else { 2 + b.bit()? };
    let mut two = b.plane(w, h)?;
    integrate(&mut one, h);
    if mode != 2 {
        integrate(&mut two, h);
    }
    if mode != 1 {
        two.iter_mut().zip(&one).for_each(|(t, o)| *t ^= o);
    }
    let (low, high) = if second_first { (two, one) } else { (one, two) };
    Ok(Pic { w, h, tiles: low.into_iter().zip(high).flat_map(|(l, h)| [l, h]).collect() })
}

/// Unpacks the general format of the second generation.
pub fn unpack(d: &[u8]) -> Result<Vec<u8>> {
    let mut out: Vec<u8> = Vec::new();
    let mut p = 0;
    let get = |p: &mut usize| -> Result<usize> {
        *p += 1;
        d.get(*p - 1).map(|b| *b as usize).context("the data ends early")
    };
    loop {
        let head = get(&mut p)?;
        if head == 0xFF {
            return Ok(out);
        }
        let (kind, n) = match head >> 5 {
            7 => (head >> 2 & 7, ((head & 3) << 8 | get(&mut p)?) + 1),
            k => (k, (head & 31) + 1),
        };
        match kind {
            0 => {
                out.extend(d.get(p..p + n).context("the data ends early")?);
                p += n;
            }
            1 => {
                let v = get(&mut p)? as u8;
                out.resize(out.len() + n, v);
            }
            2 => {
                let pair = [get(&mut p)? as u8, get(&mut p)? as u8];
                out.extend((0..n).map(|i| pair[i % 2]));
            }
            3 => out.resize(out.len() + n, 0),
            4..=6 => {
                let a = get(&mut p)?;
                // Counted from the start, or back from the end
                let from = if a & 0x80 != 0 { out.len().checked_sub((a & 0x7F) + 1) } else { Some(a << 8 | get(&mut p)?) };
                let from = from.context("the data is damaged")?;
                for i in 0..n {
                    let at = if kind == 6 { from.checked_sub(i) } else { Some(from + i) };
                    let v = *at.and_then(|a| out.get(a)).context("the data is damaged")?;
                    out.push(if kind == 5 { v.reverse_bits() } else { v });
                }
            }
            _ => bail!("the data is damaged"),
        }
        ensure!(out.len() < 1 << 16, "the data is damaged");
    }
}

/// Pictures of the second generation, all square
pub fn second(d: &[u8], side: usize) -> Result<Pic> {
    let tiles = unpack(d)?;
    ensure!(tiles.len() >= side * side * 16, "the picture is too small");
    Ok(Pic { w: side, h: side, tiles })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(bits: &str) -> Vec<u8> {
        let bits: Vec<u8> = bits.bytes().filter(|b| *b != b' ').map(|b| b - b'0').collect();
        bits.chunks(8).map(|c| c.iter().enumerate().fold(0, |v, (i, b)| v | b << (7 - i))).collect()
    }

    #[test]
    fn a_picture_of_one_tile() {
        // Size 1 x 1. First plane: the first row has a change at its first
        // pixel, the rest is 31 empty pairs. Second plane: 32 empty pairs.
        // 31 = 2^5 - 1 + 0, 32 = 2^5 - 1 + 1
        let d = pack("0001 0001 0 1 10 00 11110 00000 0 0 11110 00001");
        let p = first(&d).unwrap();
        assert_eq!((p.w, p.h, p.tiles.len()), (1, 1, 16));
        assert_eq!(p.tiles[..4], [0xFF, 0, 0, 0]);
        assert!(first(&d[..2]).is_err());
    }

    #[test]
    fn all_ways_of_packing() {
        // "ab", 3 x "c", "deded", 2 zeros, 2 from the start, 3 backwards from the end
        let d = [1, b'a', b'b', 0x22, b'c', 0x44, b'd', b'e', 0x61, 0x81, 0, 0, 0xC2, 0x82, 0xFF];
        assert_eq!(unpack(&d).unwrap(), b"abcccdeded\0\0abdeb".iter().copied().take(12).chain(*b"ab").chain([0, 0, b'd']).collect::<Vec<_>>());
        assert!(unpack(&[0x81, 0xFF]).is_err() && unpack(&[5, 1]).is_err());
    }
}
