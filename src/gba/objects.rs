//! Sprites that the program creates from templates: effects of attacks, balls
//! and parts of menus. A template names tiles and palette by numbers, which
//! tables next to it explain.

use super::gallery::{Paint, Picture, Sheet};
use super::labels;
use super::rom::Rom;
use super::screens::{mark, pairs};
use super::source::{Entry, texture};
use super::tiles::{are_colors, object_size};
use crate::bytes::Bytes;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Numbers of the effects of attacks
const EFFECTS: std::ops::Range<u16> = 10000..10500;
/// Numbers of the balls in battle
const BALLS: std::ops::Range<u16> = 55000..55012;
const BALL_NAMES: [&str; 12] = [
    "Pokéball", "Superball", "Safariball", "Hyperball", "Meisterball", "Netzball", "Tauchball", "Nestball", "Wiederball", "Timerball",
    "Luxusball", "Premierball",
];

struct Template {
    /// Place of the template
    at: usize,
    tiles: u16,
    palette: u16,
    size: (usize, usize),
}

fn templates(rom: &Rom) -> Vec<Template> {
    let aligned = |i: usize| rom.aligned(rom.word(i)).is_some();
    // Descriptions of the shape, pictures and movements, then a function
    let fits = |i: &usize| {
        let i = *i;
        rom.word(i + 5) & 1 == 1
            && aligned(i + 1)
            && aligned(i + 2)
            && aligned(i + 4)
            && rom.word(i + 3) == 0
            && rom.place(rom.word(i + 5)).is_some()
            && rom.place(rom.word(i)).is_none()
    };
    (0x40..rom.words())
        .filter(fits)
        .filter_map(|i| {
            let shape = rom.follow(4 * i + 4).ok()?;
            let size = object_size(rom.data.u16_at(shape).ok()? >> 14, rom.data.u16_at(shape + 2).ok()? >> 14)?;
            let deep = rom.data.u16_at(shape).ok()? & 0x2000 != 0;
            let v = rom.word(i);
            (!deep).then_some(Template { at: 4 * i, tiles: v as u16, palette: (v >> 16) as u16, size })
        })
        .collect()
}

/// Colors at a place, packed or not
fn has_colors(rom: &Rom, at: usize) -> bool {
    match rom.packed(at) {
        Some(n) => n <= 0x200 && rom.unpack(at).is_ok_and(|d| are_colors(&d)),
        None => rom.data.sub(at, 32).is_ok_and(are_colors),
    }
}

pub fn list(rom: &Rom, known: &HashSet<usize>) -> Vec<Entry> {
    let templates = templates(rom);
    let tags: HashSet<u16> = templates.iter().map(|t| t.tiles).filter(|t| *t != 0xFFFF).chain(EFFECTS).chain(BALLS).collect();
    let colored: HashSet<u16> = templates.iter().map(|t| t.palette).filter(|t| *t != 0xFFFF).chain(EFFECTS).chain(BALLS).collect();
    let mut sheets: BTreeMap<u16, Vec<(usize, usize, usize)>> = BTreeMap::new();
    let mut palettes: HashMap<u16, Vec<(usize, usize)>> = HashMap::new();
    for i in 0x40..rom.words() {
        let Some(at) = rom.aligned(rom.word(i)) else { continue };
        let v = rom.word(i + 1);
        let (size, tag) = ((v & 0xFFFF) as usize, (v >> 16) as u16);
        if size > 0 && size % 32 == 0 && size <= 0x4000 && tags.contains(&tag) && (tag > 0 || size != 32) && !known.contains(&at) {
            // Nearly all are packed; others have to look like the entry of a table.
            let good = match rom.packed(at) {
                Some(n) => n >= size.min(n) && n % 32 == 0,
                None => tag > 0 && rom.data.sub(at, size).is_ok_and(|d| pairs(d, 25)),
            };
            if good {
                sheets.entry(tag).or_default().push((4 * i, at, size));
            }
        }
        if size > 0 && tag == 0 && colored.contains(&(v as u16)) && has_colors(rom, at) {
            palettes.entry(v as u16).or_default().push((4 * i, at));
        }
    }
    let palette = |tag: u16, near: usize| palettes.get(&tag)?.iter().min_by_key(|p| p.0.abs_diff(near)).filter(|p| tag >= 1000 || p.0.abs_diff(near) < 0x1000).map(|p| p.1);
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut sheets: Vec<_> = sheets.into_iter().collect();
    sheets.sort_by_key(|(tag, _)| !(EFFECTS.contains(tag) || BALLS.contains(tag)));
    for (tag, places) in &sheets {
        for (place, at, size) in places {
            let users = templates.iter().filter(|t| t.tiles == *tag);
            let template = users.min_by_key(|t| t.at.abs_diff(*place)).filter(|t| *tag >= 1000 || t.at.abs_diff(*place) < 0x1000);
            let listed = EFFECTS.contains(tag) || BALLS.contains(tag);
            if template.is_none() && !listed {
                continue;
            }
            // Effects have their own palette, which not all templates use.
            let own = if listed { palette(*tag, *place) } else { None };
            let Some(colors) = own.or_else(|| palette(template?.palette, *place)) else { continue };
            if !seen.insert(*at) {
                continue;
            }
            let bytes = rom.packed(*at).unwrap_or(*size);
            let count = bytes / 32;
            let fits = |s: &(usize, usize)| s.0 * s.1 <= count;
            let frame = match template.map(|t| t.size).filter(fits) {
                _ if BALLS.contains(tag) => (2, 2),
                Some(s) => s,
                None => (1..=8).rev().map(|n| (n, n)).find(|s| count % (s.0 * s.1) == 0).unwrap_or((1, 1)),
            };
            let paints = vec![Paint { name: "Bild", at: colors, bank: 0 }];
            let sheet = Sheet { at: *at, size: bytes, skip: 0, frame, columns: (32 / frame.0).clamp(1, 8), split: false, paints };
            let (group, path, name) = match tag {
                _ if EFFECTS.contains(tag) => ("Effekte · Attacken", format!("effect/{}", tag - EFFECTS.start), format!("Effekt {:03}", tag - EFFECTS.start)),
                _ if BALLS.contains(tag) => {
                    let k = (tag - BALLS.start) as usize;
                    ("Overlay · Kampf", format!("ball/{k}"), format!("Ball {:02} {}", k + 1, BALL_NAMES[k]))
                }
                _ => {
                    let Ok(mark) = rom.load(*at, bytes).map(|d| mark(&[&d])) else { continue };
                    let (group, name) = labels::label(mark).map_or_else(|| ("Weitere Sprites", format!("Sprite {at:07x}")), |(g, n)| (g, n.to_owned()));
                    (group, format!("sprite-sheet/{mark:08x}"), name)
                }
            };
            out.push(texture(group, path, name, Picture::Sheet(sheet)));
        }
    }
    let mut paths = HashSet::new();
    out.retain(|e: &Entry| paths.insert(e.asset.path.clone()));
    out
}
