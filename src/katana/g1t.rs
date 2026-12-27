//! G1T textures.

use crate::bytes::Bytes;
use crate::scene::Texture;
use crate::switch::bntx;
use anyhow::{Context, Result, ensure};

/// Arrays with more pictures are data of the game, not for looking at.
const MOST_LAYERS: usize = 64;

/// Number of textures in a file.
fn count(d: &[u8]) -> Result<usize> {
    ensure!(d.magic(b"GT1G"), "keine G1T-Datei");
    Ok(d.u32_at(16)? as usize)
}

/// Only the first picture.
pub fn first(d: &[u8], name: &str) -> Result<Texture> {
    count(d)?;
    read(d, 0, 1, name)?.pop().context("leere Textur")
}

/// All pictures of a file.
pub fn load(d: &[u8], name: &str) -> Result<Vec<Texture>> {
    let n = count(d)?;
    let mut out = Vec::new();
    for i in 0..n {
        out.extend(read(d, i, MOST_LAYERS, &if n > 1 { format!("{name}_{i:03}") } else { name.to_owned() })?);
    }
    Ok(out)
}

struct Head {
    size: [u32; 2],
    layers: usize,
    /// Number of the format in the files of the console
    format: Option<u32>,
    /// Start of the pixels
    start: usize,
}

fn head(d: &[u8], i: usize) -> Result<Head> {
    let table = d.u32_at(12)? as usize;
    let at = table + d.u32_at(table + 4 * i)? as usize;
    let h = d.sub(at, 8)?;
    let format = Some(match h[1] {
        0x00 | 0x09 | 0x0A => 0x0B,
        0x01 => 0x0C,
        0x0C => 0x15,
        0x0D => 0x19,
        0x10 | 0x59 | 0x60 => 0x1A,
        0x12 | 0x5B | 0x62 => 0x1C,
        0x5C | 0x63 => 0x1D,
        0x5D | 0x64 => 0x1E,
        0x5E | 0x65 => 0x1F,
        0x5F | 0x66 => 0x20,
        _ => 0,
    });
    let mut out = Head { size: [1 << (h[2] & 15), 1 << (h[2] >> 4)], layers: 1, format: format.filter(|f| *f > 0), start: at + 8 };
    if h[7] >> 4 == 1 {
        let more = d.u32_at(at + 8)? as usize;
        // The number of pictures is only valid for the kinds that have several.
        out.layers = match h[0] & 15 {
            1 => 6,
            3 => ((d.u32_at(at + 16)? & 0xFF_FFFF) as usize >> 4).max(1),
            _ => 1,
        };
        if more >= 20 {
            out.size = [d.u32_at(at + 20)?, d.u32_at(at + 24)?];
        }
        out.start += more;
    }
    Ok(out)
}

/// Whether a file, of which `d` is the beginning, has something to look at.
pub fn is_picture(d: &[u8]) -> bool {
    count(d).is_ok() && head(d, 0).is_ok_and(|h| h.format.is_some() && h.size != [1, 1])
}

fn read(d: &[u8], i: usize, most: usize, name: &str) -> Result<Vec<Texture>> {
    let h = head(d, i)?;
    let end = if i + 1 < count(d)? { d.u32_at(12)? as usize + d.u32_at(d.u32_at(12)? as usize + 4 * i + 4)? as usize } else { d.len() };
    let format = h.format.context("Texturformat wird nicht unterstützt")?;
    let data = d.sub(h.start, end.checked_sub(h.start).context("texture")?)?;
    let step = data.len() / h.layers;
    (0..h.layers.min(most))
        .map(|l| {
            let name = if h.layers > 1 { format!("{name}_{l:02}") } else { name.to_owned() };
            bntx::from_blocks(name, h.size, format, &data[l * step..])
        })
        .collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A texture of four by four pixels in one color.
    pub fn plain(color: [u8; 4]) -> Vec<u8> {
        let mut d = b"GT1G0060".to_vec();
        [0u32, 32, 1, 24, 0, 0].iter().for_each(|n| d.extend(n.to_le_bytes()));
        d.extend(4u32.to_le_bytes());
        d.extend([0x10, 0x0A, 0x22, 0, 0, 0x21, 0x21, 0x10]);
        [12u32, 0, 0].iter().for_each(|n| d.extend(n.to_le_bytes()));
        d.extend(color.repeat(128));
        d
    }

    #[test]
    fn pictures_are_read_with_their_size() {
        let t = load(&plain([1, 2, 3, 4]), "t").unwrap();
        assert_eq!((t.len(), t[0].width, t[0].height, &t[0].rgba[60..]), (1, 4, 4, &[1, 2, 3, 4][..]));
        assert!(is_picture(&plain([0; 4])[..48]) && !is_picture(b"GT1G"));
        assert!(load(b"GT1G", "").is_err() && first(&plain([0; 4])[..40], "").is_err());
    }
}
