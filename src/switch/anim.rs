//! Trinity animations: TRANM (skeleton) and TRACM (materials, visibility).

use super::flat::{self, Table};
use super::model::uv_transform;
use crate::scene::*;
use anyhow::{Result, bail};
use glam::{Mat3, Quat, Vec3};
use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

/// Values at ascending key frames.
pub(crate) struct Track<T> {
    pub(crate) times: Vec<f32>,
    pub(crate) values: Vec<T>,
}

impl<T: Copy> Track<T> {
    pub(crate) fn sample(&self, frame: f32, mix: impl Fn(T, T, f32) -> T) -> Option<T> {
        let i = self.times.partition_point(|&t| t <= frame);
        if i == 0 || i >= self.values.len() {
            return self.values.get(i.saturating_sub(1)).or(self.values.last()).copied();
        }
        let (a, b) = (self.times[i - 1], self.times[i]);
        Some(mix(self.values[i - 1], self.values[i], (frame - a) / (b - a).max(1e-6)))
    }
}

/// Reads the engine's fixed/dynamic/16-bit/8-bit keyed track union.
pub(crate) fn track<T>(t: &Table, field: usize, size: usize, get: impl Fn(&[u8]) -> Option<T>) -> Option<Track<T>> {
    let kind = t.u8(field, 0);
    let body = t.table(field + 1)?;
    let list = |i: usize| -> Vec<T> {
        let v = body.vec(i);
        (0..v.len).filter_map(|k| get(v.buf.get(v.pos + k * size..)?)).collect()
    };
    Some(match kind {
        1 => Track { times: vec![0.0], values: vec![get(body.buf.get(body.field(0)?..)?)?] },
        2 => {
            let values = list(0);
            Track { times: (0..values.len()).map(|i| i as f32).collect(), values }
        }
        3 | 4 => {
            let f = body.vec(0);
            let times = (0..f.len).map(|i| if kind == 3 { f.u16(i) as f32 } else { f.u8(i) as f32 });
            let (mut times, mut values): (Vec<f32>, _) = (times.collect(), list(1));
            let n = times.len().min(values.len());
            times.truncate(n);
            values.truncate(n);
            Track { times, values }
        }
        _ => return None,
    })
}

pub(crate) fn vec3(b: &[u8]) -> Option<Vec3> {
    let f = |i: usize| Some(f32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?));
    Some(Vec3::new(f(0)?, f(4)?, f(8)?))
}

/// 48-bit "smallest three" quaternion.
pub(crate) fn quat(b: &[u8]) -> Option<Quat> {
    let b = b.get(..6)?;
    let v = u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], 0, 0]);
    let f = |s: u32| ((v >> s) & 0x7FFF) as f32 * (FRAC_PI_2 / 32767.0) - FRAC_PI_4;
    let q = [f(3), f(18), f(33)];
    let w = (1.0 - q.iter().map(|x| x * x).sum::<f32>()).max(0.0).sqrt();
    let mut out = [0.0; 4];
    let missing = (v & 3) as usize;
    let mut it = q.into_iter();
    for (i, o) in out.iter_mut().enumerate() {
        *o = if i == missing { w } else { it.next().unwrap() };
    }
    let q = Quat::from_array(out).normalize();
    Some(if v & 4 != 0 { -q } else { q })
}

struct BoneTrack {
    scale: Option<Track<Vec3>>,
    rot: Option<Track<Quat>>,
    trans: Option<Track<Vec3>>,
    /// The values are changes on top of another pose, like a nod.
    additive: bool,
}

impl BoneTrack {
    fn apply(&self, frame: f32, j: &mut Joint) {
        let mix = |a: Vec3, b: Vec3, t: f32| a.lerp(b, t);
        if let Some(s) = self.scale.as_ref().and_then(|t| t.sample(frame, mix)) {
            j.scale = if self.additive { j.scale + s } else { s };
        }
        if let Some(r) = self.rot.as_ref().and_then(|t| t.sample(frame, |a, b, t| a.slerp(b, t))) {
            let r = Mat3::from_quat(r);
            j.rot = if self.additive { j.rot * r } else { r };
        }
        if let Some(p) = self.trans.as_ref().and_then(|t| t.sample(frame, mix)) {
            j.trans = if self.additive { j.trans + p } else { p };
        }
    }
}

struct MaterialTrack {
    /// scale x, scale y, offset x, offset y
    uv: Option<[Option<Track<f32>>; 4]>,
    color: Option<[Option<Track<f32>>; 4]>,
}

#[derive(Default)]
pub struct TrinityClip {
    frames: f32,
    fps: f32,
    bones: HashMap<String, BoneTrack>,
    materials: HashMap<String, MaterialTrack>,
    visible: HashMap<String, Track<bool>>,
}

impl TrinityClip {
    /// Parses skeletal data and, optionally, the matching material clip.
    pub fn load(tranm: Option<&[u8]>, tracm: Option<&[u8]>) -> Result<Self> {
        let mut clip = Self { fps: 30.0, ..Default::default() };
        if let Some(d) = tranm {
            clip.read_bones(d)?;
        }
        if let Some(d) = tracm {
            clip.read_materials(d)?;
        }
        if clip.bones.is_empty() && clip.materials.is_empty() && clip.visible.is_empty() {
            bail!("animation has no tracks");
        }
        Ok(clip)
    }

    /// Adds what `other` moves in addition, e.g. the hair to the body.
    pub fn extend(&mut self, other: Self) {
        self.frames = self.frames.max(other.frames);
        other.bones.into_iter().for_each(|(k, v)| {
            self.bones.entry(k).or_insert(v);
        });
        other.materials.into_iter().for_each(|(k, v)| {
            self.materials.entry(k).or_insert(v);
        });
        other.visible.into_iter().for_each(|(k, v)| {
            self.visible.entry(k).or_insert(v);
        });
    }

    /// Whether the clip only makes sense on top of another one. Parts added
    /// by `extend` do not count.
    pub fn is_additive(&self) -> bool {
        self.bones.get("origin").is_some_and(|b| b.additive)
    }

    fn read_bones(&mut self, d: &[u8]) -> Result<()> {
        let root = flat::root(d)?;
        if let Some(info) = root.table(0) {
            self.frames = info.u32(1, 1) as f32;
            self.fps = info.u32(2, 30).max(1) as f32;
        }
        let Some(anim) = root.table(1) else { return Ok(()) };
        for t in anim.vec(0).tables() {
            let Some(name) = t.str(0) else { continue };
            let bone = BoneTrack {
                scale: track(&t, 1, 12, vec3),
                rot: track(&t, 3, 6, quat),
                trans: track(&t, 5, 12, vec3),
                additive: false,
            };
            self.bones.insert(name.to_owned(), bone);
        }
        // Changes instead of poses have a scale of zero nearly everywhere. A
        // single joint of that size is just hidden.
        let scales = || self.bones.values().filter_map(|b| b.scale.as_ref()?.values.first());
        if scales().filter(|s| s.abs().max_element() < 1e-6).count() * 2 > scales().count() {
            self.bones.values_mut().for_each(|b| b.additive = true);
        }
        // Walk cycles carry the character forward through this bone, which
        // would make the preview jump back at the end of every loop.
        let looping = root.table(0).is_some_and(|i| i.u32(0, 0) != 0);
        if let (true, Some(t)) = (looping, self.bones.get_mut("origin").and_then(|b| b.trans.as_mut())) {
            stay_in_place(&mut t.values);
        }
        Ok(())
    }

    fn read_materials(&mut self, d: &[u8]) -> Result<()> {
        let root = flat::root(d)?;
        if let Some(info) = root.table(0)
            && self.frames == 0.0 {
                self.frames = info.u32(1, 1) as f32;
                self.fps = info.u32(2, 30).max(1) as f32;
            }
        for t in root.vec(1).tables() {
            let mesh = t.str(0).unwrap_or_default().to_owned();
            for m in t.table(4).map(|a| a.vec(2)).into_iter().flat_map(|v| v.tables()) {
                let Some(name) = m.str(0) else { continue };
                let find = |n: &str| {
                    let v = m.vec(2).tables().find(|v| v.str(0) == Some(n))?.table(1)?;
                    Some(std::array::from_fn(|i| v.table(i).map(|c| keyframes(&c))))
                };
                let track = MaterialTrack { uv: find("UVScaleOffset"), color: find("BaseColor") };
                self.materials.insert(name.to_owned(), track);
            }
            if let Some(v) = t.table(5).and_then(|v| v.table(2))
                && let Some(track) = track(&v, 0, 1, |b| Some(*b.first()? != 0)) {
                    self.visible.insert(mesh, track);
                }
        }
        Ok(())
    }
}

/// Removes horizontal movement but keeps jumps and hovering.
pub(crate) fn stay_in_place(path: &mut [Vec3]) {
    let Some(&first) = path.first() else { return };
    for p in path {
        (p.x, p.z) = (first.x, first.z);
    }
}

fn keyframes(t: &Table) -> Track<f32> {
    let keys = t.vec(0);
    let (times, values) = keys.tables().map(|k| (k.f32(0, 0.0), k.f32(1, 0.0))).unzip();
    Track { times, values }
}

pub(crate) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl Clip for TrinityClip {
    fn frames(&self) -> f32 {
        self.frames.max(1.0)
    }
    fn fps(&self) -> f32 {
        self.fps
    }

    fn apply(&self, model: &Model, frame: f32, pose: &mut Pose) {
        for (i, name) in model.joint_names.iter().enumerate() {
            let Some(t) = self.bones.get(name) else { continue };
            t.apply(frame, &mut pose.joints[i]);
        }
        for (i, m) in model.materials.iter().enumerate() {
            let Some(t) = self.materials.get(&m.name) else { continue };
            let eval = |tracks: &[Option<Track<f32>>; 4], default: [f32; 4]| -> [f32; 4] {
                std::array::from_fn(|k| {
                    tracks[k].as_ref().and_then(|t| t.sample(frame, lerp)).unwrap_or(default[k])
                })
            };
            if let Some(uv) = &t.uv {
                pose.uv[i] = uv_transform(eval(uv, [1.0, 1.0, 0.0, 0.0]));
            }
            if let Some(c) = &t.color {
                pose.color[i] = eval(c, [1.0; 4]);
            }
        }
        for (i, mesh) in model.meshes.iter().enumerate() {
            if let Some(v) = self.visible.get(&mesh.name).and_then(|t| t.sample(frame, |a, _, _| a)) {
                pose.mesh_visible[i] = v;
            }
        }
    }

    fn matches(&self, model: &Model) -> usize {
        model.joint_names.iter().filter(|n| self.bones.contains_key(*n)).count()
            + model.materials.iter().filter(|m| self.materials.contains_key(&m.name)).count()
            + model.meshes.iter().filter(|m| self.visible.contains_key(&m.name)).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn additive_clips_change_the_pose_below() {
        let still = |v| Some(Track { times: vec![0.0], values: vec![v] });
        let turn = Quat::from_rotation_x(0.5);
        let bone = |additive, scale| BoneTrack {
            scale: still(Vec3::splat(scale)),
            rot: Some(Track { times: vec![0.0], values: vec![turn] }),
            trans: still(Vec3::ZERO),
            additive,
        };
        let below = Joint::new(Vec3::ONE, Quat::from_rotation_y(1.0), Vec3::X);
        let mut j = below;
        bone(true, 0.0).apply(0.0, &mut j);
        assert_eq!((j.scale, j.trans), (below.scale, below.trans));
        assert!(j.rot.abs_diff_eq(below.rot * Mat3::from_quat(turn), 1e-5));
        bone(false, 2.0).apply(0.0, &mut j);
        assert_eq!((j.scale, j.trans), (Vec3::splat(2.0), Vec3::ZERO));
    }

    #[test]
    fn walk_cycles_keep_only_vertical_motion() {
        let mut path = [Vec3::new(1.0, 0.0, 2.0), Vec3::new(3.0, 0.5, 9.0)];
        stay_in_place(&mut path);
        assert_eq!(path, [Vec3::new(1.0, 0.0, 2.0), Vec3::new(1.0, 0.5, 2.0)]);
    }
}
