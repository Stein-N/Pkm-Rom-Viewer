//! Maps: their layouts, tilesets and names.

use super::gallery::Picture;
use super::rom::Rom;
use super::source::{Entry, texture};
use super::text::{self, capitalized};
use super::tiles::{Canvas, Color, colors};
use crate::bytes::Bytes;
use crate::scene::Texture;
use anyhow::{Context, Result, bail};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Tiles of both tilesets together
const TILES: usize = 1024;
/// Blocks per row in the picture of a tileset
const COLUMNS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Tileset {
    packed: bool,
    second: bool,
    /// What the blocks are: grass, water, doors
    pub attributes: usize,
    tiles: usize,
    palettes: usize,
    blocks: usize,
    /// FireRed and LeafGreen give the first tileset more room.
    pub wide: bool,
}

impl Tileset {
    fn read(rom: &Rom, at: usize) -> Option<Self> {
        let d = &rom.data;
        let flags = d.u16_at(at).ok()?.to_le_bytes();
        if at % 4 != 0 || flags[0] > 1 || flags[1] > 1 {
            return None;
        }
        let place = |k: usize| rom.follow(at + 4 * k).ok();
        // A function or the attributes of the blocks
        let last = d.u32_at(at + 16).ok()?;
        if last != 0 && rom.place(last).is_none() {
            return None;
        }
        let (tiles, palettes, blocks) = (place(1)?, place(2)?, place(3)?);
        let fits = flags[0] == 0 || rom.packed(tiles).is_some();
        let wide = last % 2 != 0 || last == 0;
        let attributes = place(if wide { 5 } else { 4 }).unwrap_or(rom.data.len());
        fits.then_some(Self { packed: flags[0] == 1, second: flags[1] == 1, tiles, palettes, blocks, attributes, wide })
    }

    /// Tiles and palettes that belong to the first tileset; there are as many
    /// blocks as tiles.
    pub fn share(self) -> (usize, usize) {
        if self.wide { (640, 7) } else { (512, 6) }
    }
}

#[derive(Clone, Debug)]
pub struct Layout {
    pub size: (usize, usize),
    pub blocks: usize,
    pub sets: [Tileset; 2],
}

impl Layout {
    fn read(rom: &Rom, at: usize) -> Option<Self> {
        let size = (rom.data.u32_at(at).ok()? as usize, rom.data.u32_at(at + 4).ok()? as usize);
        if !(1..=512).contains(&size.0) || !(1..=512).contains(&size.1) || size.0 * size.1 > 0x4000 {
            return None;
        }
        rom.follow(at + 8).ok()?;
        let blocks = rom.follow(at + 12).ok()?;
        let set = |k: usize| Tileset::read(rom, rom.follow(at + k).ok()?).filter(|s| s.second == (k == 20));
        let first = set(16)?;
        // A few maps have no second set; nothing refers to it then.
        let sets = [first, if rom.data.u32_at(at + 20).ok()? == 0 { first } else { set(20)? }];
        rom.data.sub(blocks, 2 * size.0 * size.1).is_ok().then_some(Self { size, blocks, sets })
    }
}

/// Tiles and colors of two tilesets that are used together
struct Look {
    tiles: Vec<u8>,
    colors: Vec<Color>,
    /// Descriptions of the blocks of both sets, and how many the first has
    blocks: [usize; 2],
    share: usize,
}

impl Look {
    fn read(rom: &Rom, sets: &[Tileset; 2]) -> Result<Self> {
        let (share, palettes) = sets[0].share();
        let mut tiles = Vec::new();
        for (set, room) in sets.iter().zip([share, TILES - share]) {
            let mut d = if set.packed { rom.unpack(set.tiles)? } else { rom.from(set.tiles)[..].iter().copied().take(32 * room).collect() };
            d.resize(32 * room, 0);
            tiles.extend(d);
        }
        let mut list = colors(rom.data.sub(sets[0].palettes, 32 * palettes)?);
        list.extend(colors(rom.data.sub(sets[1].palettes + 32 * palettes, 32 * (13 - palettes))?));
        Ok(Self { tiles, colors: list, blocks: [sets[0].blocks, sets[1].blocks], share })
    }

    /// Draws a block of 16x16 pixels: four tiles below four others.
    fn block(&self, rom: &Rom, c: &mut Canvas, block: usize, x: usize, y: usize) {
        let at = match block.checked_sub(self.share) {
            Some(k) => self.blocks[1] + 16 * k,
            None => self.blocks[0] + 16 * block,
        };
        for (i, v) in rom.u16s(at, 8).unwrap_or_default().into_iter().enumerate() {
            c.entry(&self.tiles, v, &self.colors, (0, 0), x + 8 * (i % 2), y + 8 * (i / 2 % 2));
        }
    }
}

/// What the header of a map says
pub struct Header {
    pub at: usize,
    /// Number of the layout, from 1
    pub layout: usize,
    section: u8,
    pub kind: u8,
    /// Floor in FireRed and LeafGreen
    floor: i8,
}

pub struct Atlas {
    pub layouts: Vec<Option<Layout>>,
    /// Tilesets with one they are used together with
    pub sets: Vec<[Tileset; 2]>,
    /// In the order of the cartridge, all groups in a row
    pub maps: Vec<Header>,
    /// The list with the addresses of the maps
    pub table: usize,
    names: BTreeMap<u8, String>,
}

impl Atlas {
    pub fn read(rom: &Rom) -> Result<Self> {
        let found: HashMap<usize, Layout> = (0x40..rom.words()).filter_map(|i| Some((4 * i, Layout::read(rom, 4 * i)?))).collect();
        // Gaps are unused numbers.
        let points = |i: usize| rom.place(rom.word(i)).is_some_and(|a| found.contains_key(&a));
        let near = |i: usize| (1..8).any(|k| points(i + k)) && (1..8).any(|k| points(i.saturating_sub(k)));
        let tables = rom.tables(1, 100, |i, k| points(i) || (k > 0 && rom.word(i) == 0 && near(i)));
        let &(table, count) = tables.iter().max_by_key(|t| t.1).context("Karten fehlen")?;
        // The first numbers may be unused. The maps tell where the table starts.
        let spots: HashMap<usize, usize> = (0..count).filter_map(|k| Some((rom.follow(table + 4 * k).ok()?, table + 4 * k))).collect();
        let mut votes: BTreeMap<usize, usize> = BTreeMap::new();
        for i in 0x40..rom.words() {
            let number = (rom.word(i + 4) >> 16) as usize;
            if let Some(start) = rom.place(rom.word(i)).and_then(|a| (spots.get(&a)? + 4).checked_sub(4 * number)) {
                *votes.entry(start).or_default() += 1;
            }
        }
        let start = votes.into_iter().max_by_key(|v| v.1).filter(|v| v.1 > 9 && v.0.abs_diff(table) < 0x400).map_or(table, |v| v.0);
        let (table, count) = (start, (table + 4 * count - start) / 4);
        let layouts: Vec<Option<Layout>> = (0..count).map(|k| found.get(&rom.follow(table + 4 * k).ok()?).cloned()).collect();

        let header = |a: usize| -> Option<Header> {
            let d = rom.data.sub(a, 28).ok()?;
            let layout = d.u16_at(18).ok()? as usize;
            let own = rom.data.u32_at(table + 4 * layout.checked_sub(1)?).ok()?;
            let events = d.u32_at(4).ok()?;
            let valid = a % 4 == 0 && layout <= count && own != 0 && d.u32_at(0).ok()? == own && (events == 0 || rom.place(events).is_some());
            valid.then(|| Header { at: a, layout, section: d[20], kind: d[23], floor: if found_wide(&layouts) { d[26] as i8 } else { 0 } })
        };
        let headers: HashSet<usize> = (0x40..rom.words()).map(|i| 4 * i).filter(|a| header(*a).is_some()).collect();
        let lists = rom.tables(1, 20, |i, _| rom.place(rom.word(i)).is_some_and(|a| headers.contains(&a)));
        let &(list, count) = lists.iter().max_by_key(|t| t.1).unwrap_or(&(0, 0));
        let maps: Vec<Header> = (0..count).filter_map(|k| header(rom.follow(list + 4 * k).ok()?)).collect();
        let mut sets: Vec<[Tileset; 2]> = Vec::new();
        for l in layouts.iter().flatten() {
            // The first set stands for itself.
            for pair in [[l.sets[0]; 2], l.sets] {
                if !sets.iter().any(|s| s[1] == pair[1]) {
                    sets.push(pair);
                }
            }
        }
        sets.sort_by_key(|s| (s[1].second, s[1].tiles));
        let names = names(rom, &maps);
        Ok(Self { layouts, sets, maps, table: list, names })
    }

    fn place(&self, m: &Header) -> String {
        match self.names.get(&m.section) {
            Some(n) if !n.is_empty() => n.clone(),
            // Rooms that can be anywhere, such as those for exchanging Pokémon
            _ => "Besonderer Ort".into(),
        }
    }

    /// Place and floor
    pub fn name(&self, m: &Header) -> String {
        match m.floor {
            0 => self.place(m),
            127 => format!("{} Dach", self.place(m)),
            f if f < 0 => format!("{} B{}F", self.place(m), -(f as i32)),
            f => format!("{} {f}F", self.place(m)),
        }
    }

    pub fn list(&self) -> Vec<Entry> {
        let mut out = Vec::new();
        let mut uses: BTreeMap<usize, usize> = BTreeMap::new();
        self.maps.iter().for_each(|m| *uses.entry(m.layout).or_default() += 1);
        let group = |m: &Header| match m.kind {
            4 => "Karten · Höhlen",
            8 | 9 => "Karten · Innenräume",
            _ => "Karten",
        };
        let base = |m: &Header| self.name(m);
        // Each layout belongs to the first map that uses it.
        let mut listed = HashSet::new();
        let first: Vec<&Header> = self.maps.iter().filter(|m| listed.insert(m.layout)).collect();
        let mut total: HashMap<(&str, String), usize> = HashMap::new();
        first.iter().for_each(|m| *total.entry((group(m), base(m))).or_default() += 1);
        let mut number: HashMap<(&str, String), usize> = HashMap::new();
        let mut looks = HashMap::new();
        for m in first {
            let key = (group(m), base(m));
            let n = number.entry(key.clone()).or_default();
            *n += 1;
            let mut name = key.1.clone();
            if total[&key] > 1 {
                name += &if key.0 == "Karten" { format!(" ({n})") } else { format!(" – {} {n}", if m.kind == 4 { "Teil" } else { "Raum" }) };
            }
            for set in self.layouts[m.layout - 1].iter().flat_map(|l| l.sets) {
                looks.entry(set).or_insert_with(|| self.place(m));
            }
            match uses[&m.layout] {
                1 => {}
                n => name += &format!(" (auch {} weitere)", n - 1),
            }
            out.push(texture(key.0, format!("map/{}", m.layout), name, Picture::Map(m.layout - 1)));
        }
        out.sort_by_key(|e| ["Karten", "Karten · Höhlen"].iter().position(|g| e.asset.group == *g).unwrap_or(2));
        for (i, _) in self.layouts.iter().enumerate().filter(|(i, l)| l.is_some() && !uses.contains_key(&(i + 1))) {
            // The program exchanges some maps for these.
            let place = self.layouts[i].as_ref().and_then(|l| looks.get(&l.sets[1]));
            let name = format!("Karte {:04}{}", i + 1, place.map_or(String::new(), |p| format!(" · Kacheln wie {p}")));
            out.push(texture("Karten · Weitere", format!("map/{}", i + 1), name, Picture::Map(i)));
        }
        for (i, set) in self.sets.iter().enumerate() {
            let what = if set[1].second { "Zusatz" } else { "Grundlage" };
            let name = format!("{i:03} {what} · {}", looks.get(&set[1]).map_or("unbenutzt", String::as_str));
            out.push(texture("Karten-Texturen", format!("tileset/{i}"), name, Picture::Tileset(i)));
        }
        out
    }

    pub fn draw(&self, rom: &Rom, layout: usize) -> Result<Vec<Texture>> {
        let l = self.layouts.get(layout).and_then(Option::as_ref).context("Karte fehlt")?;
        let look = Look::read(rom, &l.sets)?;
        let (w, h) = l.size;
        let mut c = Canvas::new(16 * w, 16 * h).filled([0, 0, 0, 255]);
        for (i, v) in rom.u16s(l.blocks, w * h)?.into_iter().enumerate() {
            look.block(rom, &mut c, v as usize & 0x3FF, 16 * (i % w), 16 * (i / w));
        }
        Ok(vec![c.texture("Karte", "Kacheln")])
    }

    pub fn draw_set(&self, rom: &Rom, set: usize) -> Result<Vec<Texture>> {
        let sets = self.sets.get(set).context("Kacheln fehlen")?;
        let look = Look::read(rom, sets)?;
        let (first, room) = if sets[1].second { (look.share, TILES - look.share) } else { (0, look.share) };
        // The descriptions end where other data begin.
        let ends = self.sets.iter().flatten().flat_map(|s| [s.tiles, s.palettes, s.blocks]);
        let end = ends.filter(|e| *e > sets[1].blocks).min().unwrap_or(rom.data.len());
        let count = ((end - sets[1].blocks) / 16).min(room);
        if count == 0 {
            bail!("Kacheln fehlen");
        }
        let mut c = Canvas::new(16 * COLUMNS, 16 * count.div_ceil(COLUMNS));
        for k in 0..count {
            look.block(rom, &mut c, first + k, 16 * (k % COLUMNS), 16 * (k / COLUMNS));
        }
        Ok(vec![c.texture("Kacheln", "Kacheln")])
    }
}

fn found_wide(layouts: &[Option<Layout>]) -> bool {
    layouts.iter().flatten().next().is_some_and(|l| l.sets[0].wide)
}

/// Names of the places by their number
fn names(rom: &Rom, maps: &[Header]) -> BTreeMap<u8, String> {
    let (Some(low), Some(high)) = (maps.iter().map(|m| m.section).min(), maps.iter().map(|m| m.section).max()) else { return BTreeMap::new() };
    // The words that the program fills in are swapped in Ruby.
    let ruby = |n: String| if rom.code.starts_with("AXV") { n.replace("AQUA", "MAGMA") } else { n };
    let name = |a: u32| text::decode(rom.from(rom.place(a)?), 40).filter(|n| n.chars().count() <= 24).map(ruby);
    let read = |table: usize, stride: usize, first: u8, count: usize| -> BTreeMap<u8, String> {
        (first..=u8::MAX).zip(0..count).filter_map(|(s, k)| Some((s, capitalized(&name(rom.data.u32_at(table + stride * k).ok()?)?)))).collect()
    };
    // Place on the world map, then the name
    let named = |a: u32| name(a).is_some_and(|n| !n.is_empty());
    let spots = rom.tables(2, 60, |i, k| {
        let [x, y, w, h] = rom.word(i).to_le_bytes();
        let size = if k == 0 { 1..=8 } else { 0..=8 };
        x < 32 && y < 32 && size.contains(&w) && size.contains(&h) && if k == 0 { named(rom.word(i + 1)) } else { name(rom.word(i + 1)).is_some() }
    });
    if let Some(&(table, count)) = spots.iter().max_by_key(|t| t.1) {
        return read(table + 4, 8, 0, count);
    }
    // FireRed and LeafGreen only list the names, starting behind those of Hoenn.
    const KANTO: u8 = 88;
    let lists = rom.tables(1, 100, |i, _| named(rom.word(i)));
    let fits = lists.iter().find(|t| low >= KANTO && t.1 >= (high - KANTO) as usize);
    fits.map_or_else(BTreeMap::new, |t| read(t.0, 4, KANTO, t.1))
}

#[cfg(test)]
mod tests {
    use super::super::rom::tests::cartridge;
    use super::*;

    const P: u32 = 0x0800_0000;

    #[test]
    fn maps_are_drawn_from_two_layers() {
        // A map of 2x1 blocks with one tileset
        let mut r = cartridge(&[2, 1, P + 0x120, P + 0x120, P + 0x130, 0, 0, 0]);
        r.data.resize(0x8000, 0);
        r.data[0x120..0x124].copy_from_slice(&[1, 0, 0, 4]);
        let set = [0, P + 0x1000, P + 0x200, P + 0x140, P + 0x800];
        set.iter().enumerate().for_each(|(i, v)| r.data[0x130 + 4 * i..][..4].copy_from_slice(&v.to_le_bytes()));
        // Blocks lie at 0x140: the second has tile 1 below and tile 2 above.
        r.data[0x150..0x152].copy_from_slice(&[1, 0]);
        r.data[0x158..0x15A].copy_from_slice(&[2, 0x10]);
        r.data[0x1020..0x1040].fill(0x11);
        r.data[0x1040] = 0x01;
        // Red and, in the second group, blue
        r.data[0x202..0x204].copy_from_slice(&[0x1F, 0]);
        r.data[0x222..0x224].copy_from_slice(&[0, 0x7C]);
        let l = Layout::read(&r, 0x100).unwrap();
        assert!(!l.sets[0].wide && l.sets[0] == l.sets[1]);
        let atlas = Atlas { layouts: vec![Some(l), None], sets: Vec::new(), maps: Vec::new(), table: 0, names: BTreeMap::new() };
        let t = &atlas.draw(&r, 0).unwrap()[0];
        assert_eq!((t.width, t.height), (32, 16));
        let at = |x: usize| &t.rgba[4 * x..4 * x + 4];
        assert_eq!((at(0), at(1), at(16), at(8)), (&[0, 0, 255, 255][..], &[255, 0, 0, 255][..], &[0, 0, 0, 255][..], &[0, 0, 0, 255][..]));
        assert!(atlas.draw(&r, 1).is_err() && atlas.draw(&r, 2).is_err());
        // Sizes that cannot be
        r.data[0x100] = 0;
        assert!(Layout::read(&r, 0x100).is_none());
    }

    #[test]
    fn names_of_places_are_read() {
        let mut words = Vec::new();
        for i in 0..70u32 {
            words.extend([0x0101_0000 | i % 28, P + 0x400 + 8 * i]);
        }
        let mut r = cartridge(&words);
        r.data.resize(0x800, 0);
        for i in 0..70 {
            let t = super::text::tests::encode(if i == 3 { "ROUTE A" } else { "TOWN" });
            r.data[0x400 + 8 * i..][..t.len()].copy_from_slice(&t);
        }
        let header = |section| Header { at: 0, layout: 1, section, kind: 3, floor: 0 };
        let names = names(&r, &[header(0), header(69)]);
        assert_eq!((names.len(), names[&3].as_str(), names[&69].as_str()), (70, "Route A", "Town"));
    }
}
