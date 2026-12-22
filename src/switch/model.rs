//! Trinity engine models: TRMDL, TRMSH, TRMBF, TRSKL and TRMTR.

use super::bntx::{self, decode_srgb, encode_srgb, half};
use super::flat::{self, Table};
use super::trpfs::Trpfs;
use crate::bytes::Bytes;
use crate::scene::*;
use anyhow::{Context, Result, bail};
use glam::{EulerRot, Mat4, Quat, Vec3};
use rayon::prelude::*;
use std::collections::HashMap;

/// Resolves `name` relative to directory `dir` (which ends in '/').
pub fn join(dir: &str, name: &str) -> String {
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for p in name.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

const PLAYER_SKELETON: &str = "chara/model_pc_base/model/p0_base.trskl";

pub fn dir_of(path: &str) -> &str {
    &path[..path.rfind('/').map_or(0, |i| i + 1)]
}

/// Loads a model. `materials` overrides the material file, e.g. for shinies.
pub fn load(fs: &Trpfs, path: &str, materials: Option<&str>) -> Result<Model> {
    let dir = dir_of(path);
    let data = fs.read(path)?;
    let mdl = flat::root(&data)?;
    let mesh_file = mdl.vec(1).table(0).and_then(|t| t.str(0)).context("model has no mesh")?;

    let mut skel = Skeleton::default();
    if let Some(name) = mdl.table(2).and_then(|t| t.str(0)) {
        let own = fs.read(&join(dir, name)).context("skeleton")?;
        // Clothes and hair continue the bone numbering of the player's body.
        if flat::root(&own)?.i32(4, 0) > 0
            && let Ok(base) = fs.read(PLAYER_SKELETON) {
                skel.append(&base)?;
            }
        skel.append(&own)?;
    }

    let mtr_path = match materials {
        Some(p) => p.to_owned(),
        None => join(dir, mdl.vec(3).str(0).context("model has no material")?),
    };
    let (materials, textures) = load_materials(fs, &mtr_path)?;

    let mut model = Model {
        name: path[dir.len()..].trim_end_matches(".trmdl").to_owned(),
        vertices: Vec::new(),
        indices: Vec::new(),
        meshes: Vec::new(),
        materials,
        textures,
        joint_names: Vec::new(),
        rest: Vec::new(),
        rig: Rig::Tree(TreeRig::default()),
    };
    let msh_path = join(dir, mesh_file);
    load_meshes(fs, &msh_path, &mut model, &mut skel)?;
    model.joint_names = skel.names;
    model.rest = skel.rest;
    model.rig = Rig::Tree(skel.rig);
    Ok(model)
}

#[derive(Default)]
struct Skeleton {
    names: Vec<String>,
    rest: Vec<Joint>,
    rig: TreeRig,
}

impl Skeleton {
    fn append(&mut self, data: &[u8]) -> Result<()> {
        let skl = flat::root(data)?;
        let (nodes, bones) = (skl.vec(1), skl.vec(2));
        let base = self.names.len();
        let rig_offset = skl.i32(4, 0).max(0) as usize;
        let mut slots: Vec<(usize, usize)> = Vec::new();
        for i in 0..nodes.len {
            let n = nodes.table(i).context("skeleton node")?;
            let name = n.str(0).unwrap_or_default().to_owned();
            let tf = n.table(1);
            let v = |k, d: f32| Vec3::from(tf.and_then(|t| t.floats::<3>(k)).unwrap_or([d; 3]));
            let r = v(1, 0.0);
            let rot = Quat::from_euler(EulerRot::ZYX, r.z, r.y, r.x);
            let parent = n.i32(4, -1);
            self.names.push(name);
            self.rest.push(Joint::new(v(0, 1.0), rot, v(2, 0.0)));
            let own = (parent >= 0 && (parent as usize) < nodes.len).then(|| base + parent as usize);
            // Attached parts name their parent in the base skeleton instead.
            let outer = || self.names[..base].iter().position(|j| Some(j.as_str()) == n.str(6));
            self.rig.parents.push(own.or_else(outer));
            let bone_idx = n.i32(5, -1);
            let bone = (bone_idx >= 0).then(|| bones.table(bone_idx as usize)).flatten();
            self.rig.scale_compensate.push(bone.is_some_and(|b| b.u8(0, 0) != 0));
            if bone.is_some() {
                slots.push((rig_offset + bone_idx as usize, base + i));
            }
        }
        let need = slots.iter().map(|s| s.0 + 1).max().unwrap_or(0);
        if need > 4096 {
            bail!("implausible bone count {need}");
        }
        if self.rig.skin.len() < need {
            self.rig.skin.resize(need, (0, Mat4::IDENTITY));
        }
        // Meshes are modeled in the rest pose. The stored bind matrices say
        // the same, except for a few props where they contradict it.
        let world = self.rig.world(&self.rest);
        for (slot, joint) in slots {
            self.rig.skin[slot] = (joint, world[joint].inverse());
        }
        Ok(())
    }
}

fn load_meshes(fs: &Trpfs, path: &str, model: &mut Model, skel: &mut Skeleton) -> Result<()> {
    let data = fs.read(path)?;
    let msh = flat::root(&data)?;
    let buf_data = fs.read(&join(dir_of(path), msh.str(2).context("mesh has no buffer file")?))?;
    let buffers = flat::root(&buf_data)?.vec(1);
    let by_name: HashMap<String, usize> =
        model.materials.iter().enumerate().map(|(i, m)| (m.name.clone(), i)).collect();

    // Extra palette slots for rigid meshes attached to a node of the same name.
    let mut rigid = Vec::new();
    for (i, shape) in msh.vec(1).tables().enumerate() {
        let shape_name = shape.str(0).unwrap_or_default().to_owned();
        let buffer = buffers.table(i).context("mesh buffer")?;
        let ib = buffer.vec(0).table(0).context("index buffer")?.vec(0).bytes();
        let vb = buffer.vec(1);
        let layout = shape.vec(3).table(0).context("vertex layout")?;
        let base = model.vertices.len() as u32;
        let (mut verts, skinned) = read_vertices(&layout, vb)?;
        if !skinned {
            let node = shape.str(12).and_then(|n| skel.names.iter().position(|j| j == n));
            let start = base as usize;
            rigid.push((start..start + verts.len(), node));
        }
        model.vertices.append(&mut verts);

        let size = 1usize << shape.u32(2, 0).min(3);
        let index = |k: usize| -> Result<u32> {
            Ok(match size {
                1 => ib.u8_at(k)? as u32,
                2 => ib.u16_at(k * 2)? as u32,
                4 => ib.u32_at(k * 4)?,
                _ => ib.u64_at(k * 8)? as u32,
            })
        };
        let count = model.vertices.len() as u32 - base;
        for part in shape.vec(4).tables() {
            let (n, off) = (part.u32(0, 0) as usize, part.u32(1, 0) as usize);
            let start = model.indices.len() as u32;
            for k in off..off + n / 3 * 3 {
                let v = index(k)?;
                if v >= count {
                    bail!("{shape_name}: index {v} exceeds {count} vertices");
                }
                model.indices.push(base + v);
            }
            let mat = part.str(3).unwrap_or_default();
            let material = *by_name.get(mat).unwrap_or(&0);
            model.meshes.push(Mesh {
                name: shape_name.clone(),
                material,
                indices: start..model.indices.len() as u32,
            });
        }
    }
    if model.materials.is_empty() {
        model.materials.push(Material::default());
    }
    for (range, node) in rigid {
        // Slot `skin.len()` is the identity matrix appended by the rig.
        let slot = match node {
            Some(j) => {
                skel.rig.skin.push((j, Mat4::IDENTITY));
                Some(skel.rig.skin.len() - 1)
            }
            None => None,
        };
        for v in &mut model.vertices[range] {
            v.joints[0] = slot.map_or(u32::MAX, |s| s as u32);
        }
    }
    let identity = skel.rig.skin.len() as u32;
    for v in &mut model.vertices {
        for j in &mut v.joints {
            *j = (*j).min(identity);
        }
    }
    Ok(())
}

fn read_vertices(layout: &Table, streams: flat::Vector) -> Result<(Vec<Vertex>, bool)> {
    let strides = layout.vec(1);
    let mut out: Vec<Vertex> = Vec::new();
    let mut skinned = false;
    for a in layout.vec(0).tables() {
        let (usage, layer, format) = (a.u32(1, 0), a.u32(2, 0), a.u32(3, 0));
        let offset = a.u32(4, 0) as usize;
        let stream = a.u32(5, 0) as usize;
        if layer != 0 || !(1..=8).contains(&usage) {
            continue;
        }
        let Some(stride) = strides.table(stream).map(|t| t.u32(0, 0) as usize).filter(|&s| s > 0) else {
            continue;
        };
        let Some(data) = streams.table(stream).map(|t| t.vec(0).bytes()) else { continue };
        let count = data.len() / stride;
        if out.is_empty() {
            out.resize(count, Vertex::default());
        }
        for (i, v) in out.iter_mut().enumerate().take(count) {
            let p = i * stride + offset;
            let e = attribute(data, p, format)?;
            match usage {
                1 => v.pos = [e[0], e[1], e[2]],
                2 => v.normal = [e[0], e[1], e[2]],
                6 => v.uv = [e[0], 1.0 - e[1]],
                7 => v.joints = e.map(|x| x as u32),
                8 => v.weights = e,
                _ => {}
            }
        }
        // Bone indices without weights bind each vertex to one bone.
        skinned |= usage == 7;
    }
    if skinned {
        for v in &mut out {
            let sum: f32 = v.weights.iter().sum();
            if sum > 1e-4 {
                v.weights = v.weights.map(|w| w / sum);
            } else {
                v.weights = [1.0, 0.0, 0.0, 0.0];
            }
        }
    }
    Ok((out, skinned))
}

fn attribute(d: &[u8], p: usize, format: u32) -> Result<[f32; 4]> {
    let mut e = [0.0f32; 4];
    match format {
        20 => (0..4).try_for_each(|i| d.u8_at(p + i).map(|x| e[i] = x as f32 / 255.0))?,
        22 => (0..4).try_for_each(|i| d.u8_at(p + i).map(|x| e[i] = x as f32))?,
        39 => (0..4).try_for_each(|i| d.u16_at(p + 2 * i).map(|x| e[i] = x as f32 / 65535.0))?,
        43 => (0..4).try_for_each(|i| d.u16_at(p + 2 * i).map(|x| e[i] = half(x)))?,
        48 => (0..2).try_for_each(|i| d.f32_at(p + 4 * i).map(|x| e[i] = x))?,
        51 => (0..3).try_for_each(|i| d.f32_at(p + 4 * i).map(|x| e[i] = x))?,
        52 => (0..4).try_for_each(|i| d.u32_at(p + 4 * i).map(|x| e[i] = x as f32))?,
        54 => (0..4).try_for_each(|i| d.f32_at(p + 4 * i).map(|x| e[i] = x))?,
        f => bail!("unknown vertex format {f}"),
    }
    Ok(e)
}

struct RawMaterial {
    mat: Material,
    albedo: Option<String>,
    normal: Option<String>,
    mask: Option<String>,
    ao: Option<String>,
    layers: [([f32; 3], f32); 4],
    layered: bool,
    base: [f32; 3],
}

fn load_materials(fs: &Trpfs, path: &str) -> Result<(Vec<Material>, Vec<Texture>)> {
    let dir = dir_of(path).to_owned();
    let data = fs.read(path)?;
    let raws: Vec<RawMaterial> = flat::root(&data)?.vec(1).tables().map(|m| parse_material(&m)).collect();

    let baked: Vec<(Material, Vec<Texture>)> = raws
        .into_par_iter()
        .map(|r| {
            let get = |n: &Option<String>| {
                let p = join(&dir, n.as_ref()?);
                bntx::load(&fs.read(&p).ok()?).ok()?.into_iter().next()
            };
            let mut textures = Vec::new();
            let mut mat = r.mat.clone();
            if let Some(t) = bake(&r, get(&r.albedo), get(&r.mask), get(&r.ao)) {
                if mat.alpha == Alpha::Opaque {
                    let mut t = t;
                    t.rgba.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
                    textures.push(t);
                } else {
                    textures.push(t);
                }
                mat.texture = Some(0);
            }
            if let Some(n) = get(&r.normal) {
                mat.normal_map = Some(textures.len());
                textures.push(n);
            }
            (mat, textures)
        })
        .collect();

    let (mut materials, mut textures) = (Vec::new(), Vec::new());
    for (mut m, t) in baked {
        m.texture = m.texture.map(|i| i + textures.len());
        m.normal_map = m.normal_map.map(|i| i + textures.len());
        textures.extend(t);
        materials.push(m);
    }
    Ok((materials, textures))
}

fn parse_material(m: &Table) -> RawMaterial {
    let tex = |name: &str| {
        m.vec(2).tables().find(|t| t.str(0) == Some(name)).and_then(|t| t.str(1)).map(str::to_owned)
    };
    let float = |name: &str, d: f32| {
        m.vec(4).tables().find(|t| t.str(0) == Some(name)).map_or(d, |t| t.f32(1, 0.0))
    };
    let vec4 = |name: &str| {
        m.vec(7).tables().find(|t| t.str(0) == Some(name)).and_then(|t| t.floats::<4>(1))
    };
    let option = |name: &str| {
        m.vec(1).tables().flat_map(|s| s.vec(1).tables()).find(|o| o.str(0) == Some(name)).and_then(|o| o.str(1))
    };
    let mode = m.str(15).unwrap_or("Opaque");
    let alpha = match mode {
        "Opaque" => Alpha::Opaque,
        "AlphaTest" | "Cutout" => Alpha::Mask,
        _ => Alpha::Blend,
    };
    let wrap = m.vec(3).table(0).map_or([Wrap::Repeat; 2], |s| {
        let w = |v| match v {
            6 | 7 => Wrap::Mirror,
            2 => Wrap::Clamp,
            _ => Wrap::Repeat,
        };
        [w(s.u32(9, 0)), w(s.u32(10, 0))]
    });
    let layers = std::array::from_fn(|i| {
        let c = vec4(&format!("BaseColorLayer{}", i + 1)).unwrap_or([1.0; 4]);
        ([c[0], c[1], c[2]], float(&format!("LayerMaskScale{}", i + 1), 1.0))
    });
    let base = vec4("BaseColor").unwrap_or([1.0; 4]);
    let so = vec4("UVScaleOffset").unwrap_or([1.0, 1.0, 0.0, 0.0]);
    RawMaterial {
        mat: Material {
            name: m.str(0).unwrap_or_default().to_owned(),
            wrap,
            alpha,
            cull: Cull::None,
            uv: uv_transform(so),
            ..Default::default()
        },
        albedo: tex("BaseColorMap"),
        normal: tex("NormalMap"),
        mask: tex("LayerMaskMap"),
        ao: tex("AOMap").or_else(|| tex("OcclusionMap")),
        layered: option("NumMaterialLayer").is_some_and(|n| n != "0" && n != "1"),
        layers,
        base: [base[0], base[1], base[2]],
    }
}

/// Scale and offset are applied in the engine's bottom-up V direction.
pub fn uv_transform([sx, sy, ox, oy]: [f32; 4]) -> UvTransform {
    UvTransform { x: [sx, 0.0, ox], y: [0.0, sy, 1.0 - sy - oy] }
}

/// Flattens the layered material into a single color texture.
fn bake(r: &RawMaterial, albedo: Option<Texture>, mask: Option<Texture>, ao: Option<Texture>) -> Option<Texture> {
    let mask = mask.filter(|_| r.layered);
    let plain = r.base == [1.0; 3] && mask.is_none() && ao.is_none();
    if plain {
        return albedo;
    }
    let size = [&albedo, &mask].into_iter().flatten().map(|t| (t.width, t.height)).max().unwrap_or((4, 4));
    let sample = |t: &Texture, x: u32, y: u32| -> [u8; 4] {
        let (sx, sy) = (x * t.width / size.0, y * t.height / size.1);
        let i = ((sy * t.width + sx) * 4) as usize;
        t.rgba[i..i + 4].try_into().unwrap()
    };
    let mut rgba = Vec::with_capacity((size.0 * size.1 * 4) as usize);
    for y in 0..size.1 {
        for x in 0..size.0 {
            let a = albedo.as_ref().map_or([255; 4], |t| sample(t, x, y));
            let mut tint = r.base;
            if let Some(m) = &mask {
                let m = sample(m, x, y);
                for (k, (color, scale)) in r.layers.iter().enumerate() {
                    let w = (m[k] as f32 / 255.0 * scale).clamp(0.0, 1.0);
                    for c in 0..3 {
                        tint[c] += (color[c] - tint[c]) * w;
                    }
                }
            }
            let occ = ao.as_ref().map_or(1.0, |t| 0.4 + 0.6 * sample(t, x, y)[0] as f32 / 255.0);
            for c in 0..3 {
                rgba.push(encode_srgb(decode_srgb(a[c]) * tint[c] * occ));
            }
            rgba.push(a[3]);
        }
    }
    let src = albedo.as_ref().or(mask.as_ref());
    Some(Texture {
        name: src.map_or_else(|| r.mat.name.clone(), |t| t.name.clone()),
        width: size.0,
        height: size.1,
        rgba,
        format: src.map_or("", |t| &t.format).to_owned(),
    })
}
