//! Pokémon, trainers and items: finds their tables and names them.

use super::rom::{Rom, Tagged};
use super::source::{Entry, texture};
use super::text::{self, capitalized};
use super::tiles::{Canvas, Color, colors, frames};
use crate::bytes::Bytes;
use crate::scene::Texture;
use crate::species;
use anyhow::{Context, Result};
use std::collections::BTreeMap;

/// Colors of a sprite: name, place of the palette and group of 16 colors in it
#[derive(Clone, Debug)]
pub struct Paint {
    pub name: &'static str,
    pub at: usize,
    pub bank: usize,
}

/// Sprite whose tiles follow one another
#[derive(Clone, Debug)]
pub struct Sheet {
    pub at: usize,
    /// Bytes of the unpacked tiles
    pub size: usize,
    /// Bytes before the first picture
    pub skip: usize,
    /// Size of a picture in tiles
    pub frame: (usize, usize),
    pub columns: usize,
    /// Every picture becomes a texture of its own.
    pub split: bool,
    pub paints: Vec<Paint>,
}

impl Sheet {
    pub fn draw(&self, rom: &Rom) -> Result<Vec<Texture>> {
        // Some sheets are a little shorter than their table says.
        let tiles = match rom.packed(self.at) {
            Some(_) => rom.unpack(self.at)?,
            None => rom.data.sub(self.at, self.skip + self.size)?.to_vec(),
        };
        let end = (self.skip + self.size).min(tiles.len());
        let tiles = tiles.get(self.skip..end).filter(|t| t.len() >= 32).context("Grafik fehlt")?;
        let paint = |p: &Paint| -> Result<Vec<Color>> {
            let d = rom.load(p.at, 32 * (p.bank + 1))?;
            Ok(colors(d.sub(32 * p.bank, 32)?))
        };
        let part = 32 * self.frame.0 * self.frame.1;
        let parts: Vec<&[u8]> = if self.split { tiles.chunks(part).collect() } else { vec![tiles] };
        let mut out = Vec::new();
        for (i, part) in parts.into_iter().enumerate() {
            for p in &self.paints {
                let name = if i == 0 { p.name.to_owned() } else { format!("{} · Bild {}", p.name, i + 1) };
                let t = frames(part, self.frame, self.columns, &paint(p)?).texture(&name, "4 Bit");
                // Forms and eggs leave their second picture empty.
                if i == 0 || !t.is_invisible() {
                    out.push(t);
                }
            }
        }
        Ok(out)
    }
}

/// One color per pixel, 16 pixels wide
pub fn footprint(rom: &Rom, at: usize) -> Result<Texture> {
    let d = rom.data.sub(at, 32)?;
    let mut c = Canvas::new(16, 16);
    for i in 0..256 {
        let tile = i / 128 * 2 + i / 8 % 2;
        if d[8 * tile + i / 16 % 8] >> (i % 8) & 1 != 0 {
            c.pixels[i] = [0, 0, 0, 255];
        }
    }
    Ok(c.texture("Grafik", "1 Bit"))
}

/// Number of the entries for Pokémon in all tables
const POKEMON: usize = 440;
/// Entries that repeat the picture of an unknown Pokémon
const UNUSED: std::ops::Range<usize> = 252..277;
const EGG: usize = 412;
const UNOWN: usize = 201;
const CASTFORM: usize = 351;
const DEOXYS: usize = 386;

/// Which Pokémon stands at each place of the tables: the games sort those of
/// the third generation in their own way.
pub struct Order(Vec<u16>);

impl Order {
    pub fn read(rom: &Rom) -> Result<Self> {
        let first: Vec<u8> = (1..=251u16).flat_map(u16::to_le_bytes).collect();
        let d = &rom.data;
        let start = |o: &usize| d[*o..].starts_with(&first) && d.u16_at(o + 2 * UNUSED.end - 2).is_ok_and(|v| v == 252);
        let at = (0..d.len()).step_by(2).filter(|o| d[*o] == 1).find(start).context("Reihenfolge der Pokémon fehlt")?;
        Ok(Self(rom.u16s(at, EGG - 1)?))
    }

    /// National number
    pub fn number(&self, place: usize) -> Option<usize> {
        let number = *self.0.get(place.checked_sub(1)?)? as usize;
        (!UNUSED.contains(&place) && (1..=DEOXYS).contains(&number)).then_some(number)
    }

    /// Places of the Pokémon with the number of their cry. That of the third
    /// generation follows the National Dex in another order again.
    pub fn cries(&self, rom: &Rom) -> Vec<(usize, usize)> {
        let count = EGG - UNUSED.end;
        // They are counted from 0, unlike the numbers of the National Dex, and
        // two are left out.
        let later = UNUSED.start - 1..UNUSED.start + 1 + count;
        let fits = |o: usize| {
            let mut seen = vec![false; later.len()];
            let new = |v: &u16| later.contains(&(*v as usize)) && !std::mem::replace(&mut seen[*v as usize - later.start], true);
            rom.u16s(o, count).is_ok_and(|l| l.contains(&(later.start as u16)) && l.iter().all(new))
        };
        // The first entries rule out nearly all places at once.
        let likely = |o: usize| rom.u16s(o, 2).is_ok_and(|l| l[0] != l[1] && l.iter().all(|v| later.contains(&(*v as usize))));
        let list = (0..rom.data.len()).step_by(2).find(|&o| likely(o) && fits(o)).and_then(|o| rom.u16s(o, count).ok());
        let third = list.into_iter().flatten().zip(UNUSED.end..).map(|(cry, place)| (place, cry as usize));
        (1..UNUSED.start).map(|place| (place, place - 1)).chain(third).collect()
    }

    /// Path, name and whether it is one of several forms
    pub fn who(&self, place: usize) -> Option<(String, String, bool)> {
        let letter = |i: usize| match i {
            26 => ("ausrufezeichen".to_owned(), "!".to_owned()),
            27 => ("fragezeichen".to_owned(), "?".to_owned()),
            i => {
                let c = (b'A' + i as u8) as char;
                (c.to_ascii_lowercase().to_string(), c.to_string())
            }
        };
        let unown = |i: usize| {
            let (path, name) = letter(i);
            (format!("{UNOWN}/{path}"), format!("{} · {name}", species::label(UNOWN)), i > 0)
        };
        Some(match place {
            0 => ("0".into(), "000 Unbekannt".into(), true),
            UNOWN => unown(0),
            EGG => ("ei".into(), "Ei".into(), true),
            413..POKEMON => unown(place - EGG),
            _ => {
                let n = self.number(place)?;
                (n.to_string(), species::label(n), false)
            }
        })
    }
}

const SPRITES: &str = "Pokémon-Sprites";
const FORMS: &str = "Pokémon-Sprites · Formen";

pub fn pokemon(rom: &Rom, order: &Order) -> Vec<Entry> {
    let tables: Vec<usize> = rom.sheets(0, POKEMON).into_iter().map(|t| t.0).collect();
    let palettes = |first| rom.palettes(first, POKEMON).first().map(|t| t.0);
    let (Some(normal), Some(shiny)) = (palettes(0), palettes(500)) else { return Vec::new() };
    let [front, back, moving @ ..] = &tables[..] else { return Vec::new() };
    // Emerald has fronts with two pictures in a third table.
    let front = moving.first().unwrap_or(front);
    let mut out = Vec::new();
    for (table, side, label) in [(*front, "front", "vorne"), (*back, "back", "hinten")] {
        for place in 0..POKEMON {
            let Some((path, name, form)) = order.who(place) else { continue };
            let (Ok(s), Ok(n), Ok(c)) = (rom.sheet(table, place), rom.palette(normal, place), rom.palette(shiny, place)) else { continue };
            let size = rom.packed(s.at).unwrap_or(s.size);
            let sheet = |skip: usize, size: usize, bank: usize| Sheet {
                at: s.at,
                size,
                skip,
                frame: (8, 8),
                columns: 1,
                split: true,
                paints: [("Normal", n.at), ("Schillernd", c.at)].map(|(name, at)| Paint { name, at, bank }).into(),
            };
            let group = if form { FORMS } else { SPRITES };
            let entry = |group: &str, path: String, name: String, sheet| texture(group, format!("sprite/{path}"), name, Picture::Sheet(sheet));
            let number = order.number(place).unwrap_or(0);
            let one = 0x800;
            // Those with other forms have one picture and palette per form.
            let forms: &[(&str, &str)] = match number {
                CASTFORM => &[("sonne", "Sonnenform"), ("regen", "Regenform"), ("schnee", "Schneeform")],
                DEOXYS if size > one => match rom.code.get(..3) {
                    Some("BPR") => &[("angriff", "Angriffsform")],
                    Some("BPG") => &[("verteidigung", "Verteidigungsform")],
                    _ => &[("initiative", "Initiativeform")],
                },
                _ => &[],
            };
            let own = if forms.is_empty() { size } else { one };
            out.push(entry(group, format!("{path}/{side}"), format!("{name} – {label}"), sheet(0, own, 0)));
            for (i, (key, form)) in (1..).zip(forms).take_while(|(i, _)| i * one < size) {
                let bank = if number == CASTFORM { i } else { 0 };
                out.push(entry(FORMS, format!("{path}/{key}/{side}"), format!("{name} · {form} – {label}"), sheet(i * one, one, bank)));
            }
        }
    }
    out
}

/// Icons and footprints
pub fn small(rom: &Rom, order: &Order) -> Vec<Entry> {
    // The palettes follow the table of icons and the palette of each icon.
    let Some(&(palettes, _)) = rom.palettes(56000, 3).first() else { return Vec::new() };
    let Some(table) = palettes.checked_sub(5 * POKEMON) else { return Vec::new() };
    let icon = |place: usize| rom.follow(table + 4 * place);
    let mut out = Vec::new();
    for place in 0..POKEMON {
        let (Ok(at), Some((path, name, _))) = (icon(place), order.who(place)) else { continue };
        let bank = rom.data[palettes - POKEMON + place] as usize;
        let Ok(palette) = rom.palette(palettes, bank) else { continue };
        let paints = vec![Paint { name: "Symbol", at: palette.at, bank: 0 }];
        let sheet = Sheet { at, size: 0x400, skip: 0, frame: (4, 4), columns: 2, split: false, paints };
        out.push(texture("Pokémon-Icons", format!("icon/{path}"), name, Picture::Sheet(sheet)));
    }
    // The footprint of a Pokémon lies behind its icon.
    let fits = |i: usize, k: usize| rom.place(rom.word(i)).is_some() && (k > 40 || icon(k + 1).is_ok_and(|a| rom.place(rom.word(i)) == Some(a + 0x400)));
    if let Some(&(feet, count)) = rom.tables(1, 41, fits).first() {
        for place in 1..EGG.min(count + 1) {
            let Some(n) = order.number(place) else { continue };
            // Some leave none.
            if let Some(at) = rom.follow(feet + 4 * (place - 1)).ok().filter(|a| rom.data.sub(*a, 32).is_ok_and(|d| d.iter().any(|b| *b != 0))) {
                out.push(texture("Pokémon-Fußabdrücke", format!("footprint/{n}"), species::label(n), Picture::Footprint(at)));
            }
        }
    }
    out
}

/// Words per item: name, number, price, description and what it does
const ITEM: usize = 44;

/// Names of the items by their number
pub fn items(rom: &Rom) -> Vec<String> {
    let numbered = |o: usize, k: usize| rom.data.u16_at(o + ITEM * k + 14).is_ok_and(|v| v as usize == k) && rom.follow(o + ITEM * k + 20).is_ok();
    let table = (0..rom.data.len()).step_by(4).find(|&o| (0..40).all(|k| numbered(o, k)));
    let name = |o| text::decode(rom.from(o), 14).map(|n| capitalized(&n)).unwrap_or_default();
    // Unused items have the number 0.
    let real = |o: usize| (0..2).any(|k| rom.follow(o + ITEM * k + 20).is_ok());
    table.map_or_else(Vec::new, |t| (0..600).map(|k| t + ITEM * k).take_while(|o| real(*o)).map(name).collect())
}

fn icon_table(rom: &Rom) -> Option<(usize, usize)> {
    let packed = |i: usize, sizes: &[usize]| rom.aligned(rom.word(i)).and_then(|a| rom.packed(a)).is_some_and(|n| sizes.contains(&n));
    let tables = rom.tables(2, 100, |i, _| packed(i, &[0x120, 0x200]) && packed(i + 1, &[0x20]));
    tables.into_iter().max_by_key(|t| t.1)
}

/// For every item the first one with the same icon; only that is listed.
pub fn shared_icons(rom: &Rom) -> Vec<usize> {
    let Some((table, count)) = icon_table(rom) else { return Vec::new() };
    let look = |i: usize| rom.data.get(table + 8 * i..table + 8 * i + 8);
    (0..count).map(|i| (0..i).find(|k| look(*k) == look(i)).unwrap_or(i)).collect()
}

pub fn item_icons(rom: &Rom, items: &[String]) -> Vec<Entry> {
    let Some((table, count)) = icon_table(rom) else { return Vec::new() };
    // Items that share a picture, such as machines, are listed once.
    let mut seen: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    let mut out: Vec<Entry> = Vec::new();
    for i in 0..count {
        let (Ok(at), Ok(palette)) = (rom.follow(table + 8 * i), rom.follow(table + 8 * i + 4)) else { continue };
        let name = items.get(i).map(String::as_str).filter(|n| n.chars().any(char::is_alphanumeric));
        if let Some(&first) = seen.get(&(at, palette)) {
            let known = &mut out[first].asset.name;
            if name.is_some_and(|n| !known.ends_with(n)) && !known.ends_with('…') {
                *known += " …";
            }
            continue;
        }
        seen.insert((at, palette), out.len());
        let name = match (i, name) {
            (0, _) => "000 Unbekannt".into(),
            (_, Some(n)) => format!("{i:03} {n}"),
            _ if i + 1 == count => "Zurück-Pfeil".into(),
            _ => format!("{i:03}"),
        };
        let side = if rom.packed(at) == Some(0x200) { 4 } else { 3 };
        let paints = vec![Paint { name: "Symbol", at: palette, bank: 0 }];
        let sheet = Sheet { at, size: 32 * side * side, skip: 0, frame: (side, side), columns: 1, split: false, paints };
        out.push(texture("Items", format!("item/{i}"), name, Picture::Sheet(sheet)));
    }
    out
}

/// Who a picture of trainers shows: class and names of all with that picture
fn trainers(rom: &Rom, pictures: usize) -> BTreeMap<usize, String> {
    const STRIDE: usize = 40;
    let d = &rom.data;
    let fits = |i: usize, _: usize| {
        let head = rom.word(i).to_le_bytes();
        head[0] < 4 && (head[3] as usize) < pictures && (1..=6).contains(&rom.word(i + 8)) && rom.aligned(rom.word(i + 9)).is_some()
    };
    let Some(&(table, count)) = rom.tables(STRIDE / 4, 100, fits).iter().max_by_key(|t| t.1) else { return BTreeMap::new() };
    let mut people: BTreeMap<usize, (usize, Vec<String>)> = BTreeMap::new();
    let mut highest = 0;
    for o in (0..count).map(|k| table + STRIDE * k) {
        let class = d[o + 1] as usize;
        highest = highest.max(class);
        let person = people.entry(d[o + 3] as usize).or_insert((class, Vec::new()));
        if let Some(name) = text::decode(&d[o + 4..], 12).filter(|n| !person.1.contains(n)) {
            person.1.push(name);
        }
    }
    // The first two classes have the same name.
    let same = |o: usize| d.get(o..o + 13).is_some_and(|a| d.get(o + 13..o + 26) == Some(a));
    let classes = text::lists(rom, 13, highest + 1).into_iter().find(|c| c.1 < 200 && same(c.0));
    let class = |i: usize| classes.and_then(|(at, _)| text::decode(rom.from(at + 13 * i), 13)).map_or("Trainer".into(), |n| capitalized(&n));
    let label = |(c, names): (usize, Vec<String>)| match &names[..] {
        [one] if !one.is_empty() => format!("{} {}", class(c), capitalized(one)),
        _ => class(c),
    };
    people.into_iter().map(|(p, who)| (p, label(who))).collect()
}

pub fn trainer_pictures(rom: &Rom) -> Vec<Entry> {
    let mut out = Vec::new();
    let all = rom.sheets(0, 3);
    // The size in the table of some pictures is wrong.
    let size = |s: Tagged| rom.packed(s.at).unwrap_or(s.size);
    let sizes = |t: &(usize, usize), good: &dyn Fn(usize) -> bool| (0..t.1).all(|k| rom.sheet(t.0, k).is_ok_and(|s| good(size(s))));
    let paired = |t: &(usize, usize)| {
        let list = rom.palettes(0, t.1);
        list.into_iter().find(|p| p.0 > t.0 && p.1 == t.1).map(|p| p.0)
    };
    let mut add = |group: &str, key: &str, (table, palettes, count): (usize, usize, usize), names: &dyn Fn(usize) -> String| {
        for k in 0..count {
            let (Ok(s), Ok(p)) = (rom.sheet(table, k), rom.palette(palettes, k)) else { continue };
            let paints = vec![Paint { name: "Bild", at: p.at, bank: 0 }];
            let sheet = Sheet { at: s.at, size: size(s), skip: 0, frame: (8, 8), columns: 8, split: false, paints };
            out.push(texture(group, format!("{key}/{k}"), names(k), Picture::Sheet(sheet)));
        }
    };
    if let Some(t) = all.iter().find(|t| (50..POKEMON).contains(&t.1) && sizes(t, &|s| s == 0x800))
        && let Some(p) = paired(t)
    {
        let people = trainers(rom, t.1);
        add("Trainer", "trainer", (t.0, p, t.1), &|k| format!("{k:03} {}", people.get(&k).map_or("Trainer", String::as_str)));
    }
    if let Some(t) = all.iter().find(|t| t.1 < 20 && sizes(t, &|s| (0x2000..=0x3000).contains(&s)))
        && let Some(p) = paired(t)
    {
        let who: &[&str] = match t.1 {
            3 => &["Brix", "Maike", "Heiko"],
            8 => &["Brix", "Maike", "Rot", "Blatt", "Brix (Rubin & Saphir)", "Maike (Rubin & Saphir)", "Heiko", "Troy"],
            6 => &["Rot", "Blatt", "Brix (Rubin & Saphir)", "Maike (Rubin & Saphir)", "Pokédude", "Alter Mann"],
            _ => &[],
        };
        add("Trainer (Rückseite)", "trainer-back", (t.0, p, t.1), &|k| format!("{k:03} {}", who.get(k).unwrap_or(&"Trainer")));
    }
    out
}

/// Everything that can be drawn
#[derive(Clone, Debug)]
pub enum Picture {
    Sheet(Sheet),
    Footprint(usize),
    Figure(super::figures::Figure),
    /// Number of the layout
    Map(usize),
    /// Number of the tileset
    Tileset(usize),
    Screen(super::screens::Screen),
    /// Frame of a window, not packed
    Frame(super::screens::Screen),
}

impl Picture {
    /// Places of the graphics it uses
    pub fn data(&self) -> Vec<usize> {
        match self {
            Self::Sheet(s) => vec![s.at],
            Self::Screen(s) => [Some(s.tiles), s.map].into_iter().flatten().collect(),
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::rom::tests::cartridge;
    use super::*;

    #[test]
    fn sheets_are_drawn_in_every_color() {
        let mut r = cartridge(&[]);
        // Two pictures of one tile each and two palettes
        r.data[0x200] = 0x01;
        r.data[0x220] = 0x02;
        r.data[0x302..0x306].copy_from_slice(&[0x1F, 0, 0xE0, 0x03]);
        r.data[0x322..0x324].copy_from_slice(&[0, 0x7C]);
        let paints = [("Normal", 0x300), ("Schillernd", 0x320)].map(|(name, at)| Paint { name, at, bank: 0 }).into();
        let mut s = Sheet { at: 0x200, size: 64, skip: 0, frame: (1, 1), columns: 1, split: true, paints };
        let t = s.draw(&r).unwrap();
        assert_eq!(t.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["Normal", "Schillernd", "Normal · Bild 2", "Schillernd · Bild 2"]);
        assert_eq!([&t[0], &t[1], &t[2]].map(|t| t.rgba[..4].to_vec()), [[255, 0, 0, 255], [0, 0, 255, 255], [0, 255, 0, 255]]);
        s.at = 0x3F0;
        assert!(s.draw(&r).is_err());
    }

    #[test]
    fn pokemon_are_numbered_by_the_national_dex() {
        let mut r = cartridge(&[]);
        // The third generation starts at place 277; here the first two are swapped.
        let numbers = (1..=251u16).chain(387..412).chain([253, 252]).chain(254..=386);
        r.data.resize(0x800, 0);
        numbers.enumerate().for_each(|(i, n)| r.data[0x200 + 2 * i..][..2].copy_from_slice(&n.to_le_bytes()));
        assert!(Order::read(&r).is_err());
        r.data[0x200 + 2 * 276..][..2].copy_from_slice(&252u16.to_le_bytes());
        let o = Order::read(&r).unwrap();
        assert_eq!([0, 25, 251, 252, 277, 411, 412].map(|p| o.number(p)), [None, Some(25), Some(251), None, Some(252), Some(386), None]);
        assert_eq!(o.who(25), Some(("25".into(), "025 Pikachu".into(), false)));
        assert_eq!(o.who(413), Some(("201/b".into(), "201 Icognito · B".into(), true)));
        assert_eq!(o.who(439).unwrap().1, "201 Icognito · ?");
        assert_eq!((o.who(260), o.who(412).unwrap().1), (None, "Ei".into()));
        assert_eq!(o.cries(&r).len(), 251);
    }

    #[test]
    fn footprints_have_one_bit_per_pixel() {
        let mut r = cartridge(&[]);
        // Second pixel of the second tile, first pixel of the third
        (r.data[0x208], r.data[0x210]) = (2, 1);
        let t = footprint(&r, 0x200).unwrap();
        let black = |x: usize, y: usize| t.rgba[4 * (16 * y + x) + 3] == 255;
        assert!(black(9, 0) && black(0, 8) && !black(8, 0));
        assert!(footprint(&r, 0x3F0).is_err());
    }
}
