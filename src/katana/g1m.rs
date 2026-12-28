//! G1M models: skeleton, bind matrices and geometry.

use crate::bytes::Bytes;
use crate::scene::*;
use crate::switch::bntx::half;
use anyhow::{Context, Result, bail, ensure};
use glam::{Mat4, Quat, Vec3};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// Uses of the textures of a material
const COLOR: u16 = 1;
const NORMAL: u16 = 3;
/// Color of the lit side in materials that also have a ramp for the shading.
const LIT: u16 = 19;
const RAMP: u16 = 73;

/// Texture numbers of a material: color, color of the lit side, normal map
pub type Look = [Option<usize>; 3];

/// Parts that are shown and hidden together, like one expression of a face.
#[derive(Debug, PartialEq)]
pub struct Group {
    /// Hash of the name
    pub name: u32,
    /// Numbers of meshes
    pub meshes: Vec<usize>,
}

pub struct Loaded {
    pub model: Model,
    /// Textures of every material
    pub looks: Vec<Look>,
    pub groups: Vec<Group>,
    /// Joints by the numbers animations use for them
    pub bones: HashMap<u16, usize>,
}

/// Reads a model. `groups` is the content of the file with its groups.
pub fn load(d: &[u8], groups: Option<&[u8]>, name: &str) -> Result<Loaded> {
    ensure!(d.magic(b"_M1G"), "keine G1M-Datei");
    let mut at = d.u32_at(12)? as usize;
    let (mut skeleton, mut matrices, mut geometry) = (None, Vec::new(), None);
    for _ in 0..d.u32_at(20)? {
        let part = d.sub(at, d.u32_at(at + 8)? as usize)?;
        ensure!(part.len() >= 12, "beschädigter Abschnitt");
        match &part[..4] {
            b"SM1G" => skeleton = Some(read_skeleton(part)?),
            b"MM1G" => matrices = (0..part.u32_at(12)? as usize).map(|i| matrix(part, 16 + 64 * i)).collect::<Result<_>>()?,
            b"GM1G" => geometry = Some(part),
            _ => {}
        }
        at += part.len();
    }
    let (mut rest, parents, bones) = skeleton.context("Modell ohne Skelett")?;
    let own: Vec<Vec3> = rest.iter().map(|j| j.scale).collect();
    set_scales(&parents, &own, &mut rest);
    let mut rig = TreeRig { scale_compensate: vec![true; rest.len()], parents, skin: Vec::new() };
    let mut model = Model {
        name: name.to_owned(),
        vertices: Vec::new(),
        indices: Vec::new(),
        meshes: Vec::new(),
        materials: Vec::new(),
        textures: Vec::new(),
        joint_names: (0..rest.len()).map(|i| format!("Bone_{i:03}")).collect(),
        rest,
        rig: Rig::Tree(TreeRig::default()),
    };
    let s = Sections::read(geometry.context("Modell ohne Geometrie")?)?;
    let mut looks = read_materials(&s, &mut model)?;
    let numbers = read_meshes(&s, &matrices, &mut model, &mut rig, &mut looks)?;
    model.rig = Rig::Tree(rig);
    let groups = groups.map_or(Ok(Vec::new()), |g| read_groups(g, &numbers))?;
    Ok(Loaded { model, looks, groups, bones })
}

/// Leaves only some meshes and the vertices they need.
pub fn keep(model: &mut Model, meshes: &HashSet<usize>) {
    let (vertices, indices) = (std::mem::take(&mut model.vertices), std::mem::take(&mut model.indices));
    let old = std::mem::take(&mut model.meshes).into_iter().enumerate();
    for mut m in old.filter(|(i, _)| meshes.contains(i)).map(|(_, m)| m) {
        // Every mesh has a range of vertices of its own.
        let list = &indices[m.indices.start as usize..m.indices.end as usize];
        let (Some(&lo), Some(&hi)) = (list.iter().min(), list.iter().max()) else { continue };
        let (base, start) = (model.vertices.len() as u32, model.indices.len() as u32);
        model.vertices.extend_from_slice(&vertices[lo as usize..=hi as usize]);
        model.indices.extend(list.iter().map(|i| i - lo + base));
        m.indices = start..model.indices.len() as u32;
        model.meshes.push(m);
    }
}

type Skeleton = (Vec<Joint>, Vec<Option<usize>>, HashMap<u16, usize>);

fn read_skeleton(d: &[u8]) -> Result<Skeleton> {
    let (start, count) = (d.u32_at(12)? as usize, d.u16_at(20)? as usize);
    // The joint of every number, where a part of the numbers is not used.
    let numbers = d.sub(28, 2 * d.u16_at(22)? as usize)?.as_chunks::<2>().0;
    let bones = numbers.iter().enumerate().map(|(i, b)| (i as u16, u16::from_le_bytes(*b) as usize)).filter(|b| b.1 < count).collect();
    let mut out = (Vec::with_capacity(count), Vec::with_capacity(count), bones);
    for i in 0..count {
        let o = start + 48 * i;
        let f = |k: usize| d.f32_at(o + 4 * k);
        let rot = Quat::from_xyzw(f(4)?, f(5)?, f(6)?, f(7)?);
        let rot = if rot.length_squared() > 1e-6 { rot.normalize() } else { Quat::IDENTITY };
        out.0.push(Joint::new(Vec3::new(f(0)?, f(1)?, f(2)?), rot, Vec3::new(f(8)?, f(9)?, f(10)?)));
        out.1.push(Some(d.u32_at(o + 12)? as usize).filter(|p| *p < count));
    }
    Ok(out)
}

/// The game multiplies the scales of bones apart from their turns, so that
/// every bone is stretched along its own axes. That is the same as joints that
/// ignore the scale of their parent but already have the product as their own.
/// `own` are the scales without the parents.
pub fn set_scales(parents: &[Option<usize>], own: &[Vec3], joints: &mut [Joint]) {
    for (i, j) in joints.iter_mut().enumerate() {
        let mut at = Some(i);
        j.scale = Vec3::ONE;
        // The number of steps is limited, as damaged files may have circles.
        for _ in 0..own.len() {
            let Some(p) = at else { break };
            j.scale *= own[p];
            at = parents[p];
        }
    }
}

fn matrix(d: &[u8], at: usize) -> Result<Mat4> {
    let mut m = [0.0; 16];
    for (i, v) in m.iter_mut().enumerate() {
        *v = d.f32_at(at + 4 * i)?;
    }
    Ok(Mat4::from_cols_array(&m))
}

/// The nine tables of the geometry, without their headers.
struct Sections<'a> {
    version: u32,
    tables: HashMap<u32, (&'a [u8], usize)>,
}

const MATERIALS: u32 = 2;
const VERTICES: u32 = 4;
const LAYOUTS: u32 = 5;
const PALETTES: u32 = 6;
const INDICES: u32 = 7;
const SUBMESHES: u32 = 8;
const LEVELS: u32 = 9;

impl<'a> Sections<'a> {
    fn read(d: &'a [u8]) -> Result<Self> {
        // "4400" stands for version 44.
        let version = d[4..8].iter().rev().fold(0, |v, c| v * 10 + (c.wrapping_sub(b'0') as u32).min(9));
        let mut out = Self { version, tables: HashMap::new() };
        let mut at = 48;
        for _ in 0..d.u32_at(44)? {
            let size = d.u32_at(at + 4)? as usize;
            ensure!(size >= 12, "beschädigte Tabelle");
            let t = d.sub(at, size)?;
            out.tables.insert(t.u32_at(0)? & 0xFFFF, (&t[12..], t.u32_at(8)? as usize));
            at += size;
        }
        Ok(out)
    }

    fn get(&self, id: u32) -> Result<(&'a [u8], usize)> {
        self.tables.get(&id).copied().with_context(|| format!("Tabelle {id} fehlt"))
    }
}

fn read_materials(s: &Sections, model: &mut Model) -> Result<Vec<Look>> {
    let (d, count) = s.get(MATERIALS)?;
    let (mut at, mut looks) = (0, Vec::new());
    for i in 0..count {
        let textures = d.u32_at(at + 4)? as usize;
        let list = d.sub(at + 16, textures.saturating_mul(12))?.as_chunks::<12>().0;
        let find = |wanted| list.iter().find(|t| t.u16_at(4).ok() == Some(wanted)).map(|t| t.u16_at(0).unwrap_or(0) as usize);
        looks.push([find(COLOR), find(RAMP).and(find(LIT)), find(NORMAL)]);
        model.materials.push(Material { name: format!("Material_{i:02}"), ..Default::default() });
        at += 16 + 12 * textures;
    }
    if model.materials.is_empty() {
        model.materials.push(Material::default());
        looks.push([None; 3]);
    }
    Ok(looks)
}

/// One value of the vertices. Their colors are masks for effects, not colors
/// to look at.
struct Attribute {
    buffer: usize,
    offset: usize,
    format: u8,
    meaning: u8,
    layer: u8,
}

const POSITION: u8 = 0;
const WEIGHTS: u8 = 1;
const JOINTS: u8 = 2;
const NORMALS: u8 = 3;
const UV: u8 = 5;

struct Buffer<'a> {
    stride: usize,
    data: &'a [u8],
}

fn read_buffers<'a>(s: &Sections<'a>) -> Result<Vec<Buffer<'a>>> {
    let (d, count) = s.get(VERTICES)?;
    let (mut at, mut out) = (0, Vec::new());
    let head = if s.version > 40 { 16 } else { 12 };
    for _ in 0..count {
        let (stride, n) = (d.u32_at(at + 4)? as usize, d.u32_at(at + 8)? as usize);
        let data = d.sub(at + head, stride.checked_mul(n).context("vertex buffer")?)?;
        out.push(Buffer { stride, data });
        at += head + data.len();
    }
    Ok(out)
}

fn read_layouts(s: &Sections) -> Result<Vec<Vec<Attribute>>> {
    let (d, count) = s.get(LAYOUTS)?;
    let (mut at, mut out) = (0, Vec::new());
    for _ in 0..count {
        let buffers = d.sub(at + 4, (d.u32_at(at)? as usize).saturating_mul(4))?.as_chunks::<4>().0;
        at += 4 + 4 * buffers.len();
        let list = d.sub(at + 4, (d.u32_at(at)? as usize).saturating_mul(8))?.as_chunks::<8>().0;
        at += 4 + 8 * list.len();
        let attribute = |a: &[u8; 8]| {
            let buffer = buffers.get(a.u16_at(0)? as usize).context("vertex layout")?;
            Ok(Attribute { buffer: u32::from_le_bytes(*buffer) as usize, offset: a.u16_at(2)? as usize, format: a[4], meaning: a[6], layer: a[7] })
        };
        out.push(list.iter().map(attribute).collect::<Result<_>>()?);
    }
    Ok(out)
}

/// Values of a vertex and how many of the four there are.
fn value(d: &[u8], at: usize, format: u8) -> Result<([f32; 4], usize)> {
    let mut out = [0.0; 4];
    let (n, size) = match format {
        0..=3 => (format as usize + 1, 4),
        5 | 13 => (4, 1),
        7 | 11 => (4, 2),
        6 | 10 => (2, 2),
        f => bail!("Zahlenformat {f} der Punkte wird nicht unterstützt"),
    };
    for (i, v) in out.iter_mut().enumerate().take(n) {
        let o = at + i * size;
        *v = match format {
            5 => d.u8_at(o)? as f32,
            13 => d.u8_at(o)? as f32 / 255.0,
            6 | 7 => d.u16_at(o)? as f32,
            10 | 11 => half(d.u16_at(o)?),
            _ => d.f32_at(o)?,
        };
    }
    Ok((out, n))
}

/// Matrix and joint of every entry
fn read_palettes(s: &Sections) -> Result<Vec<Vec<(usize, usize)>>> {
    let (d, count) = s.get(PALETTES)?;
    let (mut at, mut out) = (0, Vec::new());
    for _ in 0..count {
        let list = d.sub(at + 4, (d.u32_at(at)? as usize).saturating_mul(12))?.as_chunks::<12>().0;
        at += 4 + 12 * list.len();
        out.push(list.iter().map(|e| Ok((e.u32_at(0)? as usize, e.u32_at(8)? as usize))).collect::<Result<_>>()?);
    }
    Ok(out)
}

fn read_index_buffers(s: &Sections) -> Result<Vec<Vec<u32>>> {
    let (d, count) = s.get(INDICES)?;
    let (mut at, mut out) = (0, Vec::new());
    let head = if s.version > 40 { 12 } else { 8 };
    for _ in 0..count {
        let (n, bits) = (d.u32_at(at)? as usize, d.u32_at(at + 4)?);
        let data = d.sub(at + head, n.saturating_mul(bits as usize / 8))?;
        out.push(match bits {
            8 => data.iter().map(|b| *b as u32).collect(),
            16 => data.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b) as u32).collect(),
            32 => data.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect(),
            b => bail!("{b} Bit je Index werden nicht unterstützt"),
        });
        at += head + data.len().next_multiple_of(4);
    }
    Ok(out)
}

/// Every mesh of the file with the numbers of its parts in the model. The
/// solid ones come first, followed by the translucent ones.
struct Numbers {
    solid: usize,
    meshes: Vec<Vec<usize>>,
}

fn read_meshes(s: &Sections, matrices: &[Mat4], model: &mut Model, rig: &mut TreeRig, looks: &mut Vec<Look>) -> Result<Numbers> {
    let (buffers, layouts, palettes, indices) = (read_buffers(s)?, read_layouts(s)?, read_palettes(s)?, read_index_buffers(s)?);
    let (parts, part_count) = s.get(SUBMESHES)?;
    let (levels, _) = s.get(LEVELS)?;
    // Only the first level of detail; the others are coarser.
    let (solid, clear) = (levels.u32_at(12)? as usize, levels.u32_at(16)? as usize);
    let mut at = if s.version > 40 { 36 } else { 20 };
    let mut out = Numbers { solid, meshes: Vec::new() };
    let mut slots: HashMap<(usize, usize), u32> = HashMap::new();
    let mut blended: HashMap<usize, usize> = HashMap::new();
    for number in 0..solid.saturating_add(clear) {
        let count = levels.u32_at(at + 24)? as usize;
        let list = levels.sub(at + 28, count.saturating_mul(4))?.as_chunks::<4>().0;
        at += 28 + 4 * count.max(1);
        let mut found = Vec::new();
        for i in list.iter().map(|b| u32::from_le_bytes(*b) as usize).filter(|i| *i < part_count) {
            let p = parts.sub(56 * i, 56)?;
            let field = |k: usize| p.u32_at(4 * k).map(|v| v as usize);
            let layout = layouts.get(field(1)?).context("vertex layout")?;
            let palette = palettes.get(field(2)?).map_or(&[][..], |p| p);
            let source = indices.get(field(7)?).context("index buffer")?;
            let source = source.get(field(12)?..).and_then(|l| l.get(..field(13).ok()?)).context("indices")?;
            let list = match field(9)? {
                3 => source[..source.len() / 3 * 3].to_vec(),
                4 => unroll(source),
                _ => continue,
            };
            let (Some(&lo), Some(&hi)) = (list.iter().min(), list.iter().max()) else { continue };
            let palette: Vec<u32> = palette
                .iter()
                .map(|&(m, joint)| {
                    *slots.entry((m, joint)).or_insert_with(|| {
                        let inverse = matrices.get(m).copied().unwrap_or(Mat4::IDENTITY);
                        rig.skin.push((if joint < model.rest.len() { joint } else { 0 }, inverse));
                        rig.skin.len() as u32 - 1
                    })
                })
                .collect();
            let base = model.vertices.len() as u32;
            read_vertices(&buffers, layout, &palette, lo as usize..hi as usize + 1, &mut model.vertices)?;
            let start = model.indices.len() as u32;
            model.indices.extend(list.iter().map(|i| i - lo + base));
            let mut material = Some(field(6)?).filter(|m| *m < model.materials.len()).unwrap_or(0);
            if number >= solid {
                material = *blended.entry(material).or_insert_with(|| {
                    let m = Material { alpha: Alpha::Blend, ..model.materials[material].clone() };
                    model.materials.push(m);
                    looks.push(looks[material]);
                    model.materials.len() - 1
                });
            }
            found.push(model.meshes.len());
            model.meshes.push(Mesh { name: format!("Mesh_{number:02}"), material, indices: start..model.indices.len() as u32 });
        }
        out.meshes.push(found);
    }
    // Slot behind the last one is the identity matrix appended by the rig.
    let unbound = rig.skin.len() as u32;
    model.vertices.iter_mut().for_each(|v| v.joints = v.joints.map(|j| j.min(unbound)));
    Ok(out)
}

/// Triangles of a strip
fn unroll(strip: &[u32]) -> Vec<u32> {
    let turned = |(i, t): (usize, &[u32])| if i % 2 == 0 { [t[0], t[1], t[2]] } else { [t[1], t[0], t[2]] };
    strip.windows(3).enumerate().map(turned).filter(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2]).flatten().collect()
}

fn read_vertices(buffers: &[Buffer], layout: &[Attribute], palette: &[u32], range: Range<usize>, out: &mut Vec<Vertex>) -> Result<()> {
    let slot = |j: f32| palette.get(j as usize / 3).copied().unwrap_or(u32::MAX);
    for i in range {
        let mut v = Vertex { joints: [palette.first().copied().unwrap_or(u32::MAX), 0, 0, 0], ..Default::default() };
        let (mut weights, mut stored, mut joints, mut bound) = ([0.0f32; 8], 0, [0.0f32; 8], 0);
        for a in layout.iter().filter(|a| a.layer == 0 || (a.layer == 1 && matches!(a.meaning, WEIGHTS | JOINTS))) {
            let b = buffers.get(a.buffer).context("vertex buffer")?;
            if !matches!(a.meaning, POSITION | WEIGHTS | JOINTS | NORMALS | UV) {
                continue;
            }
            let (x, n) = value(b.data, i * b.stride + a.offset, a.format)?;
            let first = 4 * a.layer as usize;
            match a.meaning {
                POSITION => v.pos = [x[0], x[1], x[2]],
                NORMALS => v.normal = [x[0], x[1], x[2]],
                UV => v.uv = [x[0], x[1]],
                WEIGHTS => {
                    weights[first..first + n].copy_from_slice(&x[..n]);
                    stored = stored.max(first + n);
                }
                _ => {
                    joints[first..first + n].copy_from_slice(&x[..n]);
                    bound = bound.max(first + n);
                }
            }
        }
        if bound > 0 {
            // The last weight is not stored but follows from the others.
            if stored < bound {
                weights[stored] = (1.0 - weights[..stored].iter().sum::<f32>()).max(0.0);
            }
            strongest(&weights, &joints, slot, &mut v);
        }
        out.push(v);
    }
    Ok(())
}

/// Keeps the four joints with the most influence.
fn strongest(weights: &[f32; 8], joints: &[f32; 8], slot: impl Fn(f32) -> u32, v: &mut Vertex) {
    let mut order: [usize; 8] = std::array::from_fn(|i| i);
    order.sort_by(|a, b| weights[*b].total_cmp(&weights[*a]));
    let sum: f32 = order[..4].iter().map(|i| weights[*i].max(0.0)).sum();
    if sum <= 0.0 {
        (v.joints[0], v.weights) = (slot(joints[0]), [1.0, 0.0, 0.0, 0.0]);
        return;
    }
    for (k, &i) in order[..4].iter().enumerate() {
        let w = weights[i].max(0.0) / sum;
        (v.weights[k], v.joints[k]) = (w, if w > 0.0 { slot(joints[i]) } else { 0 });
    }
}

/// The groups share the meshes among themselves, in the order of the file.
fn read_groups(d: &[u8], numbers: &Numbers) -> Result<Vec<Group>> {
    let (mut solid, mut clear) = (0usize, numbers.solid);
    let mut out = Vec::new();
    for g in d.as_chunks::<32>().0 {
        let (a, b) = (g.u32_at(20)? as usize, g.u32_at(24)? as usize);
        let meshes = (solid..solid.saturating_add(a)).take_while(|i| *i < numbers.solid).chain((clear..clear.saturating_add(b)).take_while(|i| *i < numbers.meshes.len()));
        out.push(Group { name: g.u32_at(0)?, meshes: meshes.flat_map(|i| numbers.meshes[i].iter().copied()).collect() });
        (solid, clear) = (solid.saturating_add(a), clear.saturating_add(b));
    }
    Ok(out)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn numbers(list: &[u32]) -> Vec<u8> {
        list.iter().flat_map(|n| n.to_le_bytes()).collect()
    }

    fn floats(list: &[f32]) -> Vec<u8> {
        list.iter().flat_map(|n| n.to_le_bytes()).collect()
    }

    fn chunk(name: &[u8], content: &[u8]) -> Vec<u8> {
        [name, b"0040", &numbers(&[12 + content.len() as u32]), content].concat()
    }

    /// Two joints and a triangle bound to the second one.
    pub fn triangle() -> Vec<u8> {
        let mut joints = numbers(&[24, 0, 2]);
        for (parent, y) in [(u32::MAX, 0.0), (0, 5.0)] {
            joints.extend(floats(&[1.0, 1.0, 1.0]));
            joints.extend(parent.to_le_bytes());
            joints.extend(floats(&[0.0, 0.0, 0.0, 1.0, 0.0, y, 0.0, 1.0]));
        }
        let matrix = [&numbers(&[1])[..], &floats(&Mat4::from_translation(Vec3::NEG_Y * 5.0).to_cols_array())].concat();
        let table = |id: u32, count: u32, content: Vec<u8>| [numbers(&[0x1_0000 | id, 12 + content.len() as u32, count]), content].concat();
        let mut vertices = numbers(&[0, 28, 3, 0]);
        for (x, y) in [(0.0, 5.0), (1.0, 5.0), (0.0, 6.0)] {
            vertices.extend(floats(&[x, y, 0.0]));
            vertices.extend([0, 3, 0, 0]);
            vertices.extend(floats(&[0.25, x, y]));
        }
        // Buffer, offset, type and meaning of every value
        let attributes = [[0u8, 0, 0, 0, 2, 0, 0, 0], [0, 0, 12, 0, 5, 0, 2, 0], [0, 0, 16, 0, 0, 0, 1, 0], [0, 0, 20, 0, 1, 0, 5, 0]];
        let mut level = numbers(&[0, 0, 0, 1, 0, 0, 0, 0, 0]);
        level.extend(b"@00000001\0\0\0\0\0\0\0");
        level.extend(numbers(&[0, 0, 1, 0]));
        let tables = [
            table(MATERIALS, 1, numbers(&[0, 1, 1, 1, 0, 1 | 1 << 16, 4 | 4 << 16])),
            table(VERTICES, 1, vertices),
            table(LAYOUTS, 1, [&numbers(&[1, 0, 4])[..], attributes.as_flattened()].concat()),
            table(PALETTES, 1, numbers(&[2, 0, 0, 0, 0, 0, 1])),
            table(INDICES, 1, numbers(&[3, 16, 0, 1 << 16, 2])),
            table(SUBMESHES, 1, numbers(&[0, 0, 0, 0, 1, 0, 0, 0, 0, 3, 0, 3, 0, 3])),
            table(LEVELS, 1, level),
        ];
        let geometry = [&[0; 32][..], &numbers(&[tables.len() as u32]), &tables.concat()].concat();
        let chunks = [chunk(b"SM1G", &joints), chunk(b"MM1G", &matrix), chunk(b"GM1G", &geometry)].concat();
        [b"_M1G0073", &numbers(&[0, 24, 0, 3])[..], &chunks].concat()
    }

    #[test]
    fn geometry_follows_its_joints() {
        let l = load(&triangle(), None, "t").unwrap();
        let v = &l.model.vertices[1];
        assert_eq!((l.model.vertices.len(), &l.model.indices[..], v.uv), (3, &[0, 1, 2][..], [1.0, 5.0]));
        // The second weight is what the first one leaves; it is the stronger one.
        assert_eq!((v.weights, l.looks[0]), ([0.75, 0.25, 0.0, 0.0], [Some(0), None, None]));
        let Rig::Tree(rig) = &l.model.rig else { panic!() };
        assert_eq!((rig.skin[v.joints[0] as usize].0, &rig.parents[..]), (1, &[None, Some(0)][..]));
        assert!(l.groups.is_empty());
    }

    #[test]
    fn damaged_files_are_errors() {
        let d = triangle();
        for n in 0..d.len() - 1 {
            assert!(load(&d[..n], None, "t").is_err(), "{n}");
        }
        // Wrong numbers must not crash.
        for i in (24..d.len()).step_by(4) {
            let mut d = d.clone();
            d[i..i + 4].copy_from_slice(&[0xFF; 4]);
            let _ = load(&d, Some(&[0xFF; 64]), "t");
        }
    }

    #[test]
    fn strips_become_triangles() {
        assert_eq!(unroll(&[0, 1, 2, 3, 3, 4]), [0, 1, 2, 2, 1, 3]);
        assert_eq!(unroll(&[0, 1]), Vec::<u32>::new());
    }

    #[test]
    fn groups_share_the_meshes() {
        let numbers = Numbers { solid: 2, meshes: vec![vec![0], vec![1, 2], vec![3]] };
        let entry = |name: u32, solid: u32, clear: u32| super::tests::numbers(&[name, 0, 0, 0, 0, solid, clear, 0]);
        let groups = read_groups(&[entry(7, 1, 0), entry(8, 1, 1), entry(9, 5, 5)].concat(), &numbers).unwrap();
        assert_eq!(groups.iter().map(|g| (g.name, &g.meshes[..])).collect::<Vec<_>>(), [(7, &[0][..]), (8, &[1, 2, 3]), (9, &[])]);
    }

    #[test]
    fn only_the_wanted_meshes_stay() {
        let mut m = load(&triangle(), None, "t").unwrap().model;
        keep(&mut m, &HashSet::from([0]));
        assert_eq!((m.vertices.len(), m.indices.len(), m.meshes.len()), (3, 3, 1));
        keep(&mut m, &HashSet::new());
        assert_eq!((m.vertices.len(), m.indices.len(), m.meshes.len()), (0, 0, 0));
    }
}
