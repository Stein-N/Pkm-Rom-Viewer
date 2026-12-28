//! Animation clips: curves of single numbers and what each of them moves.

use super::mesh::{mirror, mirror_rotation};
use super::value::Value;
use crate::scene::*;
use anyhow::{Context, Result, ensure};
use glam::{EulerRot, Mat3, Quat, Vec3};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

/// Checksum of the paths and names clips refer to
pub fn checksum(text: &str) -> u32 {
    !text.bytes().fold(!0u32, |c, b| (0..8).fold(c ^ b as u32, |c, _| (c >> 1) ^ (0xEDB8_8320 * (c & 1))))
}

/// Place and four factors of a cubic curve that lasts until the next key
#[derive(Clone, Copy, Debug)]
struct Key {
    time: f32,
    factors: [f32; 4],
}

#[derive(Debug)]
enum Curve {
    Constant(f32),
    Keys(Vec<Key>),
    /// Values at equal distance: time of the first one and their rate
    Dense(f32, f32, Vec<f32>),
}

impl Curve {
    fn at(&self, time: f32) -> f32 {
        match self {
            Self::Constant(v) => *v,
            Self::Keys(keys) => {
                let i = keys.partition_point(|k| k.time <= time).saturating_sub(1);
                let Some(k) = keys.get(i) else { return 0.0 };
                // The first key reaches back to the beginning of all time.
                let t = if k.time.is_finite() { time - k.time } else { 0.0 };
                let [a, b, c, d] = k.factors;
                ((a * t + b) * t + c) * t + d
            }
            Self::Dense(start, rate, values) => {
                let place = ((time - start) * rate).clamp(0.0, values.len().saturating_sub(1) as f32);
                let i = place as usize;
                let first = values.get(i).copied().unwrap_or(0.0);
                let second = values.get(i + 1).copied().unwrap_or(first);
                first + (second - first) * (place - i as f32)
            }
        }
    }
}

/// Keys of all curves, ordered by time
fn streamed(data: &[u32], count: usize) -> Result<Vec<Curve>> {
    let mut out: Vec<Vec<Key>> = vec![Vec::new(); count];
    let mut rest = data;
    while let [time, n, tail @ ..] = rest {
        let n = *n as usize;
        let time = f32::from_bits(*time);
        ensure!(n <= tail.len() / 5, "curves end early");
        for k in tail[..5 * n].as_chunks::<5>().0 {
            let factors = [k[1], k[2], k[3], k[4]].map(f32::from_bits);
            out.get_mut(k[0] as usize).context("curve number")?.push(Key { time, factors });
        }
        rest = &tail[5 * n..];
    }
    Ok(out.into_iter().map(Curve::Keys).collect())
}

/// What a group of curves belongs to
#[derive(Clone, Copy, Debug)]
pub struct Binding {
    /// Checksum of the path of the object below the animated one
    pub path: u32,
    pub class: i32,
    pub attribute: u32,
    first: usize,
}

const POSITION: u32 = 1;
const ROTATION: u32 = 2;
const SCALE: u32 = 3;
const ANGLES: u32 = 4;

/// A clip as the file has it, not bound to a model yet
pub struct RawClip {
    pub name: String,
    rate: f32,
    length: f32,
    repeats: bool,
    curves: Vec<Curve>,
    bindings: Vec<Binding>,
}

pub fn parse(v: &Value) -> Result<RawClip> {
    let data = v.get("m_MuscleClip.m_Clip.data");
    let mut curves = streamed(data.get("m_StreamedClip.data").ints(), data.get("m_StreamedClip.curveCount").size().min(1 << 20))?;
    let dense = data.get("m_DenseClip");
    let (count, values) = (dense.get("m_CurveCount").size(), dense.get("m_SampleArray").floats());
    ensure!(count <= values.len(), "curves without values");
    let (start, rate) = (dense.get("m_BeginTime").float(), dense.get("m_SampleRate").float());
    curves.extend((0..count).map(|i| Curve::Dense(start, rate, values[i..].iter().step_by(count).copied().collect())));
    curves.extend(data.get("m_ConstantClip.data").floats().iter().map(|v| Curve::Constant(*v)));

    let mut first = 0;
    let mut bindings = Vec::new();
    for b in v.get("m_ClipBindingConstant.genericBindings").list() {
        let (class, attribute) = (b.get("typeID").int() as i32, b.get("attribute").int() as u32);
        bindings.push(Binding { path: b.get("path").int() as u32, class, attribute, first });
        first += match (class, attribute) {
            (4, POSITION | SCALE | ANGLES) => 3,
            (4, ROTATION) => 4,
            _ => 1,
        };
    }
    ensure!(first <= curves.len(), "clip has {} of {first} curves", curves.len());
    Ok(RawClip {
        name: v.get("m_Name").text().to_owned(),
        rate: Some(v.get("m_SampleRate").float()).filter(|r| *r >= 1.0 && *r < 1000.0).unwrap_or(30.0),
        length: v.get("m_MuscleClip.m_StopTime").float().clamp(0.0, 600.0),
        repeats: v.get("m_MuscleClip.m_LoopTime").flag(),
        curves,
        bindings,
    })
}

impl RawClip {
    /// Checksums of the paths of the joints it moves
    pub fn paths(&self) -> Vec<u32> {
        self.bindings.iter().filter(|b| b.class == 4).map(|b| b.path).collect()
    }
}

/// Values the artists tied to the place of a joint, a hundredth each
const TIED: f32 = 100.0;

/// Something other than a joint that follows a joint
#[derive(Clone, Debug)]
pub struct Follower {
    pub joint: usize,
    pub effect: Effect,
}

#[derive(Clone, Debug)]
pub enum Effect {
    /// Movement of the texture of a material, or only along one axis
    Move(usize, Option<usize>),
    /// Meshes that are shown while the value is one
    Show(Range<usize>),
    /// Opacity of a material
    Fade(usize),
}

/// The parts of a model that clips change without a joint
#[derive(Default)]
pub struct Extras {
    pub followers: Vec<Follower>,
    /// Curves by path and attribute that move the texture of a material:
    /// material and axis
    pub uv_curves: HashMap<(u32, u32), Vec<(usize, usize)>>,
    /// Meshes by the path of their object, for curves that switch them
    pub switches: HashMap<u32, Range<usize>>,
    /// Texture placement at rest: repetition and movement
    pub uv: Vec<([f32; 2], [f32; 2])>,
}

/// Texture coordinates count from the bottom in Unity.
pub fn uv_transform([sx, sy]: [f32; 2], [ox, oy]: [f32; 2]) -> UvTransform {
    UvTransform { x: [sx, 0.0, ox], y: [0.0, sy, 1.0 - sy - oy] }
}

impl Extras {
    /// Materials with textures that move
    pub fn moving(&self) -> HashSet<usize> {
        let follow = self.followers.iter().filter_map(|f| if let Effect::Move(m, _) = f.effect { Some(m) } else { None });
        follow.chain(self.uv_curves.values().flatten().map(|c| c.0)).collect()
    }

    /// Sets what depends on the joints of a pose.
    pub fn follow(&self, pose: &mut Pose) {
        let mut moved: HashMap<usize, [f32; 2]> = HashMap::new();
        for f in &self.followers {
            let Some(at) = pose.joints.get(f.joint).map(|j| j.trans * TIED) else { continue };
            match &f.effect {
                Effect::Move(material, axis) => {
                    let m = moved.entry(*material).or_default();
                    match axis {
                        Some(a) => m[*a] += at.x,
                        None => *m = [m[0] + at.x, m[1] + at.y],
                    }
                }
                Effect::Show(meshes) => {
                    pose.mesh_visible.iter_mut().take(meshes.end).skip(meshes.start).for_each(|v| *v = at.x > 0.5);
                }
                Effect::Fade(material) => {
                    if let Some(c) = pose.color.get_mut(*material) {
                        c[3] = at.x.clamp(0.0, 1.0);
                    }
                }
            }
        }
        self.shift(pose, moved);
    }

    /// Moves textures away from their place at rest.
    fn shift(&self, pose: &mut Pose, moved: HashMap<usize, [f32; 2]>) {
        for (material, by) in moved {
            if let (Some(uv), Some((scale, at))) = (pose.uv.get_mut(material), self.uv.get(material)) {
                *uv = uv_transform(*scale, [at[0] + by[0], at[1] + by[1]]);
            }
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Track {
    position: Option<usize>,
    rotation: Option<usize>,
    angles: Option<usize>,
    scale: Option<usize>,
}

/// A clip bound to the joints of a model
pub struct UnityClip {
    raw: Arc<RawClip>,
    tracks: Vec<(usize, Track)>,
    uvs: Vec<(usize, usize, usize)>,
    switches: Vec<(usize, Range<usize>)>,
    extras: Arc<Extras>,
}

impl UnityClip {
    /// `joints` by the checksum of their path
    pub fn new(raw: Arc<RawClip>, joints: &HashMap<u32, usize>, extras: Arc<Extras>) -> Self {
        let mut tracks: HashMap<usize, Track> = HashMap::new();
        let (mut uvs, mut switches) = (Vec::new(), Vec::new());
        for b in &raw.bindings {
            if b.class == 4 {
                let Some(joint) = joints.get(&b.path) else { continue };
                let t = tracks.entry(*joint).or_default();
                match b.attribute {
                    POSITION => t.position = Some(b.first),
                    ROTATION => t.rotation = Some(b.first),
                    SCALE => t.scale = Some(b.first),
                    ANGLES => t.angles = Some(b.first),
                    _ => {}
                }
            } else if let Some(list) = extras.uv_curves.get(&(b.path, b.attribute)) {
                uvs.extend(list.iter().map(|&(material, axis)| (material, axis, b.first)));
            } else if let Some(meshes) = extras.switches.get(&b.path).filter(|_| b.class != 114) {
                switches.push((b.first, meshes.clone()));
            }
        }
        let mut tracks: Vec<_> = tracks.into_iter().collect();
        tracks.sort_by_key(|t| t.0);
        Self { raw, tracks, uvs, switches, extras }
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty() && self.uvs.is_empty()
    }

    fn values<const N: usize>(&self, first: usize, time: f32) -> [f32; N] {
        std::array::from_fn(|i| self.raw.curves.get(first + i).map_or(0.0, |c| c.at(time)))
    }
}

impl Clip for UnityClip {
    fn frames(&self) -> f32 {
        // The last frame of a repeating clip shows the first one again.
        let last = (self.raw.length * self.raw.rate).round();
        if self.raw.repeats { last.max(1.0) } else { last + 1.0 }
    }
    fn fps(&self) -> f32 {
        self.raw.rate
    }
    fn apply(&self, _: &Model, frame: f32, pose: &mut Pose) {
        let time = frame / self.raw.rate;
        for (joint, t) in &self.tracks {
            let Some(j) = pose.joints.get_mut(*joint) else { continue };
            if let Some(c) = t.position {
                j.trans = mirror(Vec3::from(self.values(c, time)));
            }
            if let Some(c) = t.scale {
                j.scale = Vec3::from(self.values(c, time));
            }
            if let Some(c) = t.rotation {
                let q = Quat::from_array(self.values(c, time));
                if q.length_squared() > 1e-6 {
                    j.rot = Mat3::from_quat(mirror_rotation(q.normalize()));
                }
            }
            if let Some(c) = t.angles {
                j.rot = Mat3::from_quat(mirror_rotation(angles(self.values(c, time))));
            }
        }
        self.extras.follow(pose);
        let mut moved: HashMap<usize, [f32; 2]> = HashMap::new();
        for (material, axis, first) in &self.uvs {
            let [v] = self.values(*first, time);
            moved.entry(*material).or_default()[*axis] += v;
        }
        self.extras.shift(pose, moved);
        for (first, meshes) in &self.switches {
            let [v] = self.values(*first, time);
            pose.mesh_visible.iter_mut().take(meshes.end).skip(meshes.start).for_each(|s| *s = v > 0.5);
        }
    }
    fn matches(&self, _: &Model) -> usize {
        self.tracks.len() + self.uvs.len()
    }
}

/// The same clip on several objects of a model
pub struct Together(pub Vec<UnityClip>);

impl Clip for Together {
    fn frames(&self) -> f32 {
        self.0.iter().map(Clip::frames).fold(1.0, f32::max)
    }
    fn fps(&self) -> f32 {
        self.0.first().map_or(30.0, Clip::fps)
    }
    fn apply(&self, model: &Model, frame: f32, pose: &mut Pose) {
        self.0.iter().for_each(|c| c.apply(model, frame, pose));
    }
    fn matches(&self, model: &Model) -> usize {
        self.0.iter().map(|c| c.matches(model)).sum()
    }
}

/// Rotation by angles in degrees, first around X and last around Z
fn angles(a: [f32; 3]) -> Quat {
    let [x, y, z] = a.map(f32::to_radians);
    Quat::from_euler(EulerRot::ZYX, z, y, x)
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::serialized::tests::thing;
    use super::*;

    #[test]
    fn names_have_the_usual_checksum() {
        assert_eq!(checksum(""), 0);
        assert_eq!(checksum("Root/Ship_01"), 632_506_661);
    }

    /// A clip of one second that moves an object from 0 to 1 along X
    pub fn moving(path: &str) -> Value {
        // Beginning of time with three curves at rest, then a straight line
        let key = |curve: u32, factors: [f32; 4]| [vec![curve], factors.map(f32::to_bits).to_vec()].concat();
        let mut data = vec![f32::NEG_INFINITY.to_bits(), 1];
        data.extend(key(0, [0.0; 4]));
        data.extend([0f32.to_bits(), 1]);
        data.extend(key(0, [0.0, 0.0, 1.0, 0.0]));
        data.extend([f32::INFINITY.to_bits(), 0]);
        let binding = |attribute: i64| thing(vec![("path", Value::Int(checksum(path) as i64)), ("attribute", Value::Int(attribute)), ("typeID", Value::Int(4))]);
        let clip = thing(vec![
            ("m_StreamedClip", thing(vec![("data", Value::Ints(data)), ("curveCount", Value::Int(1))])),
            ("m_DenseClip", thing(vec![("m_CurveCount", Value::Int(1)), ("m_SampleRate", Value::Float(2.0)), ("m_SampleArray", Value::Floats(vec![5.0, 6.0, 7.0]))])),
            ("m_ConstantClip", thing(vec![("data", Value::Floats(vec![9.0, 2.0, 2.0, 2.0]))])),
        ]);
        thing(vec![
            ("m_Name", Value::Text("walk".into())),
            ("m_SampleRate", Value::Float(10.0)),
            ("m_MuscleClip", thing(vec![("m_Clip", thing(vec![("data", clip)])), ("m_StopTime", Value::Float(1.0))])),
            ("m_ClipBindingConstant", thing(vec![("genericBindings", Value::List(vec![binding(1), binding(3)]))])),
        ])
    }

    fn model(joints: usize) -> Model {
        Model {
            name: String::new(), vertices: Vec::new(), indices: Vec::new(), meshes: Vec::new(), materials: vec![Material::default()], textures: Vec::new(),
            joint_names: vec![String::new(); joints], rest: vec![Joint::default(); joints], rig: Rig::Tree(TreeRig::default()),
        }
    }

    #[test]
    fn curves_of_all_kinds_move_joints() {
        let raw = Arc::new(parse(&moving("a/b")).unwrap());
        assert_eq!(raw.paths(), [checksum("a/b"); 2]);
        let clip = UnityClip::new(raw, &[(checksum("a/b"), 1)].into(), Arc::default());
        let m = model(2);
        assert_eq!((clip.frames(), clip.fps(), clip.matches(&m)), (11.0, 10.0, 1));
        let mut pose = m.rest_pose();
        clip.apply(&m, 2.5, &mut pose);
        // X is mirrored, the second curve has values twice a second.
        assert!(pose.joints[1].trans.abs_diff_eq(Vec3::new(-0.25, 5.5, 9.0), 1e-5));
        assert_eq!((pose.joints[1].scale, pose.joints[0].trans), (Vec3::splat(2.0), Vec3::ZERO));
        assert!(UnityClip::new(Arc::new(parse(&moving("x")).unwrap()), &HashMap::new(), Arc::default()).is_empty());
    }

    #[test]
    fn joints_move_textures_and_hide_parts() {
        let followers = vec![
            Follower { joint: 0, effect: Effect::Move(0, None) },
            Follower { joint: 1, effect: Effect::Show(0..1) },
            Follower { joint: 0, effect: Effect::Fade(0) },
        ];
        let extras = Extras { followers, uv: vec![([2.0, 1.0], [-0.5, 0.0])], ..Default::default() };
        let mut m = model(2);
        m.meshes.push(Mesh { name: String::new(), material: 0, indices: 0..0 });
        let mut pose = m.rest_pose();
        pose.joints[0].trans = Vec3::new(0.005, 0.0025, 0.0);
        extras.follow(&mut pose);
        assert_eq!((pose.uv[0], pose.mesh_visible[0], pose.color[0][3]), (uv_transform([2.0, 1.0], [0.0, 0.25]), false, 0.5));
        assert_eq!(extras.moving(), [0].into());
        // The lowest quarter of a picture lies at the end of its rows.
        assert_eq!(uv_transform([1.0, 0.25], [0.0, 0.0]).y, [0.0, 0.25, 0.75]);
    }
}
