//! BNTX textures: container parsing, Tegra X1 deswizzling and decoding.

use crate::bytes::Bytes;
use crate::scene::Texture;
use anyhow::{Context, Result, anyhow, bail};

pub fn load(d: &[u8]) -> Result<Vec<Texture>> {
    if !d.magic(b"BNTX") {
        bail!("not a BNTX file");
    }
    let count = d.u32_at(0x24)? as usize;
    let table = d.u64_at(0x28)? as usize;
    (0..count).map(|i| texture(d, d.u64_at(table + 8 * i)? as usize)).collect()
}

/// Like `load`, but turned into what people expect to see: normal maps get
/// their blue channel, which the game computes, back. Masks may have nothing in
/// the alpha channel, which is just another one of theirs.
pub fn load_visible(d: &[u8]) -> Result<Vec<Texture>> {
    let mut list = load(d)?;
    list.iter_mut().filter(|t| t.format == "BC5" && !t.name.ends_with("_flw")).for_each(complete_normals);
    let is_mask = |t: &&mut Texture| ["_lym", "_msk", "_rgn", "_mtl"].iter().any(|e| t.name.ends_with(e));
    list.iter_mut().filter(is_mask).filter(|t| t.is_invisible()).for_each(Texture::make_opaque);
    Ok(list)
}

/// Computes the blue channel of a normal map from the other two.
pub fn complete_normals(t: &mut Texture) {
    for p in t.rgba.as_chunks_mut::<4>().0 {
        let [x, y] = [p[0], p[1]].map(|v| v as f32 / 127.5 - 1.0);
        let z = (1.0 - x * x - y * y).max(0.0).sqrt();
        (p[2], p[3]) = ((z * 127.5 + 127.5) as u8, 255);
    }
}

/// A picture from another container in the arrangement of the Switch 2. Its
/// height decides on the size of the blocks.
pub fn from_blocks(name: String, [width, height]: [u32; 2], format: u32, src: &[u8]) -> Result<Texture> {
    if width == 0 || height == 0 || width > 16384 || height > 16384 {
        bail!("{name}: implausible size {width}x{height}");
    }
    let f = Format::from_id(format).with_context(|| format!("{name}: format {format:#x}"))?;
    let (bw, bh) = (width.div_ceil(f.bw) as usize, height.div_ceil(f.bh) as usize);
    src.sub(0, bw * bh * f.bpb)?;
    let data = deswizzle(src, bw, bh, f.bpb, 16, true);
    decode(Raw { name, width, height, format, data, swizzle: [2, 3, 4, 5], is_float: false })
}

/// A picture from another container, already in rows of pixels or blocks.
pub fn from_rows(name: String, [width, height]: [u32; 2], format: u32, src: &[u8]) -> Result<Texture> {
    let f = Format::from_id(format).with_context(|| format!("{name}: format {format:#x}"))?;
    let data = src.sub(0, width.div_ceil(f.bw) as usize * height.div_ceil(f.bh) as usize * f.bpb)?.to_vec();
    decode(Raw { name, width, height, format, data, swizzle: [2, 3, 4, 5], is_float: false })
}

/// A texture before decoding, in rows of pixels or compression blocks.
pub struct Raw {
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// Format number without the numeric type
    pub format: u32,
    pub data: Vec<u8>,
    swizzle: [u8; 4],
    /// Whether its numbers are fractions with an exponent
    pub is_float: bool,
}

/// The first texture of a file without decoding, e.g. for height maps.
pub fn raw(d: &[u8]) -> Result<Raw> {
    if !d.magic(b"BNTX") {
        bail!("not a BNTX file");
    }
    read(d, first(d)?, 0, 0)
}

fn first(d: &[u8]) -> Result<usize> {
    if !d.magic(b"BNTX") {
        bail!("not a BNTX file");
    }
    Ok(d.u64_at(d.u64_at(0x28)? as usize)? as usize)
}

/// Name of the first texture.
pub fn name(d: &[u8]) -> Result<String> {
    let at = d.u64_at(first(d)? + 0x60)? as usize;
    d.fixed_str(at + 2, d.u16_at(at)? as usize)
}

/// Names of all textures
pub fn names(d: &[u8]) -> Result<Vec<String>> {
    if !d.magic(b"BNTX") {
        bail!("not a BNTX file");
    }
    let table = d.u64_at(0x28)? as usize;
    (0..d.u32_at(0x24)? as usize)
        .map(|i| {
            let at = d.u64_at(d.u64_at(table + 8 * i)? as usize + 0x60)? as usize;
            d.fixed_str(at + 2, d.u16_at(at)? as usize)
        })
        .collect()
}

/// Name of the file as its header states it. The start of the file is enough.
pub fn file_name(d: &[u8]) -> Result<String> {
    if !d.magic(b"BNTX") {
        bail!("not a BNTX file");
    }
    let rest = d.get(d.u32_at(0x10)? as usize..).context("name")?;
    let end = rest.iter().take(256).position(|&b| b == 0).context("name without end")?;
    Ok(String::from_utf8_lossy(&rest[..end]).into_owned())
}

/// The first texture in the largest stored size within `limit` pixels.
pub fn load_small(d: &[u8], limit: u32) -> Result<Texture> {
    let o = first(d)?;
    let size = d.u32_at(o + 0x24)?.max(d.u32_at(o + 0x28)?);
    let levels = d.u16_at(o + 0x16)?.max(1) as u32;
    let level = (0..levels).find(|l| size >> l <= limit).unwrap_or(levels - 1);
    decode(read(d, o, level, 0)?)
}

/// All layers of a texture array.
pub fn load_layers(d: &[u8]) -> Result<Vec<Texture>> {
    use rayon::prelude::*;
    let o = first(d)?;
    (0..d.u32_at(o + 0x30)?).into_par_iter().map(|l| decode(read(d, o, 0, l)?)).collect()
}

fn read(d: &[u8], o: usize, level: u32, layer: u32) -> Result<Raw> {
    if !d.get(o..).unwrap_or(&[]).magic(b"BRTI") {
        bail!("missing BRTI block");
    }
    let linear = d.u16_at(o + 0x12)? == 1;
    let format = d.u32_at(o + 0x1C)?;
    let (width, height) = (d.u32_at(o + 0x24)?, d.u32_at(o + 0x28)?);
    let (width, height) = if level > 0 { ((width >> level).max(1), (height >> level).max(1)) } else { (width, height) };
    let block_height = 1usize << d.u32_at(o + 0x34)?.min(5);
    let swizzle = *d.sub(o + 0x58, 4)?.first_chunk().context("swizzle")?;
    let name_at = d.u64_at(o + 0x60)? as usize;
    let name = d.fixed_str(name_at + 2, d.u16_at(name_at)? as usize)?;
    // One address per level; layers follow each other at equal distance.
    let data_at = d.u64_at(d.u64_at(o + 0x70)? as usize + 8 * level as usize)? as usize;
    let layers = d.u32_at(o + 0x30)?.max(1);
    let data_at = data_at + (d.u32_at(o + 0x50)? / layers * layer) as usize;
    if width == 0 || height == 0 || width > 16384 || height > 16384 {
        bail!("{name}: implausible size {width}x{height}");
    }
    let f = Format::from_id(format >> 8).with_context(|| format!("{name}: format {format:#x}"))?;
    let (bw, bh) = (width.div_ceil(f.bw) as usize, height.div_ceil(f.bh) as usize);
    let src = d.get(data_at..).context("texture data out of range")?;
    let data = if linear {
        src.sub(0, bw * bh * f.bpb)?.to_vec()
    } else {
        deswizzle(src, bw, bh, f.bpb, block_height, false)
    };
    Ok(Raw { name, width, height, format: format >> 8, data, swizzle, is_float: format & 0xFF == 5 })
}

fn texture(d: &[u8], o: usize) -> Result<Texture> {
    decode(read(d, o, 0, 0)?)
}

fn decode(t: Raw) -> Result<Texture> {
    let f = Format::from_id(t.format).context("format")?;
    let mut rgba = f.decode(&t.data, t.width as usize, t.height as usize)?;
    apply_swizzle(&mut rgba, &t.swizzle);
    Ok(Texture { name: t.name, width: t.width, height: t.height, rgba, format: f.name.into() })
}

fn apply_swizzle(rgba: &mut [u8], sel: &[u8]) {
    if sel == [2, 3, 4, 5] || sel == [0, 0, 0, 0] {
        return;
    }
    for px in rgba.as_chunks_mut::<4>().0 {
        let s = [px[0], px[1], px[2], px[3]];
        for (out, &c) in px.iter_mut().zip(sel) {
            *out = match c {
                0 => 0,
                1 => 255,
                c => s[(c - 2).min(3) as usize],
            };
        }
    }
}

/// Places of a byte column and a row inside a GOB of 64 bytes by 8 rows. The
/// Switch 2 arranges them differently.
fn in_gob(x: usize, y: usize, second: bool) -> usize {
    let bit = |v: usize, from: u32, to: u32| (v >> from & 1) << to;
    let row = if second { bit(y, 0, 4) + bit(y, 1, 5) + bit(x, 4, 6) + bit(y, 2, 7) } else { bit(y, 0, 4) + bit(x, 4, 5) + bit(y, 1, 6) + bit(y, 2, 7) };
    x % 16 + row + bit(x, 5, 8)
}

/// Block-linear to linear, in units of compression blocks.
fn deswizzle(src: &[u8], w: usize, h: usize, bpb: usize, block_height: usize, second: bool) -> Vec<u8> {
    let gobs_x = (w * bpb).div_ceil(64);
    // Small textures use fewer GOBs per block than the header states.
    let mut bh = block_height;
    while bh > 1 && h <= bh * 4 {
        bh /= 2;
    }
    let mut out = vec![0; w * h * bpb];
    for y in 0..h {
        let block = (y / (8 * bh)) * gobs_x * 512 * bh + (y % (8 * bh)) / 8 * 512;
        for x in 0..w {
            let xb = x * bpb;
            let at = block + (xb / 64) * 512 * bh + in_gob(xb, y, second);
            let to = (y * w + x) * bpb;
            if let Some(s) = src.get(at..at + bpb) {
                out[to..to + bpb].copy_from_slice(s);
            }
        }
    }
    out
}

struct Format {
    name: &'static str,
    bw: u32,
    bh: u32,
    bpb: usize,
    kind: Kind,
}

enum Kind {
    Raw(fn(&[u8]) -> [u8; 4]),
    Block(fn(&[u8], usize, usize, &mut [u32]) -> Result<(), &'static str>),
    /// Values above one, read as red, green, blue and alpha
    Bright(fn(&[u8]) -> [f32; 4]),
    BrightBlocks,
    Astc,
}

impl Format {
    fn from_id(id: u32) -> Option<Self> {
        use texture2ddecoder as t;
        let raw = |name, bpb, f| Format { name, bw: 1, bh: 1, bpb, kind: Kind::Raw(f) };
        let bright = |name, bpb, f| Format { name, bw: 1, bh: 1, bpb, kind: Kind::Bright(f) };
        let bc = |name, bpb, f| Format { name, bw: 4, bh: 4, bpb, kind: Kind::Block(f) };
        let astc = |name, bw, bh| Format { name, bw, bh, bpb: 16, kind: Kind::Astc };
        Some(match id {
            0x02 => raw("R8", 1, |p| [p[0], 0, 0, 255]),
            0x05 => raw("RGB5A1", 2, |p| {
                let v = u16::from_le_bytes([p[0], p[1]]) as u32;
                let e = |v: u32| ((v & 31) * 255 / 31) as u8;
                [e(v), e(v >> 5), e(v >> 10), if v >> 15 != 0 { 255 } else { 0 }]
            }),
            0x07 => raw("R5G6B5", 2, |p| {
                let v = u16::from_le_bytes([p[0], p[1]]) as u32;
                let e = |v: u32, m: u32| (v * 255 / m) as u8;
                [e(v & 31, 31), e(v >> 5 & 63, 63), e(v >> 11, 31), 255]
            }),
            0x0A => raw("R16", 2, |p| [p[1], p[1], p[1], 255]),
            0x09 => raw("RG8", 2, |p| [p[0], p[1], 0, 255]),
            0x0B => raw("RGBA8", 4, |p| [p[0], p[1], p[2], p[3]]),
            0x0C => raw("BGRA8", 4, |p| [p[2], p[1], p[0], p[3]]),
            0x0E => raw("RGB10A2", 4, |p| {
                let v = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
                [(v >> 2) as u8, (v >> 12) as u8, (v >> 22) as u8, (v >> 30) as u8 * 85]
            }),
            // Heights as fractions
            0x14 => raw("R32F", 4, |p| { let v = (f32::from_le_bytes([p[0], p[1], p[2], p[3]]).clamp(0.0, 1.0) * 255.0) as u8; [v, v, v, 255] }),
            0x15 => bright("RGBA16F", 8, |p| std::array::from_fn(|i| half(u16::from_le_bytes([p[2 * i], p[2 * i + 1]])))),
            0x19 => bright("RGBA32F", 16, |p| {
                std::array::from_fn(|i| f32::from_le_bytes([p[4 * i], p[4 * i + 1], p[4 * i + 2], p[4 * i + 3]]))
            }),
            0x1A => bc("BC1", 8, t::decode_bc1a),
            0x1B => bc("BC2", 16, t::decode_bc2),
            0x1C => bc("BC3", 16, t::decode_bc3),
            0x1D => bc("BC4", 8, t::decode_bc4),
            0x1E => bc("BC5", 16, t::decode_bc5),
            0x1F => Format { name: "BC6H", bw: 4, bh: 4, bpb: 16, kind: Kind::BrightBlocks },
            0x20 => bc("BC7", 16, t::decode_bc7),
            0x2D => astc("ASTC 4x4", 4, 4),
            0x2E => astc("ASTC 5x4", 5, 4),
            0x2F => astc("ASTC 5x5", 5, 5),
            0x30 => astc("ASTC 6x5", 6, 5),
            0x31 => astc("ASTC 6x6", 6, 6),
            0x32 => astc("ASTC 8x5", 8, 5),
            0x33 => astc("ASTC 8x6", 8, 6),
            0x34 => astc("ASTC 8x8", 8, 8),
            0x35 => astc("ASTC 10x5", 10, 5),
            0x36 => astc("ASTC 10x6", 10, 6),
            0x37 => astc("ASTC 10x8", 10, 8),
            0x38 => astc("ASTC 10x10", 10, 10),
            0x39 => astc("ASTC 12x10", 12, 10),
            0x3A => astc("ASTC 12x12", 12, 12),
            _ => return None,
        })
    }

    fn decode(&self, blocks: &[u8], w: usize, h: usize) -> Result<Vec<u8>> {
        let mut px = vec![0u32; w * h];
        match self.kind {
            Kind::Raw(f) => return Ok(blocks.chunks_exact(self.bpb).flat_map(f).collect()),
            Kind::Bright(f) => return Ok(expose(&blocks.chunks_exact(self.bpb).map(f).collect::<Vec<_>>())),
            Kind::BrightBlocks => return Ok(expose(&bright_blocks(blocks, w, h))),
            Kind::Block(f) => f(blocks, w, h, &mut px),
            Kind::Astc => {
                texture2ddecoder::decode_astc(blocks, w, h, self.bw as usize, self.bh as usize, &mut px)
            }
        }
        .map_err(|e| anyhow!("{}: {e}", self.name))?;
        // The decoder packs pixels as BGRA.
        Ok(px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8]).collect())
    }
}

fn bright_blocks(blocks: &[u8], w: usize, h: usize) -> Vec<[f32; 4]> {
    let mut out = vec![[0.0, 0.0, 0.0, 1.0]; w * h];
    for (i, block) in blocks.chunks_exact(16).enumerate() {
        let mut texels = [0f32; 48];
        bcdec_rs::bc6h_float(block, &mut texels, 12, false);
        let (bx, by) = (i % w.div_ceil(4) * 4, i / w.div_ceil(4) * 4);
        for (k, c) in texels.as_chunks::<3>().0.iter().enumerate() {
            let (x, y) = (bx + k % 4, by + k / 4);
            if x < w && y < h {
                out[y * w + x][..3].copy_from_slice(c);
            }
        }
    }
    out
}

/// Turns light into colors. Brighter pictures are darkened so that nearly all
/// of them stays below white.
fn expose(light: &[[f32; 4]]) -> Vec<u8> {
    let level = |p: &[f32; 4]| p[0].max(p[1]).max(p[2]);
    let mut levels: Vec<f32> = light.iter().step_by(light.len() / 4096 + 1).map(level).filter(|v| v.is_finite()).collect();
    levels.sort_by(f32::total_cmp);
    let white = levels.get(levels.len() * 98 / 100).copied().unwrap_or(1.0).max(1.0);
    light.iter().flat_map(|p| [encode_srgb(p[0] / white), encode_srgb(p[1] / white), encode_srgb(p[2] / white), (p[3].clamp(0.0, 1.0) * 255.0) as u8]).collect()
}

pub fn half(v: u16) -> f32 {
    let sign = if v & 0x8000 != 0 { -1.0 } else { 1.0 };
    let (e, m) = ((v >> 10 & 31) as i32, (v & 0x3FF) as f32);
    sign * match e {
        0 => m * 2f32.powi(-24),
        31 => f32::INFINITY,
        _ => (1.0 + m / 1024.0) * 2f32.powi(e - 15),
    }
}

pub fn encode_srgb(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let s = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0 + 0.5) as u8
}
pub fn decode_srgb(v: u8) -> f32 {
    let v = v as f32 / 255.0;
    if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bright_pictures_keep_their_shades() {
        let light: Vec<[f32; 4]> = (0..100).map(|i| [i as f32 / 10.0, 0.0, 0.0, 1.0]).collect();
        let out = expose(&light);
        assert_eq!(out[..4], [0, 0, 0, 255]);
        // Without exposure everything from the tenth value on would be white.
        assert!(out[4 * 20] < out[4 * 60] && out[4 * 60] < 255);
        let dim = expose(&[[0.5, 0.0, 0.0, 1.0]; 10]);
        assert_eq!(dim[0], encode_srgb(0.5));
    }
}
