//! Game Freak's compact skeletal motions, used next to BCH models.

use super::bch::{BoneTrack, Curve, Key};
use crate::bytes::Bytes;
use crate::scene::{Clip, Model, Pose, Rig};
use anyhow::{Context, Result, bail};
use glam::{Mat3, Mat4, Quat, Vec3};
use std::f32::consts::{FRAC_PI_2, PI};

struct Bone {
    name: String,
    /// The translation is given in model space (feet and hands).
    absolute: bool,
}

pub struct Motion {
    frames: u16,
    tracks: Vec<(String, bool, BoneTrack)>,
}

/// True if `d` looks like a pack of motions.
pub fn is_pack(d: &[u8]) -> bool {
    let (Ok(n), Ok(first)) = (d.u32_at(0), d.u32_at(4)) else { return false };
    n > 0 && n < 4096 && first == 4 * n + 8 && d.len() > first as usize
}

/// Motions with their index; gaps are left out.
pub fn pack(d: &[u8]) -> Result<Vec<(usize, Motion)>> {
    if !is_pack(d) {
        bail!("not a motion pack");
    }
    let bones = skeleton(d, d.u32_at(4)? as usize)?;
    let mut out = Vec::new();
    for i in 1..d.u32_at(0)? as usize {
        let at = d.u32_at(4 + 4 * i)? as usize;
        if at != 0 {
            out.push((i - 1, Motion::parse(d.get(at..).context("motion")?, &bones)?));
        }
    }
    Ok(out)
}

fn skeleton(d: &[u8], mut p: usize) -> Result<Vec<Bone>> {
    let n = d.u8_at(p)? as usize;
    p += 2;
    let mut bones = vec![Bone { name: "Origin".into(), absolute: false }];
    for i in 1..n {
        bones.push(Bone { name: String::new(), absolute: d.u8_at(p + 3 * (i - 1) + 1)? & 8 != 0 });
    }
    p += 3 * n.saturating_sub(1);
    for b in bones.iter_mut().skip(1) {
        let s = d.get(p..).context("bone name")?;
        let len = s.iter().position(|&c| c == 0).context("bone name")?;
        b.name = String::from_utf8_lossy(&s[..len]).into_owned();
        p += len + 1;
    }
    Ok(bones)
}

impl Motion {
    /// A stream of 3-bit codes says how each channel is stored: a frequent
    /// constant, a float, or linear or Hermite keys.
    fn parse(d: &[u8], bones: &[Bone]) -> Result<Self> {
        let (n, frames) = (d.u16_at(0)? as usize, d.u16_at(2)?);
        let mut p = 4;
        let mut codes = Vec::with_capacity(n);
        while codes.len() < n {
            let word = d.u16_at(p)? as u32 | (d.u8_at(p + 2)? as u32) << 16;
            p += 3;
            codes.extend((0..8).map(|i| word >> (3 * i) & 7).take(n - codes.len()));
        }
        let wide = frames > 255;
        if wide {
            p = p.next_multiple_of(2);
        }
        let number = |p: &mut usize| -> Result<u16> {
            *p += if wide { 2 } else { 1 };
            if wide { d.u16_at(*p - 2) } else { Ok(d.u8_at(*p - 1)? as u16) }
        };
        let mut times = Vec::new();
        for _ in codes.iter().filter(|&&c| c > 5) {
            let count = number(&mut p)?;
            let mut t = vec![0.0];
            for _ in 0..count {
                t.push(number(&mut p)? as f32);
            }
            t.push(frames as f32);
            times.push(t);
        }
        p = p.next_multiple_of(4);
        let mut times = times.into_iter();
        let mut tracks: Vec<(String, bool, BoneTrack)> = Vec::new();
        let (mut channel, mut current) = (0usize, usize::MAX);
        // The first two codes do not belong to a channel.
        for &code in codes.iter().skip(2) {
            if code == 1 {
                channel += 3;
                continue;
            }
            if channel / 9 != current {
                current = channel / 9;
                let b = bones.get(current).context("motion has too many bones")?;
                tracks.push((b.name.clone(), b.absolute, BoneTrack::default()));
            }
            let constant = |value| Curve { keys: vec![Key { frame: 0.0, value, slopes: [0.0; 2] }], mode: 0 };
            let float = |p: &mut usize| {
                *p += 4;
                d.f32_at(*p - 4)
            };
            let curve = match code {
                0 => constant(0.0),
                2 => constant(FRAC_PI_2),
                3 => constant(PI),
                4 => constant(-FRAC_PI_2),
                5 => constant(float(&mut p)?),
                _ => {
                    let mut keys = Vec::new();
                    for frame in times.next().context("key times")? {
                        let value = float(&mut p)?;
                        // Slopes are given per second.
                        let slope = if code == 7 { float(&mut p)? / 30.0 } else { 0.0 };
                        keys.push(Key { frame, value, slopes: [slope; 2] });
                    }
                    Curve { keys, mode: if code == 7 { 2 } else { 1 } }
                }
            };
            let t = &mut tracks.last_mut().context("track")?.2;
            [&mut t.trans, &mut t.rot, &mut t.scale][channel % 9 / 3][channel % 3] = curve;
            channel += 1;
        }
        Ok(Self { frames, tracks })
    }
}

impl Clip for Motion {
    fn frames(&self) -> f32 {
        self.frames as f32 + 1.0
    }
    fn fps(&self) -> f32 {
        30.0
    }
    fn apply(&self, model: &Model, frame: f32, pose: &mut Pose) {
        let joint = |n: &str| model.joint_names.iter().position(|j| j == n);
        for (name, _, t) in &self.tracks {
            if let Some(j) = joint(name) {
                t.apply(&mut pose.joints[j], frame);
            }
        }
        let Rig::Tree(rig) = &model.rig else { return };
        // Feet and hands are placed in model space; the limb above turns
        // towards them.
        for (name, _, _) in self.tracks.iter().filter(|t| t.1) {
            let Some(j) = joint(name) else { continue };
            let Some(p) = rig.parents[j] else { continue };
            let mut world = Mat4::IDENTITY;
            let mut at = rig.parents[p];
            while let Some(a) = at {
                let b = &pose.joints[a];
                world = Mat4::from_mat3_translation(b.rot, b.trans) * world;
                at = rig.parents[a];
            }
            let (target, limb) = (pose.joints[j].trans, pose.joints[p]);
            let local = world.inverse().transform_point3(target) - limb.trans;
            let rest = model.rest[j].trans;
            if local.length() < 1e-5 || rest.length() < 1e-5 {
                continue;
            }
            let has_rotation = self.tracks.iter().any(|t| {
                t.0 == model.joint_names[p] && t.2.rot.iter().any(|c| !c.keys.is_empty())
            });
            if !has_rotation {
                pose.joints[p].rot = Mat3::from_quat(Quat::from_rotation_arc(rest.normalize(), local.normalize()));
            }
            pose.joints[j].trans = pose.joints[p].rot.transpose() * local;
        }
    }
    fn matches(&self, model: &Model) -> usize {
        self.tracks.iter().filter(|t| model.joint_names.contains(&t.0)).count()
    }
}

/// Used by the probe tool to spot broken decoding.
pub fn largest_translation(m: &Motion) -> Vec3 {
    let max = |k: usize| {
        m.tracks.iter().flat_map(|t| &t.2.trans[k].keys).map(|k| k.value.abs()).fold(0.0, f32::max)
    };
    Vec3::new(max(0), max(1), max(2))
}
