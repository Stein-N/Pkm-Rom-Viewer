//! Asset catalog of a Game Boy game.

use super::data;
use super::maps::Maps;
use super::music::{Kind as Tone, Player, Track};
use super::names;
use super::pics::{self, Pic};
use super::rom::{BANK, Canvas, GRAY, Palette, Rom, best_list, capitalized, cut_out, titles};
use crate::audio::Sound;
use crate::gamedata::Dataset;
use crate::games;
use crate::bytes::Bytes;
use crate::library::{Asset, Kind, LoadedModel, Source};
use crate::scene::Texture;
use crate::species;
use crate::once::once;
use anyhow::{Context, Result, bail};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, OnceLock};

enum Loc {
    /// Position, size of a side for the second generation, colors
    Picture(usize, usize, Vec<(&'static str, Palette)>),
    /// Position, number of pictures of 16 x 16 pixels, colors
    Figure(usize, usize, Palette),
    Tileset(usize),
    Map(usize),
    Region(usize),
    Sound(Track),
}

pub struct GbSource {
    rom: Rom,
    maps: Maps,
    player: Player,
    assets: Vec<Asset>,
    locs: Vec<Loc>,
    title: String,
    /// Read when first needed
    data: OnceLock<Arc<Dataset>>,
}

/// First entry of the table with the values of all Pokémon
const BULBASAUR: [u8; 6] = [1, 45, 49, 49, 45, 65];
const MEW: [u8; 6] = [151, 100, 100, 100, 100, 100];

impl GbSource {
    pub fn open(path: &Path) -> Result<Self> {
        let rom = Rom::open(path)?;
        let colors = super_palettes(&rom);
        let maps = Maps::read(&rom, colors);
        let player = Player::new(&rom);
        let mut out = Self { rom, maps, player, assets: Vec::new(), locs: Vec::new(), title: games::identify(path).title, data: OnceLock::new() };
        if out.rom.second {
            out.second_generation();
        } else {
            out.first_generation(colors);
        }
        out.add_maps();
        out.add_sounds();
        if out.assets.is_empty() {
            bail!("In dieser Game-Boy-ROM wurden keine bekannten Daten gefunden. Unterstützt werden die Pokémon-Editionen Rot bis Kristall.");
        }
        Ok(out)
    }

    fn add(&mut self, kind: Kind, group: &str, name: String, path: String, loc: Loc) {
        self.assets.push(Asset { kind, group: group.into(), name, path });
        self.locs.push(loc);
    }

    fn first_generation(&mut self, colors: Option<usize>) {
        let rom = &self.rom;
        let color = |i: usize| -> Option<Palette> { rom.colors(colors? + 8 * i, 4)?.try_into().ok() };
        // Colors of each Pokémon for the Super Game Boy
        let by_species = rom.find_bytes(&[0x10, 0x16, 0x16, 0x16, 0x12, 0x12, 0x12, 0x13, 0x13, 0x13]);
        let values = rom.find_bytes(&BULBASAUR);
        let mew = rom.find_bytes(&MEW);
        let order = rom.find_bytes(&[112, 115, 32, 35, 21]);
        let mut found = Vec::new();
        for id in 1..=151usize {
            let own = values.map(|v| v + 28 * (id - 1)).filter(|v| rom.byte(*v) == Some(id as u8));
            let Some(at) = own.or(mew.filter(|_| id == 151)) else { continue };
            let Some(size) = rom.byte(at + 10) else { continue };
            // The program keeps the pictures of neighbors in one bank.
            let index = order.and_then(|o| rom.data[o..].iter().take(190).position(|n| *n as usize == id)).map_or(0, |i| i + 1);
            let likely = match index {
                0x15 => 1,
                ..0x1F => 9,
                0x1F..0x4A => 10,
                0x4A..0x74 => 11,
                0x74..0x99 => 12,
                _ => 13,
            };
            let palette = by_species.and_then(|b| color(rom.byte(b + id)? as usize)).unwrap_or(GRAY);
            for (side, offset, path) in [("vorne", 11, "front"), ("hinten", 13, "back")] {
                let Some(p) = rom.pointer(at + offset) else { continue };
                let fits = |bank: &usize| {
                    let d = rom.data.get(rom.at(*bank, p)..).unwrap_or(&[]);
                    (offset == 13 || d.first() == Some(&size)) && pics::first(d).is_ok_and(|p| p.w == p.h && p.w >= 4 && p.w <= 7)
                };
                if let Some(bank) = [likely, 9, 10, 11, 12, 13].iter().find(|b| fits(b)) {
                    found.push((format!("{} – {side}", species::label(id)), format!("pokemon/{id}/{path}"), rom.at(*bank, p), palette));
                }
            }
        }
        // Money is given in tens: 15, 10 and 15 for the first three
        let trainers = (0..rom.data.len() - 16).find(|&i| {
            let e = &rom.data[i..];
            [(0, 0x15), (5, 0x10), (10, 0x15)].iter().all(|(k, m)| e[k + 2..k + 5] == [0, *m, 0] && (0x40..0x80).contains(&e[k + 1]))
        });
        // "YOUNGSTER", then "BUG"
        let names = best_list(rom, &[0x98, 0x8E, 0x94, 0x8D, 0x86, 0x92, 0x93, 0x84, 0x91, 0x50, 0x81, 0x94, 0x86], 47);
        let names: Vec<String> = names.iter().map(|n| capitalized(n)).collect();
        let mut people = Vec::new();
        if let Some(table) = trainers {
            let fits = |bank: usize, i: usize| {
                rom.pointer(table + 5 * i).map(|p| rom.at(bank, p)).filter(|&at| pics::first(rom.data.get(at..).unwrap_or(&[])).is_ok_and(|p| (p.w, p.h) == (7, 7)))
            };
            let bank = (1..rom.data.len() / BANK).find(|&b| (0..8).all(|i| fits(b, i).is_some()));
            for i in 0..47 {
                if let Some(at) = bank.and_then(|b| fits(b, i)) {
                    let name = names.get(i).map_or("", String::as_str);
                    people.push((format!("{:02} {name}", i + 1), format!("trainer/{}", i + 1), at, color(0x10).unwrap_or(GRAY)));
                }
            }
        }
        // Position, length and bank of the people on the maps
        let figures = rom.table(4, 60, |e| (0x40..0x80).contains(&e[1]) && matches!(e[2], 0xC0 | 0x40) && (1..0x40).contains(&e[3]));
        let mut figure_list = Vec::new();
        for i in 0..figures.map_or(0, |f| f.1) {
            let at = figures.map_or(0, |f| f.0) + 4 * i;
            let (Some(p), Some(&[_, _, size, bank])) = (rom.pointer(at), rom.data.get(at..at + 4).and_then(|e| <&[u8; 4]>::try_from(e).ok())) else { continue };
            // Pictures of walking follow those of standing.
            figure_list.push((format!("Figur {:02}", i + 1), format!("figure/{}", i + 1), rom.at(bank as usize, p), if size == 0xC0 { 6 } else { 1 }));
        }
        for (name, path, at, colors) in found {
            self.add(Kind::Texture, "Pokémon-Sprites", name, path, Loc::Picture(at, 0, vec![("Normal", colors)]));
        }
        for (name, path, at, colors) in people {
            self.add(Kind::Texture, "Trainer", name, path, Loc::Picture(at, 0, vec![("Normal", colors)]));
        }
        for (name, path, at, count) in figure_list {
            // The console shows the second and third color lighter for figures.
            self.add(Kind::Texture, "Overworld-Sprites", name, path, Loc::Figure(at, count, [GRAY[0], GRAY[0], GRAY[1], GRAY[3]]));
        }
    }

    fn second_generation(&mut self) {
        let rom = &self.rom;
        let crystal = rom.title.starts_with("PM_CRYSTAL");
        // Banks of the pictures are stored in a changed form.
        let bank = |b: usize| match b {
            b if crystal => b + 0x36,
            0x13 => 0x1F,
            0x14 => 0x20,
            0x1F => 0x2E,
            b => b,
        };
        let place = |at: usize| Some(rom.at(bank(rom.byte(at)? as usize), rom.pointer(at + 1)?)).filter(|p| *p < rom.data.len());
        let decodes = |at: usize, side: usize| place(at).filter(|&p| pics::second(&rom.data[p..], side).is_ok());
        let values = rom.find_bytes(&BULBASAUR);
        let side = |id: usize| values.and_then(|v| rom.byte(v + 32 * (id - 1) + 17)).map_or(7, |s| (s & 15) as usize);
        let table = rom.table(3, 400, |e| (1..0x40).contains(&e[0]) && (0x40..0x80).contains(&e[2])).map(|t| t.0);
        // ld l, a / ld h, 0 / add hl, hl (3 x) / ld bc, colors / add hl, bc / ret
        let last = |pattern: &[i16]| {
            let mut from = 2 * BANK;
            let mut out = None;
            while let Some(at) = rom.find(from..3 * BANK, pattern) {
                out = rom.pointer(at + pattern.len() - 4).map(|p| rom.at(2, p));
                from = at + 1;
            }
            out
        };
        let colors = last(&[0x6F, 0x26, 0, 0x29, 0x29, 0x29, 0x01, -1, -1, 9, 0xC9]);
        let trainer_colors = last(&[0x6F, 0x26, 0, 0x29, 0x29, 0x01, -1, -1, 9, 0xC9]);
        let full = |at: Option<usize>| -> Palette {
            at.and_then(|a| rom.colors(a, 2)).map_or(GRAY, |c| [[255; 3], c[0], c[1], [0; 3]])
        };
        let looks = |id: usize| {
            let at = colors.map(|c| c + 8 * id);
            vec![("Normal", full(at)), ("Schillernd", full(at.map(|a| a + 4)))]
        };
        let mut found = Vec::new();
        for id in 1..=251usize {
            let Some(t) = table.filter(|_| id != 201) else { continue };
            for (word, k, size, path) in [("vorne", 0, side(id), "front"), ("hinten", 3, 6, "back")] {
                if let Some(p) = decodes(t + 6 * (id - 1) + k, size) {
                    found.push(("Pokémon-Sprites", format!("{} – {word}", species::label(id)), format!("pokemon/{id}/{path}"), p, size, looks(id)));
                }
            }
        }
        // Unown has a table with its 26 letters at the start of a bank.
        let letters = (1..rom.data.len() / BANK).map(|b| b * BANK).filter(|b| Some(*b) != table);
        let unown = letters.into_iter().find(|&t| (0..26).all(|i| decodes(t + 6 * i, side(201)).is_some() && decodes(t + 6 * i + 3, 6).is_some()));
        for i in 0..if unown.is_some() { 26 } else { 0 } {
            let letter = (b'A' + i as u8) as char;
            for (word, k, size, path) in [("vorne", 0, side(201), "front"), ("hinten", 3, 6, "back")] {
                if let Some(p) = unown.and_then(|t| decodes(t + 6 * i + k, size)) {
                    let name = format!("{} · {letter} – {word}", species::label(201));
                    found.push(("Pokémon-Sprites · Formen", name, format!("pokemon/201/{letter}/{path}"), p, size, looks(201)));
                }
            }
        }
        // "LEADER" five times
        let leader = [0x8B, 0x84, 0x80, 0x83, 0x84, 0x91, 0x50].repeat(5);
        let names = rom.find_bytes(&leader).map(|n| titles(&rom.data, n, 67)).unwrap_or_default();
        let banks = (1..rom.data.len() / BANK).map(|b| b * BANK);
        let people = banks.into_iter().find(|&t| Some(t) != table && Some(t) != unown && (0..60).all(|i| decodes(t + 3 * i, 7).is_some()));
        for i in 0..67 {
            if let Some(p) = people.and_then(|t| decodes(t + 3 * i, 7)) {
                let class = names.get(i).map_or("", String::as_str);
                let who = names::person(i + 1).map_or(String::new(), |n| format!(" ({n})"));
                let look = vec![("Normal", full(trainer_colors.map(|c| c + 4 * (i + 1))))];
                found.push(("Trainer", format!("{:02} {class}{who}", i + 1), format!("trainer/{}", i + 1), p, 7, look));
            }
        }
        // Position, length, bank, kind of movement and colors of the people on the maps
        let figures = rom.table(6, 60, |e| {
            (0x40..0x80).contains(&e[1]) && matches!(e[2], 0xC0 | 0x40) && (0x10..0x80).contains(&e[3]) && (1..4).contains(&e[4]) && e[5] < 8
        });
        // Colors by day; the first is red
        let figure_colors = rom.find_bytes(&[0xFB, 0x6F, 0x7F, 0x2A, 0xFF, 0x04, 0, 0]);
        let mut figure_list = Vec::new();
        for i in 0..figures.map_or(0, |f| f.1) {
            let at = figures.map_or(0, |f| f.0) + 6 * i;
            let (Some(p), Some(&[_, _, _, bank, kind, color])) = (rom.pointer(at), rom.data.get(at..at + 6).and_then(|e| <&[u8; 6]>::try_from(e).ok())) else { continue };
            let colors = figure_colors.and_then(|c| rom.colors(c + 8 * color as usize, 4)?.try_into().ok()).unwrap_or(GRAY);
            let count = [6, 3, 1][kind as usize - 1];
            figure_list.push((format!("Figur {:03}", i + 1), format!("figure/{}", i + 1), rom.at(bank as usize, p), count, colors));
        }
        for (group, name, path, at, size, colors) in found {
            self.add(Kind::Texture, group, name, path, Loc::Picture(at, size, colors));
        }
        for (name, path, at, count, colors) in figure_list {
            self.add(Kind::Texture, "Overworld-Sprites", name, path, Loc::Figure(at, count, colors));
        }
    }

    fn add_maps(&mut self) {
        let regions: Vec<String> = self.maps.regions.iter().map(|r| r.name.clone()).collect();
        for (i, name) in regions.into_iter().enumerate() {
            self.add(Kind::Texture, "Karten · Gesamte Welt", name, format!("region/{i}"), Loc::Region(i));
        }
        let maps: Vec<_> = self.maps.maps.iter().map(|m| (m.group, m.name.clone(), m.key.clone())).collect();
        for (i, (group, name, key)) in maps.into_iter().enumerate() {
            self.add(Kind::Texture, group, name, format!("map/{key}"), Loc::Map(i));
        }
        for i in 0..self.maps.tileset_count() {
            self.add(Kind::Texture, "Karten-Texturen", format!("Kacheln {i:02}"), format!("tileset/{i}"), Loc::Tileset(i));
        }
    }

    fn add_sounds(&mut self) {
        let mut places: HashMap<usize, usize> = HashMap::new();
        for t in std::mem::take(&mut self.player.tracks) {
            let (group, name, path) = match t.kind {
                Tone::Music => {
                    let place = places.entry(t.bank).or_default();
                    let name = names::song(self.rom.second, t.bank, *place);
                    *place += 1;
                    let number = if self.rom.second { format!("{:03}", t.id) } else { format!("{:02X}-{:02X}", t.bank, t.id) };
                    ("Musik", name.map_or_else(|| format!("Lied {number}"), |n| format!("{number} {n}")), "music")
                }
                _ => ("Effekte · Weitere", format!("Effekt {:02X}-{:02X}", t.bank, t.id), "effect"),
            };
            self.add(Kind::Sound, group, name, format!("{path}/{:x}/{:x}", t.bank, t.id), Loc::Sound(t));
        }
        for (id, t) in self.cries() {
            self.add(Kind::Sound, "Pokémon-Rufe", species::label(id), format!("cry/{id}"), Loc::Sound(t));
        }
    }

    fn cries(&self) -> Vec<(usize, Track)> {
        let rom = &self.rom;
        let mut out = Vec::new();
        if rom.second {
            // ld a, bank / switch / ld hl, cries / add hl, bc (6 x)
            let at = rom.find(0..BANK, &[0x3E, -1, 0xD7, 0x21, -1, -1, 9, 9, 9, 9, 9, 9, 0x5E]);
            let table = at.and_then(|a| Some(rom.at(rom.byte(a + 1)? as usize, rom.pointer(a + 4)?)));
            for id in 1..=251 {
                let word = |k: usize| rom.data.u16_at(table? + 6 * (id - 1) + 2 * k).ok();
                if let (Some(cry), Some(pitch), Some(length)) = (word(0), word(1), word(2)) {
                    out.push((id, Track { kind: Tone::Cry, bank: 0, id: cry as usize, pitch, length }));
                }
            }
            return out;
        }
        let order = rom.find_bytes(&[112, 115, 32, 35, 21]);
        let table = rom.find_bytes(&[0x11, 0, 0x80, 3, 0, 0x80, 0, 0, 0x80]);
        for i in 0..190 {
            let id = order.and_then(|o| rom.byte(o + i)).unwrap_or(0) as usize;
            let Some(&[cry, pitch, length]) = table.and_then(|t| rom.data.get(t + 3 * i..t + 3 * i + 3)).and_then(|e| <&[u8; 3]>::try_from(e).ok()) else { continue };
            if (1..=151).contains(&id) {
                out.push((id, Track { kind: Tone::Cry, bank: 0, id: cry as usize * 3 + 0x14, pitch: pitch.into(), length: length.into() }));
            }
        }
        out.sort_by_key(|c| c.0);
        out
    }

    fn picture(&self, at: usize, side: usize) -> Result<Pic> {
        let d = self.rom.data.get(at..).context("picture")?;
        if self.rom.second { pics::second(d, side) } else { pics::first(d) }
    }
}

/// Colors for the Super Game Boy: many sets with the same first color
fn super_palettes(rom: &Rom) -> Option<usize> {
    if rom.second {
        return None;
    }
    let same = |i: usize, n: usize| rom.data[i..i + 2] == rom.data[i + 8 * n..i + 8 * n + 2];
    let bright = |i: usize| rom.colors(i, 4).is_some_and(|c| c[0].iter().all(|v| *v > 200) && c[3].iter().all(|v| *v < 60) && c[1] != c[0]);
    let colorful = |i: usize| (0..35).filter_map(|n| rom.colors(i + 8 * n, 4)).map(|c| c[1]).collect::<HashSet<_>>().len() > 10;
    (0..rom.data.len().checked_sub(36 * 8)?).find(|&i| bright(i) && (1..35).all(|n| same(i, n)) && colorful(i))
}

impl Source for GbSource {
    fn unit(&self) -> f32 {
        1.0
    }
    fn title(&self) -> String {
        self.title.clone()
    }
    fn platform(&self) -> &'static str {
        "Game Boy"
    }
    fn assets(&self) -> &[Asset] {
        &self.assets
    }
    fn has_data(&self) -> bool {
        true
    }
    fn data(&self) -> Option<Arc<Dataset>> {
        Some(once(&self.data, || Arc::new(data::read(&self.rom, &self.maps))).clone())
    }
    fn load_model(&self, _asset: usize, _variant: usize) -> Result<LoadedModel> {
        bail!("Game-Boy-Spiele enthalten keine 3D-Modelle.")
    }

    fn load_textures(&self, asset: usize) -> Result<Vec<Texture>> {
        match self.locs.get(asset).context("asset")? {
            Loc::Picture(at, side, looks) => {
                let pic = self.picture(*at, *side)?;
                let draw = |(name, colors): &(&str, Palette)| {
                    let mut t = pic.draw(colors).finish(name);
                    cut_out(&mut t, colors[0]);
                    t
                };
                Ok(looks.iter().map(draw).collect())
            }
            Loc::Figure(at, count, colors) => {
                let d = self.rom.data.sub(*at, 64 * count)?;
                let mut c = Canvas::new(16 * count, 16);
                for (i, t) in d.chunks_exact(16).enumerate() {
                    c.tile(t, (i / 4 * 16 + i % 2 * 8, i % 4 / 2 * 8), colors, true, false);
                }
                Ok(vec![c.finish("Figur")])
            }
            Loc::Tileset(i) => Ok(vec![self.maps.tileset(&self.rom, *i)?]),
            Loc::Map(i) => Ok(vec![self.maps.picture(&self.rom, *i)?]),
            Loc::Region(i) => Ok(vec![self.maps.region(&self.rom, *i)?]),
            Loc::Sound(_) => bail!("not a texture"),
        }
    }

    fn load_sound(&self, asset: usize) -> Result<Sound> {
        match self.locs.get(asset).context("asset")? {
            Loc::Sound(t) => self.player.play(*t),
            _ => bail!("not a sound"),
        }
    }
}
