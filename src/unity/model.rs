//! Builds models from the objects of a prefab.

use super::anim::{self, Effect, Extras, Follower, UnityClip, checksum};
use super::files::{At, Files};
use super::ground::{Corner, Ground, Pictures, shade};
use super::material::{self, Cover, Flame, Paint, Planned};
use super::mesh::{self, Geometry, mirror, mirror_rotation};
use super::serialized::class;
use super::texture;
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
    /// By its own switch, and together with all those above it
    active: bool,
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
    /// Objects and their places in space; references point to both
    numbers: HashMap<At, usize>,
    behaviours: Vec<(usize, At, Value)>,
}

impl Scene {
    fn read(files: &mut Files, root: At) -> Result<Self> {
        let mut out = Self { nodes: Vec::new(), numbers: HashMap::new(), behaviours: Vec::new() };
        let mut stack = vec![(root, None)];
        while let Some((object, parent)) = stack.pop() {
            ensure!(out.nodes.len() < MOST_OBJECTS, "too many objects");
            let v = files.read(object)?;
            let index = out.nodes.len();
            let above = parent.is_none_or(|p: usize| out.nodes[p].shown);
            out.numbers.insert(object, index);
            let mut node = Node {
                name: v.get("m_Name").text().to_owned(),
                parent,
                joint: Joint::default(),
                // The topmost object is only switched off until it is used.
                active: parent.is_none() || v.get("m_IsActive").flag(),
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
                        out.numbers.insert(at, index);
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
                    class::MESH_FILTER => filter = files.read(*at).ok().and_then(|v| files.follow(at.file, v.get("m_Mesh")).or_else(|| mesh::own(v.get("m_Mesh")))),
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
            let (materials, bones): (Vec<Option<At>>, _) = (all("m_Materials"), all("m_Bones"));
            if mesh::is_own(mesh) && materials.iter().flatten().any(|m| Paint::read(files, *m).is_ok_and(|p| p.is_helper())) {
                continue;
            }
            out.push(Drawn { node, at, mesh, materials, bones });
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
        out.retain(|_, l| !l.is_empty());
        self.stray(files, &mut out);
        out.into_iter().collect()
    }

    /// The game starts some clips by itself, such as the ones of ships and
    /// doors. They belong to animated objects that have what the clip moves.
    fn stray(&self, files: &Files, known: &mut BTreeMap<usize, Vec<At>>) {
        let Some(file) = self.numbers.keys().next().map(|k| k.file) else { return };
        let used: HashSet<At> = known.values().flatten().copied().collect();
        let Ok(content) = files.content(file) else { return };
        let list = content.of_class(class::CLIP).map(|o| At { file, id: o.id }).filter(|c| !used.contains(c));
        let list: Vec<(At, Vec<u32>)> = list.filter_map(|c| Some((c, anim::parse(&files.read(c).ok()?).ok()?.paths()))).collect();
        if list.is_empty() {
            return;
        }
        let fits = |own: &[u32], paths: &HashSet<u32>| own.iter().filter(|p| paths.contains(p)).count() * 2 > own.len();
        let animated = |n: &&Node| n.parts.iter().any(|p| files.class(*p) == class::ANIMATOR);
        let mut tops: Vec<usize> = (0..self.nodes.len()).filter(|n| animated(&&self.nodes[*n]) && !known.contains_key(n)).collect();
        if tops.is_empty() && !known.contains_key(&0) {
            tops.push(0);
        }
        for top in tops {
            // Objects follow the one they belong to.
            let below = (top..self.nodes.len()).take_while(|n| self.below(*n, top));
            let paths: HashSet<u32> = below.map(|n| checksum(&self.path(n, top))).collect();
            let fitting: Vec<At> = list.iter().filter(|(_, l)| fits(l, &paths)).map(|c| c.0).collect();
            if !fitting.is_empty() {
                known.insert(top, fitting);
            }
        }
    }
}

/// Names and objects directly below an object
pub fn children(files: &mut Files, object: At) -> Result<Vec<(String, At)>> {
    let v = files.read(object)?;
    let mut out = Vec::new();
    for c in v.get("m_Component").list() {
        let Some(at) = files.follow(object.file, c.get("component")).filter(|at| files.class(*at) == class::TRANSFORM) else { continue };
        for child in files.read(at)?.get("m_Children").list() {
            let Some(place) = files.follow(at.file, child) else { continue };
            let Some(owner) = files.follow(place.file, files.read(place)?.get("m_GameObject")) else { continue };
            out.push((files.read(owner)?.get("m_Name").text().to_owned(), owner));
        }
    }
    Ok(out)
}

/// Whether an object has a shape of its own
pub fn is_drawn(files: &mut Files, object: At) -> bool {
    let Ok(v) = files.read(object) else { return false };
    let mut parts = v.get("m_Component").list().iter().filter_map(|c| files.follow(object.file, c.get("component")));
    let list: Vec<At> = parts.by_ref().collect();
    list.into_iter().any(|at| [class::MESH_RENDERER, class::SKINNED_RENDERER].contains(&files.class(at)))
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
    /// Places of the kept joints in the whole model at rest
    world: Vec<Mat4>,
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
        let mut out = Self { of: Vec::new(), within: Vec::new(), world: Vec::new(), kept: Vec::new() };
        for (i, n) in scene.nodes.iter().enumerate() {
            // Objects come after the one they belong to.
            let (joint, within) = match n.parent {
                Some(p) if !keep[i] => (out.of[p], out.within[p] * n.joint.matrix()),
                _ => {
                    // The whole model starts at the origin.
                    let above = n.parent.map(|p| out.world[out.of[p]] * n.joint.matrix());
                    out.world.push(above.unwrap_or(Mat4::from_mat3(n.joint.rot * Mat3::from_diagonal(n.joint.scale))));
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
    let mut wanted: HashSet<usize> = drawn.iter().flat_map(|d| &d.bones).flatten().filter_map(|b| scene.numbers.get(b)).copied().collect();
    for (top, _) in &clips {
        wanted.extend((*top..scene.nodes.len()).filter(|n| scene.below(*n, *top)));
    }
    let joints = Joints::new(&scene, &wanted);
    let (colorings, dyes) = scene.dyes(files, coloring);

    let mut meshes: Vec<At> = drawn.iter().map(|d| d.mesh).collect();
    meshes.sort();
    meshes.dedup();
    let geometry: HashMap<At, Geometry> = meshes.par_iter().filter_map(|m| Some((*m, mesh::load(files, *m).ok()?))).collect();

    let used = drawn.iter().flat_map(|d| &d.materials).flatten();
    let flame = used.copied().collect::<HashSet<_>>().into_iter().find_map(|m| Paint::read(files, m).ok()?.flame());
    let mut out = Assembly { flame, ..Default::default() };
    for d in &drawn {
        let Some(g) = geometry.get(&d.mesh) else { continue };
        out.add(files, &scene, &joints, d, g, &dyes, false);
    }
    let mut extras = out.extras(files, &scene, &joints);
    let moving = extras.moving();
    out.plans.iter_mut().enumerate().for_each(|(i, p)| p.align(moving.contains(&i)));
    extras.uv = out.plans.iter().map(|p| p.uv).collect();
    let extras = Arc::new(extras);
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
    settle(&mut model, &extras);
    // Equal objects on a map move together.
    let mut raw: HashMap<At, Option<Arc<anim::RawClip>>> = HashMap::new();
    let mut parts: BTreeMap<(String, At), Vec<UnityClip>> = BTreeMap::new();
    for (top, list) in clips {
        let below = (0..joints.kept.len()).filter(|j| scene.below(joints.kept[*j], top));
        let paths: HashMap<u32, usize> = below.map(|j| (checksum(&scene.path(joints.kept[j], top)), j)).collect();
        let new: Vec<At> = list.iter().filter(|c| !raw.contains_key(c)).copied().collect();
        let read = |c: &At| (*c, files.read(*c).and_then(|v| anim::parse(&v)).ok().map(Arc::new));
        raw.extend(new.par_iter().map(read).collect::<Vec<_>>());
        for at in list {
            let Some(Some(clip)) = raw.get(&at) else { continue };
            // Outfits for cycling lend their clips to all others, which have no
            // bicycle. Borrowed clips only fill gaps.
            let borrowed = at.file != root.file;
            let twice = || more.contains(&at) && parts.keys().any(|(name, a)| *a != at && *name == clip.name);
            if borrowed && (clip.name.starts_with("bike_") || twice()) {
                continue;
            }
            let object = scene.nodes[top].name.split(" (").next().unwrap_or_default();
            let label = if top == 0 { clip.name.clone() } else { format!("{object} · {}", clip.name) };
            let clip = UnityClip::new(clip.clone(), &paths, extras.clone());
            if !clip.is_empty() {
                parts.entry((label, at)).or_default().push(clip);
            }
        }
    }
    let mut bound: Vec<NamedClip> = Vec::new();
    for ((name, _), list) in parts {
        let same = bound.iter().filter(|b| b.name.split(" #").next() == Some(&name)).count();
        let name = if same > 0 { format!("{name} #{}", same + 1) } else { name };
        bound.push(NamedClip { name, kind: "Skelett", clip: Arc::new(anim::Together(list)) });
    }
    Ok(Built { model, clips: bound, colorings })
}

/// A door of a building that leads to another zone
pub struct Door {
    pub name: String,
    pub zone: i64,
    /// Number of the place in the other zone
    pub place: usize,
    pub at: Vec3,
    pub open: bool,
}

/// The doors in a map. `skip` is the same as for its models.
pub fn doors(files: &mut Files, root: At, skip: &dyn Fn(&str) -> bool) -> Result<Vec<Door>> {
    let scene = Scene::read(files, root)?;
    let mut out = Vec::new();
    for (node, _, v) in scene.behaviours.iter().filter(|b| b.2.has("transitionZone") && scene.nodes[b.0].shown) {
        let mut way: Vec<usize> = std::iter::successors(Some(*node), |n| scene.nodes[*n].parent).collect();
        let at = way.iter().fold(Vec3::ZERO, |p, n| scene.nodes[*n].joint.matrix().transform_point3(p));
        way.reverse();
        if way.get(2).is_some_and(|n| skip(&scene.nodes[*n].name)) {
            continue;
        }
        out.push(Door { name: v.get("_enityName").text().to_owned(), zone: v.get("transitionZone").int(), place: v.get("locatorIndex").size(), at, open: v.get("doorEnable").flag() });
    }
    Ok(out)
}

/// A part of a map that stands in several places
pub struct Shape {
    pub name: String,
    /// Its meshes in the model
    pub meshes: Range<usize>,
    pub spots: Vec<Mat4>,
}

/// How much water is lowered so that it does not cover the shore
const SHALLOW: f32 = 0.04;

/// Loads a map. Equal parts are in the model once, with all their places.
/// `skip` leaves out what lies two levels below the top, by its name.
pub fn load_map(files: &mut Files, root: At, name: &str, skip: &dyn Fn(&str) -> bool, place: &dyn Fn(&str) -> bool) -> Result<(Model, Vec<Shape>)> {
    let mut scene = Scene::read(files, root)?;
    let left_out = |scene: &Scene, n: usize| {
        let mut way: Vec<usize> = std::iter::successors(Some(n), |n| scene.nodes[*n].parent).collect();
        way.reverse();
        way.get(2).is_some_and(|n| skip(&scene.nodes[*n].name))
    };
    // The way to the Flower Paradise only appears with an event, but one can
    // look at every place here.
    for top in 0..scene.nodes.len() {
        let n = &scene.nodes[top];
        if !n.shown && n.parent.is_some_and(|p| scene.nodes[p].parent == Some(0)) && place(&n.name) {
            scene.nodes[top].shown = true;
            // Parents come before their children.
            for i in 0..scene.nodes.len() {
                if i != top && scene.below(i, top) {
                    scene.nodes[i].shown = scene.nodes[i].active && scene.nodes[i].parent.is_some_and(|p| scene.nodes[p].shown);
                }
            }
        }
    }
    // Some ponds have their water switched off, though one can surf there.
    let dark: Vec<usize> = (1..scene.nodes.len()).filter(|n| !scene.nodes[*n].shown && scene.nodes[*n].parent.is_some_and(|p| scene.nodes[p].shown)).collect();
    dark.iter().for_each(|n| scene.nodes[*n].shown = true);
    let mut drawn = scene.drawn(files);
    drawn.retain(|d| !left_out(&scene, d.node) && (!dark.contains(&d.node) || d.materials.iter().flatten().all(|m| Paint::read(files, *m).is_ok_and(|p| p.is_water()))));
    let wanted: HashSet<usize> = drawn.iter().flat_map(|d| &d.bones).flatten().filter_map(|b| scene.numbers.get(b)).copied().collect();
    let joints = Joints::new(&scene, &wanted);
    // Shapes at the origin, for those that stand in several places
    let flat = Joints { of: vec![0; scene.nodes.len()], within: vec![Mat4::IDENTITY; scene.nodes.len()], world: vec![Mat4::IDENTITY], kept: vec![0] };
    let shift = Mat4::from_translation(scene.nodes[0].joint.trans);
    let straight = joints.world.first().is_some_and(|w| w.abs_diff_eq(Mat4::IDENTITY, 1e-5));
    let mut meshes: Vec<At> = drawn.iter().map(|d| d.mesh).collect();
    meshes.sort();
    meshes.dedup();
    let geometry: HashMap<At, Geometry> = meshes.par_iter().filter_map(|m| Some((*m, mesh::load(files, *m).ok()?))).collect();
    let mut carpets: HashMap<At, bool> = HashMap::new();
    let mut waters: HashSet<At> = HashSet::new();
    for m in drawn.iter().flat_map(|d| &d.materials).flatten() {
        // Textures that lie on the ground differ from place to place.
        if let std::collections::hash_map::Entry::Vacant(e) = carpets.entry(*m) {
            let paint = Paint::read(files, *m).ok();
            if paint.as_ref().is_some_and(Paint::is_water) {
                waters.insert(*m);
            }
            e.insert(paint.is_some_and(|p| p.plan(&[], None).iter().any(|p| p.carpet)));
        }
    }
    let mut groups: Vec<(bool, bool, Vec<&Drawn>)> = Vec::new();
    let mut known: HashMap<(At, Vec<Option<At>>, bool), usize> = HashMap::new();
    for d in &drawn {
        let place = joints.within[d.node];
        let fixed = !straight || joints.of[d.node] != 0 || !d.bones.is_empty() || d.materials.iter().flatten().any(|m| carpets[m]);
        if fixed {
            groups.push((true, false, vec![d]));
            continue;
        }
        let flip = place.determinant() < 0.0;
        let i = *known.entry((d.mesh, d.materials.clone(), flip)).or_insert_with(|| {
            groups.push((false, flip, Vec::new()));
            groups.len() - 1
        });
        groups[i].2.push(d);
    }
    let mut out = Assembly::default();
    let mut shapes = Vec::new();
    for (fixed, flip, list) in groups {
        let first = out.meshes.len();
        let Some(g) = geometry.get(&list[0].mesh) else { continue };
        out.add(files, &scene, if fixed { &joints } else { &flat }, list[0], g, &Dyes::new(), flip);
        // Water goes on below the shore at the height of the lawn. The game
        // lets it vanish where it is not deep.
        let is_water = !list[0].materials.is_empty() && list[0].materials.iter().flatten().all(|m| waters.contains(m));
        let shift = if is_water { shift * Mat4::from_translation(Vec3::NEG_Y * SHALLOW) } else { shift };
        let spots = if fixed { vec![shift] } else { list.iter().map(|d| shift * joints.within[d.node]).collect() };
        shapes.push(Shape { name: scene.nodes[list[0].node].name.clone(), meshes: first..out.meshes.len(), spots });
    }
    out.plans.iter_mut().for_each(|p| p.align(false));
    let uv: Vec<_> = out.plans.iter().map(|p| p.uv).collect();
    let (materials, textures) = material::finish(files, out.plans);
    let of = |n: &usize| &scene.nodes[*n];
    let mut model = Model {
        name: name.to_owned(),
        vertices: out.vertices,
        indices: out.indices,
        meshes: out.meshes,
        materials,
        textures,
        joint_names: joints.kept.iter().map(|n| of(n).name.clone()).collect(),
        rest: joints.kept.iter().map(|n| of(n).joint).collect(),
        rig: Rig::Tree(TreeRig { parents: joints.kept.iter().map(|n| of(n).parent.map(|p| joints.of[p])).collect(), scale_compensate: vec![false; joints.kept.len()], skin: out.skin }),
    };
    rest_at_origin(&mut model);
    settle(&mut model, &Extras { uv, ..Extras::default() });
    Ok((model, shapes))
}

/// Where the topmost object of a prefab is
pub fn corner(files: &mut Files, root: At) -> Vec3 {
    let Ok(v) = files.read(root) else { return Vec3::ZERO };
    let parts: Vec<At> = v.get("m_Component").list().iter().filter_map(|c| files.follow(root.file, c.get("component"))).collect();
    parts.into_iter().find(|at| files.class(*at) == class::TRANSFORM).and_then(|at| files.read(at).ok()).map_or(Vec3::ZERO, |t| mirror(Vec3::from(t.get("m_LocalPosition").vector::<3>())))
}

/// Prefabs keep the place where somebody left them in the editor.
fn rest_at_origin(model: &mut Model) {
    if let Some(root) = model.rest.first_mut() {
        root.trans = Vec3::ZERO;
    }
}

/// Applies what follows the joints to the pose at rest.
fn settle(model: &mut Model, extras: &Extras) {
    let mut pose = model.rest_pose();
    extras.follow(&mut pose);
    for (m, (uv, color)) in model.materials.iter_mut().zip(pose.uv.iter().zip(&pose.color)) {
        (m.uv, m.color) = (*uv, *color);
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
    flame: Option<Flame>,
    /// What lies on top of the materials of maps
    grounds: HashMap<At, Ground>,
    pictures: Pictures,
    /// First and number of the plans for a material with certain colors
    known: HashMap<(Option<At>, String), Range<usize>>,
    /// Meshes and first plan of every material of a renderer
    renderers: HashMap<At, (Range<usize>, Vec<Option<usize>>)>,
}

impl Assembly {
    fn material(&mut self, files: &mut Files, at: Option<At>, dyes: &[(usize, [f32; 3])]) -> Range<usize> {
        let key = (at, format!("{dyes:?}"));
        if let Some(known) = self.known.get(&key) {
            return known.clone();
        }
        let first = self.plans.len();
        match at.and_then(|at| Paint::read(files, at).ok()) {
            Some(paint) => {
                self.plans.extend(paint.plan(dyes, self.flame));
                if let Some(at) = at.filter(|_| paint.is_shaded() && self.plans.len() > first) {
                    let last = self.plans.len();
                    self.ground(files, at, &paint);
                    self.known.insert(key, first..last);
                    return first..last;
                }
            }
            None => self.plans.push(Planned::plain()),
        }
        self.known.insert(key, first..self.plans.len());
        first..self.plans.len()
    }

    /// Prepares what lies on top of a material of a map.
    fn ground(&mut self, files: &Files, at: At, paint: &Paint) {
        let last = self.plans.len();
        let mut ground = Ground { plan: last, cover: None, picture: None };
        if let Some((plan, cover)) = paint.cover() {
            if let Cover::Picture { picture, .. } = cover {
                let load = || texture::load(files, picture).ok().map(Arc::new);
                ground.picture = self.pictures.entry(picture).or_insert_with(load).clone();
            }
            ground.cover = Some(cover);
            self.plans.push(plan);
        }
        self.grounds.insert(at, ground);
    }

    /// `flip` is for shapes whose places turn them inside out.
    #[allow(clippy::too_many_arguments)]
    fn add(&mut self, files: &mut Files, scene: &Scene, joints: &Joints, d: &Drawn, g: &Geometry, dyes: &Dyes, flip: bool) {
        let skinned = !g.bones.is_empty() && !d.bones.is_empty() && !g.binds.is_empty();
        let (slot, place) = if skinned {
            let first = self.skin.len() as u32;
            let bone = |i: usize| d.bones.get(i).copied().flatten().and_then(|b| scene.numbers.get(&b)).copied();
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
        let mirrored = (place.determinant() < 0.0) != flip;
        let world = joints.world[joints.of[d.node]];
        let begin = self.meshes.len();
        let mut firsts = Vec::new();
        for (i, part) in g.parts.iter().enumerate() {
            let at = d.materials.get(i).copied().flatten();
            let none = Vec::new();
            // Unity does not draw parts beyond the list of materials.
            let plans = if i < d.materials.len().max(1) { self.material(files, at, dyes.get(&(d.at, i)).unwrap_or(&none)) } else { 0..0 };
            // Parts of helpers stay away.
            firsts.push((!plans.is_empty()).then_some(plans.start));
            let mut part: Vec<u32> = part.clone();
            if mirrored {
                part.as_chunks_mut::<3>().0.iter_mut().for_each(|t| t.swap(1, 2));
            }
            let name = &scene.nodes[d.node].name;
            let Some(ground) = at.and_then(|at| self.grounds.get(&at)).cloned().filter(|_| !plans.is_empty()) else {
                for plan in plans {
                    self.mesh(name, plan, part.iter().map(|k| first + k));
                }
                continue;
            };
            let lay = |v: &mut Vertex, carpet: bool| {
                if carpet {
                    let at = world.transform_point3(Vec3::from(v.pos));
                    v.uv = [-at.x, 1.0 - at.z];
                }
            };
            let color = |i: u32| g.colors.get(i as usize).copied().unwrap_or([1.0; 4]);
            let carpet = self.plans[plans.start].carpet;
            if ground.cover.is_none() {
                for i in part.iter().collect::<HashSet<_>>() {
                    let v = &mut self.vertices[(first + i) as usize];
                    v.color = shade(color(*i));
                    lay(v, carpet);
                }
                self.mesh(name, plans.start, part.iter().map(|k| first + k));
                continue;
            }
            let corner = |i: u32| {
                let sheet = |s: usize| g.uvs[s].get(i as usize).copied().unwrap_or_default();
                let vertex = Vertex { color: shade(color(i)), ..self.vertices[(first + i) as usize] };
                Corner { vertex, sheets: [sheet(0), sheet(1)], share: color(i)[3] }
            };
            let corners: HashMap<u32, Corner> = part.iter().map(|i| (*i, corner(*i))).collect();
            let cut = ground.cut(&part, &corners, skinned);
            for (plan, mut corners) in [(plans.start, cut.base), (ground.plan, cut.top)] {
                let (start, count, carpet) = (self.vertices.len() as u32, corners.len() as u32, self.plans[plan].carpet);
                corners.iter_mut().for_each(|v| lay(v, carpet));
                self.vertices.extend(corners);
                if count > 0 {
                    self.mesh(name, plan, start..start + count);
                }
            }
        }
        self.renderers.insert(d.at, (begin..self.meshes.len(), firsts));
    }

    fn mesh(&mut self, name: &str, material: usize, indices: impl Iterator<Item = u32>) {
        let start = self.indices.len() as u32;
        self.indices.extend(indices);
        self.meshes.push(Mesh { name: name.to_owned(), material, indices: start..self.indices.len() as u32 });
    }

    /// Material a renderer uses for one of its parts
    fn plan(&self, renderer: Option<At>, part: usize) -> Option<usize> {
        self.renderers.get(&renderer?)?.1.get(part).copied().flatten()
    }

    /// Parts that follow joints or curves
    fn extras(&self, files: &mut Files, scene: &Scene, joints: &Joints) -> Extras {
        let mut out = Extras::default();
        for (node, at) in scene.nodes.iter().enumerate().flat_map(|(i, n)| n.parts.iter().map(move |p| (i, p))) {
            if let Some((meshes, _)) = self.renderers.get(at) {
                out.switches.insert(checksum(&scene.path(node, 0)), meshes.clone());
            }
        }
        for (node, at, v) in &scene.behaviours {
            // Pokémon hang values on joints.
            for s in v.get("mCNViss").list() {
                let (bone, skin) = (files.follow(at.file, s.get("bone")), files.follow(at.file, s.get("skin")));
                let joint = bone.and_then(|b| scene.numbers.get(&b)).map(|n| joints.of[*n]);
                if let (Some(joint), Some((meshes, _))) = (joint, skin.and_then(|s| self.renderers.get(&s))) {
                    out.followers.push(Follower { joint, effect: Effect::Show(meshes.clone()) });
                }
            }
            for m in v.get("mCustomNodeMaterials").list() {
                let mut plans = Vec::new();
                for u in m.get("mp.usings").list() {
                    let renderer = files.follow(at.file, u.get("renderer"));
                    plans.extend(self.plan(renderer, u.get("index").size()));
                }
                plans.sort();
                plans.dedup();
                for p in m.get("cnProperties").list() {
                    let bone = files.follow(at.file, p.get("bone"));
                    let Some(joint) = bone.and_then(|b| scene.numbers.get(&b)).map(|n| joints.of[*n]) else { continue };
                    for plan in &plans {
                        // The layer below comes right after what covers it.
                        let layer = plan + 1;
                        let effect = match p.get("propertyName").text() {
                            "ColorUVTranslate" => Effect::Move(*plan, None),
                            "Layer1UVTranslate" => Effect::Move(layer, None),
                            "Layer1UVTranslateU" => Effect::Move(layer, Some(0)),
                            "Layer1UVTranslateV" => Effect::Move(layer, Some(1)),
                            "Mask0UVTranslate" | "Trans" => Effect::Move(*plan, None),
                            "Mask0UVTranslateV" => Effect::Move(*plan, Some(1)),
                            "TransU" => Effect::Move(*plan, Some(0)),
                            "ConstantAlpha" => Effect::Fade(*plan),
                            _ => continue,
                        };
                        let target = match effect {
                            Effect::Move(m, _) | Effect::Fade(m) => m,
                            Effect::Show(_) => continue,
                        };
                        // Materials without a layer still have values for one.
                        if target == *plan || self.plans.get(layer).is_some_and(|p| p.below) {
                            out.followers.push(Follower { joint, effect });
                        }
                    }
                }
            }
            // Characters have curves for the pictures of eyes and mouth.
            for i in 0..4 {
                let name = format!("Property{i:02}");
                let p = v.get(&name);
                if p.get("propertyName").text() != "_UVOffset" {
                    continue;
                }
                let renderer = files.follow(at.file, p.get("renderer"));
                let Some(plan) = self.plan(renderer, p.get("materialIndex").size()) else { continue };
                for (axis, letter) in ["x", "y"].iter().enumerate() {
                    for part in ["baseUV", "offsetUV"] {
                        let key = (checksum(&scene.path(*node, 0)), checksum(&format!("{name}.{part}.{letter}")));
                        out.uv_curves.entry(key).or_default().push((plan, axis));
                    }
                }
            }
        }
        out
    }
}
