//! glTF 2.0 binary export (`.glb`) of a model with textures and animations.
//!
//! Tuned for Godot 4: skeletal tracks use core glTF, texture movement, color
//! and visibility animate materials through `KHR_animation_pointer`, which
//! Godot imports since 4.4. Other programs ignore the extension and still get
//! mesh, skeleton and movement.

use crate::library::LoadedModel;
use crate::scene::*;

pub mod world;

use anyhow::{Context, Result};
use glam::{Mat3, Mat4, Quat, Vec3};
use rayon::prelude::*;
use serde_json::{Value, json};
use std::borrow::Cow;
use std::collections::HashMap;

pub struct Exported {
    pub glb: Vec<u8>,
    pub animations: usize,
    /// Things the format cannot express for this model.
    pub notes: Vec<String>,
}

type Trs = (Vec3, Quat, Vec3);

/// A clip, or several clips of different kinds that belong together.
struct Sampled {
    name: String,
    fps: f32,
    poses: Vec<Pose>,
}

/// `scale` converts model units to meters.
pub fn glb(data: &LoadedModel, name: &str, scale: f32) -> Result<Exported> {
    let model = &data.model;
    let mut notes = Vec::new();
    let clips = sample(data);
    let mut rest = model.rest_pose();
    for (i, j) in rest.joints.iter_mut().enumerate() {
        // Parts that appear only during a clip have no size at rest, which
        // would lose their shape. Export them at the size they grow to.
        let grown = clips.iter().flat_map(|c| &c.poses).map(|p| p.joints[i].scale);
        let grown = grown.max_by(|a, b| a.length().total_cmp(&b.length()));
        if let (true, Some(g)) = (j.scale.abs().min_element() < 1e-4, grown.filter(|g| g.abs().min_element() > 1e-4)) {
            j.scale = g;
        }
    }
    let rig = ExportRig::new(model, &rest, &clips, scale);
    let mut w = Writer::default();

    // Which properties do animations change?
    let all = || clips.iter().flat_map(|c| &c.poses);
    let hidden: Vec<bool> = (0..model.meshes.len()).map(|i| all().any(|p| !p.mesh_visible[i])).collect();
    let mut looks: Vec<Vec<Option<usize>>> = model.materials.iter().map(|m| vec![m.texture]).collect();
    let mut uv_moves = vec![false; model.materials.len()];
    let mut color_moves = vec![false; model.materials.len()];
    for p in all() {
        for i in 0..model.materials.len() {
            if !looks[i].contains(&p.texture[i]) {
                looks[i].push(p.texture[i]);
            }
            uv_moves[i] |= uv_distance(&p.uv[i], &rest.uv[i]) > 1e-4;
            color_moves[i] |= p.color[i].iter().zip(rest.color[i]).any(|(a, b)| (a - b).abs() > 2e-3);
        }
        let rotated = |t: &UvTransform| t.x[1].abs() + t.y[0].abs() > 1e-3;
        for i in 0..model.materials.len() {
            if uv_moves[i] && rotated(&p.uv[i]) {
                uv_moves[i] = false;
                notes.push(format!("Drehende Textur auf „{}“ bleibt unbewegt", model.materials[i].name));
            }
        }
    }
    notes.sort();
    notes.dedup();

    // Always visible parts share one glTF material. Parts that come and go,
    // and every texture of a texture swap, get their own, hidden via alpha.
    struct Surface {
        source: usize,
        indices: Vec<u32>,
        /// Mesh and texture deciding about visibility
        switch: Option<(usize, Option<usize>)>,
    }
    let mut surfaces: Vec<Surface> = Vec::new();
    for (i, mesh) in model.meshes.iter().enumerate() {
        let range = mesh.indices.start as usize..mesh.indices.end as usize;
        let mut indices = model.indices.get(range).context("mesh indices")?.to_vec();
        if indices.is_empty() {
            continue;
        }
        let source = mesh.material;
        if model.materials[source].cull == Cull::Front {
            indices.chunks_exact_mut(3).for_each(|t| t.swap(1, 2));
        }
        if hidden[i] || looks[source].len() > 1 {
            for tex in &looks[source] {
                surfaces.push(Surface { source, indices: indices.clone(), switch: Some((i, *tex)) });
            }
        } else if let Some(s) = surfaces.iter_mut().find(|s| s.source == source && s.switch.is_none()) {
            s.indices.extend(indices);
        } else {
            surfaces.push(Surface { source, indices, switch: None });
        }
    }
    let shown = |s: &Surface, p: &Pose| s.switch.is_none_or(|(m, t)| p.mesh_visible[m] && p.texture[s.source] == t);
    let color = |s: &Surface, p: &Pose| {
        let mut c = linear(p.color[s.source]);
        c[3] *= if shown(s, p) { 1.0 } else { 0.0 };
        c
    };

    let skinned = !rig.nodes.is_empty();
    let baked = Baked::new(model, &rest, &rig, scale, &mut notes);
    let mut images = Images::default();
    let (mut materials, mut primitives): (Vec<Value>, Vec<Value>) = Default::default();
    let mut shrink: Vec<Place> = Vec::new();
    for s in &surfaces {
        let m = &model.materials[s.source];
        let used = (!uv_moves[s.source]).then(|| baked.uv_range(&s.indices, &rest.uv[s.source]));
        let tiling = Tiling::new(m.wrap, used);
        let k = tiling.place();
        let fades = color_moves[s.source] && all().any(|p| p.color[s.source][3] < 0.99);
        let tex = s.switch.map_or(m.texture, |s| s.1);
        let mut v = material(&model.textures, m, tex, &tiling, fades, &mut images);
        if let Some((mesh, _)) = s.switch {
            v["name"] = json!(format!("{}_{}", m.name, materials.len()));
            if v["alphaMode"] == "OPAQUE" {
                v["alphaMode"] = json!("MASK");
            }
            v["extras"] = json!({"part": model.meshes[mesh].name});
        }
        v["pbrMetallicRoughness"]["baseColorFactor"] = json!(color(s, &rest));
        if uv_moves[s.source] {
            let (offset, factor) = offset_scale(&rest.uv[s.source], k);
            let transform = json!({"KHR_texture_transform": {"offset": offset, "scale": factor}});
            for slot in ["/pbrMetallicRoughness/baseColorTexture", "/normalTexture"] {
                if let Some(t) = v.pointer_mut(slot) {
                    t["extensions"] = transform.clone();
                }
            }
        }
        let uv = (!uv_moves[s.source]).then_some((rest.uv[s.source], k));
        primitives.push(baked.primitive(&mut w, &s.indices, materials.len(), uv, skinned));
        materials.push(v);
        shrink.push(k);
    }

    // Godot moves skinned meshes below the skeleton it creates, but resolves
    // material animations through the original path. An invisible unskinned
    // mesh that shares the materials keeps those paths valid. It must be the
    // first mesh, because the first user of a material is animated.
    let driven: Vec<usize> = (0..surfaces.len())
        .filter(|&i| uv_moves[surfaces[i].source] || color_moves[surfaces[i].source] || surfaces[i].switch.is_some())
        .collect();
    let (mut meshes, mut mesh_nodes): (Vec<Value>, Vec<Value>) = Default::default();
    if skinned && !driven.is_empty() {
        let prims: Vec<Value> = driven.iter().map(|&i| point(&mut w, i)).collect();
        meshes.push(json!({"name": "Material_Animation", "primitives": prims}));
        mesh_nodes.push(json!({"name": "Material_Animation", "mesh": 0}));
    }
    if !primitives.is_empty() {
        // Distinct from the root's name; engines rename duplicates.
        let label = format!("{name}_mesh");
        let mut node = json!({"name": label, "mesh": meshes.len()});
        if skinned {
            node["skin"] = json!(0);
        }
        meshes.push(json!({"name": label, "primitives": primitives}));
        mesh_nodes.push(node);
    }

    // Nodes: 0 is the scene root, then joints, then meshes.
    let mut nodes = vec![json!({"name": name})];
    let rest_locals = rig.locals(&rest);
    for (n, (t, r, s)) in rig.nodes.iter().zip(&rest_locals) {
        let mut v = json!({
            "name": n.name, "translation": t.to_array(), "rotation": r.to_array(), "scale": s.to_array(),
        });
        let children: Vec<usize> =
            (0..rig.nodes.len()).filter(|&c| rig.nodes[c].parent == Some(nodes.len() - 1)).map(|c| c + 1).collect();
        if !children.is_empty() {
            v["children"] = json!(children);
        }
        nodes.push(v);
    }
    let mut top: Vec<usize> = (0..rig.nodes.len()).filter(|&i| rig.nodes[i].parent.is_none()).map(|i| i + 1).collect();
    top.extend(nodes.len()..nodes.len() + mesh_nodes.len());
    nodes.extend(mesh_nodes);
    nodes[0]["children"] = json!(top);

    // Animations. A property changed by any clip gets a key in every clip,
    // so that switching clips never leaves a joint in its previous pose.
    let locals: Vec<Vec<Vec<Trs>>> =
        clips.par_iter().map(|c| c.poses.iter().map(|p| rig.locals(p)).collect()).collect();
    let size = baked.size.max(1e-3);
    let mut used = vec![[false; 3]; rig.nodes.len()];
    for frame in locals.iter().flatten() {
        for (u, (a, b)) in used.iter_mut().zip(frame.iter().zip(&rest_locals)) {
            u[0] |= a.0.distance(b.0) > size * 1e-5;
            u[1] |= a.1.dot(b.1).abs() < 0.999_999;
            u[2] |= a.2.distance(b.2) > 1e-4;
        }
    }
    let mut animations = Vec::new();
    for (clip, frames) in clips.iter().zip(&locals) {
        let mut a = Animation::new(clip.fps);
        for (i, u) in used.iter().enumerate() {
            let node = i + 1;
            if u[0] {
                let v: Vec<Vec3> = frames.iter().map(|f| f[i].0).collect();
                let keys = reduce(&v, |a, b, t| a.lerp(b, t), |a, b| a.distance(b) < size * 2e-5, |_, _| false);
                a.node(&mut w, node, "translation", &keys, |v| v.to_array().to_vec());
            }
            if u[1] {
                let mut v: Vec<Quat> = frames.iter().map(|f| f[i].1).collect();
                // Neighbouring keys must lie on the same hemisphere.
                for k in 1..v.len() {
                    if v[k].dot(v[k - 1]) < 0.0 {
                        v[k] = -v[k];
                    }
                }
                let keys = reduce(&v, |a, b, t| a.slerp(b, t), |a, b| a.dot(b).abs() > 0.999_999_5, |_, _| false);
                a.rotation(&mut w, node, &keys);
            }
            if u[2] {
                let v: Vec<Vec3> = frames.iter().map(|f| f[i].2).collect();
                let keys = reduce(&v, |a, b, t| a.lerp(b, t), |a, b| a.distance(b) < 2e-4, |_, _| false);
                a.node(&mut w, node, "scale", &keys, |v| v.to_array().to_vec());
            }
        }
        for &i in &driven {
            let s = &surfaces[i];
            let base = format!("/materials/{i}/pbrMetallicRoughness");
            if uv_moves[s.source] && materials[i].pointer("/pbrMetallicRoughness/baseColorTexture").is_some() {
                let v: Vec<_> = clip.poses.iter().map(|p| offset_scale(&p.uv[s.source], shrink[i])).collect();
                for (part, values) in
                    [("offset", v.iter().map(|v| v.0).collect::<Vec<_>>()), ("scale", v.iter().map(|v| v.1).collect())]
                {
                    // Expression sheets and scrolling wrap around in jumps.
                    let keys = reduce(&values, mix, |a, b| far(a, b) < 1e-4, |a, b| far(a, b) > 0.12);
                    let target = format!("{base}/baseColorTexture/extensions/KHR_texture_transform/{part}");
                    a.pointer(&mut w, &target, &keys, "VEC2");
                }
            }
            if color_moves[s.source] || s.switch.is_some() {
                let v: Vec<[f32; 4]> = clip.poses.iter().map(|p| color(s, p)).collect();
                let on: Vec<bool> = clip.poses.iter().map(|p| shown(s, p)).collect();
                let v: Vec<([f32; 4], bool)> = v.into_iter().zip(on).collect();
                let keys = reduce(
                    &v,
                    |a, b, t| (mix(a.0, b.0, t), a.1),
                    |a, b| far(a.0, b.0) < 2e-3,
                    |a, b| a.1 != b.1,
                );
                let keys: Vec<(f32, [f32; 4])> = keys.into_iter().map(|k| (k.0, k.1.0)).collect();
                a.pointer(&mut w, &format!("{base}/baseColorFactor"), &keys, "VEC4");
            }
        }
        if !a.channels.is_empty() {
            animations.push(json!({"name": clip.name, "channels": a.channels, "samplers": a.samplers}));
        }
    }

    let mut root = json!({
        "asset": {"version": "2.0", "generator": "pkm-rom-viewer"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": nodes,
        "meshes": meshes,
        "materials": materials,
    });
    if skinned {
        let inverse: Vec<f32> = rig.bind.iter().flat_map(|m| m.to_cols_array()).collect();
        let accessor = w.accessor(&inverse, "MAT4", false, None);
        root["skins"] = json!([{
            "joints": (1..=rig.nodes.len()).collect::<Vec<_>>(), "inverseBindMatrices": accessor,
        }]);
    }
    let count = animations.len();
    if count > 0 {
        root["animations"] = json!(animations);
    }
    images.write(&mut w, &mut root)?;
    declare_extensions(&mut root);
    Ok(Exported { glb: w.finish(root), animations: count, notes })
}

fn declare_extensions(root: &mut Value) {
    let text = root.to_string();
    let extensions: Vec<&str> =
        ["KHR_materials_unlit", "KHR_texture_transform", "KHR_animation_pointer"]
            .into_iter()
            .filter(|e| text.contains(&format!("\"{e}\":")))
            .collect();
    if !extensions.is_empty() {
        root["extensionsUsed"] = json!(extensions);
    }
}

/// Evaluates all clips frame by frame. DS games split one movement into
/// several files, so clips of different kinds with the same name are joined.
fn sample(data: &LoadedModel) -> Vec<Sampled> {
    let mut groups: Vec<(String, Vec<&NamedClip>)> = Vec::new();
    for c in &data.clips {
        let base = c.name.split(" (").next().unwrap_or(&c.name).to_owned();
        match groups.iter_mut().find(|g| g.0 == base && g.1.iter().all(|x| x.kind != c.kind)) {
            Some(g) => g.1.push(c),
            None => groups.push((base, vec![c])),
        }
    }
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (name, _) in &mut groups {
        let clean: String = name.chars().map(|c| if ":/,[]".contains(c) { '_' } else { c }).collect();
        let n = seen.entry(clean.clone()).or_insert(0);
        *n += 1;
        *name = if *n > 1 { format!("{clean}_{n}") } else { clean };
    }
    groups
        .into_par_iter()
        .map(|(name, clips)| {
            let fps = clips.iter().map(|c| c.clip.fps()).fold(1.0, f32::max);
            let seconds = |c: &NamedClip| (c.clip.frames() - 1.0).max(0.0) / c.clip.fps();
            let length = clips.iter().map(|c| seconds(c)).fold(0.0, f32::max);
            let poses = (0..=(length * fps).round() as usize)
                .map(|k| {
                    let mut p = data.model.rest_pose();
                    for c in &clips {
                        let last = (c.clip.frames() - 1.0).max(0.0);
                        let f = k as f32 / fps * c.clip.fps();
                        let f = if f > last + 1e-3 { f % c.clip.frames().max(1.0) } else { f };
                        c.clip.apply(&data.model, f.min(last), &mut p);
                    }
                    p
                })
                .collect();
            Sampled { name, fps, poses }
        })
        .collect()
}

// -------------------------------------------------------------- skeleton

struct Node {
    name: String,
    /// Index into `ExportRig::nodes`.
    parent: Option<usize>,
}

/// The joint tree in glTF terms. A joint whose children ignore its scale is
/// split in two: the children attach to the unscaled half.
struct ExportRig {
    nodes: Vec<Node>,
    joints: usize,
    /// Node carrying the scale of a split joint.
    split: Vec<Option<usize>>,
    /// Parent whose scale has to be removed from the joint.
    compensated: Vec<Option<usize>>,
    bind: Vec<Mat4>,
    scale: f32,
}

impl ExportRig {
    fn new(model: &Model, rest: &Pose, clips: &[Sampled], scale: f32) -> Self {
        let n = model.rest.len();
        let (parents, compensate) = match &model.rig {
            Rig::Tree(t) => (t.parents.clone(), t.scale_compensate.clone()),
            Rig::Nitro(r) => r.hierarchy(n),
        };
        let mut rig = Self {
            nodes: Vec::new(), joints: n, split: vec![None; n], compensated: vec![None; n], bind: Vec::new(), scale,
        };
        let moves = clips.iter().flat_map(|c| &c.poses).any(|p| {
            p.joints.iter().zip(&rest.joints).any(|(a, b)| a.trans != b.trans || a.scale != b.scale || a.rot != b.rot)
        });
        // Rigid scenery needs no skeleton.
        if n == 0 || (n == 1 && !moves) {
            return rig;
        }
        let mut scaled = vec![false; n];
        for p in clips.iter().flat_map(|c| &c.poses).chain([rest]) {
            for (s, j) in scaled.iter_mut().zip(&p.joints) {
                *s |= j.scale.distance(Vec3::ONE) > 1e-4;
            }
        }
        let mut names: HashMap<String, usize> = HashMap::new();
        for (i, name) in model.joint_names.iter().enumerate() {
            let k = names.entry(name.clone()).or_insert(0);
            *k += 1;
            let name = if *k > 1 { format!("{name}_{k}") } else { name.clone() };
            rig.nodes.push(Node { name, parent: parents[i] });
        }
        for i in 0..n {
            let Some(p) = parents[i].filter(|&p| compensate[i] && scaled[p]) else { continue };
            rig.compensated[i] = Some(p);
            if rig.split[p].is_none() {
                rig.split[p] = Some(rig.nodes.len());
                rig.nodes.push(Node { name: format!("{}_scale", rig.nodes[p].name), parent: Some(p) });
            }
        }
        for i in 0..n {
            if let Some(s) = parents[i].filter(|_| rig.compensated[i].is_none()).and_then(|p| rig.split[p]) {
                rig.nodes[i].parent = Some(s);
            }
        }
        // Static vertices follow this extra joint.
        rig.nodes.push(Node { name: "static".into(), parent: None });
        let world = rig.world(rest);
        rig.bind = world.iter().map(|m| if m.determinant().abs() > 1e-12 { m.inverse() } else { Mat4::IDENTITY }).collect();
        rig
    }

    /// Node that vertices of a joint are bound to.
    fn target(&self, joint: usize) -> usize {
        self.split.get(joint).copied().flatten().unwrap_or(joint)
    }

    fn locals(&self, pose: &Pose) -> Vec<Trs> {
        if self.nodes.is_empty() {
            return Vec::new();
        }
        let mut out = vec![(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE); self.nodes.len()];
        for i in 0..self.joints {
            let j = &pose.joints[i];
            let factor = self.compensated[i].map_or(Vec3::ONE, |p| pose.joints[p].scale);
            out[i].0 = j.trans * factor * self.scale;
            out[i].1 = Quat::from_mat3(&j.rot).normalize();
            // A zero scale has no rotation, which engines reject.
            let size = Vec3::select(j.scale.abs().cmplt(Vec3::splat(1e-4)), Vec3::splat(1e-4), j.scale);
            out[self.split[i].unwrap_or(i)].2 = size;
        }
        out
    }

    fn world(&self, pose: &Pose) -> Vec<Mat4> {
        let locals = self.locals(pose);
        let local = |i: usize| Mat4::from_scale_rotation_translation(locals[i].2, locals[i].1, locals[i].0);
        (0..self.nodes.len())
            .map(|i| {
                let (mut m, mut at) = (local(i), self.nodes[i].parent);
                let mut guard = 0;
                while let Some(p) = at.filter(|_| guard < 512) {
                    m = local(p) * m;
                    at = self.nodes[p].parent;
                    guard += 1;
                }
                m
            })
            .collect()
    }
}

// -------------------------------------------------------------- geometry

/// Vertices moved into the rest pose, bound to export nodes.
struct Baked {
    vertices: Vec<Vertex>,
    size: f32,
}

impl Baked {
    fn new(model: &Model, rest: &Pose, rig: &ExportRig, scale: f32, notes: &mut Vec<String>) -> Self {
        let palette = model.resolve(rest).palette;
        let slots: Vec<Vec<(usize, f32)>> = match &model.rig {
            Rig::Tree(t) => t.skin.iter().map(|s| vec![(s.0, 1.0)]).chain([Vec::new()]).collect(),
            Rig::Nitro(r) => r.influences(),
        };
        let fixed = rig.nodes.len().saturating_sub(1);
        let mut dropped = false;
        let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
        let vertices = model.vertices.iter().map(|v| {
            let (mut p, mut n) = (Vec3::ZERO, Vec3::ZERO);
            let mut bound: Vec<(usize, f32)> = Vec::new();
            for k in (0..4).filter(|&k| v.weights[k] > 0.0) {
                let slot = v.joints[k] as usize;
                let m = palette.get(slot).copied().unwrap_or(Mat4::IDENTITY);
                p += m.transform_point3(v.pos.into()) * v.weights[k];
                n += Mat3::from_mat4(m) * Vec3::from(v.normal) * v.weights[k];
                let list = slots.get(slot).map(Vec::as_slice).unwrap_or(&[]);
                let list = if list.is_empty() { &[(usize::MAX, 1.0)][..] } else { list };
                for &(joint, w) in list {
                    let node = if joint == usize::MAX { fixed } else { rig.target(joint) };
                    match bound.iter_mut().find(|b| b.0 == node) {
                        Some(b) => b.1 += w * v.weights[k],
                        None => bound.push((node, w * v.weights[k])),
                    }
                }
            }
            bound.sort_by(|a, b| b.1.total_cmp(&a.1));
            dropped |= bound.len() > 4;
            bound.truncate(4);
            let sum: f32 = bound.iter().map(|b| b.1).sum::<f32>().max(1e-6);
            let p = p * scale;
            (lo, hi) = (lo.min(p), hi.max(p));
            let mut out = Vertex { pos: p.to_array(), normal: n.normalize_or(Vec3::Y).to_array(), weights: [0.0; 4], ..*v };
            out.joints = [0; 4];
            for (k, (node, w)) in bound.iter().enumerate() {
                (out.joints[k], out.weights[k]) = (*node as u32, w / sum);
            }
            out
        });
        let vertices = vertices.collect();
        if dropped {
            notes.push("Einzelne Eckpunkte folgen nur ihren vier stärksten Knochen".into());
        }
        Self { vertices, size: if lo.x <= hi.x { (hi - lo).length() } else { 1.0 } }
    }

    /// Smallest and largest transformed texture coordinate per axis.
    fn uv_range(&self, indices: &[u32], t: &UvTransform) -> [[f32; 2]; 2] {
        let mut r = [[f32::MAX, f32::MIN]; 2];
        for &i in indices {
            let [a, b] = self.vertices[i as usize].uv;
            for (r, m) in r.iter_mut().zip([t.x, t.y]) {
                let v = m[0] * a + m[1] * b + m[2];
                *r = [r[0].min(v), r[1].max(v)];
            }
        }
        r
    }

    fn primitive(
        &self, w: &mut Writer, indices: &[u32], material: usize, uv: Option<(UvTransform, Place)>, skinned: bool,
    ) -> Value {
        let mut map: HashMap<u32, u32> = HashMap::new();
        let mut verts: Vec<&Vertex> = Vec::new();
        let idx: Vec<u32> = indices
            .iter()
            .map(|&i| {
                *map.entry(i).or_insert_with(|| {
                    verts.push(&self.vertices[i as usize]);
                    verts.len() as u32 - 1
                })
            })
            .collect();
        let flat = |f: &dyn Fn(&Vertex) -> Vec<f32>| verts.iter().flat_map(|v| f(v)).collect::<Vec<f32>>();
        let place = |v: &Vertex| {
            let [a, b] = v.uv;
            match &uv {
                Some((t, k)) => vec![
                    (t.x[0] * a + t.x[1] * b + t.x[2]) * k[0].0 + k[0].1,
                    (t.y[0] * a + t.y[1] * b + t.y[2]) * k[1].0 + k[1].1,
                ],
                None => vec![a, b],
            }
        };
        let mut attributes = json!({
            "POSITION": w.accessor(&flat(&|v| v.pos.to_vec()), "VEC3", true, Some(34962)),
            "NORMAL": w.accessor(&flat(&|v| v.normal.to_vec()), "VEC3", false, Some(34962)),
            "TEXCOORD_0": w.accessor(&flat(&place), "VEC2", false, Some(34962)),
        });
        if verts.iter().any(|v| v.color != [1.0; 4]) {
            attributes["COLOR_0"] = json!(w.accessor(&flat(&|v| linear(v.color).to_vec()), "VEC4", false, Some(34962)));
        }
        if skinned {
            attributes["WEIGHTS_0"] = json!(w.accessor(&flat(&|v| v.weights.to_vec()), "VEC4", false, Some(34962)));
            let joints: Vec<u8> = verts.iter().flat_map(|v| v.joints).flat_map(|j| (j as u16).to_le_bytes()).collect();
            attributes["JOINTS_0"] = json!(w.raw(&joints, verts.len(), 5123, "VEC4", Some(34962)));
        }
        let bytes: Vec<u8> = idx.iter().flat_map(|i| i.to_le_bytes()).collect();
        json!({
            "attributes": attributes, "material": material,
            "indices": w.raw(&bytes, idx.len(), 5125, "SCALAR", Some(34963)),
        })
    }
}

// ------------------------------------------------------------- materials

fn linear(c: [f32; 4]) -> [f32; 4] {
    let f = |v: f32| if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    [f(c[0]), f(c[1]), f(c[2]), c[3]]
}

fn uv_distance(a: &UvTransform, b: &UvTransform) -> f32 {
    a.x.iter().chain(&a.y).zip(b.x.iter().chain(&b.y)).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
}

fn offset_scale(t: &UvTransform, [x, y]: Place) -> ([f32; 2], [f32; 2]) {
    ([t.x[2] * x.0 + x.1, t.y[2] * y.0 + y.1], [t.x[0] * x.0, t.y[1] * y.0])
}

/// Per axis: factor and offset from original to exported coordinates.
type Place = [(f32, f32); 2];

/// How a texture is rebuilt so that plain tiling or clamping suffices. Engines
/// like Godot cannot mirror and have one tiling switch for both axes.
#[derive(Hash, PartialEq, Eq, Clone, Copy)]
struct Tiling {
    mirror: [bool; 2],
    /// First tile and number of tiles covered by stretching the border.
    pad: [(i32, u32); 2],
    clamp: bool,
}

impl Tiling {
    fn new(wrap: [Wrap; 2], used: Option<[[f32; 2]; 2]>) -> Self {
        let mut t = Self { mirror: [false; 2], pad: [(0, 1); 2], clamp: wrap == [Wrap::Clamp; 2] };
        if t.clamp {
            return t;
        }
        let inside = |axis: usize| used.is_some_and(|u| u[axis][0] > -1e-3 && u[axis][1] < 1.0 + 1e-3);
        t.mirror = [0, 1].map(|i| wrap[i] == Wrap::Mirror && !inside(i));
        for i in 0..2 {
            if wrap[i] != Wrap::Clamp || inside(i) {
                continue;
            }
            if inside(1 - i) {
                t.clamp = true;
            } else if let Some(u) = used {
                let (lo, hi) = ((u[i][0] + 1e-3).floor(), (u[i][1] - 1e-3).ceil());
                if hi - lo <= 8.0 {
                    t.pad[i] = (lo as i32, (hi - lo).max(1.0) as u32);
                }
            }
        }
        t
    }

    fn place(&self) -> Place {
        [0, 1].map(|i| {
            let (first, n) = self.pad[i];
            let k = if self.mirror[i] { 0.5 } else { 1.0 / n as f32 };
            (k, -first as f32 * k)
        })
    }

    fn apply(&self, px: &[u8], w: u32, h: u32) -> (u32, u32, Vec<u8>) {
        let size = |i: usize, n: u32| n * if self.mirror[i] { 2 } else { self.pad[i].1 };
        let (nw, nh) = (size(0, w), size(1, h));
        if (nw, nh) == (w, h) {
            return (w, h, px.to_vec());
        }
        let source = |i: usize, p: u32, n: u32| {
            if self.mirror[i] {
                if p < n { p } else { 2 * n - 1 - p }
            } else {
                (p as i32 + self.pad[i].0 * n as i32).clamp(0, n as i32 - 1) as u32
            }
        };
        let mut out = Vec::with_capacity((nw * nh * 4) as usize);
        for y in 0..nh {
            for x in 0..nw {
                let at = ((source(1, y, h) * w + source(0, x, w)) * 4) as usize;
                out.extend_from_slice(&px[at..at + 4]);
            }
        }
        (nw, nh, out)
    }
}

fn material(
    textures: &[Texture], m: &Material, tex: Option<usize>, tiling: &Tiling, alpha_moves: bool, images: &mut Images,
) -> Value {
    let mut pbr = json!({"baseColorFactor": linear(m.color), "metallicFactor": 0.0, "roughnessFactor": 0.85});
    let texture = tex.and_then(|t| textures.get(t));
    // Many materials ask for blending although their texture is solid, which
    // would only cause sorting problems in an engine.
    let (mut soft, mut holes) = (false, false);
    if let (Some(t), true) = (texture, m.alpha != Alpha::Opaque) {
        for p in t.rgba.chunks_exact(4) {
            holes |= p[3] < 250;
            soft |= (6..250).contains(&p[3]);
        }
    }
    let mode = if alpha_moves || m.color[3] < 0.99 || (soft && m.alpha == Alpha::Blend) {
        "BLEND"
    } else if holes {
        "MASK"
    } else {
        "OPAQUE"
    };
    if let Some(t) = texture {
        pbr["baseColorTexture"] = json!({"index": images.texture(t, m, tiling, false)});
    }
    let mut v = json!({
        "name": m.name, "pbrMetallicRoughness": pbr, "alphaMode": mode, "doubleSided": m.cull == Cull::None,
    });
    if mode == "MASK" {
        v["alphaCutoff"] = json!(0.5);
    }
    if m.unlit {
        v["extensions"] = json!({"KHR_materials_unlit": {}});
    } else if let Some(n) = m.normal_map.and_then(|n| textures.get(n)) {
        v["normalTexture"] = json!({"index": images.texture(n, m, tiling, true)});
    }
    v
}

#[derive(Default)]
struct Images {
    /// Name, size and pixels
    images: Vec<(String, u32, u32, Vec<u8>)>,
    /// Images with three bytes per pixel, stored as JPEG because of their size
    large: Vec<usize>,
    samplers: Vec<Value>,
    textures: Vec<Value>,
    known: HashMap<u64, usize>,
}

impl Images {
    fn texture(&mut self, t: &Texture, m: &Material, tiling: &Tiling, normal: bool) -> usize {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        (&t.rgba, t.width, tiling, normal).hash(&mut h);
        let image = *self.known.entry(h.finish()).or_insert_with(|| {
            let mut px: Cow<[u8]> = Cow::Borrowed(&t.rgba);
            if normal {
                // The game stores X and Y only.
                px.to_mut().chunks_exact_mut(4).for_each(|p| {
                    let [x, y] = [p[0], p[1]].map(|v| v as f32 / 127.5 - 1.0);
                    p[2] = (((1.0 - x * x - y * y).max(0.0).sqrt() + 1.0) * 127.5) as u8;
                    p[3] = 255;
                });
            }
            let (w, h, px) = tiling.apply(&px, t.width, t.height);
            self.images.push((t.name.clone(), w, h, px));
            self.images.len() - 1
        });
        let wrap = if tiling.clamp { 33071 } else { 10497 };
        let (mag, min) = if m.pixelated { (9728, 9984) } else { (9729, 9987) };
        let sampler = json!({"wrapS": wrap, "wrapT": wrap, "magFilter": mag, "minFilter": min});
        let sampler = position(&mut self.samplers, sampler);
        position(&mut self.textures, json!({"sampler": sampler, "source": image}))
    }

    /// Texture of a terrain tile from RGB pixels
    fn ground(&mut self, rgb: Vec<u8>, size: u32) -> usize {
        self.large.push(self.images.len());
        self.images.push(("Gelaende".into(), size, size, rgb));
        let sampler = json!({"wrapS": 33071, "wrapT": 33071, "magFilter": 9729, "minFilter": 9987});
        let sampler = position(&mut self.samplers, sampler);
        position(&mut self.textures, json!({"sampler": sampler, "source": self.images.len() - 1}))
    }

    fn write(self, w: &mut Writer, root: &mut Value) -> Result<()> {
        if self.images.is_empty() {
            return Ok(());
        }
        let encoded: Vec<Result<Vec<u8>>> = self
            .images
            .par_iter()
            .enumerate()
            .map(|(i, (_, w, h, px))| {
                let mut out = std::io::Cursor::new(Vec::new());
                if self.large.contains(&i) {
                    let jpeg = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90);
                    image::ImageEncoder::write_image(jpeg, px, *w, *h, image::ExtendedColorType::Rgb8)?;
                    return Ok(out.into_inner());
                }
                let opaque = px.chunks_exact(4).all(|p| p[3] == 255);
                if opaque {
                    let rgb: Vec<u8> = px.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
                    image::RgbImage::from_raw(*w, *h, rgb)
                        .context("image size")?
                        .write_to(&mut out, image::ImageFormat::Png)?;
                } else {
                    image::RgbaImage::from_raw(*w, *h, px.clone())
                        .context("image size")?
                        .write_to(&mut out, image::ImageFormat::Png)?;
                }
                Ok(out.into_inner())
            })
            .collect();
        let mut images = Vec::new();
        for (i, ((name, ..), data)) in self.images.iter().zip(encoded).enumerate() {
            let view = w.view(&data?, None);
            let kind = if self.large.contains(&i) { "image/jpeg" } else { "image/png" };
            images.push(json!({"name": name, "mimeType": kind, "bufferView": view}));
        }
        root["images"] = json!(images);
        root["samplers"] = json!(self.samplers);
        root["textures"] = json!(self.textures);
        Ok(())
    }
}

fn position(list: &mut Vec<Value>, v: Value) -> usize {
    list.iter().position(|x| *x == v).unwrap_or_else(|| {
        list.push(v);
        list.len() - 1
    })
}

// ------------------------------------------------------------ animations

/// Keeps only the frames needed to reproduce the curve by interpolation.
/// At a `jump` both neighbouring values are kept with hardly any time between.
fn reduce<T: Copy>(
    v: &[T], mix: impl Fn(T, T, f32) -> T, near: impl Fn(T, T) -> bool, jump: impl Fn(T, T) -> bool,
) -> Vec<(f32, T)> {
    let mut out = Vec::new();
    let Some(&first) = v.first() else { return out };
    if v.iter().all(|&x| near(first, x)) {
        return vec![(0.0, first)];
    }
    out.push((0.0, first));
    let mut a = 0;
    while a + 1 < v.len() {
        if jump(v[a], v[a + 1]) {
            out.push((a as f32 + 0.98, v[a]));
            out.push((a as f32 + 1.0, v[a + 1]));
            a += 1;
            continue;
        }
        let mut b = a + 1;
        while b + 1 < v.len() && !jump(v[b], v[b + 1]) {
            let fits = (a + 1..=b).all(|k| near(mix(v[a], v[b + 1], (k - a) as f32 / (b + 1 - a) as f32), v[k]));
            if !fits {
                break;
            }
            b += 1;
        }
        out.push((b as f32, v[b]));
        a = b;
    }
    out
}

struct Animation {
    fps: f32,
    channels: Vec<Value>,
    samplers: Vec<Value>,
}

impl Animation {
    fn new(fps: f32) -> Self {
        Self { fps, channels: Vec::new(), samplers: Vec::new() }
    }

    fn times<T>(&self, w: &mut Writer, keys: &[(f32, T)]) -> usize {
        let t: Vec<f32> = keys.iter().map(|k| k.0 / self.fps).collect();
        w.shared(&t, "SCALAR", true)
    }

    fn push(&mut self, input: usize, output: usize, mode: &str, target: Value) {
        self.samplers.push(json!({"input": input, "output": output, "interpolation": mode}));
        self.channels.push(json!({"sampler": self.samplers.len() - 1, "target": target}));
    }

    fn node<T: Copy>(
        &mut self, w: &mut Writer, node: usize, path: &str, keys: &[(f32, T)], f: impl Fn(T) -> Vec<f32>,
    ) {
        let values: Vec<f32> = keys.iter().flat_map(|k| f(k.1)).collect();
        let (input, output) = (self.times(w, keys), w.shared(&values, "VEC3", false));
        self.push(input, output, "LINEAR", json!({"node": node, "path": path}));
    }

    fn rotation(&mut self, w: &mut Writer, node: usize, keys: &[(f32, Quat)]) {
        let bytes: Vec<u8> = keys
            .iter()
            .flat_map(|k| k.1.to_array())
            .flat_map(|v| ((v * 32767.0).round() as i16).to_le_bytes())
            .collect();
        let (input, output) = (self.times(w, keys), w.shared_bytes(&bytes, keys.len(), 5122, "VEC4", None));
        self.push(input, output, "LINEAR", json!({"node": node, "path": "rotation"}));
    }

    fn pointer<const N: usize>(&mut self, w: &mut Writer, to: &str, keys: &[(f32, [f32; N])], kind: &'static str) {
        let values: Vec<f32> = keys.iter().flat_map(|k| k.1).collect();
        let (input, output) = (self.times(w, keys), w.shared(&values, kind, false));
        let target = json!({"path": "pointer", "extensions": {"KHR_animation_pointer": {"pointer": to}}});
        self.push(input, output, "LINEAR", target);
    }
}

fn mix<const N: usize>(a: [f32; N], b: [f32; N], t: f32) -> [f32; N] {
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
}

fn far<const N: usize>(a: [f32; N], b: [f32; N]) -> f32 {
    a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
}

/// A triangle without area that only refers to a material.
fn point(w: &mut Writer, material: usize) -> Value {
    json!({
        "attributes": {
            "POSITION": w.accessor(&[0.0; 9], "VEC3", true, Some(34962)),
            "NORMAL": w.accessor(&[0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0], "VEC3", false, Some(34962)),
            "TEXCOORD_0": w.accessor(&[0.0; 6], "VEC2", false, Some(34962)),
        },
        "material": material,
    })
}

// ---------------------------------------------------------------- output

#[derive(Default)]
struct Writer {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    /// Animation data lives in one view; identical curves are stored once.
    curves: Vec<u8>,
    known: HashMap<(u32, &'static str, Vec<u8>), usize>,
}

/// Marks accessors whose view index is only known at the end.
const CURVES: &str = "curves";

impl Writer {
    fn view(&mut self, data: &[u8], target: Option<u32>) -> usize {
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        let mut v = json!({"buffer": 0, "byteOffset": self.bin.len(), "byteLength": data.len()});
        if let Some(t) = target {
            v["target"] = json!(t);
        }
        self.bin.extend_from_slice(data);
        self.views.push(v);
        self.views.len() - 1
    }

    fn raw(&mut self, data: &[u8], count: usize, component: u32, kind: &str, target: Option<u32>) -> usize {
        let view = self.view(data, target);
        self.accessors.push(json!({"bufferView": view, "componentType": component, "count": count, "type": kind}));
        self.accessors.len() - 1
    }

    fn accessor(&mut self, data: &[f32], kind: &str, bounds: bool, target: Option<u32>) -> usize {
        let n = components(kind);
        let i = self.raw(bytemuck::cast_slice(data), data.len() / n, 5126, kind, target);
        if bounds {
            self.set_bounds(i, data, n);
        }
        i
    }

    fn set_bounds(&mut self, i: usize, data: &[f32], n: usize) {
        let edge = |f: fn(f32, f32) -> f32| -> Vec<f32> {
            (0..n).map(|c| data.iter().skip(c).step_by(n).copied().reduce(f).unwrap_or(0.0)).collect()
        };
        self.accessors[i]["min"] = json!(edge(f32::min));
        self.accessors[i]["max"] = json!(edge(f32::max));
    }

    fn shared(&mut self, data: &[f32], kind: &'static str, bounds: bool) -> usize {
        let n = components(kind);
        self.shared_bytes(bytemuck::cast_slice(data), data.len() / n, 5126, kind, bounds.then_some(data))
    }

    fn shared_bytes(
        &mut self, data: &[u8], count: usize, component: u32, kind: &'static str, bounds: Option<&[f32]>,
    ) -> usize {
        // Bounds make time inputs differ from equal-looking outputs.
        let key = (component * 2 + bounds.is_some() as u32, kind, data.to_vec());
        if let Some(&i) = self.known.get(&key) {
            return i;
        }
        self.curves.resize(self.curves.len().next_multiple_of(4), 0);
        let mut a = json!({
            "bufferView": CURVES, "byteOffset": self.curves.len(), "componentType": component, "count": count, "type": kind,
        });
        if component == 5122 {
            a["normalized"] = json!(true);
        }
        self.curves.extend_from_slice(data);
        self.accessors.push(a);
        let i = self.accessors.len() - 1;
        if let Some(b) = bounds {
            self.set_bounds(i, b, 1);
        }
        self.known.insert(key, i);
        i
    }

    fn finish(mut self, mut root: Value) -> Vec<u8> {
        if !self.curves.is_empty() {
            let curves = std::mem::take(&mut self.curves);
            let view = self.view(&curves, None);
            for a in self.accessors.iter_mut().filter(|a| a["bufferView"] == CURVES) {
                a["bufferView"] = json!(view);
            }
        }
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        root["buffers"] = json!([{"byteLength": self.bin.len()}]);
        root["bufferViews"] = json!(self.views);
        root["accessors"] = json!(self.accessors);
        let mut text = root.to_string().into_bytes();
        text.resize(text.len().next_multiple_of(4), b' ');
        let total = 12 + 8 + text.len() + 8 + self.bin.len();
        let mut out = Vec::with_capacity(total);
        out.extend(b"glTF");
        for v in [2, total as u32, text.len() as u32] {
            out.extend(v.to_le_bytes());
        }
        out.extend(b"JSON");
        out.extend(text);
        out.extend((self.bin.len() as u32).to_le_bytes());
        out.extend(b"BIN\0");
        out.extend(self.bin);
        out
    }
}

fn components(kind: &str) -> usize {
    match kind {
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        "MAT4" => 16,
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// One bone moves up and blinks a mirrored texture.
    struct Lift;
    impl Clip for Lift {
        fn frames(&self) -> f32 {
            31.0
        }
        fn fps(&self) -> f32 {
            30.0
        }
        fn apply(&self, _: &Model, frame: f32, pose: &mut Pose) {
            pose.joints[1].trans.y = 1.0 + frame / 30.0;
            pose.joints[0].scale = Vec3::splat(2.0);
            pose.mesh_visible[0] = frame < 10.0;
            pose.uv[0].x[2] = if frame < 15.0 { 0.0 } else { 0.5 };
        }
        fn matches(&self, _: &Model) -> usize {
            1
        }
    }

    fn model() -> LoadedModel {
        let vertex = |x: f32, y: f32| Vertex { pos: [x, y, 0.0], uv: [x * 2.0, y], joints: [1, 0, 0, 0], ..Default::default() };
        let rest = vec![Joint::default(), Joint { trans: Vec3::Y, ..Default::default() }];
        let parents = vec![None, Some(0)];
        let mut rig = TreeRig { parents, scale_compensate: vec![false, true], skin: Vec::new() };
        rig.skin = rig.world(&rest).iter().enumerate().map(|(i, m)| (i, m.inverse())).collect();
        let texture = Texture { name: "t".into(), width: 1, height: 1, rgba: vec![9, 9, 9, 255], format: String::new() };
        let model = Model {
            name: "m".into(),
            vertices: vec![vertex(0.0, 1.0), vertex(1.0, 1.0), vertex(0.0, 2.0)],
            indices: vec![0, 1, 2],
            meshes: vec![Mesh { name: "a".into(), material: 0, indices: 0..3 }],
            materials: vec![Material { texture: Some(0), wrap: [Wrap::Mirror, Wrap::Clamp], ..Default::default() }],
            textures: vec![texture],
            joint_names: vec!["root".into(), "arm".into()],
            rest,
            rig: Rig::Tree(rig),
        };
        let clips = vec![NamedClip { name: "lift".into(), kind: "k", clip: Arc::new(Lift) }];
        LoadedModel { model, clips, variants: Vec::new() }
    }

    #[test]
    fn output_is_valid_gltf() {
        let out = glb(&model(), "M", 1.0).unwrap();
        // Parsing also validates indices, types and required bounds. The
        // crate predates animation pointers, so check those by hand.
        let length = u32::from_le_bytes(out.glb[12..16].try_into().unwrap()) as usize;
        let mut json: Value = serde_json::from_slice(&out.glb[20..20 + length]).unwrap();
        let channels = json["animations"][0]["channels"].as_array().unwrap().clone();
        let (pointers, plain): (Vec<_>, Vec<_>) = channels.into_iter().partition(|c| c["target"]["path"] == "pointer");
        assert_eq!(pointers.len(), 3, "offset, scale and color");
        json["animations"][0]["channels"] = json!(plain);
        let parsed = gltf::Gltf::from_slice(json.to_string().as_bytes());
        // Without the binary part the buffer is reported missing, nothing else.
        match parsed {
            Ok(_) => {}
            Err(gltf::Error::Validation(e)) => panic!("{e:?}"),
            Err(e) => assert!(format!("{e:?}").contains("Blob"), "{e:?}"),
        }
    }

    #[test]
    fn split_joints_reproduce_scale_compensation() {
        let data = model();
        let clips = sample(&data);
        let rest = data.model.rest_pose();
        let rig = ExportRig::new(&data.model, &rest, &clips, 1.0);
        assert!(rig.split[0].is_some());
        let Rig::Tree(tree) = &data.model.rig else { unreachable!() };
        for pose in &clips[0].poses {
            let (a, b) = (tree.world(&pose.joints), rig.world(pose));
            assert!((0..2).all(|j| a[j].abs_diff_eq(b[rig.target(j)], 1e-5)));
        }
    }

    #[test]
    fn curves_shrink_but_keep_jumps() {
        let line: Vec<f32> = (0..50).map(|i| i as f32).collect();
        let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        assert_eq!(reduce(&line, lerp, near, |_, _| false), [(0.0, 0.0), (49.0, 49.0)]);
        let step = [0.0, 0.0, 1.0, 1.0];
        assert_eq!(reduce(&step, lerp, near, |a, b| (a - b).abs() > 0.5), [
            (0.0, 0.0), (1.0, 0.0), (1.98, 0.0), (2.0, 1.0), (3.0, 1.0)
        ]);
    }

    #[test]
    fn mixed_tiling_stretches_the_border() {
        let t = Tiling::new([Wrap::Repeat, Wrap::Clamp], Some([[0.0, 3.0], [-0.5, 1.5]]));
        assert_eq!(t.pad[1], (-1, 3));
        let (w, h, px) = t.apply(&[1, 1, 1, 1, 2, 2, 2, 2], 1, 2);
        assert_eq!((w, h), (1, 6));
        assert_eq!(px.iter().step_by(4).copied().collect::<Vec<_>>(), [1, 1, 1, 2, 2, 2]);
    }
}
