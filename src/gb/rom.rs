//! Banks, texts and pictures made of tiles.

use crate::bytes::Bytes;
use crate::scene::Texture;
use anyhow::{Result, ensure};
use std::path::Path;

pub const BANK: usize = 0x4000;

pub struct Rom {
    pub data: Vec<u8>,
    pub title: String,
    /// Gold, Silver and Crystal
    pub second: bool,
}

/// Four colors, the first one being the background
pub type Palette = [[u8; 3]; 4];

pub const GRAY: Palette = [[255; 3], [170; 3], [85; 3], [0; 3]];

/// Stands for any byte in a pattern
pub const ANY: i16 = -1;

impl Rom {
    pub fn open(path: &Path) -> Result<Self> {
        Self::new(std::fs::read(path)?)
    }

    pub fn new(data: Vec<u8>) -> Result<Self> {
        ensure!(data.len() >= 2 * BANK && data.len() <= 512 * BANK, "Keine Game-Boy-ROM");
        let title: String = data[0x134..0x143].iter().map_while(|&b| (b.is_ascii_graphic() || b == b' ').then_some(b as char)).collect();
        let second = ["POKEMON_GLD", "POKEMON_SLV", "PM_CRYSTAL"].iter().any(|t| title.starts_with(t));
        Ok(Self { data, title, second })
    }

    /// Position of an address of the console while `bank` is switched on
    pub fn at(&self, bank: usize, address: usize) -> usize {
        if address < BANK { address } else { bank * BANK + address % BANK }
    }

    pub fn pointer(&self, at: usize) -> Option<usize> {
        self.data.u16_at(at).ok().map(usize::from).filter(|p| (BANK..2 * BANK).contains(p))
    }

    pub fn byte(&self, at: usize) -> Option<u8> {
        self.data.get(at).copied()
    }

    /// First place in the given range with this pattern
    pub fn find(&self, range: std::ops::Range<usize>, pattern: &[i16]) -> Option<usize> {
        let end = range.end.min(self.data.len());
        let area = self.data.get(range.start..end)?;
        area.windows(pattern.len()).position(|w| w.iter().zip(pattern).all(|(b, p)| *p == ANY || *b as i16 == *p)).map(|i| range.start + i)
    }

    pub fn find_bytes(&self, pattern: &[u8]) -> Option<usize> {
        self.data.windows(pattern.len()).position(|w| w == pattern)
    }

    /// Start and length of the first table with at least `least` valid entries
    pub fn table(&self, stride: usize, least: usize, valid: impl Fn(&[u8]) -> bool) -> Option<(usize, usize)> {
        (0..self.data.len()).find_map(|start| {
            let count = self.data[start..].chunks_exact(stride).take_while(|e| valid(e)).count();
            (count >= least).then_some((start, count))
        })
    }

    /// Colors with five bits each
    pub fn colors(&self, at: usize, count: usize) -> Option<Vec<[u8; 3]>> {
        (0..count)
            .map(|i| {
                let c = self.data.u16_at(at + 2 * i).ok()?;
                Some([c & 31, c >> 5 & 31, c >> 10 & 31].map(|v| (v << 3 | v >> 2) as u8))
            })
            .collect()
    }
}

/// Text of the western versions up to its end or `limit` characters
pub fn text(d: &[u8], limit: usize) -> String {
    let mut out = String::new();
    for &b in d.iter().take(limit) {
        match b {
            0x50 | 0x53 => break,
            0x80..=0x99 => out.push((b'A' + b - 0x80) as char),
            0xA0..=0xB9 => out.push((b'a' + b - 0xA0) as char),
            0xF6..=0xFF => out.push((b'0' + b - 0xF6) as char),
            0x7F | 0x1F | 0x22 | 0x25 | 0x4E | 0x4F => out.push(' '),
            0x54 => out.push_str("Poké"),
            0xBA | 0xEA => out.push('é'),
            0xC0..=0xC6 => out.push(['Ä', 'Ö', 'Ü', 'ä', 'ö', 'ü', 'ß'][b as usize - 0xC0]),
            0xE0 => out.push('’'),
            0xE1 => out.push_str("PK"),
            0xE2 => out.push_str("MN"),
            0xE3 => out.push('-'),
            0xE6 => out.push('?'),
            0xE7 => out.push('!'),
            0xE8 | 0xF2 => out.push('.'),
            0xE9 => out.push('&'),
            0xEF => out.push('♂'),
            0xF5 => out.push('♀'),
            0xF4 => out.push(','),
            0xF3 => out.push('/'),
            _ => out.push('\u{FFFD}'),
        }
    }
    out.trim().to_owned()
}

/// "MASTER BALL" -> "Master Ball"
pub fn capitalized(s: &str) -> String {
    let mut inside = false;
    s.chars()
        .flat_map(|c| {
            let list: Vec<char> = if inside { c.to_lowercase().collect() } else { vec![c] };
            inside = c.is_alphabetic() || c == '’';
            list
        })
        .collect()
}

/// `count` texts one after the other
pub fn list(d: &[u8], at: usize, count: usize) -> Vec<String> {
    let texts = d.get(at..).unwrap_or(&[]).split(|b| *b == 0x50);
    texts.take(count).map(|t| capitalized(&text(t, 40))).collect()
}

/// A picture under construction
pub struct Canvas {
    pub w: usize,
    pub h: usize,
    rgba: Vec<u8>,
}

impl Canvas {
    pub fn new(w: usize, h: usize) -> Self {
        Self { w, h, rgba: vec![0; w * h * 4] }
    }

    /// Draws a tile of 8 x 8 pixels with two bits each. `clear` leaves out color 0.
    pub fn tile(&mut self, tile: &[u8], at: (usize, usize), palette: &Palette, clear: bool, mirror: bool) {
        for (y, row) in tile.chunks_exact(2).take(8).enumerate() {
            for x in 0..8 {
                let bit = if mirror { x } else { 7 - x };
                let v = (row[0] >> bit & 1 | (row[1] >> bit & 1) << 1) as usize;
                let (px, py) = (at.0 + x, at.1 + y);
                if (clear && v == 0) || px >= self.w || py >= self.h {
                    continue;
                }
                let [r, g, b] = palette[v];
                self.rgba[4 * (py * self.w + px)..][..4].copy_from_slice(&[r, g, b, 255]);
            }
        }
    }

    /// Copies a finished picture without transparency.
    pub fn paste(&mut self, other: &Canvas, x: usize, y: usize) {
        for row in 0..other.h.min(self.h.saturating_sub(y)) {
            let n = other.w.min(self.w.saturating_sub(x)) * 4;
            let to = 4 * ((y + row) * self.w + x);
            self.rgba[to..to + n].copy_from_slice(&other.rgba[4 * row * other.w..][..n]);
        }
    }

    pub fn finish(self, name: &str) -> Texture {
        Texture { name: name.into(), width: self.w as u32, height: self.h as u32, rgba: self.rgba, format: "4 Farben".into() }
    }
}

/// The background around a figure becomes transparent, white parts inside of
/// it stay. All four colors of a picture are visible on the console.
pub fn cut_out(t: &mut Texture, background: [u8; 3]) {
    let (w, h) = (t.width as usize, t.height as usize);
    let mut open: Vec<usize> = (0..w * h).filter(|i| i % w == 0 || i % w == w - 1 || i / w == 0 || i / w == h - 1).collect();
    while let Some(i) = open.pop() {
        let p = &mut t.rgba[4 * i..4 * i + 4];
        if p[3] == 0 || p[..3] != background {
            continue;
        }
        p.fill(0);
        let (x, y) = (i % w, i / w);
        open.extend([(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)].into_iter().flatten());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_and_lists() {
        assert_eq!(text(&[0x8F, 0x88, 0x8A, 0x7F, 0xF7, 0x50, 0x80], 9), "PIK 1");
        assert_eq!(list(&[9, 0x80, 0x81, 0x50, 0x82, 0x83, 0x7F, 0x84, 0x85, 0x50], 1, 2), ["Ab", "Cd Ef"]);
    }

    #[test]
    fn tables_and_patterns_are_found() {
        let mut d = vec![0; 2 * BANK];
        d[100..106].copy_from_slice(&[1, 9, 1, 8, 1, 7]);
        let r = Rom::new(d).unwrap();
        assert_eq!(r.table(2, 3, |e| e[0] == 1 && e[1] > 5), Some((100, 3)));
        assert_eq!(r.find(0..BANK, &[1, ANY, 1, 7]), Some(102));
        assert!(Rom::new(vec![0; 100]).is_err());
    }

    #[test]
    fn only_the_outer_background_is_cut_out() {
        let mut c = Canvas::new(8, 8);
        // A frame of color 3 with color 0 inside and outside
        let tile = [0u8, 0, 0x7E, 0x7E, 0x42, 0x42, 0x42, 0x42, 0x42, 0x42, 0x42, 0x42, 0x7E, 0x7E, 0, 0];
        c.tile(&tile, (0, 0), &GRAY, false, false);
        let mut t = c.finish("t");
        cut_out(&mut t, [255; 3]);
        let alpha = |x: usize, y: usize| t.rgba[4 * (y * 8 + x) + 3];
        assert_eq!([alpha(0, 0), alpha(1, 1), alpha(3, 3)], [0, 255, 255]);
    }
}
