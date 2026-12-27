//! Maps drawn from blocks of 4 x 4 tiles, single and joined to whole regions.

use super::names;
use super::pics::unpack;
use super::rom::{ANY, BANK, Canvas, GRAY, Palette, Rom, text};
use crate::bytes::Bytes;
use crate::scene::Texture;
use anyhow::{Context, Result, ensure};
use std::collections::{HashMap, HashSet, VecDeque};

pub struct Tileset {
    /// Position of the record
    pub record: usize,
    tiles: Vec<u8>,
    /// Position of the blocks, 16 tile numbers each
    pub blocks: usize,
    /// Color sets of the tiles, two per byte
    colors: Option<usize>,
}

pub struct Map {
    pub name: String,
    pub group: &'static str,
    /// Stable part of the path: "12" or "24.4"
    pub key: String,
    /// Position of the header, and in the second generation of its second part
    pub header: usize,
    pub more: usize,
    /// Behind the connections
    pub behind: usize,
    pub tileset: usize,
    pub w: usize,
    pub h: usize,
    pub blocks: usize,
    colors: Colors,
    /// Neighbor and its position relative to this map, in blocks
    pub links: Vec<(usize, i32, i32)>,
}

#[derive(Clone)]
enum Colors {
    One(Palette),
    /// Eight sets, chosen by the tileset
    Sets(Vec<Palette>),
}

/// Maps that hang together
pub struct Region {
    pub name: String,
    places: Vec<(usize, i32, i32)>,
}

#[derive(Default)]
pub struct Maps {
    pub tilesets: Vec<Tileset>,
    pub maps: Vec<Map>,
    pub regions: Vec<Region>,
}

fn palette(colors: Vec<[u8; 3]>) -> Option<Palette> {
    colors.try_into().ok()
}

impl Maps {
    /// `super_palettes` are the colors of the Super Game Boy.
    pub fn read(rom: &Rom, super_palettes: Option<usize>) -> Self {
        let mut out = if rom.second { Self::second(rom) } else { Self::first(rom, super_palettes) }.unwrap_or_default();
        out.join(rom.second);
        out
    }

    /// Position in the list by the stable part of the path
    pub fn index(&self, key: &str) -> Option<usize> {
        self.maps.iter().position(|m| m.key == key)
    }

    pub fn tileset_count(&self) -> usize {
        self.tilesets.len()
    }

    fn first(rom: &Rom, super_palettes: Option<usize>) -> Option<Self> {
        let d = &rom.data;
        // The first tileset has no counters, grass and moving water.
        let table = rom.find(0..d.len(), &[ANY, ANY, ANY, ANY, ANY, ANY, ANY, 0xFF, 0xFF, 0xFF, 0x52, 2])?;
        let tilesets = (0..32).map_while(|i| {
            let at = table + 12 * i;
            let bank = rom.byte(at).filter(|b| (1..0x40).contains(b))? as usize;
            let [blocks, gfx] = [rom.at(bank, rom.pointer(at + 1)?), rom.at(bank, rom.pointer(at + 3)?)];
            // Some share the end of the bank with others.
            Some(Tileset { record: at, tiles: d.get(gfx..gfx + 0x600)?.to_vec(), blocks, colors: None })
        });
        let tilesets: Vec<Tileset> = tilesets.collect();

        // Size of the first towns and routes: Alabastia, Vertania, Marmoria,
        // Azuria, Lavandia, Route 1, Route 2
        const SIZES: [(usize, [u8; 3]); 7] =
            [(0, [0, 9, 10]), (1, [0, 18, 20]), (2, [0, 18, 20]), (3, [0, 18, 20]), (4, [0, 9, 10]), (12, [0, 18, 10]), (13, [0, 36, 10])];
        let fits = |bank: usize, address: usize, size: &[u8; 3]| d.get(rom.at(bank, address)..).is_some_and(|m| m.starts_with(size));
        let first: Vec<(usize, usize)> = (0..d.len() - 3).filter(|&i| d[i..i + 3] == SIZES[0].1).map(|i| (i / BANK, i % BANK + BANK)).collect();
        let (pointers, banks) = first.iter().find_map(|&(bank, address)| {
            let word = (address as u16).to_le_bytes();
            let starts = (0..d.len() - 512).filter(|&i| d[i..i + 2] == word);
            starts.filter_map(|p| {
                let list: Vec<usize> = SIZES.iter().map_while(|(i, _)| rom.pointer(p + 2 * i)).collect();
                if list.len() < SIZES.len() {
                    return None;
                }
                let banks = (0..d.len() - 256).find(|&b| {
                    d[b] as usize == bank && SIZES.iter().zip(&list).all(|((i, s), p)| fits(d[b + i] as usize, *p, s))
                })?;
                Some((p, banks))
            }).next()
        })?;

        let mut maps = Vec::new();
        let mut numbers = HashMap::new();
        let mut raw_links = Vec::new();
        let mut headers = HashSet::new();
        for id in 0..248 {
            let (Some(address), Some(bank)) = (rom.pointer(pointers + 2 * id), rom.byte(banks + id)) else { continue };
            let at = rom.at(bank as usize, address);
            let Some(&[tileset, h, w, _, _, _, _, _, _, links]) = d.get(at..at + 10).and_then(|m| <&[u8; 10]>::try_from(m).ok()) else { continue };
            let Some(blocks) = rom.pointer(at + 3).map(|p| rom.at(bank as usize, p)) else { continue };
            if tileset as usize >= tilesets.len() || w == 0 || h == 0 || w as usize * h as usize > 2500 {
                continue;
            }
            let outdoor = names::outdoor(id);
            // Unused numbers point to the header of another map.
            if !headers.insert(at) {
                continue;
            }
            let colors = super_palettes.filter(|_| outdoor.is_some()).and_then(|p| {
                palette(rom.colors(p + 8 * if id <= 10 { id + 1 } else { 0 }, 4)?)
            });
            numbers.insert(id, maps.len());
            raw_links.push((links, at + 10));
            maps.push(Map {
                name: outdoor.clone().unwrap_or_else(|| format!("Karte {id:03}")),
                group: if outdoor.is_some() { "Karten · Städte & Routen" } else { "Karten · Innenräume & Höhlen" },
                key: id.to_string(),
                header: at,
                more: at,
                behind: at + 10 + 11 * (links & 15).count_ones() as usize,
                tileset: tileset as usize,
                w: w as usize,
                h: h as usize,
                blocks,
                colors: Colors::One(colors.unwrap_or(GRAY)),
                links: Vec::new(),
            });
        }
        for (i, (flags, at)) in raw_links.into_iter().enumerate() {
            let links = links(rom, flags, at, 11, |at| numbers.get(&(rom.byte(at)? as usize)).copied(), &maps, i);
            maps[i].links = links;
        }
        Some(Self { tilesets, maps, regions: Vec::new() })
    }

    fn second(rom: &Rom) -> Option<Self> {
        let d = &rom.data;
        let switchable = |e: &[u8], i: usize| (1..0x80).contains(&e[i]) && (0x40..0x80).contains(&e[i + 2]);
        let (table, count) = rom.table(15, 20, |e| [0, 3, 6].iter().all(|&i| switchable(e, i)) && e[11] == 0 && e[12] == 0)?;
        // Neighboring tiles mostly have the same colors, which shows the right bank.
        let color_places: Vec<usize> = (0..count).filter_map(|i| rom.pointer(table + 15 * i + 13)).collect();
        let alike = |bank: usize| -> usize {
            let area = |p: &usize| d.get(rom.at(bank, *p)..rom.at(bank, *p) + 48).unwrap_or(&[]);
            color_places.iter().flat_map(area).filter(|b| **b & 0x88 == 0 && **b != 0 && **b >> 4 == **b & 15).count()
        };
        let color_bank = (1..d.len() / BANK).max_by_key(|&b| alike(b))?;
        let mut tilesets = Vec::new();
        for i in 0..count {
            let at = table + 15 * i;
            let place = |k: usize| Some(rom.at(rom.byte(at + k)? as usize, rom.pointer(at + k + 1)?));
            let colors = rom.pointer(at + 13).map(|p| rom.at(color_bank, p));
            tilesets.push(Tileset { record: at, tiles: unpack(d.get(place(0)?..)?).unwrap_or_default(), blocks: place(3)?, colors });
        }
        // Colors by day: eight sets for outside, and two groups further for inside
        let day = rom.find_bytes(&[0xFB, 0x6F, 0xB5, 0x56, 0xAD, 0x35, 0xE7, 0x1C]);
        let sets = |first: usize| -> Option<Vec<Palette>> { (0..8).map(|i| palette(rom.colors(day? + 8 * (first + i), 4)?)).collect() };
        let (outside, inside) = (sets(0), sets(24));

        // Names of the places: position on the map and a pointer
        let place = rom.find_bytes(&[0x8D, 0x84, 0x96, 0x7F, 0x81, 0x80, 0x91, 0x8A]).into_iter().chain((0..d.len() - 8).filter(|&i| d[i..i + 8] == [0x8D, 0x84, 0x96, 0x7F, 0x81, 0x80, 0x91, 0x8A]));
        let landmarks = place.into_iter().find_map(|name| {
            let word = ((name % BANK + BANK) as u16).to_le_bytes();
            let bank = name / BANK * BANK..(name / BANK + 1) * BANK;
            let at = bank.clone().find(|&i| d[i..].starts_with(&word))?;
            // The entry before is for special places.
            let start = at.checked_sub(6)?;
            (0..20).all(|i| rom.pointer(start + 4 * i + 2).is_some()).then_some((start, name / BANK))
        });

        // Groups of maps with nine bytes each
        let valid = |at: usize| {
            d.get(at..at + 9).is_some_and(|m| {
                switchable(m, 0).then_some(()).is_none() && (1..0x80).contains(&m[0]) && (m[1] as usize) < count && (1..8).contains(&m[2]) && (0x40..0x80).contains(&m[4]) && m[5] < 0x70
            })
        };
        // The pointers to them are right in front.
        let groups = (BANK..d.len() - 52).find(|&at| {
            rom.pointer(at) == Some(at % BANK + BANK + 52) && (0..26).all(|g| rom.pointer(at + 2 * g).is_some_and(|p| valid(rom.at(at / BANK, p))))
        })?;
        let mut maps: Vec<Map> = Vec::new();
        let mut numbers = HashMap::new();
        let mut raw_links = Vec::new();
        for g in 0..26 {
            let start = rom.at(groups / BANK, rom.pointer(groups + 2 * g)?);
            let next = (0..26).filter_map(|o| rom.pointer(groups + 2 * o)).map(|p| rom.at(groups / BANK, p)).filter(|p| *p > start).min();
            for n in 0..next.map_or(20, |e| (e - start) / 9) {
                let at = start + 9 * n;
                if !valid(at) {
                    break;
                }
                let [bank, tileset, kind, _, _, landmark] = d[at..at + 6] else { break };
                let Some(more) = rom.pointer(at + 3).map(|p| rom.at(bank as usize, p)) else { continue };
                let (Some(h), Some(w), Some(b), Some(p)) = (rom.byte(more + 1), rom.byte(more + 2), rom.byte(more + 3), rom.pointer(more + 4)) else { continue };
                if w == 0 || h == 0 || w as usize * h as usize > 2500 {
                    continue;
                }
                let outdoor = kind <= 2;
                let name = landmarks.and_then(|(start, bank)| {
                    let p = rom.pointer(start + 4 * landmark as usize + 2)?;
                    Some(names::place(&text(d.get(rom.at(bank, p)..)?, 24)))
                });
                let name = name.filter(|n| !n.is_empty()).unwrap_or_else(|| "Unbekannt".into());
                numbers.insert((g + 1, n + 1), maps.len());
                raw_links.push((rom.byte(more + 11).unwrap_or(0), more + 12));
                let sets = if outdoor { &outside } else { &inside };
                maps.push(Map {
                    name,
                    group: if outdoor { "Karten · Städte & Routen" } else { "Karten · Innenräume & Höhlen" },
                    key: format!("{}.{}", g + 1, n + 1),
                    header: at,
                    more,
                    behind: more + 12 + 12 * (rom.byte(more + 11).unwrap_or(0) & 15).count_ones() as usize,
                    tileset: tileset as usize,
                    w: w as usize,
                    h: h as usize,
                    blocks: rom.at(b as usize, p),
                    colors: sets.clone().map_or(Colors::One(GRAY), Colors::Sets),
                    links: Vec::new(),
                });
            }
        }
        for (i, (flags, at)) in raw_links.into_iter().enumerate() {
            let number = |at: usize| numbers.get(&(rom.byte(at)? as usize, rom.byte(at + 1)? as usize)).copied();
            let links = links(rom, flags, at, 12, number, &maps, i);
            maps[i].links = links;
        }
        Some(Self { tilesets, maps, regions: Vec::new() })
    }

    /// Follows the connections of the maps.
    fn join(&mut self, second: bool) {
        let mut seen = HashSet::new();
        for start in 0..self.maps.len() {
            if seen.contains(&start) {
                continue;
            }
            let mut places = Vec::new();
            let mut open = VecDeque::from([(start, 0, 0)]);
            while let Some((i, x, y)) = open.pop_front() {
                if !seen.insert(i) {
                    continue;
                }
                places.push((i, x, y));
                open.extend(self.maps[i].links.iter().map(|&(n, dx, dy)| (n, x + dx, y + dy)));
            }
            if places.len() > 2 {
                let johto = second && places.iter().any(|p| self.maps[p.0].name == "Neuborkia" || self.maps[p.0].name == "Dukatia City");
                self.regions.push(Region { name: if johto { "Johto" } else { "Kanto" }.into(), places });
            }
        }
        self.regions.sort_by_key(|r| std::cmp::Reverse(r.places.len()));
        for i in 1..self.regions.len() {
            let same = self.regions[..i].iter().filter(|r| r.name.starts_with(&self.regions[i].name)).count();
            if same > 0 {
                self.regions[i].name += &format!(" (Teil {})", same + 1);
            }
        }
    }

    fn draw(&self, rom: &Rom, map: &Map) -> Result<Canvas> {
        let set = self.tilesets.get(map.tileset).context("tileset")?;
        let mut out = Canvas::new(32 * map.w, 32 * map.h);
        for i in 0..map.w * map.h {
            let block = rom.data.u8_at(map.blocks + i)? as usize;
            let tiles = rom.data.sub(set.blocks + 16 * block, 16)?;
            for (k, &t) in tiles.iter().enumerate() {
                let at = (32 * (i % map.w) + 8 * (k % 4), 32 * (i / map.w) + 8 * (k / 4));
                set.draw(rom, &mut out, t, at, &map.colors);
            }
        }
        Ok(out)
    }

    pub fn picture(&self, rom: &Rom, map: usize) -> Result<Texture> {
        let map = self.maps.get(map).context("map")?;
        Ok(self.draw(rom, map)?.finish(&map.name))
    }

    pub fn region(&self, rom: &Rom, region: usize) -> Result<Texture> {
        let r = self.regions.get(region).context("region")?;
        let (x0, y0) = r.places.iter().fold((i32::MAX, i32::MAX), |m, p| (m.0.min(p.1), m.1.min(p.2)));
        let edge = |k: usize| r.places.iter().map(|p| if k == 0 { p.1 - x0 + self.maps[p.0].w as i32 } else { p.2 - y0 + self.maps[p.0].h as i32 }).max().unwrap_or(1);
        let (w, h) = (edge(0) as usize, edge(1) as usize);
        ensure!(w * h < 60_000, "the region is too large");
        let mut out = Canvas::new(32 * w, 32 * h);
        for &(i, x, y) in &r.places {
            let part = self.draw(rom, &self.maps[i])?;
            out.paste(&part, 32 * (x - x0) as usize, 32 * (y - y0) as usize);
        }
        Ok(out.finish(&r.name))
    }

    /// All tiles of a set, 16 per row
    pub fn tileset(&self, rom: &Rom, i: usize) -> Result<Texture> {
        let set = self.tilesets.get(i).context("tileset")?;
        let count = set.tiles.len() / 16;
        ensure!(count > 0, "the tileset is empty");
        let mut out = Canvas::new(128, 8 * count.div_ceil(16));
        let used = self.maps.iter().find(|m| m.tileset == i);
        let colors = used.map_or(Colors::One(GRAY), |m| m.colors.clone());
        for t in 0..count {
            // Numbers from 80 on are the second half.
            let id = if t < 0x60 { t } else { t + 0x20 };
            set.draw(rom, &mut out, id as u8, (t % 16 * 8, t / 16 * 8), &colors);
        }
        Ok(out.finish(&format!("Kacheln {i:02}")))
    }
}

impl Tileset {
    fn draw(&self, rom: &Rom, out: &mut Canvas, tile: u8, at: (usize, usize), colors: &Colors) {
        let i = if tile >= 0x80 { tile as usize - 0x20 } else { tile as usize };
        let Some(t) = self.tiles.get(16 * i..16 * i + 16) else { return };
        let palette = match colors {
            Colors::One(p) => p,
            Colors::Sets(s) => {
                let byte = self.colors.and_then(|c| rom.byte(c + tile as usize / 2)).unwrap_or(0);
                &s[(if tile % 2 == 0 { byte } else { byte >> 4 } & 7) as usize]
            }
        };
        out.tile(t, at, palette, false, false);
    }
}

/// Connections in the order north, south, west and east. Each has `size` bytes
/// that end with the shift along the edge in half blocks and a pointer.
fn links(
    rom: &Rom, flags: u8, mut at: usize, size: usize, number: impl Fn(usize) -> Option<usize>, maps: &[Map], own: usize,
) -> Vec<(usize, i32, i32)> {
    let mut out = Vec::new();
    for bit in [8, 4, 2, 1] {
        if flags & bit == 0 {
            continue;
        }
        let shift = |back: usize| -(rom.byte(at + size - back).unwrap_or(0) as i8 as i32) / 2;
        if let Some(n) = number(at) {
            let (me, other) = (&maps[own], &maps[n]);
            let (y, x) = (shift(4), shift(3));
            out.push(match bit {
                8 => (n, x, -(other.h as i32)),
                4 => (n, x, me.h as i32),
                2 => (n, -(other.w as i32), y),
                _ => (n, me.w as i32, y),
            });
        }
        at += size;
    }
    out
}
