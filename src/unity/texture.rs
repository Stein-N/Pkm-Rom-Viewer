//! Textures. They lie in plain rows of blocks, the lowest row first.

use super::files::{At, Files};
use crate::scene::{Texture, Wrap};
use crate::switch::bntx;
use anyhow::{Result, anyhow, bail, ensure};

/// How the values of a texture are meant
const NORMALS_IN_ALPHA: i64 = 3;
const NORMALS: i64 = 4;

/// Reads a texture as people expect to see it.
pub fn load(files: &Files, at: At) -> Result<Texture> {
    let v = files.read(at)?;
    let name = v.get("m_Name").text();
    let size = [v.get("m_Width"), v.get("m_Height")].map(|s| s.size() as u32);
    let data = files.data(at, v.get("image data"), v.get("m_StreamData"))?;
    let mut t = decode(name, size, v.get("m_TextureFormat").int(), &data)?;
    match v.get("m_LightmapFormat").int() {
        // Compression keeps two channels apart best in green and alpha.
        NORMALS_IN_ALPHA => {
            if t.rgba.as_chunks::<4>().0.iter().any(|p| p[3] < 250) {
                t.rgba.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[0] = p[3]);
            }
            bntx::complete_normals(&mut t);
        }
        NORMALS => bntx::complete_normals(&mut t),
        _ => {}
    }
    Ok(t)
}

pub fn wrap(settings: &super::value::Value) -> [Wrap; 2] {
    ["m_WrapU", "m_WrapV"].map(|k| match settings.get(k).int() {
        0 => Wrap::Repeat,
        1 => Wrap::Clamp,
        _ => Wrap::Mirror,
    })
}

fn decode(name: &str, [width, height]: [u32; 2], format: i64, data: &[u8]) -> Result<Texture> {
    ensure!(width > 0 && height > 0 && width <= 16384 && height <= 16384, "{name}: implausible size {width}x{height}");
    // Formats of the console with the same content
    let native = match format {
        4 => 0x0B,
        10 => 0x1A,
        12 => 0x1C,
        24 => 0x1F,
        25 => 0x20,
        26 => 0x1D,
        27 => 0x1E,
        48 => 0x2D,
        49 => 0x2F,
        50 => 0x31,
        51 => 0x34,
        52 => 0x38,
        53 => 0x3A,
        63 => 0x02,
        _ => 0,
    };
    let count = width as usize * height as usize;
    let plain = |bytes: usize, label: &str, f: fn(&[u8]) -> [u8; 4]| -> Result<Texture> {
        ensure!(data.len() >= count * bytes, "{name} ends early");
        let rgba = data.chunks_exact(bytes).take(count).flat_map(f).collect();
        Ok(Texture { name: name.to_owned(), width, height, rgba, format: label.into() })
    };
    let mut t = match format {
        _ if native != 0 => bntx::from_rows(name.to_owned(), [width, height], native, data)?,
        1 => plain(1, "A8", |p| [255, 255, 255, p[0]])?,
        3 => plain(3, "RGB8", |p| [p[0], p[1], p[2], 255])?,
        5 => plain(4, "ARGB8", |p| [p[1], p[2], p[3], p[0]])?,
        74 => plain(8, "RGBA16", |p| [p[1], p[3], p[5], p[7]])?,
        28 | 29 => {
            let mut px = vec![0u32; count];
            // The decoder trusts the header of the data.
            let decoded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                texture2ddecoder::decode_unity_crunch(data, width as usize, height as usize, &mut px)
            }));
            decoded.map_err(|_| anyhow!("{name}: damaged data"))?.map_err(|e| anyhow!("{name}: {e}"))?;
            let rgba = px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8]).collect();
            let format = if format == 28 { "BC1 (Crunch)" } else { "BC3 (Crunch)" };
            Texture { name: name.to_owned(), width, height, rgba, format: format.into() }
        }
        f => bail!("{name}: Texturformat {f} wird nicht unterstützt"),
    };
    flip(&mut t);
    Ok(t)
}

fn flip(t: &mut Texture) {
    let row = t.width as usize * 4;
    let rows = t.height as usize;
    for y in 0..rows / 2 {
        let (above, below) = t.rgba.split_at_mut((rows - 1 - y) * row);
        above[y * row..][..row].swap_with_slice(&mut below[..row]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lowest_row_comes_first() {
        let t = decode("t", [1, 3], 3, &[1, 1, 1, 2, 2, 2, 3, 3, 3]).unwrap();
        assert_eq!(t.rgba, [3, 3, 3, 255, 2, 2, 2, 255, 1, 1, 1, 255]);
        assert_eq!(decode("t", [1, 1], 4, &[1, 2, 3, 4]).unwrap().rgba, [1, 2, 3, 4]);
        assert!(decode("t", [2, 3], 3, &[0; 17]).is_err());
        assert!(decode("t", [2, 2], 50, &[0; 15]).is_err());
        assert!(decode("t", [0, 3], 3, &[]).is_err());
        assert!(decode("t", [1, 1], 99, &[0; 99]).is_err());
    }
}
