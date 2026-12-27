//! Nitro 2D graphics: tiles (NCGR), palettes (NCLR), screens made of tiles
//! (NSCR) and sprites made of tiles (NCER).
//!
//! Archives do not say which of these files belong together, so `Bundle`
//! works it out from what fits.

use crate::bytes::Bytes;
use crate::scene::Texture;
use anyhow::{Result, bail};
use std::collections::{BTreeMap, HashSet};

pub type Palette = Vec<[u8; 3]>;

pub fn palette(d: &[u8]) -> Result<Palette> {
    if !d.magic(b"RLCN") {
        bail!("not an NCLR palette");
    }
    let (size, ofs) = (d.u32_at(0x20)? as usize, d.u32_at(0x24)? as usize);
    let at = 0x18 + ofs;
    let size = size.min(d.len().saturating_sub(at));
    (0..size / 2)
        .map(|i| {
            let c = d.u16_at(at + 2 * i)?;
            Ok([c & 31, c >> 5 & 31, c >> 10 & 31].map(|v| (v << 3 | v >> 2) as u8))
        })
        .collect()
}

/// Color `v` of palette bank `bank`, a shade of gray if there is no palette.
fn color(palette: &[[u8; 3]], bank: usize, v: usize, deep: bool) -> [u8; 3] {
    let i = if deep { 256 * bank + v } else { 16 * bank + v };
    palette.get(i).copied().unwrap_or([if deep { v as u8 } else { v as u8 * 17 }; 3])
}

/// Restores the pictures of Pokémon and trainers of the fourth generation.
/// Diamond and Pearl start with the last value, later games with the first.
pub fn unscramble(d: &mut [u8]) -> Result<()> {
    let at = 0x18 + d.u32_at(0x2C)? as usize;
    let size = (d.u32_at(0x28)? as usize).min(d.len().saturating_sub(at)) & !1;
    let words: Vec<u16> = d.sub(at, size)?.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
    let solve = |list: &mut dyn Iterator<Item = &u16>| -> Vec<u16> {
        let mut key = None;
        list.map(|w| {
            let k: u32 = key.unwrap_or(*w as u32);
            key = Some(k.wrapping_mul(0x41C6_4E6D).wrapping_add(0x6073));
            w ^ k as u16
        })
        .collect()
    };
    let first = solve(&mut words.iter());
    let mut last = solve(&mut words.iter().rev());
    last.reverse();
    // The right one is mostly empty.
    let empty = |l: &[u16]| l.iter().filter(|w| **w == 0).count();
    let best = if empty(&first) >= empty(&last) { first } else { last };
    d[at..at + size].copy_from_slice(&best.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>());
    Ok(())
}

/// The graphics of an NCGR.
pub struct Tiles {
    /// Color numbers of one pixel each, 64 per tile
    pixels: Vec<u8>,
    /// Size in tiles, unless this is a loose set of tiles
    size: Option<(usize, usize)>,
    /// 256 instead of 16 colors
    pub deep: bool,
    /// Stored as one picture instead of tile by tile
    linear: bool,
    /// Loose sets are meant for sprites, the others for screens.
    pub loose: bool,
}

impl Tiles {
    pub fn parse(d: &[u8]) -> Result<Self> {
        if !d.magic(b"RGCN") {
            bail!("not an NCGR image");
        }
        let (h, w) = (d.u16_at(0x18)? as usize, d.u16_at(0x1A)? as usize);
        let deep = d.u32_at(0x1C)? == 4;
        let linear = d.u32_at(0x24)? & 0xFF != 0;
        let at = 0x18 + d.u32_at(0x2C)? as usize;
        let size = (d.u32_at(0x28)? as usize).min(d.len().saturating_sub(at));
        let data = d.sub(at, size)?;
        let pixels: Vec<u8> = if deep { data.to_vec() } else { data.iter().flat_map(|b| [b & 15, b >> 4]).collect() };
        let tiles = pixels.len() / 64;
        if tiles == 0 {
            bail!("empty image");
        }
        let loose = w == 0xFFFF || h == 0xFFFF;
        let size = (!loose && w * h > 0 && w * h <= tiles).then_some((w, h));
        Ok(Self { pixels, size, deep, linear, loose })
    }

    pub fn count(&self) -> usize {
        self.pixels.len() / 64
    }

    fn at(&self, tile: usize, x: usize, y: usize) -> u8 {
        let i = match self.size {
            Some((w, _)) if self.linear => (tile / w * 8 + y) * w * 8 + tile % w * 8 + x,
            _ => tile * 64 + y * 8 + x,
        };
        self.pixels.get(i).copied().unwrap_or(0)
    }

    fn blank(&self, tile: usize) -> bool {
        (0..64).all(|i| self.at(tile, i % 8, i / 8) == 0)
    }

    /// Where every tile goes if nothing says how they are arranged.
    fn arrangement(&self, layout: Layout) -> (usize, usize, Vec<(usize, usize)>) {
        let n = self.count();
        match (layout, self.size) {
            (Layout::Label, _) => (4, n.div_ceil(4), (0..n).map(|i| (i % 4, i / 4)).collect()),
            (Layout::Sprite, Some((w, h))) if !self.linear => {
                (w, h, (0..w * h).map(|i| object_tile(i, w, h)).collect())
            }
            (_, Some((w, h))) => (w, h, (0..w * h).map(|i| (i % w, i / w)).collect()),
            // Small loose sets hold one or two square pictures.
            _ if [4, 8, 16, 32, 64].contains(&n) => {
                let side = if n >= 64 { 8 } else if n >= 16 { 4 } else { 2 };
                let each = side * side;
                (n / side, side, (0..n).map(|i| (i / each * side + i % side, i % each / side)).collect())
            }
            _ => {
                let w = [32, 16, 8, 4, 2, 1].into_iter().find(|w| n.is_multiple_of(*w) && n / w >= w / 2).unwrap_or(1);
                (w, n.div_ceil(w), (0..n).map(|i| (i % w, i / w)).collect())
            }
        }
    }

    /// Draws all tiles; color 0 is transparent. `banks` names the part of the
    /// palette each tile uses.
    pub fn sheet(&self, palette: &[[u8; 3]], banks: &[u8], layout: Layout, name: &str) -> Texture {
        let (w, h, places) = self.arrangement(layout);
        let mut canvas = Canvas::new(w * 8, h * 8);
        for (tile, (x, y)) in places.into_iter().enumerate() {
            let bank = banks.get(tile).copied().unwrap_or(0) as usize;
            canvas.tile(self, palette, tile, bank, [false; 2], (x as i32 * 8, y as i32 * 8));
        }
        canvas.finish(name, self.format())
    }

    fn format(&self) -> &'static str {
        if self.deep { "256 Farben" } else { "16 Farben" }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Layout {
    Rows,
    /// Pictures of battle sprites consist of hardware objects.
    Sprite,
    /// A single object of 32x16 pixels
    Label,
    /// One picture whose data the older games scramble
    Scrambled,
}

/// Position of a tile in a sprite whose tiles are stored object by object: a
/// square of 64 pixels, then what remains to the right, below and in the
/// corner.
fn object_tile(i: usize, w: usize, h: usize) -> (usize, usize) {
    if w <= 8 || h <= 8 {
        return (i % w, i / w);
    }
    let (right, below) = (w - 8, h - 8);
    let (a, b, c) = (64, 64 + 8 * right, 64 + 8 * right + 8 * below);
    // Hardware objects are at most twice as wide as high.
    let wide = (2 * below).min(8);
    let part = wide * below;
    match i {
        _ if i < a => (i % 8, i / 8),
        _ if i < b => (8 + (i - a) % right, (i - a) / right),
        _ if i < c => ((i - b) / part * wide + (i - b) % wide, 8 + (i - b) % part / wide),
        _ => (8 + (i - c) % right, 8 + (i - c) / right),
    }
}

struct Canvas {
    w: usize,
    h: usize,
    rgba: Vec<u8>,
}

impl Canvas {
    fn new(w: usize, h: usize) -> Self {
        Self { w, h, rgba: vec![0; w * h * 4] }
    }

    fn tile(&mut self, t: &Tiles, palette: &[[u8; 3]], tile: usize, bank: usize, flip: [bool; 2], at: (i32, i32)) {
        for i in 0..64 {
            let (x, y) = (i % 8, i / 8);
            let v = t.at(tile, if flip[0] { 7 - x } else { x }, if flip[1] { 7 - y } else { y });
            let (px, py) = (at.0 + x as i32, at.1 + y as i32);
            if v == 0 || px < 0 || py < 0 || px as usize >= self.w || py as usize >= self.h {
                continue;
            }
            let c = color(palette, bank, v as usize, t.deep);
            self.rgba[4 * (py as usize * self.w + px as usize)..][..4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }

    fn finish(self, name: &str, format: &str) -> Texture {
        Texture { name: name.into(), width: self.w as u32, height: self.h as u32, rgba: self.rgba, format: format.into() }
    }
}

/// A use of a tile in a screen or a sprite.
#[derive(Clone, Copy)]
struct Use {
    tile: usize,
    bank: u8,
    flip: [bool; 2],
}

/// Tiles arranged to a picture of the size of a screen or more.
pub struct Screen {
    w: usize,
    h: usize,
    deep: bool,
    map: Vec<Use>,
}

impl Screen {
    pub fn parse(d: &[u8]) -> Result<Self> {
        if !d.magic(b"RCSN") {
            bail!("not an NSCR screen");
        }
        let (w, h) = (d.u16_at(0x18)? as usize / 8, d.u16_at(0x1A)? as usize / 8);
        // Kind of colors, then whether the screen can be rotated
        let (colors, kind) = (d.u16_at(0x1C)?, d.u16_at(0x1E)?);
        if w * h == 0 || w * h > 128 * 128 {
            bail!("implausible screen size");
        }
        let data = d.sub(0x24, (d.u32_at(0x20)? as usize).min(d.len().saturating_sub(0x24)))?;
        // Rotatable screens may use one byte per tile and have no flipping.
        let bytes = data.len() / (w * h);
        let read = |i: usize| -> Use {
            if bytes < 2 {
                return Use { tile: data.get(i).copied().unwrap_or(0) as usize, bank: 0, flip: [false; 2] };
            }
            let v = data.u16_at(2 * i).unwrap_or(0) as usize;
            Use { tile: v & 0x3FF, bank: (v >> 12) as u8, flip: [v & 0x400 != 0, v & 0x800 != 0] }
        };
        let mut map = vec![Use { tile: 0, bank: 0, flip: [false; 2] }; w * h];
        // Larger ordinary screens are stored in parts of 32x32 tiles.
        let split = kind == 0 && bytes >= 2 && (w > 32 || h > 32) && w % 32 == 0 && h % 32 == 0;
        for i in 0..w * h {
            let (x, y) = if split {
                let (part, k) = (i / 1024, i % 1024);
                (part % (w / 32) * 32 + k % 32, part / (w / 32) * 32 + k / 32)
            } else {
                (i % w, i / w)
            };
            map[y * w + x] = read(i);
        }
        Ok(Self { w, h, deep: colors != 0 || kind != 0, map })
    }

    fn draw(&self, t: &Tiles, palette: &[[u8; 3]], name: &str) -> Texture {
        let mut canvas = Canvas::new(self.w * 8, self.h * 8);
        for (i, u) in self.map.iter().enumerate() {
            canvas.tile(t, palette, u.tile, u.bank as usize, u.flip, ((i % self.w * 8) as i32, (i / self.w * 8) as i32));
        }
        canvas.finish(name, t.format())
    }

    /// How well the tiles suit the screen; `None` if they cannot belong to it.
    fn fit(&self, t: &Tiles) -> Option<f32> {
        if t.loose || self.deep != t.deep {
            return None;
        }
        let used: HashSet<usize> = self.map.iter().map(|u| u.tile).collect();
        let outside = self.map.iter().filter(|u| u.tile >= t.count()).count();
        if outside * 20 > self.map.len() {
            return None;
        }
        let blank = used.iter().filter(|&&u| u > 0 && t.blank(u)).count();
        // Pictures continue across the borders of their tiles.
        let edge = |u: Use, k: usize, last: bool, vertical: bool| {
            let far = if last { 7 } else { 0 };
            let (x, y) = if vertical { (k, far) } else { (far, k) };
            t.at(u.tile, if u.flip[0] { 7 - x } else { x }, if u.flip[1] { 7 - y } else { y })
        };
        let (mut same, mut all) = (0, 0);
        for i in 0..self.map.len() {
            for (next, vertical) in [((i % self.w + 1 < self.w).then_some(i + 1), false), ((i + self.w < self.map.len()).then_some(i + self.w), true)] {
                let Some((a, b)) = next.map(|n| (self.map[i], self.map[n])) else { continue };
                // A tile beside itself or its neighbor in the set proves nothing.
                if a.tile == b.tile || (a.tile == 0 && b.tile == 0) {
                    continue;
                }
                all += 8;
                same += (0..8).filter(|&k| edge(a, k, true, vertical) == edge(b, k, false, vertical)).count();
            }
        }
        let seams = if all == 0 { 0.5 } else { same as f32 / all as f32 };
        let used = used.len() as f32;
        Some(seams + 0.7 * (1.0 - blank as f32 / used) + 0.5 * used / t.count() as f32)
    }
}

/// A hardware object: a rectangle of tiles.
#[derive(Clone, Copy)]
struct Object {
    x: i32,
    y: i32,
    w: usize,
    h: usize,
    first: usize,
    deep: bool,
    bank: u8,
    flip: [bool; 2],
}

/// Sprites put together from hardware objects.
pub struct Cells {
    cells: Vec<Vec<Object>>,
    /// Tiles lie in rows of 32 instead of one object after another.
    rows: bool,
}

impl Cells {
    pub fn parse(d: &[u8]) -> Result<Self> {
        if !d.magic(b"RECN") {
            bail!("not an NCER file");
        }
        let (count, bounds) = (d.u16_at(0x18)? as usize, d.u16_at(0x1A)? != 0);
        let table = 0x18 + d.u32_at(0x1C)? as usize;
        let mapping = d.u32_at(0x20)?;
        let rows = mapping >= 4;
        let entry = if bounds { 16 } else { 8 };
        let objects = table + count * entry;
        let mut cells = Vec::new();
        for i in 0..count {
            let e = table + i * entry;
            let (n, at) = (d.u16_at(e)? as usize, objects + d.u32_at(e + 4)? as usize);
            let mut cell = Vec::new();
            for k in 0..n {
                let [a, b, c] = [0, 2, 4].map(|o| d.u16_at(at + 6 * k + o));
                let (a, b, c) = (a? as usize, b? as usize, c? as usize);
                let rotated = a & 0x100 != 0;
                if !rotated && a & 0x200 != 0 {
                    continue;
                }
                const SIZES: [[(usize, usize); 4]; 3] =
                    [[(1, 1), (2, 2), (4, 4), (8, 8)], [(2, 1), (4, 1), (4, 2), (8, 4)], [(1, 2), (1, 4), (2, 4), (4, 8)]];
                let Some(&(w, h)) = SIZES.get(a >> 14).map(|s| &s[b >> 14]) else { continue };
                let deep = a & 0x2000 != 0;
                // Rotated objects may own twice the area; they sit in its middle.
                let double = if rotated && a & 0x200 != 0 { (w as i32 * 4, h as i32 * 4) } else { (0, 0) };
                let first = if rows { c & 0x3FF } else { (c & 0x3FF) << mapping };
                cell.push(Object {
                    x: (((b & 0x1FF) as i32) << 23 >> 23) + double.0,
                    y: (a & 0xFF) as u8 as i8 as i32 + double.1,
                    w,
                    h,
                    first: if deep { first / 2 } else { first },
                    deep,
                    bank: (c >> 12) as u8,
                    flip: if rotated { [false; 2] } else { [b & 0x1000 != 0, b & 0x2000 != 0] },
                });
            }
            cells.push(cell);
        }
        Ok(Self { cells, rows })
    }

    /// Tiles of an object with their place inside of it.
    fn tiles(&self, t: &Tiles, o: &Object) -> Vec<(usize, usize, usize)> {
        let stride = if self.rows { t.size.map_or(32, |s| s.0) } else { o.w };
        (0..o.w * o.h)
            .map(|i| {
                let (x, y) = (i % o.w, i / o.w);
                (o.first + y * stride + x, if o.flip[0] { o.w - 1 - x } else { x }, if o.flip[1] { o.h - 1 - y } else { y })
            })
            .collect()
    }

    fn uses(&self, t: &Tiles) -> Vec<(usize, u8)> {
        let objects = self.cells.iter().flatten();
        objects.flat_map(|o| self.tiles(t, o).into_iter().map(|(tile, ..)| (tile, o.bank))).collect()
    }

    fn draw(&self, t: &Tiles, palette: &[[u8; 3]], i: usize, name: &str) -> Option<Texture> {
        let cell = &self.cells[i];
        let x0 = cell.iter().map(|o| o.x).min()?;
        let y0 = cell.iter().map(|o| o.y).min()?;
        let w = cell.iter().map(|o| o.x + 8 * o.w as i32).max()? - x0;
        let h = cell.iter().map(|o| o.y + 8 * o.h as i32).max()? - y0;
        let mut canvas = Canvas::new(w as usize, h as usize);
        // The first object is in front.
        for o in cell.iter().rev() {
            for (tile, x, y) in self.tiles(t, o) {
                canvas.tile(t, palette, tile, o.bank as usize, o.flip, (o.x - x0 + 8 * x as i32, o.y - y0 + 8 * y as i32));
            }
        }
        canvas.rgba.chunks_exact(4).any(|p| p[3] > 0).then(|| canvas.finish(name, t.format()))
    }

    fn fit(&self, t: &Tiles) -> Option<f32> {
        if !t.loose && !self.rows || self.cells.iter().flatten().any(|o| o.deep != t.deep) {
            return None;
        }
        let used: HashSet<usize> = self.uses(t).into_iter().map(|u| u.0).collect();
        if used.is_empty() || used.iter().any(|&u| u >= t.count()) {
            return None;
        }
        let blank = used.iter().filter(|&&u| t.blank(u)).count();
        let used = used.len() as f32;
        Some(1.0 - blank as f32 / used + used / t.count() as f32)
    }
}

/// The 2D graphics of an archive and which of them belong together.
#[derive(Default)]
pub struct Bundle {
    pub tiles: BTreeMap<usize, Tiles>,
    pub palettes: BTreeMap<usize, Palette>,
    screens: BTreeMap<usize, Screen>,
    cells: BTreeMap<usize, Cells>,
}

impl Bundle {
    pub fn read<'a>(members: impl Iterator<Item = (usize, std::borrow::Cow<'a, [u8]>)>) -> Self {
        let mut out = Self::default();
        for (i, d) in members {
            match d.get(..4) {
                Some(b"RGCN") => _ = Tiles::parse(&d).map(|t| out.tiles.insert(i, t)),
                Some(b"RLCN") => _ = palette(&d).map(|p| out.palettes.insert(i, p)),
                Some(b"RCSN") => _ = Screen::parse(&d).map(|s| out.screens.insert(i, s)),
                Some(b"RECN") => _ = Cells::parse(&d).map(|c| out.cells.insert(i, c)),
                _ => {}
            }
        }
        out
    }

    /// Everything a tile set shows: finished screens and sprites first, then
    /// the tiles themselves.
    pub fn pictures(&self, member: usize) -> Vec<Texture> {
        let Some(t) = self.tiles.get(&member) else { return Vec::new() };
        let same_kind: Vec<usize> = self.tiles.iter().filter(|o| o.1.loose == t.loose).map(|o| *o.0).collect();
        let own = |users: Vec<usize>, fit: &dyn Fn(usize, &Tiles) -> Option<f32>| -> Vec<usize> {
            let best = |u: usize| {
                let scores = same_kind.iter().filter_map(|&g| {
                    Some((g, fit(u, &self.tiles[&g])? - nearness(&users, u, &same_kind, g)))
                });
                scores.max_by(|a, b| a.1.total_cmp(&b.1)).map(|b| b.0)
            };
            users.iter().copied().filter(|&u| best(u) == Some(member)).collect()
        };
        let screens = own(self.screens.keys().copied().collect(), &|s, t| self.screens[&s].fit(t));
        let mut cells = own(self.cells.keys().copied().collect(), &|c, t| self.cells[&c].fit(t));
        if cells.is_empty() && t.loose {
            // Many sets of the same structure share one description.
            let all: Vec<usize> = self.cells.keys().copied().collect();
            let fits = all.iter().filter_map(|&c| Some((c, self.cells[&c].fit(t)? - nearness(&all, c, &same_kind, member))));
            cells.extend(fits.max_by(|a, b| a.1.total_cmp(&b.1)).map(|b| b.0));
        }

        let mut banks: Vec<Option<u8>> = vec![None; t.count()];
        let uses = screens.iter().flat_map(|s| self.screens[s].map.iter().map(|u| (u.tile, u.bank)));
        for (tile, bank) in uses.chain(cells.iter().flat_map(|c| self.cells[c].uses(t))) {
            if let Some(b) = banks.get_mut(tile) {
                b.get_or_insert(bank);
            }
        }
        // Tiles nothing uses look like the one before them.
        let mut last = banks.iter().flatten().next().copied().unwrap_or(0);
        let known: Vec<bool> = banks.iter().map(Option::is_some).collect();
        let banks: Vec<u8> = banks.into_iter().map(|b| { last = b.unwrap_or(last); last }).collect();

        // The game often picks the bank of a sprite only while it runs.
        let fixed = t.loose && !t.deep && banks.iter().all(|b| *b == banks[0]);
        let palette = self.palette_for(member, t, &banks, &known, fixed);
        let mut out = Vec::new();
        for s in &screens {
            out.push(self.screens[s].draw(t, palette, &format!("Bildschirm {s:04}")));
        }
        for c in &cells {
            let cells = &self.cells[c];
            for i in 0..cells.cells.len().min(256) {
                out.extend(cells.draw(t, palette, i, &format!("Objekt {c:04}.{i}")));
            }
        }
        // Animations repeat their pictures.
        let mut seen = HashSet::new();
        out.retain(|t| seen.insert((t.width, t.rgba.clone())));
        out.retain(|t| t.rgba.chunks_exact(4).any(|p| p[3] > 0));
        out.push(t.sheet(palette, &banks, Layout::Rows, "Kacheln"));
        out
    }

    /// The palette that gives the tiles the most sensible colors.
    /// `any_bank` also tries the banks after the one given; the palette then
    /// starts that much later.
    fn palette_for(&self, member: usize, t: &Tiles, banks: &[u8], known: &[bool], any_bank: bool) -> &[[u8; 3]] {
        // Pixels and pairs of neighboring pixels by color
        let mut pixels: BTreeMap<usize, f32> = BTreeMap::new();
        let mut pairs: BTreeMap<(usize, usize), f32> = BTreeMap::new();
        let mut border: BTreeMap<usize, f32> = BTreeMap::new();
        let any = known.contains(&true);
        for tile in (0..t.count()).filter(|&i| known[i] || !any) {
            let base = banks[tile] as usize * if t.deep { 256 } else { 16 };
            for i in 0..64 {
                let v = t.at(tile, i % 8, i / 8) as usize;
                if v == 0 {
                    continue;
                }
                *pixels.entry(base + v).or_default() += 1.0;
                let next = if i % 8 < 7 { t.at(tile, i % 8 + 1, i / 8) as usize } else { v };
                let last = if i % 8 > 0 { t.at(tile, i % 8 - 1, i / 8) } else { 1 };
                if next == 0 || last == 0 {
                    *border.entry(base + v).or_default() += 1.0;
                }
                if next != 0 && next != v {
                    *pairs.entry((base + v.min(next), base + v.max(next))).or_default() += 1.0;
                }
            }
        }
        let partner = self.partner(member);
        let score = |(k, shift): (usize, u8)| {
            let p = &self.palettes[&k];
            let total: f32 = pixels.values().sum::<f32>().max(1.0);
            let shift = shift as usize * 16;
            let missing: f32 = pixels.iter().filter(|(c, _)| **c + shift >= p.len()).map(|c| c.1).sum();
            let get = |c: usize| p.get(c + shift).copied().unwrap_or([0; 3]);
            let distance = |a: [u8; 3], b: [u8; 3]| (0..3).map(|k| (a[k] as f32 - b[k] as f32).powi(2)).sum::<f32>().sqrt();
            // Colors that are used are different ones.
            let distinct = pixels.keys().map(|&c| get(c)).collect::<HashSet<_>>().len() as f32 / pixels.len().max(1) as f32;
            // Neighbors resemble each other more than any two colors do.
            let weight: f32 = pairs.values().sum::<f32>().max(1.0);
            let near = pairs.iter().map(|((a, b), n)| distance(get(*a), get(*b)) * n).sum::<f32>() / weight;
            let used: Vec<[u8; 3]> = pixels.keys().take(64).map(|&c| get(c)).collect();
            let far = used.iter().flat_map(|a| used.iter().map(|b| distance(*a, *b))).sum::<f32>() / (used.len() * used.len()).max(1) as f32;
            // Without any contrast there is nothing to see.
            let rough = if far < 8.0 && used.len() > 1 { 2.0 } else { (near / far.max(1.0)).min(2.0) };
            // Unused entries are often filled with this color.
            let filler: f32 = pixels.iter().filter(|(c, _)| matches!(get(**c), [r, g, b] if r >= 240 && g < 16 && b >= 200)).map(|c| c.1).sum::<f32>() / total;
            let light = |c: usize| get(c).iter().map(|v| *v as f32).sum::<f32>() / 765.0;
            // Sprites tend to have a dark outline.
            let edge = |l: &BTreeMap<usize, f32>| l.iter().map(|(c, n)| light(*c) * n).sum::<f32>() / l.values().sum::<f32>().max(1.0);
            let outline = if t.loose { edge(&border) - edge(&pixels) } else { 0.0 };
            let away = partner.filter(|p| p.0 != k).map_or(0.0, |p| p.1);
            let far = 0.01 * k.abs_diff(member).min(20) as f32 + away;
            // Pictures are rarely almost black, and rather colorful than gray.
            let bright = edge(&pixels);
            let gray = |c: usize| { let c = get(c); 1.0 - (*c.iter().max().unwrap() as f32 - *c.iter().min().unwrap() as f32) / 255.0 };
            let gray = pixels.iter().map(|(c, n)| gray(*c) * n).sum::<f32>() / total;
            let dull = 0.1 * gray + if bright < 0.15 { 0.4 } else { 0.0 };
            distinct - rough - outline - 2.0 * missing / total - filler - far - dull - if shift > 0 { 0.35 } else { 0.0 }
        };
        let base = banks.first().copied().unwrap_or(0) as usize;
        let shifts = |k: usize| if any_bank { (self.palettes[&k].len() / 16).min(16).saturating_sub(base).max(1) } else { 1 };
        let all = self.palettes.keys().flat_map(|&k| (0..shifts(k) as u8).map(move |s| (k, s)));
        let scored = all.map(|c| (c, score(c)));
        let best = scored.max_by(|a, b| a.1.total_cmp(&b.1));
        best.and_then(|((k, shift), _)| self.palettes[&k].get(shift as usize * 16..)).unwrap_or(&[])
    }

    /// The palette at the same place of a list of palettes beside the list of
    /// tile sets this one is in, and how much speaks against any other.
    fn partner(&self, member: usize) -> Option<(usize, f32)> {
        let run = |has: &dyn Fn(usize) -> bool, at: usize| {
            let first = (0..=at).rev().take_while(|i| has(*i)).last()?;
            Some((first, (at..).take_while(|i| has(*i)).last()? + 1 - first))
        };
        let (first, count) = run(&|i| self.tiles.contains_key(&i), member)?;
        let is_palette = |i: usize| self.palettes.contains_key(&i);
        let before = first.checked_sub(1).and_then(|i| run(&is_palette, i));
        let after = run(&is_palette, first + count);
        // Pairs of a palette and a tile set
        let palette_first = self.palettes.keys().next() < self.tiles.keys().next();
        if let (1, Some((k, 1))) = (count, if palette_first { before } else { after }) {
            return Some((k, 0.3));
        }
        // One palette may serve two sets in a row.
        (if palette_first { [before, after] } else { [after, before] }).into_iter().flatten().filter(|r| r.1 > 2).find_map(|(start, n)| {
            let each = [1, 2].into_iter().find(|e| count == n * e || (*e == 2 && count == 2 * n + 1))?;
            let at = start + (member - first) / each;
            (at < start + n).then_some((at, 0.7))
        })
    }
}

/// Penalty for files that are far apart. Lists of the same length are
/// matched in order.
fn nearness(from: &[usize], a: usize, to: &[usize], b: usize) -> f32 {
    let at = |l: &[usize], v: usize| l.iter().position(|x| *x == v).unwrap_or(0);
    if from.len() == to.len() && from.len() > 1 {
        return 0.1 * at(from, a).abs_diff(at(to, b)).min(5) as f32;
    }
    0.02 * a.abs_diff(b).min(20) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiles(count: usize, loose: bool) -> Tiles {
        // Tile n consists of color n.
        let pixels = (0..count * 64).map(|i| (i / 64) as u8).collect();
        Tiles { pixels, size: (!loose).then_some((count, 1)), deep: false, linear: false, loose }
    }

    fn at(t: &Texture, x: u32, y: u32) -> [u8; 4] {
        t.rgba[(4 * (y * t.width + x)) as usize..][..4].try_into().unwrap()
    }

    #[test]
    fn object_tiles_cover_the_sprite_once() {
        for side in [10, 12] {
            let seen: HashSet<_> = (0..side * side).map(|i| object_tile(i, side, side)).collect();
            assert_eq!(seen.len(), side * side);
            assert!(seen.iter().all(|&(x, y)| x < side && y < side));
        }
    }

    #[test]
    fn small_loose_sets_become_squares() {
        let (w, h, places) = tiles(32, true).arrangement(Layout::Rows);
        assert_eq!((w, h), (8, 4));
        assert_eq!((places[4], places[16], places[31]), ((0, 1), (4, 0), (7, 3)));
    }

    #[test]
    fn large_screens_are_stored_in_parts() {
        let mut d = b"RCSN".to_vec();
        d.resize(0x24, 0);
        d[0x18..0x1C].copy_from_slice(&[0, 2, 0, 1]);
        d[0x20..0x24].copy_from_slice(&4096u32.to_le_bytes());
        d.resize(0x24 + 4096, 0);
        // First tile of the second part: tile 3, flipped, bank 2
        d[0x24 + 2048..0x24 + 2050].copy_from_slice(&0x2403u16.to_le_bytes());
        let s = Screen::parse(&d).unwrap();
        assert_eq!((s.w, s.h), (64, 32));
        let u = s.map[32];
        assert_eq!((u.tile, u.bank, u.flip), (3, 2, [true, false]));
    }

    #[test]
    fn screens_take_colors_from_their_bank() {
        let use_of = |tile, bank| Use { tile, bank, flip: [false; 2] };
        let s = Screen { w: 2, h: 1, deep: false, map: vec![use_of(1, 0), use_of(1, 1)] };
        let mut palette = vec![[0; 3]; 32];
        (palette[1], palette[17]) = ([255, 0, 0], [0, 255, 0]);
        let t = s.draw(&tiles(2, false), &palette, "");
        assert_eq!((at(&t, 0, 0), at(&t, 8, 0)), ([255, 0, 0, 255], [0, 255, 0, 255]));
    }

    #[test]
    fn lists_of_the_same_length_belong_together() {
        let mut b = Bundle::default();
        for i in 0..6 {
            b.tiles.insert(i, tiles(1, false));
        }
        (6..12).for_each(|i| _ = b.palettes.insert(i, Vec::new()));
        let partner = |b: &Bundle, i| b.partner(i).map(|p| p.0);
        assert_eq!((partner(&b, 0), partner(&b, 5)), (Some(6), Some(11)));
        (9..12).for_each(|i| _ = b.palettes.remove(&i));
        assert_eq!((partner(&b, 1), partner(&b, 5)), (Some(6), Some(8)));
    }

    #[test]
    fn cells_place_objects_around_their_center() {
        let o = |x, first| Object { x, y: -4, w: 1, h: 1, first, deep: false, bank: 0, flip: [false; 2] };
        let c = Cells { cells: vec![vec![o(-8, 1), o(0, 2)], vec![]], rows: false };
        let palette = [[0; 3], [1; 3], [2; 3]];
        let t = c.draw(&tiles(3, true), &palette, 0, "").unwrap();
        assert_eq!((t.width, t.height, at(&t, 0, 0)[0], at(&t, 8, 0)[0]), (16, 8, 1, 2));
        assert!(c.draw(&tiles(3, true), &palette, 1, "").is_none());
    }
}
