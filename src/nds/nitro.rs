//! Nintendo's Nitro 3D models (NSBMD) and textures (NSBTX).

use crate::bytes::Bytes;
use crate::scene::*;
use anyhow::{Context, Result, bail};
use glam::{Mat3, Mat4, Vec3};
use std::collections::HashMap;

pub fn fx32(d: &[u8], p: usize) -> Result<f32> {
    Ok(d.i32_at(p)? as f32 / 4096.0)
}
pub fn fx16(d: &[u8], p: usize) -> Result<f32> {
    Ok(d.i16_at(p)? as f32 / 4096.0)
}
fn fx32x3(d: &[u8], p: usize) -> Result<Vec3> {
    Ok(Vec3::new(fx32(d, p)?, fx32(d, p + 4)?, fx32(d, p + 8)?))
}
pub fn rgb5(c: u16) -> [f32; 3] {
    [c & 31, c >> 5 & 31, c >> 10 & 31].map(|v| v as f32 / 31.0)
}

/// Locates a block (e.g. `TEX0`) inside a Nitro file.
pub fn block<'a>(d: &'a [u8], magic: &[u8]) -> Result<Option<&'a [u8]>> {
    for i in 0..d.u16_at(14)? as usize {
        let b = d.get(d.u32_at(16 + 4 * i)? as usize..).context("block out of range")?;
        if b.magic(magic) {
            return Ok(Some(b));
        }
    }
    Ok(None)
}

/// Name -> position of the entry's data.
pub fn dict(d: &[u8], p: usize) -> Result<Vec<(String, usize)>> {
    let count = d.u8_at(p + 1)? as usize;
    let entries = p + d.u16_at(p + 6)? as usize;
    let unit = d.u16_at(entries)? as usize;
    let names = entries + d.u16_at(entries + 2)? as usize;
    (0..count).map(|i| Ok((d.fixed_str(names + 16 * i, 16)?, entries + 4 + unit * i))).collect()
}

/// Rotation with one row/column being a unit axis.
pub fn pivot(index: usize, a: f32, b: f32, neg: bool, rev_c: bool, rev_d: bool) -> Mat3 {
    let mut m = [[0.0f32; 3]; 3];
    let (row, col) = ((index / 3).min(2), index % 3);
    let rows: Vec<usize> = (0..3).filter(|&r| r != row).collect();
    let cols: Vec<usize> = (0..3).filter(|&c| c != col).collect();
    m[row][col] = if neg { -1.0 } else { 1.0 };
    m[rows[0]][cols[0]] = a;
    m[rows[0]][cols[1]] = b;
    m[rows[1]][cols[0]] = if rev_c { -b } else { b };
    m[rows[1]][cols[1]] = if rev_d { -a } else { a };
    Mat3::from_cols_array_2d(&m)
}

// ---------------------------------------------------------------- textures

/// The `TEX0` block of an NSBMD or NSBTX file.
#[derive(Clone)]
pub struct TexSet {
    data: Vec<u8>,
    pub textures: Vec<(String, usize)>,
    pub palettes: Vec<(String, usize)>,
}

impl TexSet {
    pub fn parse(file: &[u8]) -> Result<Option<Self>> {
        let Some(b) = block(file, b"TEX0")? else { return Ok(None) };
        let size = (b.u32_at(4)? as usize).min(b.len());
        let data = b[..size].to_vec();
        let textures = dict(&data, data.u16_at(0x0E)? as usize)?;
        let palettes = match data.u16_at(0x34)? {
            0 => Vec::new(),
            p => dict(&data, p as usize)?,
        };
        Ok(Some(Self { data, textures, palettes }))
    }

    /// Width and height of a texture
    pub fn size(&self, tex: usize) -> Option<[u32; 2]> {
        let params = self.data.u32_at(self.textures.get(tex)?.1).ok()?;
        Some([8 << (params >> 20 & 7), 8 << (params >> 23 & 7)])
    }

    pub fn has(&self, name: &str) -> bool {
        self.textures.iter().any(|t| t.0 == name)
    }

    /// Best guess for a texture that is not paired with a palette by a model.
    pub fn guess_palette(&self, tex: usize) -> Option<usize> {
        let name = &self.textures.get(tex)?.0;
        let stem = |s: &str| s.trim_end_matches("_pl").to_owned();
        self.palettes
            .iter()
            .position(|p| stem(&p.0) == *name)
            .or_else(|| self.palettes.iter().position(|p| p.0.starts_with(name.as_str())))
            .or((self.palettes.len() == self.textures.len()).then_some(tex))
            .or((!self.palettes.is_empty()).then_some(0))
    }

    pub fn decode_named(&self, tex: &str, pal: Option<&str>) -> Result<(Texture, bool)> {
        let t = self.textures.iter().position(|t| t.0 == tex).context("texture not found")?;
        let p = pal.and_then(|n| self.palettes.iter().position(|p| p.0 == n)).or_else(|| self.guess_palette(t));
        self.decode(t, p)
    }

    /// Returns the image and whether it has translucent (not just cut out) texels.
    pub fn decode(&self, tex: usize, pal: Option<usize>) -> Result<(Texture, bool)> {
        let d = &self.data[..];
        let (name, at) = self.textures.get(tex).context("texture index")?;
        let param = d.u32_at(*at)?;
        let addr = (param & 0xFFFF) as usize * 8;
        let (w, h) = (8usize << (param >> 20 & 7), 8usize << (param >> 23 & 7));
        let format = param >> 26 & 7;
        let clear0 = param >> 29 & 1 != 0;
        let base = d.u32_at(if format == 5 { 0x24 } else { 0x14 })? as usize + addr;
        let pal_base = match pal.and_then(|p| self.palettes.get(p)) {
            Some((_, p)) => d.u32_at(0x38)? as usize + d.u16_at(*p)? as usize * 8,
            None => 0,
        };
        let color = |i: usize| -> [u8; 3] {
            let c = if pal_base == 0 {
                let g = (i as u16 * 2).min(31);
                g | g << 5 | g << 10
            } else {
                d.u16_at(pal_base + 2 * i).unwrap_or(0)
            };
            [c & 31, c >> 5 & 31, c >> 10 & 31].map(|v| (v << 3 | v >> 2) as u8)
        };
        let mut out = vec![0u8; w * h * 4];
        let mut translucent = false;
        let mut put = |i: usize, c: [u8; 3], a: u8| {
            out[4 * i..4 * i + 4].copy_from_slice(&[c[0], c[1], c[2], a]);
        };
        let names = ["", "A3I5", "4 Farben", "16 Farben", "256 Farben", "4x4", "A5I3", "RGB555"];
        match format {
            1 | 6 => {
                let (bits, max) = if format == 1 { (5, 7) } else { (3, 31) };
                for (i, &b) in d.sub(base, w * h)?.iter().enumerate() {
                    let a = (b >> bits) as u32 * 255 / max;
                    // Many solid textures use these formats for their shades.
                    translucent |= a > 0 && a < 255;
                    put(i, color((b & ((1 << bits) - 1)) as usize), a as u8);
                }
            }
            2..=4 => {
                let bpp = 1 << (format - 1);
                let src = d.sub(base, w * h * bpp / 8)?;
                for i in 0..w * h {
                    let bit = i * bpp;
                    let v = (src[bit / 8] >> (bit % 8)) as usize & ((1 << bpp) - 1);
                    put(i, color(v), if v == 0 && clear0 { 0 } else { 255 });
                }
            }
            5 => {
                let idx = d.u32_at(0x28)? as usize + addr / 2;
                for b in 0..w * h / 16 {
                    let texels = d.u32_at(base + 4 * b)?;
                    let info = d.u16_at(idx + 2 * b)? as usize;
                    let pal = (info & 0x3FFF) * 2;
                    let (c0, c1) = (color(pal), color(pal + 1));
                    let mix = |x: u16, y: u16, n: u16| -> [u8; 3] {
                        std::array::from_fn(|k| ((c0[k] as u16 * x + c1[k] as u16 * y) / n) as u8)
                    };
                    let table = match info >> 14 {
                        0 => [Some(c0), Some(c1), Some(color(pal + 2)), None],
                        1 => [Some(c0), Some(c1), Some(mix(1, 1, 2)), None],
                        2 => [Some(c0), Some(c1), Some(color(pal + 2)), Some(color(pal + 3))],
                        _ => [Some(c0), Some(c1), Some(mix(5, 3, 8)), Some(mix(3, 5, 8))],
                    };
                    let (bx, by) = (b % (w / 4) * 4, b / (w / 4) * 4);
                    for t in 0..16 {
                        let c = table[(texels >> (2 * t) & 3) as usize];
                        put((by + t / 4) * w + bx + t % 4, c.unwrap_or_default(), if c.is_some() { 255 } else { 0 });
                    }
                }
            }
            7 => {
                for i in 0..w * h {
                    let c = d.u16_at(base + 2 * i)?;
                    let rgb = [c & 31, c >> 5 & 31, c >> 10 & 31].map(|v| (v << 3 | v >> 2) as u8);
                    put(i, rgb, if c & 0x8000 != 0 { 255 } else { 0 });
                }
            }
            f => bail!("{name}: texture format {f}"),
        }
        let tex = Texture {
            name: name.clone(),
            width: w as u32,
            height: h as u32,
            rgba: out,
            format: names[format as usize].into(),
        };
        Ok((tex, translucent))
    }
}

// ------------------------------------------------------------------- rig

/// Matrix computations recorded from the model's render command list.
#[derive(Clone, Debug)]
enum Op {
    Identity,
    Node { base: usize, node: usize, parent: Option<usize>, compensate: bool },
    Mix(Vec<(usize, usize, f32)>),
}

#[derive(Clone)]
pub struct NitroRig {
    ops: Vec<Op>,
    inv_bind: Vec<Mat4>,
    pub parents: Vec<Option<usize>>,
    /// Node controlling each mesh's visibility.
    pub mesh_node: Vec<usize>,
}

impl NitroRig {
    /// Parent and scale compensation per joint, as used by the matrix ops.
    pub fn hierarchy(&self, joints: usize) -> (Vec<Option<usize>>, Vec<bool>) {
        let (mut parents, mut compensated) = (vec![None; joints], vec![false; joints]);
        for op in &self.ops {
            if let Op::Node { base, node, compensate, .. } = op
                && *node < joints
            {
                parents[*node] = match &self.ops[*base] {
                    Op::Node { node: p, .. } if p != node => Some(*p),
                    _ => None,
                };
                compensated[*node] = *compensate;
            }
        }
        (parents, compensated)
    }

    /// Joints and weights behind every palette slot; empty means static.
    pub fn influences(&self) -> Vec<Vec<(usize, f32)>> {
        let single = |i: usize| match &self.ops[i] {
            Op::Node { node, .. } => Some(*node),
            _ => None,
        };
        (0..self.ops.len())
            .map(|i| match &self.ops[i] {
                Op::Mix(parts) => parts.iter().filter_map(|(src, node, w)| Some((single(*src).unwrap_or(*node), *w))).collect(),
                _ => single(i).map(|n| (n, 1.0)).into_iter().collect(),
            })
            .collect()
    }

    pub fn resolve(&self, pose: &Pose) -> Resolved {
        let mut palette: Vec<Mat4> = Vec::with_capacity(self.ops.len());
        let mut node_pos: Vec<Option<Vec3>> = vec![None; pose.joints.len()];
        for op in &self.ops {
            let m = match op {
                Op::Identity => Mat4::IDENTITY,
                Op::Node { base, node, parent, compensate } => {
                    let j = pose.joints.get(*node).copied().unwrap_or_default();
                    let mut m = j.matrix();
                    if let (true, Some(p)) = (compensate, parent.and_then(|p| pose.joints.get(p)))
                        && p.scale.min_element() > 1e-4 {
                            let r = Mat3::from_diagonal(p.scale.recip()) * Mat3::from_mat4(m);
                            m = Mat4::from_mat3_translation(r, j.trans);
                        }
                    let m = palette[*base] * m;
                    if let Some(p) = node_pos.get_mut(*node) {
                        *p = Some(m.w_axis.truncate());
                    }
                    m
                }
                Op::Mix(parts) => {
                    let mut sum = Mat4::ZERO;
                    for (src, node, w) in parts {
                        let inv = self.inv_bind.get(*node).copied().unwrap_or(Mat4::IDENTITY);
                        sum += palette[*src] * inv * *w;
                    }
                    sum
                }
            };
            palette.push(m);
        }
        let bones = (0..node_pos.len())
            .filter_map(|i| Some([node_pos[self.parents[i]?]?, node_pos[i]?]))
            .collect();
        Resolved { palette, bones }
    }
}

// ----------------------------------------------------------------- models

pub fn model_names(file: &[u8]) -> Result<Vec<String>> {
    let b = block(file, b"MDL0")?.context("no MDL0 block")?;
    Ok(dict(b, 8)?.into_iter().map(|(n, _)| n).collect())
}

/// Texture names used by a model, to find a matching external NSBTX.
pub fn texture_refs(file: &[u8], index: usize) -> Result<Vec<String>> {
    let b = block(file, b"MDL0")?.context("no MDL0 block")?;
    let (_, at) = dict(b, 8)?.into_iter().nth(index).context("model index")?;
    let m = &b[(b.u32_at(at)? as usize).min(b.len())..];
    let mats = m.get(m.u32_at(8)? as usize..).context("materials")?;
    Ok(dict(mats, mats.u16_at(0)? as usize)?.into_iter().map(|(n, _)| n).collect())
}

pub struct NitroModel {
    pub model: Model,
    pub missing_textures: usize,
}

pub fn load_model(file: &[u8], index: usize, textures: Option<&TexSet>) -> Result<NitroModel> {
    let b = block(file, b"MDL0")?.context("no MDL0 block")?;
    let (name, at) = dict(b, 8)?.into_iter().nth(index).context("model index")?;
    let m = b.get(b.u32_at(at)? as usize..).context("model out of range")?;

    let (sbc, mat_ofs) = (m.u32_at(4)? as usize, m.u32_at(8)? as usize);
    let (shp_ofs, evp_ofs) = (m.u32_at(12)? as usize, m.u32_at(16)? as usize);
    let maya = m.u8_at(0x15)? == 1;
    let pos_scale = fx32(m, 0x1C)?;

    let nodes = dict(m, 0x40)?;
    let mut joint_names = Vec::new();
    let mut rest = Vec::new();
    for (n, p) in &nodes {
        joint_names.push(n.clone());
        rest.push(node(m, 0x40 + m.u32_at(*p)? as usize)?);
    }
    let inv_bind = if evp_ofs != 0 && evp_ofs < m.len() {
        (0..nodes.len())
            .map(|i| {
                let v = |k: usize| fx32x3(m, evp_ofs + 0x54 * i + 12 * k);
                Ok(Mat4::from_cols(
                    v(0)?.extend(0.0),
                    v(1)?.extend(0.0),
                    v(2)?.extend(0.0),
                    v(3)?.extend(1.0),
                ))
            })
            .collect::<Result<Vec<_>>>()
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    let mats = m.get(mat_ofs..).context("materials out of range")?;
    let (mut materials, sizes, tex_list, missing) = load_materials(mats, textures)?;
    let shapes = {
        let s = m.get(shp_ofs..).context("shapes out of range")?;
        dict(s, 0)?
            .into_iter()
            .map(|(n, p)| {
                let sh = s.u32_at(p)? as usize;
                let dl = s.sub(sh + s.u32_at(sh + 8)? as usize, s.u32_at(sh + 12)? as usize)?;
                Ok((n, dl))
            })
            .collect::<Result<Vec<_>>>()?
    };

    // Run the render command list once, recording how matrices are derived.
    let mut ops = vec![Op::Identity];
    let mut stack = [0usize; 32];
    let mut cur = 0usize;
    let mut parents = vec![None; nodes.len()];
    let (mut material, mut vis_node, mut scaled) = (0usize, 0usize, false);
    let mut mesh_node = Vec::new();
    let mut geo = Geometry::default();
    let mut meshes = Vec::new();
    let mut p = sbc;
    for _ in 0..100_000 {
        let c = m.u8_at(p)?;
        let (cmd, opt) = (c & 0x1F, c >> 5);
        let arg = |i: usize| m.u8_at(p + 1 + i).map(usize::from);
        let len = match cmd {
            0 => 0,
            1 => break,
            2 => {
                vis_node = arg(0)?;
                2
            }
            3 => {
                cur = stack[arg(0)? & 31];
                1
            }
            4 => {
                material = arg(0)?;
                1
            }
            5 => {
                let (sname, dl) = shapes.get(arg(0)?).context("shape index")?;
                let start = geo.indices.len() as u32;
                let mat = material.min(materials.len().saturating_sub(1));
                let scale = if scaled { pos_scale } else { 1.0 };
                geo.run(dl, &stack, cur, scale, sizes.get(mat).copied().unwrap_or([1.0; 2]))?;
                meshes.push(Mesh { name: sname.clone(), material: mat, indices: start..geo.indices.len() as u32 });
                mesh_node.push(vis_node);
                1
            }
            6 => {
                let (n, parent, flags) = (arg(0)?, arg(1)?, arg(2)?);
                let mut k = 3;
                let store = if opt & 1 != 0 { k += 1; Some(arg(k - 1)?) } else { None };
                if opt & 2 != 0 {
                    cur = stack[arg(k)? & 31];
                    k += 1;
                }
                let parent = (parent != n && parent < nodes.len()).then_some(parent);
                if let Some(slot) = parents.get_mut(n) {
                    *slot = parent;
                }
                ops.push(Op::Node { base: cur, node: n, parent, compensate: maya && flags & 1 != 0 });
                cur = ops.len() - 1;
                if let Some(s) = store {
                    stack[s & 31] = cur;
                }
                k
            }
            7 | 8 => {
                let mut k = 1;
                let store = if opt & 1 != 0 { k += 1; Some(arg(k - 1)?) } else { None };
                if opt & 2 != 0 {
                    cur = stack[arg(k)? & 31];
                    k += 1;
                }
                if let Some(s) = store {
                    stack[s & 31] = cur;
                }
                k
            }
            9 => {
                let (store, n) = (arg(0)?, arg(1)?);
                let parts = (0..n)
                    .map(|i| {
                        let o = 2 + 3 * i;
                        Ok((stack[arg(o)? & 31], arg(o + 1)?, arg(o + 2)? as f32 / 256.0))
                    })
                    .collect::<Result<Vec<_>>>()?;
                ops.push(Op::Mix(normalized(parts)));
                cur = ops.len() - 1;
                stack[store & 31] = cur;
                2 + 3 * n
            }
            10 => 8,
            11 => {
                scaled = opt & 1 == 0;
                0
            }
            12 | 13 => 2,
            c => bail!("unknown render command {c:#x}"),
        };
        p += 1 + len;
    }
    if materials.is_empty() {
        materials.push(Material::default());
    }
    let model = Model {
        name,
        vertices: geo.vertices,
        indices: geo.indices,
        meshes,
        materials,
        textures: tex_list,
        joint_names,
        rest,
        rig: Rig::Nitro(NitroRig { ops, inv_bind, parents, mesh_node }),
    };
    Ok(NitroModel { model, missing_textures: missing })
}

fn normalized(mut parts: Vec<(usize, usize, f32)>) -> Vec<(usize, usize, f32)> {
    let sum: f32 = parts.iter().map(|p| p.2).sum();
    if sum > 0.0 {
        parts.iter_mut().for_each(|p| p.2 /= sum);
    }
    parts
}

fn node(m: &[u8], p: usize) -> Result<Joint> {
    let flag = m.u16_at(p)?;
    let mut at = p + 4;
    let mut j = Joint::default();
    if flag & 1 == 0 {
        j.trans = fx32x3(m, at)?;
        at += 12;
    }
    if flag & 2 == 0 {
        if flag & 8 != 0 {
            let (a, b) = (fx16(m, at)?, fx16(m, at + 2)?);
            j.rot = pivot((flag >> 4 & 15) as usize, a, b, flag & 0x100 != 0, flag & 0x200 != 0, flag & 0x400 != 0);
            at += 4;
        } else {
            let mut v = [fx16(m, p + 2)?; 9];
            for (i, x) in v.iter_mut().enumerate().skip(1) {
                *x = fx16(m, at + 2 * (i - 1))?;
            }
            j.rot = Mat3::from_cols_array(&v);
            at += 16;
        }
    }
    if flag & 4 == 0 {
        j.scale = fx32x3(m, at)?;
    }
    Ok(j)
}

/// Texture matrix as computed by the SDK for Maya models.
pub fn texture_matrix(scale: [f32; 2], sin: f32, cos: f32, trans: [f32; 2]) -> UvTransform {
    let [ss, st] = scale;
    UvTransform {
        x: [ss * cos, -st * sin, ss * (-0.5 * cos - (0.5 * sin - 0.5) - trans[0])],
        y: [ss * sin, st * cos, st * (-0.5 * cos + (0.5 * sin - 0.5) + trans[1]) + 1.0],
    }
}

type Materials = (Vec<Material>, Vec<[f32; 2]>, Vec<Texture>, usize);

fn load_materials(d: &[u8], set: Option<&TexSet>) -> Result<Materials> {
    // Texture and palette names list the materials that use them.
    let users = |ofs: usize| -> Result<HashMap<usize, String>> {
        let mut map = HashMap::new();
        for (name, p) in dict(d, ofs)? {
            let (list, n) = (d.u16_at(p)? as usize, d.u8_at(p + 2)? as usize);
            for i in 0..n {
                map.insert(d.u8_at(list + i)? as usize, name.clone());
            }
        }
        Ok(map)
    };
    let tex_of = users(d.u16_at(0)? as usize)?;
    let pal_of = users(d.u16_at(2)? as usize)?;
    let (mut materials, mut sizes, mut textures) = (Vec::new(), Vec::new(), Vec::<Texture>::new());
    let mut cache: HashMap<(String, Option<String>), (usize, bool)> = HashMap::new();
    let mut missing = 0;
    for (i, (name, p)) in dict(d, 4)?.into_iter().enumerate() {
        let m = d.get(d.u32_at(p)? as usize..).context("material out of range")?;
        let diff_amb = m.u32_at(4)?;
        let poly = m.u32_at(12)?;
        let tex_param = m.u32_at(0x14)?;
        let flag = m.u16_at(0x1E)?;
        let mut size = [m.u16_at(0x20)? as f32, m.u16_at(0x22)? as f32];
        let mut at = 0x2C;
        let (mut scale, mut rot, mut trans) = ([1.0; 2], [0.0, 1.0], [0.0; 2]);
        if flag & 1 != 0 {
            if flag & 2 == 0 {
                scale = [fx32(m, at)?, fx32(m, at + 4)?];
                at += 8;
            }
            if flag & 4 == 0 {
                rot = [fx16(m, at)?, fx16(m, at + 2)?];
                at += 4;
            }
            if flag & 8 == 0 {
                trans = [fx32(m, at)?, fx32(m, at + 4)?];
            }
        }
        let mut texture = None;
        let mut translucent = false;
        let mut cutout = false;
        if let Some(tex) = tex_of.get(&i) {
            let key = (tex.clone(), pal_of.get(&i).cloned());
            if let Some(&(t, tr)) = cache.get(&key) {
                texture = Some(t);
                translucent = tr;
            } else if let Some((t, tr)) = set.and_then(|s| s.decode_named(tex, key.1.as_deref()).ok()) {
                textures.push(t);
                texture = Some(textures.len() - 1);
                translucent = tr;
                cache.insert(key, (textures.len() - 1, tr));
            } else {
                missing += 1;
            }
            if let Some(t) = texture.map(|t| &textures[t]) {
                size = [t.width as f32, t.height as f32];
                cutout = t.rgba.as_chunks::<4>().0.iter().any(|p| p[3] < 255);
            }
        }
        let wrap = |rep: u32, flip: u32| match (tex_param >> rep & 1, tex_param >> flip & 1) {
            (0, _) => Wrap::Clamp,
            (_, 0) => Wrap::Repeat,
            _ => Wrap::Mirror,
        };
        let alpha = (poly >> 16 & 31) as f32 / 31.0;
        let lit = poly & 15 != 0;
        let diffuse = rgb5(diff_amb as u16);
        let ambient = rgb5((diff_amb >> 16) as u16);
        let rgb: [f32; 3] = std::array::from_fn(|k| (diffuse[k] + ambient[k] * 0.5).min(1.0));
        let rgb = if lit && rgb.iter().sum::<f32>() > 0.1 { rgb } else { [1.0; 3] };
        materials.push(Material {
            name,
            texture,
            normal_map: None,
            second: None,
            hidden: false,
            wrap: [wrap(16, 18), wrap(17, 19)],
            // Alpha 0 means wireframe on the DS; show it solid instead.
            color: [rgb[0], rgb[1], rgb[2], if alpha == 0.0 { 1.0 } else { alpha }],
            alpha: match (translucent || (alpha > 0.0 && alpha < 1.0), cutout) {
                (true, _) => Alpha::Blend,
                (_, true) => Alpha::Mask,
                _ => Alpha::Opaque,
            },
            cull: match poly >> 6 & 3 {
                1 => Cull::Front,
                2 => Cull::Back,
                _ => Cull::None,
            },
            unlit: !lit,
            uv: texture_matrix(scale, rot[0], rot[1], trans),
            pixelated: true,
            unit: 0,
            placements: Default::default(),
            expressions: None,
        });
        sizes.push(size.map(|s| s.max(1.0)));
    }
    Ok((materials, sizes, textures, missing))
}

// --------------------------------------------------------------- geometry

#[derive(Default)]
struct Geometry {
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
}

impl Geometry {
    /// Interprets a GX display list.
    fn run(&mut self, dl: &[u8], stack: &[usize; 32], cur: usize, scale: f32, size: [f32; 2]) -> Result<()> {
        let mut v = Vertex { joints: [cur as u32, 0, 0, 0], ..Default::default() };
        let mut pos = [0i32; 3];
        let mut mul = [scale; 3];
        let (mut prim, mut start) = (0u32, self.vertices.len());
        let mut p = 0;
        while p + 4 <= dl.len() {
            let cmds = dl.sub(p, 4)?;
            p += 4;
            for &cmd in cmds {
                let n = match cmd {
                    0x00 | 0x11 | 0x15 | 0x41 => 0,
                    0x10 | 0x12..=0x14 | 0x20..=0x22 | 0x24..=0x2B | 0x30..=0x33 | 0x40 | 0x50 | 0x60 | 0x72 => 1,
                    0x23 | 0x71 => 2,
                    0x1B | 0x1C | 0x70 => 3,
                    0x1A => 9,
                    0x17 | 0x19 => 12,
                    0x16 | 0x18 => 16,
                    0x34 => 32,
                    c => bail!("unknown GX command {c:#x}"),
                };
                let a = if n > 0 { dl.u32_at(p)? } else { 0 };
                let (lo, hi) = (a as i16 as i32, (a >> 16) as i16 as i32);
                let ten = |s: u32| ((a >> s << 22) as i32) >> 22;
                let mut emit = true;
                match cmd {
                    0x23 => pos = [lo, hi, dl.i16_at(p + 4)? as i32],
                    0x24 => pos = [ten(0) << 6, ten(10) << 6, ten(20) << 6],
                    0x25 => pos = [lo, hi, pos[2]],
                    0x26 => pos = [lo, pos[1], hi],
                    0x27 => pos = [pos[0], lo, hi],
                    0x28 => (0..3).for_each(|i| pos[i] += ten(10 * i as u32)),
                    _ => emit = false,
                }
                if emit {
                    v.pos = std::array::from_fn(|i| pos[i] as f32 / 4096.0 * mul[i]);
                    self.vertices.push(v);
                }
                match cmd {
                    0x14 => {
                        v.joints[0] = stack[(a & 31) as usize] as u32;
                        // The position scale belongs to the replaced matrix.
                        mul = [1.0; 3];
                    }
                    0x1B => {
                        for (i, m) in mul.iter_mut().enumerate() {
                            *m *= fx32(dl, p + 4 * i)?;
                        }
                    }
                    0x20 => {
                        let c = rgb5(a as u16);
                        v.color = [c[0], c[1], c[2], 1.0];
                    }
                    0x21 => {
                        v.normal = [0, 10, 20].map(|s| ten(s) as f32 / 512.0);
                        v.color = [1.0; 4];
                    }
                    0x22 => v.uv = [lo as f32 / 16.0 / size[0], hi as f32 / 16.0 / size[1]],
                    0x40 => {
                        prim = a & 3;
                        start = self.vertices.len();
                    }
                    0x41 => self.assemble(prim, start),
                    _ => {}
                }
                p += 4 * n;
            }
        }
        Ok(())
    }

    fn assemble(&mut self, prim: u32, start: usize) {
        let n = self.vertices.len() - start;
        let s = start as u32;
        let mut tri = |a: usize, b: usize, c: usize| {
            self.indices.extend([s + a as u32, s + b as u32, s + c as u32]);
        };
        match prim {
            0 => (0..n / 3).for_each(|i| tri(3 * i, 3 * i + 1, 3 * i + 2)),
            1 => (0..n / 4).for_each(|i| {
                tri(4 * i, 4 * i + 1, 4 * i + 2);
                tri(4 * i, 4 * i + 2, 4 * i + 3);
            }),
            2 => (0..n.saturating_sub(2)).for_each(|i| {
                if i % 2 == 0 { tri(i, i + 1, i + 2) } else { tri(i + 1, i, i + 2) }
            }),
            _ => (0..(n / 2).saturating_sub(1)).for_each(|i| {
                tri(2 * i, 2 * i + 1, 2 * i + 3);
                tri(2 * i, 2 * i + 3, 2 * i + 2);
            }),
        }
    }
}
