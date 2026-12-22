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

/// A texture before decoding, in rows of pixels or compression blocks.
pub struct Raw {
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// Format number without the numeric type
    pub format: u32,
    pub data: Vec<u8>,
    swizzle: [u8; 4],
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
        deswizzle(src, bw, bh, f.bpb, block_height)
    };
    Ok(Raw { name, width, height, format: format >> 8, data, swizzle })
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

/// Block-linear to linear, in units of compression blocks.
fn deswizzle(src: &[u8], w: usize, h: usize, bpb: usize, block_height: usize) -> Vec<u8> {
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
            let gob = block + (xb / 64) * 512 * bh;
            let at = gob
                + ((xb % 64) / 32) * 256
                + ((y % 8) / 2) * 64
                + ((xb % 32) / 16) * 32
                + (y % 2) * 16
                + xb % 16;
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
    Astc,
}

impl Format {
    fn from_id(id: u32) -> Option<Self> {
        use texture2ddecoder as t;
        let raw = |name, bpb, f| Format { name, bw: 1, bh: 1, bpb, kind: Kind::Raw(f) };
        let bc = |name, bpb, f| Format { name, bw: 4, bh: 4, bpb, kind: Kind::Block(f) };
        let astc = |name, bw, bh| Format { name, bw, bh, bpb: 16, kind: Kind::Astc };
        Some(match id {
            0x02 => raw("R8", 1, |p| [p[0], 0, 0, 255]),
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
            0x15 => raw("RGBA16F", 8, |p| {
                std::array::from_fn(|i| {
                    let v = half(u16::from_le_bytes([p[2 * i], p[2 * i + 1]]));
                    if i == 3 { (v.clamp(0.0, 1.0) * 255.0) as u8 } else { encode_srgb(v) }
                })
            }),
            0x1A => bc("BC1", 8, t::decode_bc1a),
            0x1B => bc("BC2", 16, t::decode_bc2),
            0x1C => bc("BC3", 16, t::decode_bc3),
            0x1D => bc("BC4", 8, t::decode_bc4),
            0x1E => bc("BC5", 16, t::decode_bc5),
            0x1F => bc("BC6H", 16, t::decode_bc6_unsigned),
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
