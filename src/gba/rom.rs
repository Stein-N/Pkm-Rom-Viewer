//! Reads a cartridge image and finds tables in it.
//!
//! The cartridge has no file system: the program refers to everything by
//! address. Tables are therefore recognized by their contents, which works for
//! all languages and revisions.

use crate::bytes::Bytes;
use crate::nds::rom::decompress;
use anyhow::{Context, Result, bail};
use std::borrow::Cow;
use std::path::Path;

/// Address of the cartridge in the memory of the console
const BASE: u32 = 0x0800_0000;
/// Largest cartridge the console can address
const LARGEST: u64 = 32 << 20;

pub struct Rom {
    pub data: Vec<u8>,
    /// "POKEMON EMER"
    pub title: String,
    /// "BPEE"
    pub code: String,
}

/// An entry that names its data by a number: address, size and number of a
/// graphic, or address and number of a palette
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tagged {
    pub at: usize,
    pub size: usize,
    pub tag: u16,
}

impl Rom {
    pub fn open(path: &Path) -> Result<Self> {
        if std::fs::metadata(path)?.len() > LARGEST {
            bail!("Die Datei ist zu groß für ein Modul des Game Boy Advance.");
        }
        Self::new(std::fs::read(path)?)
    }

    pub fn new(data: Vec<u8>) -> Result<Self> {
        if data.len() < 0x200 || data[0xB2] != 0x96 {
            bail!("Das ist kein Modul des Game Boy Advance.");
        }
        let (title, code) = (data.fixed_str(0xA0, 12)?, data.fixed_str(0xAC, 4)?);
        Ok(Self { data, title, code })
    }

    /// Word number `i` of the cartridge
    pub fn word(&self, i: usize) -> u32 {
        self.data.get(4 * i..4 * i + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    pub fn words(&self) -> usize {
        self.data.len() / 4
    }

    /// Place in the cartridge that an address refers to
    pub fn place(&self, address: u32) -> Option<usize> {
        let at = address.checked_sub(BASE)? as usize;
        (at < self.data.len()).then_some(at)
    }
    /// Like [`Self::place`], for data that has to start at a full word
    pub fn aligned(&self, address: u32) -> Option<usize> {
        self.place(address).filter(|a| a % 4 == 0)
    }
    /// Follows the address stored at `at`.
    pub fn follow(&self, at: usize) -> Result<usize> {
        let a = self.data.u32_at(at)?;
        self.place(a).with_context(|| format!("{a:#010x} at {at:#x} is no address"))
    }
    pub fn from(&self, at: usize) -> &[u8] {
        self.data.get(at..).unwrap_or(&[])
    }

    /// Length after unpacking, if there may be packed data
    pub fn packed(&self, at: usize) -> Option<usize> {
        let head = self.data.get(at..at + 5)?;
        let size = u32::from_le_bytes([head[1], head[2], head[3], 0]) as usize;
        // The first block cannot repeat anything yet.
        (at % 4 == 0 && head[0] == 0x10 && head[4] & 0x80 == 0 && (0x10..=0x20000).contains(&size)).then_some(size)
    }

    pub fn unpack(&self, at: usize) -> Result<Vec<u8>> {
        if self.packed(at).is_some()
            && let Cow::Owned(d) = decompress(self.from(at))
        {
            return Ok(d);
        }
        bail!("no packed data at {at:#x}")
    }

    /// Data that may or may not be packed
    pub fn load(&self, at: usize, size: usize) -> Result<Vec<u8>> {
        match self.packed(at).filter(|n| *n >= size) {
            Some(_) => self.unpack(at),
            None => Ok(self.data.sub(at, size)?.to_vec()),
        }
    }

    /// All tables with at least `least` entries of `stride` words that pass
    /// `test`, given the word number of the entry and its place in the table.
    pub fn tables(&self, stride: usize, least: usize, test: impl Fn(usize, usize) -> bool) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        // End of the last table for each of the ways to divide the words
        let mut ends = vec![0; stride];
        // The header is no data.
        for i in 0x30..self.words() {
            if i < ends[i % stride] || !test(i, 0) {
                continue;
            }
            let count = 1 + (1..).take_while(|&k| i + (k + 1) * stride <= self.words() && test(i + k * stride, k)).count();
            ends[i % stride] = i + count * stride;
            if count >= least {
                out.push((4 * i, count));
            }
        }
        out
    }

    /// Graphics with consecutive numbers from `first` on
    pub fn sheets(&self, first: u16, least: usize) -> Vec<(usize, usize)> {
        self.tables(2, least, |i, k| {
            let v = self.word(i + 1);
            v >> 16 == first as u32 + k as u32 && v & 0xFFFF != 0 && v & 31 == 0 && self.aligned(self.word(i)).is_some()
        })
    }
    /// Palettes with consecutive numbers from `first` on
    pub fn palettes(&self, first: u16, least: usize) -> Vec<(usize, usize)> {
        self.tables(2, least, |i, k| self.word(i + 1) == first as u32 + k as u32 && self.aligned(self.word(i)).is_some())
    }

    /// Entry `k` of a table of graphics
    pub fn sheet(&self, table: usize, k: usize) -> Result<Tagged> {
        let v = self.data.u32_at(table + 8 * k + 4)?;
        Ok(Tagged { at: self.follow(table + 8 * k)?, size: (v & 0xFFFF) as usize, tag: (v >> 16) as u16 })
    }
    /// Entry `k` of a table of palettes
    pub fn palette(&self, table: usize, k: usize) -> Result<Tagged> {
        Ok(Tagged { at: self.follow(table + 8 * k)?, size: 32, tag: self.data.u16_at(table + 8 * k + 4)? })
    }

    pub fn u16s(&self, at: usize, count: usize) -> Result<Vec<u16>> {
        Ok(self.data.sub(at, 2 * count)?.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect())
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A cartridge with the given words from 0x100 on
    pub fn cartridge(words: &[u32]) -> Rom {
        let mut d = vec![0; 0x100];
        d[0xA0..0xB0].copy_from_slice(b"POKEMON TESTBPEE");
        d[0xB2] = 0x96;
        d.extend(words.iter().flat_map(|w| w.to_le_bytes()));
        d.resize(d.len().max(0x400), 0);
        Rom::new(d).unwrap()
    }

    #[test]
    fn cartridges_are_checked() {
        let r = cartridge(&[]);
        assert_eq!((r.title.as_str(), r.code.as_str()), ("POKEMON TEST", "BPEE"));
        assert!(Rom::new(vec![0; 0x400]).is_err() && Rom::new(Vec::new()).is_err());
        assert_eq!((r.place(0x0800_0004), r.place(0x0900_0000), r.place(5)), (Some(4), None, None));
        assert!(r.follow(0x3FE).is_err());
    }

    #[test]
    fn tables_are_found_by_their_contents() {
        let p = 0x0800_0200;
        // Graphics 7, 8 and 9, then palettes 1 and 2
        let r = cartridge(&[5, p, 7 << 16 | 0x40, p, 8 << 16 | 0x40, p, 9 << 16 | 0x20, 0, p, 1, p, 2, 0]);
        assert_eq!(r.sheets(7, 3), [(0x104, 3)]);
        assert!(r.sheets(7, 4).is_empty() && r.sheets(8, 3).is_empty());
        assert_eq!(r.palettes(1, 2), [(0x120, 2)]);
        assert_eq!(r.sheet(0x104, 2).unwrap(), Tagged { at: 0x200, size: 0x20, tag: 9 });
        assert_eq!(r.palette(0x120, 1).unwrap().tag, 2);
        assert!(r.palette(0x120, 2).is_err());
    }

    #[test]
    fn packed_data_is_recognized() {
        // 16 bytes: two literals, then a repetition
        let r = cartridge(&[0x0000_1010, 0x02_01_20_00 & 0xFFFF_FF00 | 0x20, 0xB0_01_02_01, 0]);
        assert_eq!(r.packed(0x100), Some(16));
        assert_eq!((r.packed(0x104), r.packed(0x10_0000)), (None, None));
        assert!(r.unpack(0x104).is_err());
    }
}
