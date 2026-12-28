//! GFBMDL models: skeleton, meshes and materials in one FlatBuffer.

use super::paint::{self, Slot, Surface};
use crate::bytes::Bytes;
use crate::scene::*;
use crate::switch::bntx::half;
use crate::switch::flat::{self, Table, Vector};
use anyhow::{Context, Result, bail, ensure};
use glam::{EulerRot, Mat4, Quat, Vec3};
use rayon::prelude::*;
use std::collections::HashMap;

/// First version of Sword and Shield
const LATE: u32 = 0x1810_0000;

/// Whether the start of a file looks like a model. Its first field is the date
/// of the format, like 0x18100920.
pub fn is_model(head: &[u8]) -> bool {
    let version = || {
        let root = head.u32_at(0).ok()? as usize;
        let table = (root as i64 - head.i32_at(root).ok()? as i64) as usize;
        let (size, first) = (head.u16_at(table).ok()?, head.u16_at(table + 4).ok()?);
        (size >= 20 && first > 0).then(|| head.u32_at(root + first as usize).ok())?
    };
    version().is_some_and(|v| (0x1600_0000..0x2100_0000).contains(&v))
}

/// Name of the first bone, which nearly always is that of the file.
pub fn root_name(d: &[u8]) -> Option<String> {
    flat::root(d).ok()?.vec(9).table(0)?.str(0).map(str::to_owned)
}

/// Whether a model has only bones
pub fn is_empty(d: &[u8]) -> bool {
    flat::root(d).is_ok_and(|r| r.vec(7).len == 0)
}

pub struct Skeleton {
    pub names: Vec<String>,
    pub rest: Vec<Joint>,
    pub rig: TreeRig,
}

impl Skeleton {
    pub fn read(bones: Vector) -> Result<Self> {
        ensure!(bones.len <= 4096, "implausible bone count {}", bones.len);
        let mut out = Self { names: Vec::new(), rest: Vec::new(), rig: TreeRig::default() };
        let mut skinned = Vec::new();
        for i in 0..bones.len {
            let b = bones.table(i).context("bone")?;
            let v = |k: usize, d: f32| Vec3::from(b.floats::<3>(k).unwrap_or([d; 3]));
            let r = v(6, 0.0);
            let rot = Quat::from_euler(EulerRot::ZYX, r.z, r.y, r.x);
            out.names.push(b.str(0).unwrap_or_default().to_owned());
            out.rest.push(Joint::new(v(5, 1.0), rot, v(7, 0.0)));
            let parent = b.i32(2, 0);
            out.rig.parents.push((parent >= 0 && (parent as usize) < bones.len && parent as usize != i).then_some(parent as usize));
            out.rig.scale_compensate.push(b.u8(4, 0) != 0);
            // Vertices only count the bones that are not marked as rigid.
            if b.field(10).is_none() {
                skinned.push(i);
            }
        }
        let world = out.rig.world(&out.rest);
        out.rig.skin = skinned.into_iter().map(|i| (i, world[i].inverse())).collect();
        Ok(out)
    }
}

/// Vertex data before the choice of texture coordinates
struct Source {
    pos: Vec<[f32; 3]>,
    normal: Vec<[f32; 3]>,
    uv: [Vec<[f32; 2]>; 4],
    color: Vec<[f32; 4]>,
    joints: Vec<[u32; 4]>,
    weights: Vec<[f32; 4]>,
}

fn read_vertices(mesh: &Table) -> Result<Source> {
    let mut layout = Vec::new();
    let mut stride = 0;
    for a in mesh.vec(1).tables() {
        let (kind, format, count) = (a.u32(0, 0), a.u32(1, 0), a.u32(2, 0) as usize);
        let size = match format {
            0 => 4,
            1 | 5 | 6 => 2,
            3 | 4 | 8 | 9 => 1,
            f => bail!("unknown vertex format {f}"),
        };
        ensure!((1..=4).contains(&count), "vertex attribute with {count} parts");
        layout.push((kind, format, count, stride));
        stride += size * count;
    }
    ensure!(stride > 0, "mesh without vertex layout");
    let data = mesh.vec(2).bytes();
    let count = data.len() / stride;
    let column = |kind: u32| -> Result<Option<Vec<[f32; 4]>>> {
        let Some(&(_, format, parts, at)) = layout.iter().find(|l| l.0 == kind) else { return Ok(None) };
        let read = |v: usize| {
            let mut e = [0.0; 4];
            for (k, e) in e.iter_mut().enumerate().take(parts) {
                let p = v * stride + at;
                *e = match format {
                    0 => data.f32_at(p + 4 * k)?,
                    1 => half(data.u16_at(p + 2 * k)?),
                    5 => data.u16_at(p + 2 * k)? as f32,
                    6 => data.u16_at(p + 2 * k)? as f32 / 65535.0,
                    3 | 4 => data.u8_at(p + k)? as f32,
                    _ => data.u8_at(p + k)? as f32 / 255.0,
                };
            }
            Ok(e)
        };
        (0..count).map(read).collect::<Result<_>>().map(Some)
    };
    let three = |c: Vec<[f32; 4]>| c.into_iter().map(|v| [v[0], v[1], v[2]]).collect();
    let uv = |kind| Ok::<_, anyhow::Error>(column(kind)?.unwrap_or_default().into_iter().map(|v| [v[0], 1.0 - v[1]]).collect());
    Ok(Source {
        pos: three(column(0)?.context("mesh without positions")?),
        normal: column(1)?.map(three).unwrap_or_default(),
        uv: [uv(3)?, uv(4)?, uv(5)?, uv(6)?],
        color: column(7)?.unwrap_or_default().into_iter().map(|v| v.map(|c| c / 255.0)).collect(),
        joints: column(11)?.unwrap_or_default().into_iter().map(|v| v.map(|c| c as u32)).collect(),
        weights: column(12)?.unwrap_or_default(),
    })
}

impl Source {
    fn uv(&self, i: usize, set: usize) -> [f32; 2] {
        let list = if self.uv[set.min(3)].is_empty() { &self.uv[0] } else { &self.uv[set.min(3)] };
        list.get(i).copied().unwrap_or([0.0; 2])
    }

    fn vertex(&self, i: usize, uv: usize) -> Option<Vertex> {
        let mut weights = self.weights.get(i).copied().unwrap_or([0.0; 4]);
        let sum: f32 = weights.iter().sum();
        weights = if sum > 1e-4 { weights.map(|w| w / sum) } else { [1.0, 0.0, 0.0, 0.0] };
        Some(Vertex {
            pos: *self.pos.get(i)?,
            normal: self.normal.get(i).copied().unwrap_or([0.0, 1.0, 0.0]),
            uv: self.uv(i, uv),
            color: self.color.get(i).copied().unwrap_or([1.0; 4]),
            joints: self.joints.get(i).copied().unwrap_or([u32::MAX; 4]),
            weights,
        })
    }
}

/// Loads a model. `texture` finds the textures by name.
/// Whether nothing of a model is meant to be seen, like the reach of a light
pub fn is_helper(d: &[u8]) -> bool {
    let Ok(root) = flat::root(d) else { return true };
    let names: Vec<&str> = root.vec(2).strs().collect();
    let list: Vec<Surface> = root.vec(6).tables().map(|m| surface(&m, &names)).collect();
    list.iter().all(|s| paint::is_hidden(s, &list))
}

pub fn load(name: &str, data: &[u8], texture: &(dyn Fn(&str) -> Option<Texture> + Sync)) -> Result<Model> {
    let root = flat::root(data)?;
    let mut skel = Skeleton::read(root.vec(9))?;
    let names: Vec<&str> = root.vec(2).strs().collect();
    let raws: Vec<Surface> = root.vec(6).tables().map(|m| Surface { late: root.u32(0, 0) >= LATE, ..surface(&m, &names) }).collect();

    // Several materials share their textures.
    let mut wanted: Vec<&str> = raws.iter().flat_map(paint::needed).collect();
    wanted.sort_unstable();
    wanted.dedup();
    let found: HashMap<&str, Texture> = wanted.into_par_iter().filter_map(|n| Some((n, texture(n)?))).collect();
    let painted: Vec<Vec<paint::Layer>> = raws.par_iter().map(|s| paint::layers(s, &raws, &found)).collect();

    let mut model = Model {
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
    // Layers of a surface become materials of their own, one above the other.
    let mut layers: Vec<Vec<(usize, usize, paint::Tint)>> = Vec::with_capacity(painted.len());
    for surface in painted {
        let mut list = Vec::new();
        for mut l in surface {
            let base = model.textures.len();
            l.material.texture = l.material.texture.map(|t| t + base);
            l.material.normal_map = l.material.normal_map.map(|t| t + base);
            list.push((model.materials.len(), l.uv, l.tint));
            model.textures.append(&mut l.textures);
            model.materials.push(l.material);
        }
        layers.push(list);
    }
    if model.materials.is_empty() {
        model.materials.push(Material::default());
    }
    // A model made of helpers alone would look empty.
    if model.materials.iter().all(|m| m.hidden) {
        model.materials.iter_mut().for_each(|m| (m.hidden, m.color[3], m.alpha) = (false, 0.35, Alpha::Blend));
    }

    let meshes: Vec<Table> = root.vec(8).tables().collect();
    let sources: Vec<Source> = meshes.par_iter().map(read_vertices).collect::<Result<_>>()?;
    for group in root.vec(7).tables() {
        let (bone, index) = (group.u32(0, 0) as usize, group.u32(1, 0) as usize);
        let (Some(mesh), Some(source)) = (meshes.get(index), sources.get(index)) else { bail!("group without mesh") };
        // Meshes without weights hang on one bone as a whole.
        let rigid = source.joints.is_empty().then(|| {
            let joint = if bone < skel.rest.len() { bone } else { 0 };
            skel.rig.skin.push((joint, Mat4::IDENTITY));
            skel.rig.skin.len() as u32 - 1
        });
        for part in mesh.vec(0).tables() {
            let faces = part.vec(1);
            let Some(list) = layers.get(part.u32(0, 0) as usize) else { continue };
            for (material, uv, tint) in list.iter().filter(|l| !model.materials[l.0].hidden) {
                let (material, uv) = (*material, *uv);
                let mut known: HashMap<u16, u32> = HashMap::new();
                let start = model.indices.len() as u32;
                for k in 0..faces.len / 3 * 3 {
                    let i = faces.u16(k);
                    let at = match known.get(&i) {
                        Some(at) => *at,
                        None => {
                            let mut v = source.vertex(i as usize, uv).with_context(|| format!("vertex {i} is missing"))?;
                            v.color = tint.apply(v.color, |set| source.uv(i as usize, set));
                            if let Some(slot) = rigid {
                                (v.joints, v.weights) = ([slot, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]);
                            }
                            let at = model.vertices.len() as u32;
                            model.vertices.push(v);
                            known.insert(i, at);
                            at
                        }
                    };
                    model.indices.push(at);
                    // Upper layers are hidden in many places.
                    if k % 3 == 2 && model.materials[material].alpha == Alpha::Blend {
                        let n = model.indices.len() - 3;
                        if model.indices[n..].iter().all(|i| model.vertices[*i as usize].color[3] < 0.004) {
                            model.indices.truncate(n);
                        }
                    }
                }
                model.meshes.push(Mesh {
                    name: skel.names.get(bone).cloned().unwrap_or_default(),
                    material,
                    indices: start..model.indices.len() as u32,
                });
            }
        }
    }
    let identity = skel.rig.skin.len() as u32;
    model.vertices.iter_mut().for_each(|v| v.joints = v.joints.map(|j| j.min(identity)));
    (model.joint_names, model.rest) = (skel.names, skel.rest);
    model.rig = Rig::Tree(skel.rig);
    Ok(model)
}

/// Collects everything the file says about a material by name.
fn surface<'a>(m: &Table<'a>, textures: &[&'a str]) -> Surface<'a> {
    let mut out = Surface { name: m.str(0).unwrap_or_default(), shader: m.str(1).unwrap_or_default(), ..Default::default() };
    for t in m.vec(11).tables() {
        let (Some(slot), Some(&texture)) = (t.str(0), textures.get(t.u32(1, 0) as usize)) else { continue };
        let wrap = t.table(2).map_or([Wrap::Repeat; 2], |s| {
            [1, 2].map(|i| match s.u32(i, 0) {
                0 => Wrap::Repeat,
                2 => Wrap::Mirror,
                _ => Wrap::Clamp,
            })
        });
        out.slots.push(Slot { slot, texture, wrap });
    }
    let switch = |t: Table<'a>| Some((t.str(0)?, f32::from(t.u8(1, 0))));
    out.values.extend(m.vec(12).tables().filter_map(switch));
    out.values.extend(m.vec(13).tables().filter_map(|t| Some((t.str(0)?, t.f32(1, 0.0)))));
    out.colors.extend(m.vec(14).tables().filter_map(|t| Some((t.str(0)?, t.floats::<3>(1).unwrap_or_default()))));
    // Settings of the renderer: switches and numbers
    if let Some(s) = m.table(20) {
        out.values.extend(s.vec(0).tables().filter_map(switch));
        out.values.extend(s.vec(1).tables().filter_map(|t| Some((t.str(0)?, t.i32(1, 0) as f32))));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::build::{Field::*, file};
    use super::*;

    /// One triangle that hangs on the bone "B" as a whole
    fn model() -> Vec<u8> {
        let bone = |name, parent: i32, x: f32| {
            vec![Text(name), Int(1), Int(parent as u32), None, Byte(1), Floats(vec![1.0; 3]), Floats(vec![0.0; 3]), Floats(vec![x, 0.0, 0.0])]
        };
        let mut vertices = Vec::new();
        for (x, v) in [(0.0f32, 0.0f32), (1.0, 0.0), (0.0, 0.25)] {
            [x, 0.0, 0.0, 0.5, v].iter().for_each(|f| vertices.extend(f.to_le_bytes()));
        }
        let mut material: Vec<_> = vec![Text("skin"), Text("CharaDefaultShader")];
        material.extend((2..11).map(|_| None));
        material.push(Tables(vec![vec![Text("Col0Tex"), Int(0), Table(vec![None, Int(2)])]]));
        file(vec![
            Int(0x1810_0920), None, Texts(vec!["color"]), None, None, None,
            Tables(vec![material]),
            Tables(vec![vec![Int(1), Int(0)]]),
            Tables(vec![vec![
                Tables(vec![vec![Int(0), Shorts(vec![0, 1, 2])]]),
                Tables(vec![vec![Int(0), Int(0), Int(3)], vec![Int(3), Int(0), Int(2)]]),
                Bytes(vertices),
            ]]),
            Tables(vec![bone("A", -1, 5.0), bone("B", 0, 2.0)]),
        ])
    }

    #[test]
    fn a_rigid_mesh_follows_its_bone() {
        let d = model();
        assert!(is_model(&d) && !is_empty(&d) && !is_model(b"BNTX"));
        assert_eq!(root_name(&d).as_deref(), Some("A"));
        let white = Texture { name: "color".into(), width: 1, height: 1, rgba: vec![255; 4], format: String::new() };
        let m = load("x", &d, &|n| (n == "color").then(|| white.clone())).unwrap();
        assert_eq!((m.meshes[0].name.as_str(), m.indices.len(), m.textures.len()), ("B", 3, 1));
        // The engine counts V from the bottom.
        assert_eq!(m.vertices[2].uv, [0.5, 0.75]);
        let (lo, hi) = m.bounds(&m.rest_pose());
        assert_eq!((lo.x, hi.x), (7.0, 8.0));
    }

    #[test]
    fn damaged_models_do_not_panic() {
        let d = model();
        for end in 0..d.len() {
            let _ = load("x", &d[..end], &|_| Option::None);
        }
        for i in 0..d.len() {
            for v in [0, 1, 0x7F, 0xFF] {
                let mut broken = d.clone();
                broken[i] = v;
                let _ = (load("x", &broken, &|_| Option::None), is_model(&broken), root_name(&broken));
            }
        }
    }
}
