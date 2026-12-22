//! Nitro 2D graphics: NCGR tiles with NCLR palettes.

use crate::bytes::Bytes;
use crate::scene::Texture;
use anyhow::{Result, bail};

pub fn palette(d: &[u8]) -> Result<Vec<[u8; 3]>> {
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

/// Draws all tiles of an NCGR; palette entry 0 is transparent.
/// `sprite` marks battle sprites, whose 96x96 images consist of objects.
pub fn image(d: &[u8], palette: &[[u8; 3]], name: &str, sprite: bool) -> Result<Texture> {
    if !d.magic(b"RGCN") {
        bail!("not an NCGR image");
    }
    let (h, w) = (d.u16_at(0x18)? as usize, d.u16_at(0x1A)? as usize);
    let bpp = if d.u32_at(0x1C)? == 4 { 8 } else { 4 };
    let linear = d.u32_at(0x24)? & 0xFF != 0;
    let at = 0x18 + d.u32_at(0x2C)? as usize;
    let size = (d.u32_at(0x28)? as usize).min(d.len().saturating_sub(at));
    let data = d.sub(at, size)?;
    let tiles = size / (8 * bpp);
    if tiles == 0 {
        bail!("empty image");
    }
    // Free-form tile sets have no size; lay them out in a readable sheet.
    let (w, h) = if w == 0xFFFF || h == 0xFFFF || w * h == 0 || w * h > tiles {
        let w = [32, 16, 8, 4, 2, 1].into_iter().find(|w| tiles.is_multiple_of(*w) && tiles / w >= w / 2).unwrap_or(1);
        (w, tiles.div_ceil(w))
    } else {
        (w, h)
    };
    let (pw, ph) = (w * 8, h * 8);
    let objects = sprite && (w, h) == (12, 12);
    let mut rgba = vec![0u8; pw * ph * 4];
    for i in 0..(pw * ph).min(size * 8 / bpp) {
        let v = if bpp == 8 { data[i] } else { data[i / 2] >> (4 * (i & 1)) & 15 } as usize;
        let (x, y) = if linear {
            (i % pw, i / pw)
        } else {
            let (tx, ty) = if objects { object_tile(i / 64) } else { (i / 64 % w, i / 64 / w) };
            (tx * 8 + i % 8, ty * 8 + i % 64 / 8)
        };
        if v != 0 {
            let c = palette.get(v).copied().unwrap_or([v as u8 * if bpp == 8 { 1 } else { 17 }; 3]);
            rgba[4 * (y * pw + x)..][..4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    let format = if bpp == 8 { "256 Farben" } else { "16 Farben" };
    Ok(Texture { name: name.into(), width: pw as u32, height: ph as u32, rgba, format: format.into() })
}

/// Tile position inside a 96x96 sprite made of 64x64, 32x64, 64x32 and 32x32
/// pixel objects stored one after another.
fn object_tile(i: usize) -> (usize, usize) {
    match i {
        0..64 => (i % 8, i / 8),
        64..96 => (8 + i % 4, (i - 64) / 4),
        96..128 => (i % 8, 8 + (i - 96) / 8),
        _ => (8 + i % 4, 8 + (i - 128) / 4 % 4),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn object_tiles_cover_the_sprite_once() {
        let seen: std::collections::HashSet<_> = (0..144).map(super::object_tile).collect();
        assert_eq!(seen.len(), 144);
        assert!(seen.iter().all(|&(x, y)| x < 12 && y < 12));
    }
}
