//! Builds models from the objects of a prefab.

use super::anim::{self, Effect, Extras, Follower, UnityClip, UvPart, checksum};
use super::files::{At, Files};
use super::material::{self, Paint, Planned};
use super::mesh::{self, Geometry, mirror, mirror_rotation};
use super::serialized::class;
use super::value::Value;
use crate::scene::*;
use anyhow::{Result, ensure};
use glam::{Mat3, Mat4, Quat, Vec3};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

/// Larger scenes only come from damaged files.
const MOST_OBJECTS: usize = 200_000;

struct Node {
    name: String,
    parent: Option<usize>,
    joint: Joint,
    shown: bool,
    parts: Vec<At>,
}

/// Mesh, materials and bones of an object that can be seen
struct Drawn {
    node: usize,
    at: At,
    mesh: At,
    materials: Vec<Option<At>>,
    bones: Vec<Option<At>>,
}

pub struct Built {
    pub model: Model,
    pub clips: Vec<NamedClip>,
    /// Number of colorings, for characters
    pub colorings: usize,
}

struct Scene {
    nodes: Vec<Node>,
    transforms: HashMap<At, usize>,
    behaviours: Vec<(usize, At, Value)>,
}

impl Scene {
    fn read(files: &mut Files, root: At) -> Result<Self> {
        let mut out = Self { nodes: Vec::new(), transforms: HashMap::new(), behaviours: Vec::new() };
        let mut stack = vec![(root, None)];
        while let Some((object, parent)) = stack.pop() {
            ensure!(out.nodes.len() < MOST_OBJECTS, "too many objects");
            let v = files.read(object)?;
            let index = out.nodes.len();
            let above = parent.is_none_or(|p: usize| out.nodes[p].shown);
            let mut node = Node {
                name: v.get("m_Name").text().to_owned(),
                parent,
                joint: Joint::default(),
                // The topmost object is only switched off until it is used.
                shown: above && (parent.is_none() || v.get("m_IsActive").flag()),
                parts: Vec::new(),
            };
            for c in v.get("m_Component").list() {
                let Some(at) = files.follow(object.file, c.get("component")) else { continue };
                match files.class(at) {
                    class::TRANSFORM | class::RECT => {
                        let t = files.read(at)?;
                        let q = Quat::from_array(t.get("m_LocalRotation").vector());
                        node.joint = Joint {
                            scale: Vec3::from(t.get("m_LocalScale").vector::<3>()),
                            rot: Mat3::from_quat(mirror_rotation(q.normalize())),
                            trans: mirror(Vec3::from(t.get("m_LocalPosition").vector::<3>())),
                        };
                        out.transforms.insert(at, index);
                        let children: Vec<At> = t.get("m_Children").list().iter().filter_map(|c| files.follow(at.file, c)).collect();
                        for child in children.into_iter().rev() {
                            let owner = files.read(child)?;
                            if let Some(o) = files.follow(child.file, owner.get("m_GameObject")) {
                                stack.push((o, Some(index)));
                            }
                        }
                    }
                    class::BEHAVIOUR => {
                        if let Ok(v) = files.read(at) {
                            out.behaviours.push((index, at, v));
                        }
                    }
                    _ => node.parts.push(at),
                }
            }
            out.nodes.push(node);
        }
        Ok(out)
    }

    fn below(&self, node: usize, top: usize) -> bool {
        std::iter::successors(Some(node), |n| self.nodes[*n].parent).any(|n| n == top)
    }

    /// Path of an object below another one, as clips name it
    fn path(&self, node: usize, top: usize) -> String {
        let up = std::iter::successors(Some(node), |n| self.nodes[*n].parent).take_while(|n| *n != top);
        let mut names: Vec<&str> = up.map(|n| self.nodes[n].name.as_str()).collect();
        names.reverse();
        names.join("/")
    }

    fn drawn(&self, files: &mut Files) -> Vec<Drawn> {
        let mut out = Vec::new();
        for (node, n) in self.nodes.iter().enumerate().filter(|(_, n)| n.shown) {
            let mut filter = None;
            let mut renderer = None;
            for at in &n.parts {
                match files.class(*at) {
                    class::MESH_FILTER => filter = files.read(*at).ok().and_then(|v| files.follow(at.file, v.get("m_Mesh"))),
                    class::MESH_RENDERER | class::SKINNED_RENDERER => renderer = Some(*at),
                    _ => {}
                }
            }
            let Some((at, v)) = renderer.and_then(|r| Some((r, files.read(r).ok()?))) else { continue };
            let Some(mesh) = files.follow(at.file, v.get("m_Mesh")).or(filter) else { continue };
            if !v.get("m_Enabled").flag() {
                continue;
            }
            let mut all = |name: &str| v.get(name).list().iter().map(|p| files.follow(at.file, p)).collect();
            out.push(Drawn { node, at, mesh, materials: all("m_Materials"), bones: all("m_Bones") });
        }
        out
    }

    /// Clips by the object they start from
    fn clips(&self, files: &mut Files) -> Vec<(usize, Vec<At>)> {
        let mut out: BTreeMap<usize, Vec<At>> = BTreeMap::new();
        for (node, at, v) in &self.behaviours {
            let mut list = Vec::new();
            pointers(v, "_clips", &mut |p| list.extend(files.follow(at.file, p)));
            if !list.is_empty() {
                out.entry(*node).or_default().extend(list);
            }
        }
        for (node, n) in self.nodes.iter().enumerate() {
            for at in &n.parts {
                if files.class(*at) == class::ANIMATOR
                    && let Ok(v) = files.read(*at)
                    && let Some(c) = files.follow(at.file, v.get("m_Controller"))
                {
                    out.entry(node).or_default().extend(controlled(files, c));
                }
            }
        }
        for list in out.values_mut() {
            let mut seen = HashSet::new();
            list.retain(|c| files.class(*c) == class::CLIP && seen.insert(*c));
        }
        out.into_iter().filter(|(_, l)| !l.is_empty()).collect()
    }
}

/// Clips that belong to the topmost object of a prefab
pub fn clips(files: &mut Files, root: At) -> Vec<At> {
    let list = Scene::read(files, root).map(|s| s.clips(files)).unwrap_or_default();
    list.into_iter().find(|c| c.0 == 0).map(|c| c.1).unwrap_or_default()
}

/// Calls `found` for every reference in the lists with a name.
fn pointers(v: &Value, name: &str, found: &mut impl FnMut(&Value)) {
    match v {
        Value::Struct(fields) => {
            for (key, v) in fields {
                if &**key == name { v.list().iter().for_each(&mut *found) } else { pointers(v, name, found) }
            }
        }
        Value::List(list) => list.iter().for_each(|v| pointers(v, name, found)),
        _ => {}
    }
}

/// Clips of an animator, also of one that replaces those of another
fn controlled(files: &mut Files, at: At) -> Vec<At> {
    let Ok(v) = files.read(at) else { return Vec::new() };
    let list = v.get("m_AnimationClips").list().iter();
    let mut out: Vec<At> = list.filter_map(|c| files.follow(at.file, c)).collect();
    for c in v.get("m_Clips").list() {
        out.extend(files.follow(at.file, c.get("m_OverrideClip")).or_else(|| files.follow(at.file, c.get("m_OriginalClip"))));
    }
    out
}

/// Colors of a character by renderer and material
type Dyes = HashMap<(At, usize), Vec<(usize, [f32; 3])>>;

impl Scene {
    /// Number of colorings and the colors of one of them
    fn dyes(&self, files: &mut Files, coloring: usize) -> (usize, Dyes) {
        let mut out = Dyes::new();
        let Some((_, at, v)) = self.behaviours.iter().find(|b| b.2.has("ColorIndex")) else { return (0, out) };
        let count = (0..4).take_while(|i| !v.get(&format!("Property{i:02}")).list().is_empty()).count();
        for part in v.get(&format!("Property{coloring:02}")).list() {
            let Some(renderer) = files.follow(at.file, part.get("renderer")) else { continue };
            for c in part.get("colors").list() {
                let entry = out.entry((renderer, c.get("materialIndex").size())).or_default();
                entry.push((c.get("channel").size(), c.get("color").vector()));
            }
        }
        (count, out)
    }
}

/// Which joints the model keeps and where the objects without one are
struct Joints {
    /// Joint of an object or of the next one above that has one
    of: Vec<usize>,
    /// Position of the object in that joint
    within: Vec<Mat4>,
    kept: Vec<usize>,
}

impl Joints {
    fn new(scene: &Scene, wanted: &HashSet<usize>) -> Self {
        let mut keep = vec![false; scene.nodes.len()];
        for n in wanted.iter().copied().chain([0]) {
            let mut at = Some(n);
            while let Some(n) = at.filter(|n| !keep[*n]) {
                keep[n] = true;
                at = scene.nodes[n].parent;
            }
        }
        let mut out = Self { of: Vec::new(), within: Vec::new(), kept: Vec::new() };
        for (i, n) in scene.nodes.iter().enumerate() {
            // Objects come after the one they belong to.
            let (joint, within) = match n.parent {
                Some(p) if !keep[i] => (out.of[p], out.within[p] * n.joint.matrix()),
                _ => {
                    out.kept.push(i);
                    (out.kept.len() - 1, Mat4::IDENTITY)
                }
            };
            out.of.push(joint);
            out.within.push(within);
        }
        out
    }
}

/// Loads a prefab. `more` are clips of other files for the same object.
pub fn load(files: &mut Files, root: At, name: &str, coloring: usize, more: &[At]) -> Result<Built> {
    let scene = Scene::read(files, root)?;
    let drawn = scene.drawn(files);
    let mut clips = scene.clips(files);
    if !more.is_empty() {
        match clips.iter_mut().find(|c| c.0 == 0) {
            Some((_, list)) => list.extend(more.iter().filter(|m| !list.contains(m)).copied().collect::<Vec<_>>()),
            None => clips.push((0, more.to_vec())),
        }
    }
    let mut wanted: HashSet<usize> = drawn.iter().flat_map(|d| &d.bones).flatten().filter_map(|b| scene.transforms.get(b)).copied().collect();
    for (top, _) in &clips {
        wanted.extend((*top..scene.nodes.len()).filter(|n| scene.below(*n, *top)));
    }
    let joints = Joints::new(&scene, &wanted);
    let (colorings, dyes) = scene.dyes(files, coloring);

    let mut meshes: Vec<At> = drawn.iter().map(|d| d.mesh).collect();
    meshes.sort();
    meshes.dedup();
    let geometry: HashMap<At, Geometry> = meshes.par_iter().filter_map(|m| Some((*m, mesh::load(files, *m).ok()?))).collect();

    let mut out = Assembly::default();
    for d in &drawn {
        let Some(g) = geometry.get(&d.mesh) else { continue };
        out.add(files, &scene, &joints, d, g, &dyes);
    }
    let extras = Arc::new(out.extras(files, &scene, &joints));
    let (materials, textures) = material::finish(files, out.plans);
    let of = |n: &usize| &scene.nodes[*n];
    let rig = TreeRig {
        parents: joints.kept.iter().map(|n| of(n).parent.map(|p| joints.of[p])).collect(),
        scale_compensate: vec![false; joints.kept.len()],
        skin: out.skin,
    };
    let mut model = Model {
        name: name.to_owned(),
        vertices: out.vertices,
        indices: out.indices,
        meshes: out.meshes,
        materials,
        textures,
        joint_names: joints.kept.iter().map(|n| of(n).name.clone()).collect(),
        rest: joints.kept.iter().map(|n| of(n).joint).collect(),
        rig: Rig::Tree(rig),
    };
    rest_at_origin(&mut model);
    let mut bound = Vec::new();
    for (top, list) in clips {
        let below = (0..joints.kept.len()).filter(|j| scene.below(joints.kept[*j], top));
        let paths: HashMap<u32, usize> = below.map(|j| (checksum(&scene.path(joints.kept[j], top)), j)).collect();
        let raw: Vec<_> = list.par_iter().filter_map(|c| anim::parse(&files.read(*c).ok()?).ok()).collect();
        for raw in raw {
            let label = if top == 0 { raw.name.clone() } else { format!("{} · {}", scene.nodes[top].name, raw.name) };
            let clip = UnityClip::new(Arc::new(raw), &paths, extras.clone());
            if !clip.is_empty() {
                bound.push(NamedClip { name: label, kind: "Skelett", clip: Arc::new(clip) });
            }
        }
    }
    bound.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(Built { model, clips: bound, colorings })
}

/// Prefabs keep the place where somebody left them in the editor.
fn rest_at_origin(model: &mut Model) {
    if let Some(root) = model.rest.first_mut() {
        root.trans = Vec3::ZERO;
    }
}

/// The growing geometry of a model
#[derive(Default)]
struct Assembly {
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
    meshes: Vec<Mesh>,
    skin: Vec<(usize, Mat4)>,
    /// Skin slots of joints that carry rigid parts
    rigid: HashMap<usize, u32>,
    plans: Vec<Planned>,
    /// First and number of the plans for a material with certain colors
    known: HashMap<(Option<At>, String), Range<usize>>,
    /// Meshes and first plan of every material of a renderer
    renderers: HashMap<At, (Range<usize>, Vec<usize>)>,
}

impl Assembly {
    fn material(&mut self, files: &mut Files, at: Option<At>, dyes: &[(usize, [f32; 3])]) -> Range<usize> {
        let key = (at, format!("{dyes:?}"));
        if let Some(known) = self.known.get(&key) {
            return known.clone();
        }
        let first = self.plans.len();
        match at.and_then(|at| Paint::read(files, at).ok()) {
            Some(paint) => self.plans.extend(paint.plan(dyes)),
            None => self.plans.push(Planned { material: Material::default(), color: None, normals: None, uv: ([1.0; 2], [0.0; 2]) }),
        }
        self.known.insert(key, first..self.plans.len());
        first..self.plans.len()
    }

    fn add(&mut self, files: &mut Files, scene: &Scene, joints: &Joints, d: &Drawn, g: &Geometry, dyes: &Dyes) {
        let skinned = !g.bones.is_empty() && !d.bones.is_empty() && !g.binds.is_empty();
        let (slot, place) = if skinned {
            let first = self.skin.len() as u32;
            let bone = |i: usize| d.bones.get(i).copied().flatten().and_then(|b| scene.transforms.get(&b)).copied();
            for (i, bind) in g.binds.iter().enumerate() {
                let node = bone(i).unwrap_or(d.node);
                self.skin.push((joints.of[node], joints.within[node] * *bind));
            }
            (first, Mat4::IDENTITY)
        } else {
            let joint = joints.of[d.node];
            let skin = &mut self.skin;
            let slot = *self.rigid.entry(joint).or_insert_with(|| {
                skin.push((joint, Mat4::IDENTITY));
                skin.len() as u32 - 1
            });
            (slot, joints.within[d.node])
        };
        let first = self.vertices.len() as u32;
        let turn = Mat3::from_mat4(place).inverse().transpose();
        for (i, p) in g.positions.iter().enumerate() {
            let (joints, weights) = match g.bones.get(i).filter(|_| skinned) {
                Some((bones, weights)) => (bones.map(|b| slot + b.min(g.binds.len() as u32 - 1)), *weights),
                None => ([slot, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]),
            };
            let normal = g.normals.get(i).copied().unwrap_or(Vec3::Y);
            self.vertices.push(Vertex {
                pos: place.transform_point3(*p).into(),
                normal: (turn * normal).normalize_or(Vec3::Y).into(),
                uv: g.uvs[0].get(i).copied().unwrap_or_default(),
                color: [1.0; 4],
                joints,
                weights,
            });
        }
        // Parts scaled by a negative number are inside out.
        let mirrored = place.determinant() < 0.0;
        let begin = self.meshes.len();
        let mut firsts = Vec::new();
        for (i, part) in g.parts.iter().enumerate() {
            let at = d.materials.get(i).copied().flatten();
            let none = Vec::new();
            let plans = self.material(files, at, dyes.get(&(d.at, i)).unwrap_or(&none));
            firsts.push(plans.start);
            for plan in plans {
                let start = self.indices.len() as u32;
                self.indices.extend(part.iter().map(|k| first + k));
                if mirrored {
                    self.indices[start as usize..].as_chunks_mut::<3>().0.iter_mut().for_each(|t| t.swap(1, 2));
                }
                self.meshes.push(Mesh { name: scene.nodes[d.node].name.clone(), material: plan, indices: start..self.indices.len() as u32 });
            }
        }
        self.renderers.insert(d.at, (begin..self.meshes.len(), firsts));
    }

    /// Parts that follow joints or curves
    fn extras(&self, files: &mut Files, scene: &Scene, joints: &Joints) -> Extras {
        let mut out = Extras { uv: self.plans.iter().map(|p| p.uv).collect(), ..Default::default() };
        let _ = (files, scene, joints, UvPart::Move, |f: Follower| f, |e: Effect| e);
        out.followers.clear();
        out
    }
}
