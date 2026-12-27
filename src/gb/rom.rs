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

    /// All places of the pattern
    pub fn find_all(&self, pattern: &[i16]) -> Vec<usize> {
        let mut out = Vec::new();
        let mut from = 0;
        while let Some(at) = self.find(from..self.data.len(), pattern) {
            out.push(at);
            from = at + 1;
        }
        out
    }

    /// Start of the table of pointers in the bank of `target` whose entry
    /// number `index` leads there, and that has `count` valid entries
    pub fn pointers_to(&self, target: usize, index: usize, count: usize) -> Option<usize> {
        let bank = target / BANK;
        let word = ((target % BANK + BANK) as u16).to_le_bytes();
        let area = bank * BANK..(bank + 1) * BANK;
        area.clone().filter(|&i| self.data.get(i..i + 2) == Some(&word)).filter_map(|i| i.checked_sub(2 * index)).find(|&t| {
            t >= area.start && (0..count).all(|i| self.pointer(t + 2 * i).is_some())
        })
    }

    /// Position of entry `i` of a table of pointers into its own bank
    pub fn follow(&self, table: usize, i: usize) -> Option<usize> {
        Some(self.at(table / BANK, self.pointer(table + 2 * i)?))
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

/// Characters of the western versions. Those from 80 on are the same in both
/// generations, except for a few signs.
pub fn character(b: u8, second: bool) -> Option<&'static str> {
    const UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ():;[]abcdefghijklmnopqrstuvwxyz";
    const DIGITS: &str = "0123456789";
    let plain = |s: &'static str, i: u8| s.get(i as usize..i as usize + 1);
    Some(match b {
        0x80..=0xB9 => return plain(UPPER, b - 0x80),
        0xF6..=0xFF => return plain(DIGITS, b - 0xF6),
        0x7F | 0x1F | 0x25 => " ",
        // Points where a name may be broken into two lines
        0x22 | 0x24 if second => " ",
        0x4A => "PKMN",
        0x54 => "POKé",
        0x56 => "……",
        0x5B => "PC",
        0x5C => "TM",
        0x5D => "TRAINER",
        0x5E => "ROCKET",
        0x70 => "‘",
        0x71 => "’",
        0x72 => "“",
        0x73 => "”",
        0x74 => "·",
        0x75 => "…",
        0xBA if !second => "é",
        0xBB if !second => "'d",
        0xBC if !second => "'l",
        0xBD if !second => "'s",
        0xBE if !second => "'t",
        0xBF if !second => "'v",
        0xE4 if !second => "'r",
        0xE5 if !second => "'m",
        0xC0 => "Ä",
        0xC1 => "Ö",
        0xC2 => "Ü",
        0xC3 => "ä",
        0xC4 => "ö",
        0xC5 => "ü",
        0xD0 if second => "'d",
        0xD1 if second => "'l",
        0xD2 if second => "'m",
        0xD3 if second => "'r",
        0xD4 if second => "'s",
        0xD5 if second => "'t",
        0xD6 if second => "'v",
        0xE0 => "'",
        0xE1 => "PK",
        0xE2 => "MN",
        0xE3 => "-",
        0xE6 => "?",
        0xE7 => "!",
        0xE8 | 0xF2 => ".",
        0xE9 => "&",
        0xEA => "é",
        0xEB => "→",
        0xEC => "▷",
        0xED => "▶",
        0xEE => "▼",
        0xEF => "♂",
        0xF0 => "$",
        0xF1 => "×",
        0xF3 => "/",
        0xF4 => ",",
        0xF5 => "♀",
        _ => return None,
    })
}

/// A name up to its end or `limit` characters
pub fn text(d: &[u8], limit: usize) -> String {
    let mut out = String::new();
    for &b in d.iter().take(limit).take_while(|b| **b != 0x50) {
        match b {
            0x4E | 0x4F | 0x22 => out.push(' '),
            b => out += character(b, true).or(character(b, false)).unwrap_or("�"),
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
            inside = c.is_alphabetic() || c == '\'';
            list
        })
        .collect()
}

/// `count` names one after the other
pub fn list(d: &[u8], at: usize, count: usize) -> Vec<String> {
    d.get(at..).unwrap_or(&[]).split(|b| *b == 0x50).take(count).map(|t| text(t, 40)).collect()
}

/// The list that starts like `head` and has the most names without unknown
/// characters, since some games contain a shorter one as well
pub fn best_list(rom: &Rom, head: &[u8], count: usize) -> Vec<String> {
    let head: Vec<i16> = head.iter().map(|b| *b as i16).collect();
    let clean = |l: &Vec<String>| l.iter().take_while(|n| !n.is_empty() && !n.contains('\u{FFFD}')).count();
    rom.find_all(&head).into_iter().map(|at| list(&rom.data, at, count)).max_by_key(clean).unwrap_or_default()
}

/// The same for the lists of the viewer: "MASTER BALL" becomes "Master Ball".
pub fn titles(d: &[u8], at: usize, count: usize) -> Vec<String> {
    list(d, at, count).iter().map(|n| capitalized(n)).collect()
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
        assert_eq!(titles(&[9, 0x80, 0x81, 0x50, 0x82, 0x83, 0x7F, 0x84, 0x85, 0x50], 1, 2), ["Ab", "Cd Ef"]);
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
