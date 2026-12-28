//! Screens, menus and effects: graphics that only the program knows how to
//! use.
//!
//! No table lists them. The program loads tiles, their arrangement and colors
//! next to each other, so what one function refers to belongs together.

use super::code;
use super::gallery::Picture;
use super::labels;
use super::rom::Rom;
use super::source::{Entry, texture};
use super::tiles::{Canvas, Color, Look, are_colors, colors, frames};
use crate::bytes::Bytes;
use crate::scene::Texture;
use anyhow::{Context, Result};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Colors that the program loads: place, number of the first one and amount
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Load {
    pub at: usize,
    pub to: usize,
    pub count: usize,
}

impl Load {
    fn banks(&self) -> std::ops::Range<usize> {
        self.to / 16..(self.to + self.count).div_ceil(16)
    }
}

/// Tiles with a palette and, if known, their arrangement
#[derive(Clone, Debug)]
pub struct Screen {
    pub tiles: usize,
    pub palette: Vec<Load>,
    pub map: Option<usize>,
    /// Tiles per row
    pub width: usize,
    /// Numbers of the first tile and the first group of colors
    pub first: (usize, usize),
    /// 256 colors per tile
    pub deep: bool,
    /// For backgrounds that can turn: one byte per tile, always square
    pub round: bool,
    /// Rows of tiles to draw
    pub rows: usize,
}

impl Screen {
    /// Lowest group of colors that an arrangement uses
    pub fn first_bank(rom: &Rom, map: usize) -> Option<usize> {
        Some(range(&words(&rom.unpack(map).ok()?))?.1.0)
    }

    /// Nine tiles that are not packed
    pub fn draw_frame(&self, rom: &Rom) -> Result<Vec<Texture>> {
        let tiles = rom.data.sub(self.tiles, 9 * 32)?;
        let paint = palette(rom, self.palette.first().context("Farben fehlen")?.at).context("Farben fehlen")?;
        Ok(vec![frames(tiles, (3, 3), 1, &paint).texture("Rahmen", "4 Bit")])
    }

    pub fn draw(&self, rom: &Rom) -> Result<Vec<Texture>> {
        let tiles = rom.load(self.tiles, 32)?;
        // Without known colors, shades of gray
        let mut paint: Vec<Color> = (0..256).map(|i| [(i % 16 * 17) as u8; 3]).map(|[v, ..]| [v, v, v, 255]).collect();
        for l in &self.palette {
            let list = palette(rom, l.at).unwrap_or_default();
            paint.iter_mut().skip(l.to).zip(list.into_iter().take(l.count)).for_each(|(p, c)| *p = c);
        }
        let canvas = match self.map {
            Some(at) => {
                let map = rom.load(at, 2)?;
                if self.round { bytewise(&tiles, &map, &paint) } else { arranged(&tiles, &words(&map), &paint, self) }
            }
            None => {
                let look = Look { deep: self.deep, ..Look::default() };
                let count = tiles.len() / if self.deep { 64 } else { 32 };
                let mut c = Canvas::new(8 * self.width, 8 * count.div_ceil(self.width).max(1));
                for t in 0..count {
                    c.tile(&tiles, t, &paint, look, 8 * (t % self.width), 8 * (t / self.width));
                }
                c
            }
        };
        Ok(vec![canvas.trimmed().texture("Grafik", if self.deep { "8 Bit" } else { "4 Bit" })])
    }
}

fn words(d: &[u8]) -> Vec<u16> {
    d.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect()
}

fn bytewise(tiles: &[u8], map: &[u8], paint: &[Color]) -> Canvas {
    let side = map.len().isqrt();
    let mut c = Canvas::new(8 * side, 8 * side);
    for (i, t) in map.iter().take(side * side).enumerate() {
        c.tile(tiles, *t as usize, paint, Look { deep: true, ..Look::default() }, 8 * (i % side), 8 * (i / side));
    }
    c
}

/// Screens larger than 32x32 tiles consist of several of that size.
fn arranged(tiles: &[u8], map: &[u16], paint: &[Color], s: &Screen) -> Canvas {
    const BLOCK: usize = 32 * 32;
    let blocks = if s.width == 64 { 2 } else { 1 };
    let height = map.len().div_ceil(s.width).min(s.rows);
    let mut c = Canvas::new(8 * s.width, 8 * height);
    for (i, v) in map.iter().enumerate() {
        let (x, y) = match blocks {
            2 => (i / BLOCK % 2 * 32 + i % 32, i / BLOCK / 2 * 32 + i % BLOCK / 32),
            _ => (i % s.width, i / s.width),
        };
        if s.deep {
            let look = Look { deep: true, flip: (v & 0x400 != 0, v & 0x800 != 0), bank: 0 };
            if let Some(t) = (*v as usize & 0x3FF).checked_sub(s.first.0) {
                c.tile(tiles, t, paint, look, 8 * x, 8 * y);
            }
        } else {
            c.entry(tiles, *v, paint, s.first, 8 * x, 8 * y);
        }
    }
    c
}

/// Colors at a place, packed or not. The amount of those that are not packed
/// is unknown; more than needed do no harm.
fn palette(rom: &Rom, at: usize) -> Option<Vec<Color>> {
    if rom.packed(at).is_some()
        && let Ok(d) = rom.unpack(at)
    {
        return are_colors(&d).then(|| colors(&d));
    }
    let d = rom.from(at);
    are_colors(d.get(..32)?).then(|| colors(&d[..d.len().min(512)]))
}

/// Whether unpacked data may be colors that are loaded on their own
fn raw_colors(rom: &Rom, at: usize) -> bool {
    let Ok(d) = rom.data.sub(at, 32) else { return false };
    let words = d.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b));
    let distinct: HashSet<[u8; 2]> = d.as_chunks::<2>().0.iter().copied().collect();
    are_colors(d) && distinct.len() >= 5 && words.into_iter().filter(|w| (0x0800_0000..0x0A00_0000).contains(w) || (0x0200_0000..0x0800_0000).contains(w) && w & 0xFFFF < 0x40).count() < 3
}

/// Number that tells graphics apart in all editions
pub fn mark(parts: &[&[u8]]) -> u32 {
    parts.iter().flat_map(|p| p.iter()).fold(0x811C_9DC5, |h, b| (h ^ *b as u32).wrapping_mul(0x0100_0193))
}

/// Lowest and highest tile and group of colors of an arrangement
type Range = ((usize, usize), (usize, usize));

struct Block {
    data: Vec<u8>,
    is_palette: bool,
    range: Option<Range>,
    /// Highest tile if the data are one byte per tile
    round: Option<usize>,
    /// 256 colors per tile
    deep: bool,
}

impl Block {
    fn new(data: Vec<u8>) -> Self {
        let is_palette = data.len() <= 0x200 && data.len() % 32 == 0 && are_colors(&data);
        Self { is_palette, range: arrangement(&data), round: round(&data), deep: deep(&data), data }
    }
}

fn range(v: &[u16]) -> Option<Range> {
    let (mut tiles, mut banks) = ((usize::MAX, 0), (usize::MAX, 0));
    for e in v.iter().filter(|e| **e & 0x3FF != 0) {
        let (t, b) = (*e as usize & 0x3FF, *e as usize >> 12);
        tiles = (tiles.0.min(t), tiles.1.max(t));
        banks = (banks.0.min(b), banks.1.max(b));
    }
    (tiles.0 != usize::MAX).then_some((tiles, banks))
}

/// Judges whether data are numbers of tiles: these often continue or repeat.
fn arrangement(d: &[u8]) -> Option<Range> {
    if !(0x80..=0x2000).contains(&d.len()) || d.len() % 2 != 0 {
        return None;
    }
    let v = words(d);
    let near = v.windows(2).filter(|w| w[0] & 0xF000 == w[1] & 0xF000 && w[0].abs_diff(w[1]) <= 1).count();
    // Drawings with large areas of one color are like that, too.
    if near * 5 >= v.len() * 2 && !pairs(d, 50) { range(&v) } else { None }
}

/// The same for one byte per tile
fn round(d: &[u8]) -> Option<usize> {
    let near = d.windows(2).filter(|w| w[0].abs_diff(w[1]) <= 1).count();
    let next = d.windows(2).filter(|w| w[0].abs_diff(w[1]) == 1).count();
    let valid = matches!(d.len(), 0x100 | 0x400 | 0x1000) && near * 5 >= d.len() * 2 && next * 40 >= d.len();
    valid.then(|| d.iter().copied().max().unwrap_or(0) as usize)
}

/// Rows of a tile resemble each other. They have 8 bytes for 256 colors and
/// 4 bytes for 16.
fn deep(d: &[u8]) -> bool {
    let same = |lag: usize| (0..d.len().saturating_sub(8)).filter(|i| d[*i] != 0 && d[*i] == d[i + lag]).count();
    d.len() % 64 == 0 && d.len() >= 0x400 && same(8) * 10 > same(4) * 11 && !pairs(d, 35)
}

/// Whether at least this share of the bytes that are not empty holds two equal
/// pixels of 16 colors, as in nearly all drawings
pub fn pairs(d: &[u8], percent: usize) -> bool {
    let used = d.iter().filter(|b| **b != 0);
    let equal = used.clone().filter(|b| *b >> 4 == *b & 15).count();
    equal * 100 >= used.count() * percent
}

/// Whether data look like tiles and not like something else
fn plausible(d: &[u8]) -> bool {
    d.len() % 32 == 0 && (pairs(d, 18) || deep(d) || d.iter().filter(|b| **b == 0).count() * 2 > d.len())
}

/// Tiles per row of an arrangement
fn map_width(d: &[u8]) -> usize {
    match d.len() / 2 {
        0x1000 => 64,
        // Two parts below or next to each other: how well do their edges fit?
        0x800 => {
            let v = words(d);
            let fit = |a: usize, b: usize| (v[a].abs_diff(v[b]) <= 1) as usize;
            let beside: usize = (0..32).map(|y| fit(32 * y + 31, 0x400 + 32 * y)).sum();
            let below: usize = (0..32).map(|x| fit(31 * 32 + x, 0x400 + x)).sum();
            if below > beside { 32 } else { 64 }
        }
        n if n % 32 != 0 && n % 30 == 0 => 30,
        _ => 32,
    }
}

/// Data and colors that a function and those around it use
struct Scene<'a> {
    rom: &'a Rom,
    blocks: &'a HashMap<usize, Block>,
    data: Vec<usize>,
    /// Data of the functions nearby, the nearest first
    near: Vec<usize>,
    loads: Vec<Load>,
    near_loads: Vec<Load>,
    /// Numbers of the first tile that calls give
    offsets: HashMap<usize, usize>,
}

impl Scene<'_> {
    fn is_tiles(&self, at: usize) -> bool {
        self.blocks.get(&at).is_some_and(|b| plausible(&b.data) && !b.is_palette && !self.loads.iter().any(|l| l.at == at))
    }

    fn count(&self, tiles: usize) -> usize {
        self.blocks.get(&tiles).map_or(0, |b| b.data.len() / 32)
    }

    /// Groups of colors that data hold which no call explains
    fn loose(&self, at: usize) -> Option<usize> {
        match self.blocks.get(&at) {
            Some(b) => b.is_palette.then_some(b.data.len() / 32),
            // Their amount is unknown.
            None => {
                let row = |k: usize| self.rom.data.sub(at + 32 * k, 32).is_ok_and(|d| d.iter().skip(1).step_by(2).all(|b| *b < 0x80));
                self.rom.packed(at).is_none().then(|| (0..16).take_while(|k| row(*k)).count())
            }
        }
    }

    /// Tiles that an arrangement refers to
    fn source(&self, map: usize, tiles: (usize, usize)) -> Option<usize> {
        let fits = |a: &usize| {
            *a != map && self.is_tiles(*a) && {
                let count = self.count(*a);
                tiles.1 < count || tiles.1 - tiles.0 < count && tiles.0 > 1
            }
        };
        // Arrangements lie behind their tiles.
        let distance = |a: &usize| if *a < map { map - a } else { 4 * (a - map) };
        // What may be an arrangement itself is only the last resort.
        let closest = |list: &[usize]| list.iter().copied().filter(fits).min_by_key(|a| (self.blocks[a].range.is_some() && self.blocks[a].data.len() >= 0x400, distance(a)));
        closest(&self.data).or_else(|| closest(&self.near))
    }

    /// Colors for the groups `banks` that an arrangement uses
    fn background(&self, tiles: usize, banks: (usize, usize)) -> Vec<Load> {
        let mut out: Vec<Load> = Vec::new();
        let missing = |out: &[Load]| (banks.0..=banks.1).filter(|b| !out.iter().any(|l| l.banks().contains(b))).count();
        for (loads, data) in [(&self.loads, &self.data), (&self.near_loads, &self.near)] {
            // A few colors alone only change those that are there.
            for l in loads.iter().filter(|l| l.to < 256 && l.count >= 8) {
                if missing(&[&out[..], &[*l]].concat()) < missing(&out) {
                    out.push(*l);
                }
            }
            if missing(&out) == 0 {
                return out;
            }
            let fits = |a: &usize| self.loose(*a).is_some_and(|room| room > banks.1 - banks.0) && !loads.iter().any(|l| l.at == *a);
            if let Some(at) = data.iter().copied().filter(fits).min_by_key(|a| a.abs_diff(tiles)) {
                let packed = self.blocks.contains_key(&at);
                let first = if self.loose(at).is_some_and(|room| room > banks.1) && (packed || banks.0 != banks.1) { 0 } else { banks.0 };
                return vec![Load { at, to: 16 * first, count: 256 - 16 * first }];
            }
        }
        out
    }

    /// Groups of colors that tiles with 256 colors use
    fn pixels(&self, tiles: usize) -> (usize, usize) {
        let used = || self.blocks.get(&tiles).into_iter().flat_map(|b| b.data.iter()).filter(|b| **b != 0);
        (used().min().map_or(0, |b| (b >> 4) as usize), used().max().map_or(0, |b| (b >> 4) as usize))
    }

    /// Colors for tiles without an arrangement
    fn plain(&self, tiles: usize) -> Vec<Load> {
        if self.blocks.get(&tiles).is_some_and(|b| b.deep) {
            return self.background(tiles, self.pixels(tiles));
        }
        let closest = |loads: &[Load], data: &[usize]| {
            let loads = loads.iter().map(|l| l.at);
            loads.chain(data.iter().copied().filter(|a| self.loose(*a).is_some())).min_by_key(|a| a.abs_diff(tiles))
        };
        let at = closest(&self.loads, &self.data).or_else(|| closest(&self.near_loads, &self.near));
        at.map(|at| Load { at, to: 0, count: 256 }).into_iter().collect()
    }

    fn arranged(&self, map: usize) -> Option<(usize, Screen)> {
        let block = self.blocks.get(&map)?;
        // Backgrounds that turn have tiles of 256 colors.
        if let Some(highest) = block.round
            && let Some(tiles) = self.data.iter().chain(&self.near).copied().find(|a| *a != map && self.is_tiles(*a) && self.blocks[a].deep && (highest + 1..4 * highest + 2).contains(&(self.count(*a) / 2)))
        {
            return Some((tiles, Screen { tiles, palette: self.background(tiles, self.pixels(tiles)), map: Some(map), width: 0, first: (0, 0), deep: true, round: true, rows: usize::MAX }));
        }
        let (tiles, banks) = block.range?;
        let source = self.source(map, tiles)?;
        let count = self.count(source);
        let first = match self.offsets.get(&source) {
            Some(o) if (*o..o + count).contains(&tiles.1) => *o,
            _ if tiles.1 < count => 0,
            _ => tiles.0,
        };
        // With 256 colors there are half as many tiles.
        let deep = self.blocks[&source].deep && tiles.1 < count / 2;
        let palette = self.background(source, if deep { self.pixels(source) } else { banks });
        Some((source, Screen { tiles: source, palette, map: Some(map), width: map_width(&block.data), first: (first, 0), deep, round: false, rows: usize::MAX }))
    }
}

/// Colors that a call loads: place, first color, number of bytes
fn load(rom: &Rom, call: &[Option<u32>; 4]) -> Option<Load> {
    let (at, to, size) = (rom.place(call[0]?)?, call[1]? as usize, call[2]? as usize);
    let valid = to < 512 && (2..=512).contains(&size) && size % 2 == 0 && at % 2 == 0;
    let colors = rom.packed(at).is_some() || rom.data.sub(at, size).is_ok_and(|d| d.iter().skip(1).step_by(2).all(|b| *b < 0x80));
    (valid && colors).then_some(Load { at, to, count: size / 2 })
}

/// Number of the first tile that a call gives for tiles: either the place in
/// the memory for pictures or the number itself
fn offset(rom: &Rom, call: &[Option<u32>; 4]) -> Option<(usize, usize)> {
    let place = |i: usize| call[i].and_then(|a| rom.place(a)).filter(|a| rom.packed(*a).is_some());
    if let (Some(at), Some(to @ 0x0600_0000..0x0601_8000)) = (place(0), call[1]) {
        return Some((at, (to as usize & 0x3FFF) / 32));
    }
    Some((place(1)?, call[3].filter(|v| *v < 1024)? as usize))
}

/// Screens that are found by the functions loading them. `known` are packed
/// data that belong to something else.
pub fn list(rom: &Rom, known: &HashSet<usize>) -> Vec<Entry> {
    let functions = code::functions(rom, |a| a % 4 == 0 && !known.contains(&a) && (rom.packed(a).is_some() || raw_colors(rom, a)));
    let places: HashSet<usize> = functions.values().flat_map(|f| f.data.iter().copied()).collect();
    let blocks: HashMap<usize, Block> =
        places.into_par_iter().filter_map(|a| Some((a, Block::new(rom.packed(a).and_then(|_| rom.unpack(a).ok())?)))).collect();
    let loads: Vec<(usize, Vec<Load>)> = functions.iter().map(|(s, f)| (*s, f.calls.iter().filter_map(|c| load(rom, c)).collect())).collect();
    let mut out: BTreeMap<usize, (Screen, u32)> = BTreeMap::new();
    let mut maps = HashSet::new();
    for (i, (start, f)) in functions.iter().enumerate() {
        // Colors are often loaded by a neighbour.
        let mut near: Vec<usize> = (i.saturating_sub(4)..(i + 5).min(loads.len())).filter(|k| *k != i && loads[*k].0.abs_diff(*start) < 0x600).collect();
        near.sort_by_key(|k| loads[*k].0.abs_diff(*start));
        let scene = Scene {
            rom,
            blocks: &blocks,
            data: f.data.clone(),
            near: near.iter().flat_map(|k| functions[&loads[*k].0].data.iter().copied()).collect(),
            loads: loads[i].1.clone(),
            near_loads: near.iter().flat_map(|k| loads[*k].1.iter().copied()).collect(),
            offsets: f.calls.iter().filter_map(|c| offset(rom, c)).collect(),
        };
        for at in &f.data {
            if let Some((source, screen)) = scene.arranged(*at) {
                maps.insert(*at);
                out.entry(*at).or_insert_with(|| (screen, mark(&[&blocks[&source].data, &blocks[at].data])));
            }
        }
        for at in f.data.iter().filter(|a| scene.is_tiles(**a)) {
            let d = &blocks[at].data;
            let screen = Screen { tiles: *at, palette: scene.plain(*at), map: None, width: 16, first: (0, 0), deep: blocks[at].deep, round: false, rows: usize::MAX };
            out.entry(*at).or_insert_with(|| (screen, mark(&[d])));
        }
    }
    // Tiles that some screen arranges need no picture of their own.
    let arranged: HashSet<usize> = out.values().filter(|s| s.0.map.is_some()).map(|s| s.0.tiles).collect();
    out.retain(|at, s| s.0.map.is_some() || !(arranged.contains(at) || maps.contains(at)));
    let entry = |(at, (s, mark)): (usize, (Screen, u32))| {
        let (group, name) = match labels::label(mark) {
            Some((g, n)) => (g, n.to_owned()),
            None if s.map.is_some() => ("Weitere Grafiken", format!("Grafik {at:07x}")),
            // Nobody knows in which order these belong.
            None => ("Weitere Kacheln", format!("Kacheln {at:07x}")),
        };
        texture(group, format!("screen/{mark:08x}"), name, Picture::Screen(s))
    };
    let mut seen = HashSet::new();
    out.into_iter().map(entry).filter(|e| seen.insert(e.asset.path.clone())).collect()
}

#[cfg(test)]
mod tests {
    use super::super::rom::tests::cartridge;
    use super::*;

    #[test]
    fn arrangements_differ_from_drawings() {
        // Tiles 3 to 130 with the second group of colors
        let map: Vec<u8> = (3..131u16).flat_map(|t| (t | 0x1000).to_le_bytes()).collect();
        assert_eq!(arrangement(&map), Some(((3, 130), (1, 1))));
        assert_eq!(arrangement(&[0x11; 0x100]), None);
        assert_eq!(arrangement(&map[..10]), None);
        // One byte per tile
        let map: Vec<u8> = (0..0x400).map(|i| (i % 32) as u8).collect();
        assert_eq!((round(&map), round(&[0; 0x400]), round(&map[1..])), (Some(31), None, None));
        assert!(plausible(&[0x22; 64]) && !plausible(&map) && !plausible(&[0x22; 63]));
    }

    #[test]
    fn sizes_of_arrangements() {
        let v = |n: usize| vec![0u8; 2 * n];
        assert_eq!([v(1024), v(640), v(600), v(4096)].map(|m| map_width(&m)), [32, 32, 30, 64]);
        // The right part goes on where the left one ends.
        let beside: Vec<u8> = (0..0x800u16).flat_map(|i| (if i < 0x400 { i % 32 } else { 32 + i % 32 }).to_le_bytes()).collect();
        assert_eq!(map_width(&beside), 64);
    }

    #[test]
    fn screens_are_drawn_with_the_loaded_colors() {
        let mut r = cartridge(&[]);
        r.data[0x220..0x240].fill(0x11);
        r.data[0x302..0x304].copy_from_slice(&[0x1F, 0]);
        r.data[0x320..0x322].copy_from_slice(&[1, 0x50]);
        let map: Vec<u16> = vec![0x5001, 0];
        let palette = vec![Load { at: 0x300, to: 80, count: 16 }];
        let s = Screen { tiles: 0x200, palette, map: Some(0x320), width: 2, first: (0, 0), deep: false, round: false, rows: usize::MAX };
        let mut paint = vec![[9; 4]; 256];
        paint[81] = [255, 0, 0, 255];
        let c = arranged(&r.data[0x200..0x240], &map, &paint, &s);
        assert_eq!((c.width, c.height, c.pixels[0], c.pixels[8]), (16, 8, [255, 0, 0, 255], [0; 4]));
        // Damaged places
        assert!(Screen { tiles: 0x3FF, ..s.clone() }.draw(&r).is_err());
        assert!(Screen { map: Some(0x500), ..s }.draw(&r).is_err());
    }

    #[test]
    fn colors_are_recognized_by_the_call() {
        let r = cartridge(&[]);
        let call = |to, size| [Some(0x0800_0200), Some(to), Some(size), None];
        assert_eq!(load(&r, &call(0x20, 0x20)), Some(Load { at: 0x200, to: 0x20, count: 16 }));
        assert_eq!((load(&r, &call(0x200, 0x20)), load(&r, &call(0, 3)), load(&r, &[None; 4])), (None, None, None));
    }
}
