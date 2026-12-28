//! Trinity engine models: TRMDL, TRMSH, TRMBF, TRSKL and TRMTR.

use super::bntx::{self, decode_srgb, encode_srgb, half};
use super::flat::{self, Table};
use super::files::Files;
use super::look::Look;
use crate::bytes::Bytes;
use crate::scene::*;
use anyhow::{Context, Result, bail};
use glam::{EulerRot, Mat4, Quat, Vec3};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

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
/// Face, hair, clothes and bags of the player
const PLAYER_PARTS: &str = "chara/model_pc/";
/// The game colors skin as the user chose. The files contain placeholders that
/// differ from part to part; this is the one of hands and collars.
const PLAYER_SKIN: [f32; 3] = [0.883, 0.659, 0.58];

pub fn dir_of(path: &str) -> &str {
    &path[..path.rfind('/').map_or(0, |i| i + 1)]
}

/// Loads a model. `materials` overrides the material file, e.g. for shinies.
pub fn load(fs: &dyn Files, path: &str, materials: Option<&str>) -> Result<Model> {
    load_as(fs, path, &Look { file: materials.map(str::to_owned), ..Look::default() })
}

/// Loads a model with one of its looks.
pub fn load_as(fs: &dyn Files, path: &str, look: &Look) -> Result<Model> {
    let dir = dir_of(path);
    let data = fs.read(path)?;
    let mdl = flat::root(&data)?;
    let mesh_file = mdl.vec(1).table(0).and_then(|t| t.str(0)).context("model has no mesh")?;

    let mut skel = Skeleton::default();
    if let Some(name) = mdl.table(2).and_then(|t| t.str(0)) {
        let own = fs.read(&join(dir, name)).context("skeleton")?;
        // Clothes and hair continue the bone numbering of the player's body.
        if flat::root(&own)?.i32(4, 0) > 0
        {
            let below = fs.body_of(path);
            let below = if below.is_empty() { vec![PLAYER_SKELETON.to_owned()] } else { below };
            for base in below.iter().filter_map(|b| fs.read(b).ok()) {
                skel.append(&base)?;
            }
        }
        skel.append(&own)?;
    } else {
        // Clothes without extra bones hang on the body alone.
        for body in fs.body_of(path) {
            skel.append(&fs.read(&body)?)?;
        }
    }

    let mtr_path = match &look.file {
        Some(p) => p.clone(),
        None => join(dir, mdl.vec(3).str(0).context("model has no material")?),
    };
    let skin = dir.starts_with(PLAYER_PARTS).then_some(PLAYER_SKIN);
    let (materials, textures) = load_materials_sized(fs, &mtr_path, None, skin, look)?;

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
    model.meshes.retain(|m| !look.hidden.contains(&m.name));
    // Vertex colors only control how materials mix, except where the material
    // asks for them, like on the roofs of Lumiose City.
    let colored = colored(&fs.read(&mtr_path)?)?;
    let mut keep = vec![false; model.vertices.len()];
    for mesh in model.meshes.iter().filter(|m| colored.contains(&m.material)) {
        for i in &model.indices[mesh.indices.start as usize..mesh.indices.end as usize] {
            keep[*i as usize] = true;
        }
    }
    for (v, keep) in model.vertices.iter_mut().zip(keep) {
        v.color = if keep { [v.color[0], v.color[1], v.color[2], 1.0] } else { [1.0; 4] };
    }
    model.joint_names = skel.names;
    model.rest = skel.rest;
    model.rig = Rig::Tree(skel.rig);
    Ok(model)
}

/// Materials whose color is multiplied with that of the vertices
fn colored(materials: &[u8]) -> Result<HashSet<usize>> {
    let wants = |m: &Table| m.vec(1).tables().flat_map(|s| s.vec(1).tables()).any(|o| o.str(0) == Some("EnableVertexBaseColor") && o.str(1) == Some("True"));
    Ok(flat::root(materials)?.vec(1).tables().enumerate().filter(|(_, m)| wants(m)).map(|(i, _)| i).collect())
}

/// Joins parts of the player, each on top of the same body skeleton, to one
/// model. Bones that several parts share exist only once.
pub fn join_parts(name: &str, parts: Vec<Model>) -> Model {
    let mut out = Model {
        name: name.to_owned(),
        vertices: Vec::new(),
        indices: Vec::new(),
        meshes: Vec::new(),
        materials: Vec::new(),
        textures: Vec::new(),
        joint_names: Vec::new(),
        rest: Vec::new(),
        rig: Rig::Tree(TreeRig::default()),
    };
    let mut rig = TreeRig::default();
    for part in parts {
        let Rig::Tree(own) = part.rig else { continue };
        let mut joints: Vec<usize> = Vec::with_capacity(part.rest.len());
        for (i, name) in part.joint_names.iter().enumerate() {
            let known = out.joint_names.iter().position(|n| n == name);
            joints.push(known.unwrap_or(out.joint_names.len()));
            if known.is_none() {
                out.joint_names.push(name.clone());
                out.rest.push(part.rest[i]);
                // Joint numbers of this part, translated below
                rig.parents.push(own.parents[i].map(|p| p + usize::MAX / 2));
                rig.scale_compensate.push(own.scale_compensate[i]);
            }
        }
        for p in rig.parents.iter_mut().flatten().filter(|p| **p >= usize::MAX / 2) {
            *p = joints[*p - usize::MAX / 2];
        }
        let (vertex, index) = (out.vertices.len() as u32, out.indices.len() as u32);
        let (slot, unbound) = (rig.skin.len() as u32, own.skin.len() as u32);
        rig.skin.extend(own.skin.iter().map(|&(j, m)| (joints.get(j).copied().unwrap_or(0), m)));
        out.vertices.extend(part.vertices.into_iter().map(|mut v| {
            v.joints = v.joints.map(|j| if j >= unbound { u32::MAX } else { j + slot });
            v
        }));
        out.indices.extend(part.indices.iter().map(|i| i + vertex));
        let (material, texture) = (out.materials.len(), out.textures.len());
        out.meshes.extend(part.meshes.into_iter().map(|m| Mesh {
            material: m.material + material,
            indices: m.indices.start + index..m.indices.end + index,
            ..m
        }));
        out.materials.extend(part.materials.into_iter().map(|mut m| {
            m.texture = m.texture.map(|t| t + texture);
            m.normal_map = m.normal_map.map(|t| t + texture);
            m.second = m.second.map(|(t, s)| (t + texture, s));
            m
        }));
        out.textures.extend(part.textures);
    }
    let identity = rig.skin.len() as u32;
    out.vertices.iter_mut().for_each(|v| v.joints = v.joints.map(|j| j.min(identity)));
    out.rig = Rig::Tree(rig);
    out
}

/// Largest side of textures in the open world
const WORLD_TEXTURE: u32 = 256;

/// A model for the open world: small textures and all levels of detail, as
/// models that share the materials of the first one.
pub fn load_levels(fs: &dyn Files, path: &str) -> Result<Vec<Model>> {
    let dir = dir_of(path);
    let data = fs.read(path)?;
    let mdl = flat::root(&data)?;
    let mut skeleton = Skeleton::default();
    if let Some(name) = mdl.table(2).and_then(|t| t.str(0)) {
        skeleton.append(&fs.read(&join(dir, name))?)?;
    }
    let mtr = join(dir, mdl.vec(3).str(0).context("model has no material")?);
    let (mut materials, mut textures) = load_materials_sized(fs, &mtr, Some(WORLD_TEXTURE), None, &Look::default())?;
    materials.iter_mut().filter(|m| is_water(&m.name)).for_each(|m| {
        // The game computes water from waves and depth, not from a color.
        (m.texture, m.second, m.alpha) = (None, None, Alpha::Blend);
        // The sea bed ends at the edge of the terrain, so the sea hides it.
        m.color = [0.13, 0.45, 0.62, if m.name.contains("sea01_water01") { 1.0 } else { 0.9 }];
        // Foam along the coast
        m.hidden |= m.name.contains("_wave");
    });
    let sheets = tree_sheets(&fs.read(&mtr)?)?;
    // Small copies of far trees would lose their fine leaves.
    for t in materials.iter().filter(|m| m.name.contains("_lod_") && m.alpha == Alpha::Mask).filter_map(|m| m.texture) {
        textures[t].rgba.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = p[3].saturating_mul(2));
    }
    let mut out: Vec<Model> = Vec::new();
    for file in mdl.vec(1).tables().filter_map(|t| t.str(0)) {
        let mut model = Model {
            name: path[dir.len()..].trim_end_matches(".trmdl").to_owned(),
            vertices: Vec::new(),
            indices: Vec::new(),
            meshes: Vec::new(),
            materials: materials.clone(),
            textures: if out.is_empty() { textures.clone() } else { Vec::new() },
            joint_names: Vec::new(),
            rest: Vec::new(),
            rig: Rig::Tree(TreeRig::default()),
        };
        let mut skel = skeleton.clone();
        let count = out.len();
        match load_meshes(fs, &join(dir, file), &mut model, &mut skel) {
            Ok(()) => {}
            Err(e) if out.is_empty() => return Err(e),
            Err(_) => break,
        }
        (model.joint_names, model.rest, model.rig) = (skel.names, skel.rest, Rig::Tree(skel.rig));
        if count > 0 && !unfold(&mut model, &sheets) {
            cross(&mut model);
        }
        // Colors of water control depth and foam.
        for mesh in model.meshes.iter().filter(|i| is_water(&model.materials[i.material].name)) {
            for i in &model.indices[mesh.indices.start as usize..mesh.indices.end as usize] {
                model.vertices[*i as usize].color = [1.0; 4];
            }
        }
        out.push(model);
    }
    Ok(out)
}

/// Pictures of a tree from many directions in a square grid. The outer ones
/// show it from the side, the inner ones from above.
struct TreeSheet {
    material: usize,
    /// Pictures per row
    frames: f32,
    /// Half the edge length of a picture in world units
    size: f32,
    middle: Vec3,
}

fn tree_sheets(materials: &[u8]) -> Result<Vec<TreeSheet>> {
    let sheet = |(material, m): (usize, Table)| {
        let number = |name| m.vec(4).tables().find(|t| t.str(0) == Some(name)).map(|t| t.f32(1, 0.0));
        let middle = m.vec(7).tables().find(|t| t.str(0) == Some("ImposterOffset"))?.floats::<4>(1)?;
        let (frames, size) = (number("ImposterFrame")?, number("ImposterScale")?);
        (frames >= 1.0).then_some(TreeSheet { material, frames, size, middle: Vec3::from_slice(&middle[..3]) })
    };
    Ok(flat::root(materials)?.vec(1).tables().enumerate().filter_map(sheet).collect())
}

/// The game turns a flat square into the fitting picture of a sheet. Two
/// crossed side views and a lying top view need no turning.
fn unfold(m: &mut Model, sheets: &[TreeSheet]) -> bool {
    let mut found = false;
    for k in 0..m.meshes.len() {
        let Some(s) = sheets.iter().find(|s| s.material == m.meshes[k].material) else { continue };
        let Some(&first) = m.indices.get(m.meshes[k].indices.start as usize) else { continue };
        let pattern = m.vertices[first as usize];
        let (last, inner) = (s.frames - 1.0, (s.frames * 0.5).floor());
        let start = m.indices.len() as u32;
        for (frame, right, up) in [
            ([last, 0.0], Vec3::X, Vec3::Y),
            ([last, last], Vec3::NEG_Z, Vec3::Y),
            ([inner, inner], Vec3::X, Vec3::NEG_Z),
        ] {
            let base = m.vertices.len() as u32;
            for (x, y) in [(-1.0, 1.0), (1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
                // Stay clear of the neighboring pictures.
                let uv = [x * 0.49 + 0.5, 0.5 - y * 0.49];
                m.vertices.push(Vertex {
                    pos: (s.middle + (right * x + up * y) * s.size).into(),
                    normal: [0.0, 1.0, 0.0],
                    uv: [(frame[0] + uv[0]) / s.frames, (frame[1] + uv[1]) / s.frames],
                    color: [1.0; 4],
                    ..pattern
                });
            }
            m.indices.extend([0, 1, 2, 0, 2, 3].map(|i| base + i));
        }
        m.meshes[k].indices = start..m.indices.len() as u32;
        found = true;
    }
    found
}

/// Far trees are pictures that turn to the camera in the game. A second one
/// at a right angle looks solid from all sides without turning.
fn cross(m: &mut Model) {
    let picture = |i: &Mesh| m.materials[i.material].name.contains("_lod_");
    for mesh in m.meshes.iter().filter(|i| picture(i)).cloned().collect::<Vec<_>>() {
        let range = mesh.indices.start as usize..mesh.indices.end as usize;
        let (first, start) = (m.vertices.len() as u32, m.indices.len() as u32);
        let list = m.indices[range].to_vec();
        for (k, i) in list.iter().enumerate() {
            let mut v = m.vertices[*i as usize];
            (v.pos, v.normal) = ([v.pos[2], v.pos[1], -v.pos[0]], [v.normal[2], v.normal[1], -v.normal[0]]);
            m.vertices.push(v);
            m.indices.push(first + k as u32);
        }
        m.meshes.push(Mesh { indices: start..m.indices.len() as u32, ..mesh });
    }
}

fn is_water(material: &str) -> bool {
    ["water", "sea01", "lake", "river"].iter().any(|w| material.contains(w)) && !material.contains("cliff")
        // Houses at the river
        && !["riverside", "seaside"].iter().any(|w| material.contains(w))
}

#[derive(Default, Clone)]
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

fn load_meshes(fs: &dyn Files, path: &str, model: &mut Model, skel: &mut Skeleton) -> Result<()> {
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
            if model.materials.get(material).is_some_and(|m| m.hidden) {
                model.indices.truncate(start as usize);
                continue;
            }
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
                5 => v.color = e,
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
    second: Option<(String, [f32; 2])>,
    layers: [([f32; 3], f32); 4],
    layered: bool,
    base: [f32; 3],
    /// Texture with a row of colors, how many there are and which one, counted
    /// from 1, each layer takes instead of its own.
    palette: Option<(String, u32, [i32; 4])>,
}

impl RawMaterial {
    fn recolor(&mut self, colors: &Texture, count: u32, places: [i32; 4]) {
        for (layer, place) in self.layers.iter_mut().zip(places) {
            // A palette has the same colors in all of its rows.
            let x = (place - 1).max(0) as u32 * colors.width / count + colors.width / count / 2;
            let at = x.min(colors.width.saturating_sub(1)) as usize * 4;
            if let Some(c) = colors.rgba.get(at..at + 3).filter(|_| place > 0) {
                layer.0 = std::array::from_fn(|k| decode_srgb(c[k]));
            }
        }
    }
}

/// With a size limit, normal maps are left out as well. `skin` replaces the
/// color of human skin.
fn load_materials_sized(fs: &dyn Files, path: &str, limit: Option<u32>, skin: Option<[f32; 3]>, look: &Look) -> Result<(Vec<Material>, Vec<Texture>)> {
    let dir = dir_of(path).to_owned();
    let data = fs.read(path)?;
    let mut raws: Vec<RawMaterial> = flat::root(&data)?.vec(1).tables().map(|m| parse_material(&m, look)).collect();
    if let Some(skin) = skin {
        for r in raws.iter_mut().filter(|r| r.mat.name.ends_with("_skin")) {
            let own = r.layers[0].0;
            r.layers.iter_mut().filter(|l| l.0 == own).for_each(|l| l.0 = skin);
        }
    }

    let baked: Vec<(Material, Vec<Texture>)> = raws
        .into_par_iter()
        .map(|mut r| {
            let get = |n: &Option<String>| {
                let name = n.as_ref()?;
                let print = look.printed(name).and_then(|p| fs.read(&join(&dir, &p)).ok());
                let data = print.or_else(|| fs.read(&join(&dir, name)).ok())?;
                match limit {
                    Some(l) => bntx::load_small(&data, l).ok(),
                    None => bntx::load(&data).ok()?.into_iter().next(),
                }
            };
            if let Some((name, count, places)) = r.palette.take()
                && let Some(colors) = get(&Some(name))
            {
                r.recolor(&colors, count, places);
            }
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
            if let Some(n) = get(&r.normal.filter(|_| limit.is_none())) {
                mat.normal_map = Some(textures.len());
                textures.push(n);
            }
            if let Some((name, scale)) = r.second.filter(|_| limit.is_some())
                && let Some(t) = get(&Some(name))
            {
                mat.second = Some((textures.len(), scale));
                textures.push(t);
            }
            (mat, textures)
        })
        .collect();

    let (mut materials, mut textures) = (Vec::new(), Vec::new());
    for (mut m, t) in baked {
        m.texture = m.texture.map(|i| i + textures.len());
        m.normal_map = m.normal_map.map(|i| i + textures.len());
        m.second = m.second.map(|(i, s)| (i + textures.len(), s));
        textures.extend(t);
        materials.push(m);
    }
    Ok((materials, textures))
}

fn parse_material(m: &Table, look: &Look) -> RawMaterial {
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
    let cutout = option("EnableAlphaTest") == Some("True") || option("BillboardType").is_some_and(|b| b != "Disable") || option("ImposterType").is_some();
    let alpha = match mode {
        "Opaque" if cutout => Alpha::Mask,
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
    let mut layers: [([f32; 3], f32); 4] = layers;
    let colors = [look.tint.skin].into_iter().chain(look.tint.layers);
    layers.iter_mut().zip(colors).for_each(|(l, c)| l.0 = c.unwrap_or(l.0));
    let mut base = vec4("BaseColor").unwrap_or([1.0; 4]);
    let technique = m.vec(1).table(0).and_then(|s| s.str(0)).unwrap_or_default();
    if let (Some(depth), true) = (vec4("WaterFogColorFar"), technique == "Water" && base[..3] == [1.0; 3]) {
        // Such water has its color only from what is below. Twice as bright, as
        // there is no light on it.
        base = depth.map(|c| (c * 2.0).min(1.0));
    }
    let so = vec4("UVScaleOffset").unwrap_or([1.0, 1.0, 0.0, 0.0]);
    let layered = option("NumMaterialLayer").is_some_and(|n| n != "0" && n != "1");
    let second = tex("BaseColorMap1").filter(|_| layered && option("LayerMaskSource") == Some("VertexColor"));
    let own = vec4("UVScaleOffset1").unwrap_or([1.0, 1.0, 0.0, 0.0]);
    RawMaterial {
        second: second.map(|t| (t, [own[0] / so[0].abs().max(1e-3), own[1] / so[1].abs().max(1e-3)])),
        mat: Material {
            // The last one is a pale sheet over the sea near the coast.
            hidden: technique.starts_with("Shadow") || m.str(0) == Some("objects_un_sea01_water03"),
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
        layered,
        layers,
        base: [base[0], base[1], base[2]],
        palette: tex("ColorTableMap").filter(|_| option("EnableColorTableMap") == Some("True")).map(|t| {
            let own = |name: &str| look.numbers.get(&(m.str(0).unwrap_or_default().to_owned(), name.to_owned())).copied();
            let number = |name: &str| own(name).unwrap_or_else(|| {
                m.vec(9).tables().find(|t| t.str(0) == Some(name)).map_or(0, |t| t.i32(1, 0))
            });
            let places = std::array::from_fn(|i| number(&format!("BaseColorIndex{}", i + 1)));
            (t, number("ColorTableDivideNumber").max(1) as u32, places)
        }),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn houses_at_the_river_are_no_water() {
        assert!(is_water("ground_area00_water01") && is_water("objects_un_dlc2_water_outside01"));
        assert!(!is_water("objects_area00_riverside01_01") && !is_water("objects_area00_seaside02"));
    }

    #[test]
    fn a_tree_sheet_becomes_three_pictures() {
        let mut m = Model {
            name: String::new(),
            vertices: vec![Vertex::default(); 4],
            indices: vec![0, 1, 2, 0, 2, 3],
            meshes: vec![Mesh { name: String::new(), material: 1, indices: 0..6 }],
            materials: Vec::new(),
            textures: Vec::new(),
            joint_names: Vec::new(),
            rest: Vec::new(),
            rig: Rig::Tree(TreeRig::default()),
        };
        let sheet = |material| TreeSheet { material, frames: 8.0, size: 5.0, middle: Vec3::new(1.0, 4.0, 0.0) };
        assert!(!unfold(&mut m, &[sheet(0)]));
        assert!(unfold(&mut m, &[sheet(1)]));
        assert_eq!(m.meshes[0].indices, 6..24);
        let used: Vec<&Vertex> = m.indices[6..].iter().map(|i| &m.vertices[*i as usize]).collect();
        let range = |k: usize| used.iter().map(|v| v.pos[k]).fold((f32::MAX, f32::MIN), |a, v| (a.0.min(v), a.1.max(v)));
        assert_eq!([range(0), range(1), range(2)], [(-4.0, 6.0), (-1.0, 9.0), (-5.0, 5.0)]);
        // Side views come from the corners of the sheet, the top view from its middle.
        let cell = |i: usize| used[i].uv.map(|t| (t * 8.0) as u32);
        assert_eq!([cell(0), cell(6), cell(12)], [[7, 0], [7, 7], [4, 4]]);
    }
}
