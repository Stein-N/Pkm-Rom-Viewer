//! Backgrounds that tables list: battles, attacks, boxes for Pokémon and
//! frames of windows.

use super::gallery::Picture;
use super::rom::Rom;
use super::screens::{Load, Screen};
use super::source::{Entry, texture};

/// Kinds of ground, the later ones only in FireRed and LeafGreen
const GROUNDS: [&str; 20] = [
    "Gras", "Hohes Gras", "Sand", "Unter Wasser", "Wasser", "Teich", "Gebirge", "Höhle", "Gebäude", "Ebene", "Linkkampf", "Arena", "Arenaleiter",
    "Innenraum 2", "Innenraum 1", "Lorelei", "Bruno", "Agathe", "Siegfried", "Champ",
];
/// Group of colors that the background of a battle starts with
const GROUND_BANK: usize = 2;
/// Rows of tiles that the window with the texts leaves visible
const GROUND_ROWS: usize = 14;
/// Tiles per row of the background of a box
const BOX_WIDTH: usize = 20;

pub fn list(rom: &Rom) -> Vec<Entry> {
    let place = |i: usize| rom.aligned(rom.word(i));
    let packed = |i: usize, sizes: std::ops::RangeInclusive<usize>| place(i).and_then(|a| rom.packed(a)).filter(|n| sizes.contains(n));
    let mut out = Vec::new();
    let screen = |tiles, palette: Load, map, width| Screen { tiles, palette: vec![palette], map: Some(map), width, first: (0, 0), deep: false, round: false, rows: usize::MAX };

    // Tiles and arrangement of the ground and of the start, colors
    let grounds = rom.tables(5, 5, |i, _| {
        packed(i, 0x100..=0x8000).is_some()
            && packed(i + 1, 0x800..=0x2000).is_some()
            && packed(i + 2, 0x20..=0x8000).is_some()
            && packed(i + 3, 0x300..=0x2000).is_some()
            && packed(i + 4, 0x20..=0x100).is_some()
    });
    if let Some(&(table, count)) = grounds.iter().max_by_key(|t| t.1) {
        for k in 0..count {
            let i = table / 4 + 5 * k;
            let (Some(tiles), Some(map), Some(start), Some(start_map), Some(colors)) = (place(i), place(i + 1), place(i + 2), place(i + 3), place(i + 4)) else { continue };
            let colors = Load { at: colors, to: 16 * GROUND_BANK, count: 96 };
            let name = GROUNDS.get(k).copied().unwrap_or("Boden");
            let group = "Kampfhintergründe";
            out.push(texture(group, format!("battle/{k}"), format!("{k:02} {name}"), Picture::Screen(Screen { rows: GROUND_ROWS, ..screen(tiles, colors, map, 32) })));
            out.push(texture(group, format!("battle/{k}/start"), format!("{k:02} {name} · Einleitung"), Picture::Screen(screen(start, colors, start_map, 32))));
        }
    }

    // Tiles, colors and arrangement
    let moves = rom.tables(3, 15, |i, _| packed(i, 0x40..=0x8000).is_some() && packed(i + 1, 0x20..=0x200).is_some() && packed(i + 2, 0x400..=0x2000).is_some());
    if let Some(&(table, count)) = moves.iter().max_by_key(|t| t.1) {
        for k in 0..count {
            let i = table / 4 + 3 * k;
            let (Some(tiles), Some(colors), Some(map)) = (place(i), place(i + 1), place(i + 2)) else { continue };
            let bank = Screen::first_bank(rom, map).unwrap_or(0);
            let s = screen(tiles, Load { at: colors, to: 16 * bank, count: 256 - 16 * bank }, map, 32);
            out.push(texture("Effekte · Attacken", format!("effect-background/{k}"), format!("Hintergrund {k:02}"), Picture::Screen(s)));
        }
    }

    // Tiles, arrangement and colors that are not packed; Ruby and Sapphire put
    // the size in between.
    let mut number = 0;
    for (stride, map, colors) in [(3, 1, 2), (4, 2, 3)] {
        let boxes = rom.tables(stride, 10, |i, _| {
            packed(i, 0x100..=0x4000).is_some() && packed(i + map, 0x2D0..=0x2D0).is_some() && place(i + colors).is_some_and(|a| rom.packed(a).is_none())
        });
        for i in boxes.into_iter().flat_map(|(table, count)| (0..count).map(move |k| table / 4 + stride * k)) {
            let (Some(tiles), Some(map), Some(colors)) = (place(i), place(i + map), place(i + colors)) else { continue };
            let bank = Screen::first_bank(rom, map).unwrap_or(0);
            let s = screen(tiles, Load { at: colors, to: 16 * bank, count: 32 }, map, BOX_WIDTH);
            out.push(texture("Overlay · PC-Boxen", format!("box/{number}"), format!("Hintergrund {:02}", number + 1), Picture::Screen(s)));
            number += 1;
        }
    }

    // Nine tiles and a palette
    let frames = rom.tables(2, 8, |i, k| {
        let step = |n: usize| (rom.word(i + n).wrapping_sub(rom.word(i + n - 2)), rom.word(i + n + 1).wrapping_sub(rom.word(i + n - 1)));
        let fits = |s: (u32, u32)| (0x120..=0x160).contains(&s.0) && (s.1 == 0x20 || s.1 == s.0);
        place(i).is_some() && place(i + 1).is_some() && fits(step(if k == 0 { 2 } else { 0 }))
    });
    if let Some(&(table, count)) = frames.iter().max_by_key(|t| t.1) {
        for k in 0..count {
            let (Some(tiles), Some(colors)) = (place(table / 4 + 2 * k), place(table / 4 + 2 * k + 1)) else { continue };
            let s = Screen { tiles, palette: vec![Load { at: colors, to: 0, count: 16 }], map: None, width: 3, first: (0, 0), deep: false, round: false, rows: usize::MAX };
            out.push(texture("Overlay · Fenster & Schrift", format!("frame/{k}"), format!("Rahmen {:02}", k + 1), Picture::Frame(s)));
        }
    }
    out
}
