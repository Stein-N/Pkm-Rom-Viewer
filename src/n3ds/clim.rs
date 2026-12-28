//! Pictures of menus: CLIM images and the `darc` archives they come in. The
//! seventh generation has FLIM images in `SARC` archives instead.

use super::bch::decode_texture;
use crate::bytes::Bytes;
use crate::scene::Texture;
use anyhow::{Context, Result, bail};
use std::borrow::Cow;

/// The description follows the pixels.
const FOOT: usize = 40;

pub fn is_image(d: &[u8]) -> bool {
    d.len() > FOOT && [b"CLIM", b"FLIM"].iter().any(|m| d[d.len() - FOOT..].starts_with(*m))
}

pub fn image(d: &[u8], name: &str) -> Result<Texture> {
    if !is_image(d) {
        bail!("not a CLIM image");
    }
    let foot = d.len() - FOOT;
    let newer = d[foot] == b'F';
    let (w, h) = (d.u16_at(foot + 0x1C)? as usize, d.u16_at(foot + 0x1E)? as usize);
    if w * h == 0 || w.max(h) > 4096 {
        bail!("{name}: implausible size {w}x{h}");
    }
    // Numbers of the GPU formats
    let format = match if newer { d.u8_at(foot + 0x22)? as u32 } else { d.u32_at(foot + 0x20)? } {
        0 => 7,
        1 => 8,
        2 => 9,
        3 => 5,
        4 => 6,
        5 => 3,
        6 => 1,
        7 => 2,
        8 => 4,
        9 => 0,
        10 => 12,
        11 => 13,
        12 => 10,
        13 => 11,
        f => bail!("{name}: picture format {f}"),
    };
    let size = |v: usize| v.next_power_of_two().max(8);
    let (full, rows) = (size(w), size(h));
    // Some of the newer ones lie on their side, turned or mirrored.
    let way = if newer { d.u8_at(foot + 0x23)? & 12 } else { 0 };
    if way != 0 {
        let (rgba, label) = decode_texture(&d[..foot], rows, full, format).with_context(|| name.to_owned())?;
        let place = |x: usize, y: usize| if way == 4 { (rows - 1 - y, x) } else { (y, x) };
        let rgba = (0..h).flat_map(|y| (0..w).map(move |x| place(x, y))).flat_map(|(x, y)| rgba[4 * (y * rows + x)..][..4].to_vec()).collect();
        return Ok(Texture { name: name.into(), width: w as u32, height: h as u32, rgba, format: label.into() });
    }
    let data = unpack(&d[..foot]).map_or(Cow::Borrowed(&d[..foot]), Cow::Owned);
    let (rgba, label) = decode_texture(&data, full, rows, format).with_context(|| name.to_owned())?;
    let rgba = (0..h).flat_map(|y| rgba[4 * y * full..][..4 * w].iter().copied()).collect();
    Ok(Texture { name: name.into(), width: w as u32, height: h as u32, rgba, format: label.into() })
}

/// Small pictures list their distinct 16-bit values, then refer to them.
fn unpack(d: &[u8]) -> Option<Vec<u8>> {
    let (magic, count) = (d.u16_at(0).ok()?, d.u16_at(2).ok()? as usize);
    if magic != 2 || count == 0 || count > 256 {
        return None;
    }
    let values = d.get(4..4 + 2 * count)?;
    let refs = &d[4 + 2 * count..];
    let total = d.len() / 2;
    let nibbles = count <= 16;
    let (used, rest) = refs.split_at_checked(if nibbles { total / 2 } else { total })?;
    // Ordinary pictures may start with the same bytes.
    if rest.iter().any(|b| *b != 0) {
        return None;
    }
    let mut out = Vec::with_capacity(d.len());
    for i in 0..total {
        // The upper half of a byte comes first.
        let r = if nibbles { used[i / 2] >> (4 * (1 - (i & 1))) & 15 } else { used[i] } as usize;
        out.extend_from_slice(values.get(2 * r..2 * r + 2)?);
    }
    Some(out)
}

/// One menu: what its layouts are called, and its pictures by name.
pub struct Menu<'a> {
    pub title: String,
    pub images: Vec<(String, &'a [u8])>,
}

/// Files of a `SARC` archive with their names
fn sarc(d: &[u8]) -> Result<Vec<(String, &[u8])>> {
    let (head, data) = (d.u16_at(4)? as usize, d.u32_at(12)? as usize);
    let count = d.u16_at(head + 6)? as usize;
    let names = head + 12 + 16 * count + 8;
    (0..count).map(|i| {
        let e = head + 12 + 16 * i;
        let (name, from, to) = (d.u32_at(e + 4)?, d.u32_at(e + 8)? as usize, d.u32_at(e + 12)? as usize);
        let at = names + 4 * (name & 0xFF_FFFF) as usize;
        let path = d.fixed_str(at, 256.min(d.len().saturating_sub(at)))?;
        let file = path.rsplit('/').next().unwrap_or_default();
        let stem = file.rsplit_once('.').map_or(file, |s| s.0).to_owned();
        Ok((stem, d.sub(data + from, to.saturating_sub(from))?))
    }).collect()
}

/// All archives with pictures inside `d`.
pub fn menus(d: &[u8]) -> Vec<Menu<'_>> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(d) = d.get(at..).filter(|d| d.len() > 28) {
        if d.starts_with(b"darc\xFF\xFE\x1C\0") {
            let list = files(d).unwrap_or_default();
            let layouts: Vec<&str> = list.iter().filter(|f| f.1.starts_with(b"CLYT")).map(|f| f.0.as_str()).collect();
            let title = topic(&layouts);
            let images: Vec<_> = list.into_iter().filter(|f| is_image(f.1)).collect();
            if !images.is_empty() {
                let names: Vec<&str> = images.iter().map(|f| f.0.as_str()).collect();
                let title = if title.is_empty() { topic(&names) } else { title };
                out.push(Menu { title, images });
            }
            at += (d.u32_at(12).unwrap_or(0) as usize).max(4) & !3;
        } else if d.starts_with(b"SARC\x14\0\xFF\xFE") {
            let list = sarc(d).unwrap_or_default();
            let layouts: Vec<&str> = list.iter().filter(|f| f.1.starts_with(b"FLYT")).map(|f| f.0.as_str()).collect();
            let title = topic(&layouts);
            let images: Vec<_> = list.into_iter().filter(|f| is_image(f.1)).collect();
            if !images.is_empty() {
                out.push(Menu { title, images });
            }
            at += (d.u32_at(8).unwrap_or(0) as usize).max(4) & !3;
        } else {
            at += 4;
        }
    }
    out
}

fn files(d: &[u8]) -> Result<Vec<(String, &[u8])>> {
    let table = d.u32_at(0x10)? as usize;
    // The root folder says how many entries there are.
    let count = d.u32_at(table + 8)? as usize;
    if count > 65536 {
        bail!("implausible number of files");
    }
    let names = table + 12 * count;
    let mut out = Vec::new();
    for i in 1..count {
        let e = table + 12 * i;
        let name = d.u32_at(e)?;
        if name >> 24 != 0 {
            continue;
        }
        let units: Vec<u16> =
            (0..128).map_while(|k| d.u16_at(names + name as usize + 2 * k).ok().filter(|u| *u != 0)).collect();
        let name = String::from_utf16_lossy(&units);
        let stem = name.rsplit_once('.').map_or(name.as_str(), |s| s.0).to_owned();
        out.push((stem, d.sub(d.u32_at(e + 4)? as usize, d.u32_at(e + 8)? as usize)?));
    }
    Ok(out)
}

/// What the names have in common, up to a separator.
pub fn topic(names: &[&str]) -> String {
    let Some(first) = names.first() else { return String::new() };
    let common = names.iter().map(|n| n.bytes().zip(first.bytes()).take_while(|(a, b)| a == b).count()).min();
    let common = first.get(..common.unwrap_or(0)).unwrap_or("");
    let whole = names.iter().all(|n| n[common.len()..].is_empty() || n[common.len()..].starts_with('_'));
    let end = if whole { common.len() } else { common.rfind('_').unwrap_or(0) };
    if end < 3 { (*first).to_owned() } else { common[..end].trim_end_matches('_').to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clim(pixels: &[u8], w: u16, h: u16, format: u32) -> Vec<u8> {
        let mut d = pixels.to_vec();
        d.extend(b"CLIM");
        d.resize(pixels.len() + 0x1C, 0);
        d.extend(w.to_le_bytes().into_iter().chain(h.to_le_bytes()).chain(format.to_le_bytes()));
        d.extend((pixels.len() as u32).to_le_bytes());
        d
    }

    #[test]
    fn pictures_are_cut_to_their_size() {
        // 8x8 pixels of L8, of which 5x3 are used
        let t = image(&clim(&[200; 64], 5, 3, 0), "a").unwrap();
        assert_eq!((t.width, t.height, t.rgba.len()), (5, 3, 60));
        assert_eq!(t.rgba[..4], [200, 200, 200, 255]);
    }

    #[test]
    fn listed_values_are_restored() {
        let mut d = vec![2, 0, 2, 0, 0x34, 0x12, 0x78, 0x56, 0x10];
        d.resize(32, 0);
        let out = unpack(&d).unwrap();
        assert_eq!((out.len(), &out[..6]), (32, &[0x78, 0x56, 0x34, 0x12, 0x34, 0x12][..]));
        d[31] = 1;
        assert!(unpack(&d).is_none());
    }

    #[test]
    fn topic_is_the_common_part() {
        assert_eq!(topic(&["bag_bg_00", "bag_button"]), "bag");
        assert_eq!(topic(&["map_a", "map_ab"]), "map");
        assert_eq!(topic(&["mode01", "x"]), "mode01");
        assert_eq!(topic(&["title", "title_02"]), "title");
    }
}
