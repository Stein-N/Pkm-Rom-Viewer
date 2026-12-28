//! Figures on the maps: people, Pokémon and things.

use super::gallery::Picture;
use super::names;
use super::rom::Rom;
use super::source::{Entry, texture};
use super::tiles::{Canvas, Color, Look, colors, object_size};
use crate::bytes::Bytes;
use crate::scene::Texture;
use anyhow::{Context, Result, bail};
use std::collections::{HashMap, HashSet};

/// Pictures in one row of the sheet
const COLUMNS: usize = 9;
const PALETTES: std::ops::Range<u16> = 0x1100..0x1200;

/// Description of a figure: what the program knows about its pictures
#[derive(Clone, Debug)]
pub struct Figure {
    pub size: (usize, usize),
    images: usize,
    count: usize,
    palette: usize,
    /// Parts of large figures: position, size in tiles and first tile
    parts: Vec<(i32, i32, (usize, usize), usize)>,
}

impl Figure {
    pub fn draw(&self, rom: &Rom) -> Result<Vec<Texture>> {
        let (w, h) = self.size;
        let columns = self.count.clamp(1, COLUMNS);
        let paint: Vec<Color> = colors(rom.data.sub(self.palette, 32)?);
        let mut c = Canvas::new(w * columns, h * self.count.div_ceil(columns));
        for i in 0..self.count {
            let at = rom.follow(self.images + 8 * i)?;
            let tiles = rom.data.sub(at, rom.data.u16_at(self.images + 8 * i + 4)? as usize)?;
            let (x, y) = (i % columns * w, i / columns * h);
            for (px, py, (tw, th), first) in &self.parts {
                for t in 0..tw * th {
                    let (tx, ty) = (*px + 8 * (t % tw) as i32, *py + 8 * (t / tw) as i32);
                    if (0..w as i32).contains(&tx) && (0..h as i32).contains(&ty) {
                        c.tile(tiles, first + t, &paint, Look::default(), x + tx as usize, y + ty as usize);
                    }
                }
            }
        }
        Ok(vec![c.texture("Grafik", "4 Bit")])
    }
}

/// Palettes of the figures by their number
fn palettes(rom: &Rom) -> HashMap<u16, usize> {
    let tables = rom.tables(2, 10, |i, _| {
        u16::try_from(rom.word(i + 1)).is_ok_and(|t| PALETTES.contains(&t)) && rom.aligned(rom.word(i)).is_some()
    });
    let Some(&(table, count)) = tables.iter().max_by_key(|t| t.1) else { return HashMap::new() };
    (0..count).filter_map(|k| rom.palette(table, k).ok()).map(|p| (p.tag, p.at)).collect()
}

/// Whether there is the description of a figure at the word `i`
fn described(rom: &Rom, i: usize) -> bool {
    let side = |v: u32| v % 8 == 0 && (8..=128).contains(&v);
    rom.word(i) & 0xFFFF == 0xFFFF
        && side(rom.word(i + 2) & 0xFFFF)
        && side(rom.word(i + 2) >> 16)
        && [4, 6, 7].iter().all(|k| rom.aligned(rom.word(i + k)).is_some())
}

/// Descriptions of the figures by their number
fn infos(rom: &Rom) -> Vec<Option<usize>> {
    let known: HashSet<usize> = (0x40..rom.words()).filter(|&i| described(rom, i)).map(|i| 4 * i).collect();
    // A few entries stand for figures whose look the game chooses.
    let points = |i: usize| rom.place(rom.word(i)).is_some_and(|a| known.contains(&a));
    let tables = rom.tables(1, 100, |i, _| points(i) || (points(i + 1) && points(i.saturating_sub(1))));
    let Some(&(table, count)) = tables.iter().max_by_key(|t| t.1) else { return Vec::new() };
    (0..count).map(|k| rom.follow(table + 4 * k).ok().filter(|a| known.contains(a))).collect()
}

/// Size of a figure in pixels, and the first one that looks the same; only
/// that is listed.
pub fn looks(rom: &Rom) -> Vec<Option<(usize, (u16, u16))>> {
    let d = &rom.data;
    let look = |a: usize| Some((rom.follow(a + 0x1C).ok()?, d.u16_at(a + 2).ok()?, (d.u16_at(a + 8).ok()?, d.u16_at(a + 10).ok()?)));
    let looks: Vec<_> = infos(rom).into_iter().map(|a| a.and_then(look)).collect();
    looks.iter().map(|l| l.and_then(|(images, palette, size)| Some((looks.iter().position(|o| o.is_some_and(|o| (o.0, o.1) == (images, palette)))?, size)))).collect()
}

pub fn list(rom: &Rom) -> Vec<Entry> {
    let (palettes, edition) = (palettes(rom), names::edition(rom));
    let infos = infos(rom);
    // Lists of pictures end where the next one starts.
    let starts: HashSet<usize> = infos.iter().flatten().filter_map(|a| rom.follow(a + 0x1C).ok()).collect();
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for (k, info) in infos.into_iter().enumerate() {
        let Some(figure) = info.and_then(|a| read(rom, a, &starts, &palettes).ok()) else { continue };
        if seen.insert((figure.images, figure.palette)) {
            out.push(texture("Overworld-Sprites", format!("figure/{k}"), names::figure(edition, k), Picture::Figure(figure)));
        }
    }
    out
}

fn read(rom: &Rom, at: usize, starts: &HashSet<usize>, palettes: &HashMap<u16, usize>) -> Result<Figure> {
    let d = &rom.data;
    let size = (d.u16_at(at + 8)? as usize, d.u16_at(at + 10)? as usize);
    let bytes = size.0 * size.1 / 2;
    let palette = *palettes.get(&d.u16_at(at + 2)?).context("palette")?;
    let images = rom.follow(at + 0x1C)?;
    let count = (0..64)
        .take_while(|k| {
            let o = images + 8 * k;
            (*k == 0 || !starts.contains(&o)) && rom.follow(o).is_ok() && d.u32_at(o + 4).is_ok_and(|v| v & 0xFFFF == bytes as u32)
        })
        .count();
    if count == 0 {
        bail!("no pictures");
    }
    let oam = rom.follow(at + 0x10)?;
    let object = object_size(d.u16_at(oam)? >> 14, d.u16_at(oam + 2)? >> 14).context("shape")?;
    let mut parts = vec![(0, 0, object, 0)];
    if (8 * object.0, 8 * object.1) != size {
        // The first lists may be empty, all others show the same picture.
        let lists = rom.follow(at + 0x14)?;
        let list = (0..6).map(|k| lists + 8 * k).find(|l| d.u8_at(*l).is_ok_and(|n| n > 0)).context("parts")?;
        let (n, first) = (d.u8_at(list)? as usize, rom.follow(list + 4)?);
        // Ruby and Sapphire store the positions with 16 bits each.
        let part = |wide: bool, i: usize| -> Result<(i32, i32, (usize, usize), usize)> {
            let (x, y, v) = match wide {
                true => (d.i16_at(first + 8 * i)? as i32, d.i16_at(first + 8 * i + 2)? as i32, d.u16_at(first + 8 * i + 4)?),
                false => (d.u8_at(first + 4 * i)? as i8 as i32, d.u8_at(first + 4 * i + 1)? as i8 as i32, d.u16_at(first + 4 * i + 2)?),
            };
            Ok((x, y, object_size(v & 3, v >> 2).context("shape")?, (v >> 4 & 0x3FF) as usize))
        };
        let read = |wide: bool| (0..n).map(|i| part(wide, i)).collect::<Result<Vec<_>>>();
        let complete = |p: &Vec<(i32, i32, (usize, usize), usize)>| p.iter().map(|p| p.2.0 * p.2.1).sum::<usize>() * 64 == size.0 * size.1;
        parts = match read(true).ok().filter(complete) {
            Some(p) => p,
            None => read(false)?,
        };
        // Positions count from the middle.
        let (left, top) = (parts.iter().map(|p| p.0).min().unwrap_or(0), parts.iter().map(|p| p.1).min().unwrap_or(0));
        parts.iter_mut().for_each(|p| (p.0, p.1) = (p.0 - left, p.1 - top));
    }
    Ok(Figure { size, images, count, palette, parts })
}

#[cfg(test)]
mod tests {
    use super::super::rom::tests::cartridge;
    use super::*;

    const P: u32 = 0x0800_0000;

    #[test]
    fn figures_are_composed_of_parts() {
        // 24x8 pixels of three tiles, which no single sprite can show
        let info = [0x1103_FFFF, 0x0060_0000, 0x0008_0018, 0, P + 0x140, P + 0x148, P + 0x200, P + 0x160, 0];
        let mut r = cartridge(&info);
        let mut put = |at: usize, words: &[u32]| words.iter().enumerate().for_each(|(i, w)| r.data[at + 4 * i..][..4].copy_from_slice(&w.to_le_bytes()));
        put(0x148, &[0, 0, 2, P + 0x158]);
        // A part of 16x8 and one of 8x8
        put(0x158, &[1 << 16 | 0xFCF4, 2 << 20 | 0xFC04]);
        put(0x160, &[P + 0x200, 0x60, P + 0x200, 0x60, 0, 0]);
        r.data[0x240] = 1;
        r.data[0x302] = 0x1F;
        let palettes = [(0x1103, 0x300)].into();
        assert!(described(&r, 0x40));
        let f = read(&r, 0x100, &HashSet::new(), &palettes).unwrap();
        assert_eq!((f.size, f.count, f.parts.len()), ((24, 8), 2, 2));
        let t = &f.draw(&r).unwrap()[0];
        assert_eq!((t.width, t.height, &t.rgba[64..68]), (48, 8, &[255, 0, 0, 255][..]));
        assert!(read(&r, 0x100, &HashSet::new(), &HashMap::new()).is_err());
    }
}
