//! GFBANM animations: bones, materials and visibility in one FlatBuffer.

use super::paint::{placement, transform};
use crate::scene::*;
use crate::switch::anim::{Track, lerp, quat, stay_in_place, track, vec3};
use crate::switch::flat::{self, Table};
use anyhow::{Result, bail};
use glam::{Mat3, Quat, Vec3};
use std::collections::HashMap;

struct BoneTrack {
    scale: Option<Track<Vec3>>,
    rot: Option<Track<Quat>>,
    trans: Option<Track<Vec3>>,
}

struct MaterialTrack {
    values: HashMap<String, Track<f32>>,
}

#[derive(Default)]
pub struct GfClip {
    frames: f32,
    fps: f32,
    /// First bone of the file, usually named like the model
    root: Option<String>,
    bones: HashMap<String, BoneTrack>,
    materials: HashMap<String, MaterialTrack>,
    visible: HashMap<String, Track<bool>>,
}

/// A single value or key frames. A missing value stands for zero.
fn number(t: &Table) -> Option<Track<f32>> {
    if t.u8(1, 0) == 1 {
        return Some(Track { times: vec![0.0], values: vec![t.table(2)?.f32(0, 0.0)] });
    }
    track(t, 1, 4, |b| Some(f32::from_le_bytes(b.get(..4)?.try_into().ok()?)))
}

/// Pictures of a face lie side by side in one texture. Jumps from one to
/// another within a frame must not show what is between them.
fn step(a: f32, b: f32, t: f32) -> f32 {
    if (a - b).abs() > 0.1 { a } else { lerp(a, b, t) }
}

/// Visibility: one bit per frame or key
fn shown(t: &Table) -> Option<Track<bool>> {
    let body = t.table(2)?;
    let bits = |field: usize, count: usize| -> Vec<bool> {
        let list = body.vec(field);
        (0..count.min(list.len * 8)).map(|i| list.u8(i / 8) >> (i % 8) & 1 != 0).collect()
    };
    Some(match t.u8(1, 0) {
        1 => Track { times: vec![0.0], values: vec![body.u8(0, 0) != 0] },
        2 => {
            let values = bits(0, usize::MAX);
            Track { times: (0..values.len()).map(|i| i as f32).collect(), values }
        }
        k @ (3 | 4) => {
            let keys = body.vec(0);
            let mut times: Vec<f32> = (0..keys.len).map(|i| if k == 3 { keys.u16(i) as f32 } else { keys.u8(i) as f32 }).collect();
            let values = bits(1, times.len());
            times.truncate(values.len());
            Track { times, values }
        }
        _ => return None,
    })
}

impl GfClip {
    pub fn load(d: &[u8]) -> Result<Self> {
        let root = flat::root(d)?;
        let mut clip = Self { fps: 30.0, ..Default::default() };
        let mut looping = false;
        if let Some(info) = root.table(0) {
            looping = info.u32(0, 0) != 0;
            clip.frames = info.u32(1, 1).min(1 << 20) as f32;
            clip.fps = info.u32(2, 30).clamp(1, 240) as f32;
        }
        for t in root.table(1).into_iter().flat_map(|a| a.vec(0).tables()) {
            let Some(name) = t.str(0) else { continue };
            let bone = BoneTrack { scale: track(&t, 1, 12, vec3), rot: track(&t, 3, 6, quat), trans: track(&t, 5, 12, vec3) };
            clip.root.get_or_insert_with(|| name.to_owned());
            clip.bones.insert(name.to_owned(), bone);
        }
        for t in root.table(2).into_iter().flat_map(|a| a.vec(0).tables()) {
            let Some(name) = t.str(0) else { continue };
            // Values that do not change are the same as in the model, or belong
            // to a look the model does not have.
            let values = t.vec(2).tables().filter_map(|v| Some((v.str(0)?.to_owned(), number(&v)?))).collect();
            clip.materials.insert(name.to_owned(), MaterialTrack { values });
        }
        for t in root.table(3).into_iter().flat_map(|a| a.vec(0).tables()) {
            if let (Some(name), Some(track)) = (t.str(0), shown(&t)) {
                clip.visible.insert(name.to_owned(), track);
            }
        }
        if clip.bones.is_empty() && clip.materials.is_empty() && clip.visible.is_empty() {
            bail!("animation has no tracks");
        }
        // A walk would jump back at the end of every round.
        if let (true, Some(t)) = (looping, clip.bones.get_mut("Origin").and_then(|b| b.trans.as_mut())) {
            stay_in_place(&mut t.values);
        }
        Ok(clip)
    }

    pub fn root(&self) -> Option<&str> {
        self.root.as_deref()
    }

    pub fn moves_bones(&self) -> bool {
        !self.bones.is_empty()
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
}

impl Clip for GfClip {
    fn frames(&self) -> f32 {
        self.frames.max(1.0)
    }
    fn fps(&self) -> f32 {
        self.fps
    }

    fn apply(&self, model: &Model, frame: f32, pose: &mut Pose) {
        let mix = |a: Vec3, b: Vec3, t: f32| a.lerp(b, t);
        for (i, name) in model.joint_names.iter().enumerate() {
            let Some(t) = self.bones.get(name) else { continue };
            let j = &mut pose.joints[i];
            j.scale = t.scale.as_ref().and_then(|t| t.sample(frame, mix)).unwrap_or(j.scale);
            j.trans = t.trans.as_ref().and_then(|t| t.sample(frame, mix)).unwrap_or(j.trans);
            j.rot = t.rot.as_ref().and_then(|t| t.sample(frame, |a, b, t| a.slerp(b, t))).map_or(j.rot, Mat3::from_quat);
        }
        for (i, m) in model.materials.iter().enumerate() {
            let Some(t) = self.materials.get(&m.name) else { continue };
            let rest = &m.placements[0];
            let moved = placement(&|n| t.values.get(n)?.sample(frame, step), 0);
            if rest.tool == 1 {
                // The baked picture already contains the placement at rest.
                let shift = |k: usize| (moved.translation[k] - rest.translation[k]) / rest.scale[k].abs().max(1e-3) * rest.scale[k].signum();
                pose.uv[i].x[2] = m.uv.x[2] + shift(0);
                pose.uv[i].y[2] = m.uv.y[2] - shift(1);
            } else if t.values.keys().any(|k| k.contains("ranslat")) {
                pose.uv[i] = transform(&moved);
            }
            if let Some(a) = ["OnGameAlpha", "OpacityScale", "Transparent"].iter().find_map(|n| t.values.get(*n)?.sample(frame, lerp)) {
                pose.color[i][3] = m.color[3] * a.clamp(0.0, 1.0);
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

/// Animations a configuration lists: name and file
pub fn listed(config: &[u8]) -> Result<Vec<(String, String)>> {
    let row = |t: Table| Some((t.str(0)?.to_owned(), t.str(1)?.to_owned()));
    Ok(flat::root(config)?.table(6).map(|t| t.vec(0).tables().filter_map(row).collect()).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::super::build::{Field::*, file};
    use super::*;

    fn clip() -> Vec<u8> {
        // Two keys for the position, a fixed value for the material
        let mut path = Vec::new();
        [0.0f32, 0.0, 0.0, 4.0, 2.0, 0.0].iter().for_each(|v| path.extend(v.to_le_bytes()));
        let values: Vec<_> = vec![vec![Text("ColorUVTranslateU"), Byte(1), Table(vec![Floats(vec![0.5])])], vec![Text("ColorUVScaleU"), Byte(1), Table(vec![Floats(vec![2.0])])]];
        file(vec![
            Table(vec![None, Int(11), Int(60)]),
            Table(vec![Tables(vec![vec![Text("Waist"), None, None, None, None, Byte(4), Table(vec![Bytes(vec![0, 10]), Bytes(path)])]])]),
            Table(vec![Tables(vec![vec![Text("eye"), None, Tables(values)]])]),
            Table(vec![Tables(vec![vec![Text("tail"), Byte(4), Table(vec![Bytes(vec![0, 5]), Bytes(vec![0b10])])]])]),
        ])
    }

    #[test]
    fn tracks_move_bones_textures_and_visibility() {
        let c = GfClip::load(&clip()).unwrap();
        assert_eq!((c.frames(), c.fps(), c.root()), (11.0, 60.0, Some("Waist")));
        // The list of positions counts bytes here, only its first two are read.
        let at = |f: f32| c.bones["Waist"].trans.as_ref().and_then(|t| t.sample(f, |a, b, t| a.lerp(b, t)));
        assert_eq!((at(5.0), at(20.0)), (Some(Vec3::new(2.0, 1.0, 0.0)), Some(Vec3::new(4.0, 2.0, 0.0))));
        let seen = |f: f32| c.visible["tail"].sample(f, |a, _, _| a);
        assert_eq!([seen(0.0), seen(4.0), seen(5.0)], [Some(false), Some(false), Some(true)]);

        let mut model = Model {
            name: String::new(), vertices: Vec::new(), indices: Vec::new(), meshes: Vec::new(), textures: Vec::new(),
            materials: vec![Material { name: "eye".into(), ..Default::default() }],
            joint_names: Vec::new(), rest: Vec::new(), rig: Rig::Tree(TreeRig::default()),
        };
        // Half a texture is a quarter of the baked picture of twice the width.
        model.materials[0].placements[0] = Placement { tool: 1, scale: [2.0, 1.0], ..Default::default() };
        let mut pose = model.rest_pose();
        c.apply(&model, 0.0, &mut pose);
        assert_eq!(pose.uv[0].x, [1.0, 0.0, 0.25]);
    }

    #[test]
    fn pictures_of_a_face_do_not_mix() {
        assert_eq!((step(0.0, 0.5, 0.5), step(0.0, 0.02, 0.5)), (0.0, 0.01));
    }

    #[test]
    fn damaged_animations_do_not_panic() {
        let d = clip();
        for end in 0..d.len() {
            let _ = GfClip::load(&d[..end]);
        }
        for i in 0..d.len() {
            let mut broken = d.clone();
            broken[i] = 0xFF;
            let _ = (GfClip::load(&broken), listed(&broken));
        }
    }

    #[test]
    fn configurations_name_their_files() {
        let mut fields: Vec<_> = (0..6).map(|_| None).collect();
        fields.push(Table(vec![Tables(vec![vec![Text("wait01"), Text("pm0001_00_wait01.gfbanm")]])]));
        assert_eq!(listed(&file(fields)).unwrap(), [("wait01".to_owned(), "pm0001_00_wait01.gfbanm".to_owned())]);
    }
}
