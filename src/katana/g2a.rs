//! G2A animations: curves of the third degree for turn, place and size of bones.

use super::g1m::set_scales;
use crate::bytes::Bytes;
use crate::scene::*;
use anyhow::{Result, ensure};
use glam::{Mat3, Quat, Vec3};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Target {
    Rotation,
    Translation,
    Scale,
}

struct Track {
    joint: usize,
    target: Target,
    /// First frame of every piece of the curve
    times: Vec<u16>,
    /// Four packed factors per piece, for the powers of the time in it
    pieces: Vec<[u64; 4]>,
}

pub struct G2aClip {
    frames: f32,
    fps: f32,
    tracks: Vec<Track>,
    /// Bones and how many of them the skeleton does not have
    bones: (usize, usize),
}

/// Three numbers of 20 bits with a common exponent
fn unpack(v: u64) -> Vec3 {
    let part = |low: u32| ((v >> low << 44) as i64 >> 44) as f32;
    Vec3::new(part(40), part(20), part(0)) * 2f32.powi((v >> 60) as i32 - 15)
}

impl Track {
    fn sample(&self, frame: f32, end: f32) -> Option<Vec3> {
        let i = self.times.partition_point(|t| *t as f32 <= frame).saturating_sub(1);
        let [a, b, c, d] = self.pieces.get(i)?.map(unpack);
        let (from, to) = (self.times[i] as f32, self.times.get(i + 1).map_or(end, |t| *t as f32));
        let t = if to > from { ((frame - from) / (to - from)).clamp(0.0, 1.0) } else { 0.0 };
        Some(a + t * (b + t * (c + t * d)))
    }
}

impl G2aClip {
    /// `bones` holds the joints by the numbers the animations use for them.
    pub fn load(d: &[u8], bones: &HashMap<u16, usize>) -> Result<Self> {
        ensure!(d.magic(b"_A2G"), "keine G2A-Datei");
        ensure!(d.sub(4, 4)? == b"0400", "Diese Version der Animationen wird nicht unterstützt");
        let (fps, sizes) = (d.f32_at(12)?, d.u32_at(16)?);
        ensure!((1.0..=240.0).contains(&fps), "unplausible Bildrate");
        let (frames, list) = (sizes & 0x3FFF, (sizes >> 18 & 0x3FFC) as usize);
        let keys = d.sub(32 + list, d.u32_at(20)? as usize)?;
        let values = &d[32 + list + keys.len()..];
        let (mut tracks, mut last, mut base, mut count) = (Vec::new(), 0, 0, (0, 0));
        for i in 0..list / 4 {
            let info = d.u32_at(32 + 4 * i)?;
            // Only the last ten bits of the ascending numbers are stored.
            let id = info >> 4 & 0x3FF;
            base += if id < last { 0x400 } else { 0 };
            last = id;
            count.0 += 1;
            let Some(&joint) = u16::try_from(base + id).ok().and_then(|id| bones.get(&id)) else {
                count.1 += 1;
                continue;
            };
            let mut at = (info >> 14) as usize;
            for _ in 0..info & 15 {
                let (kind, count, first) = (keys.u16_at(at)?, keys.u16_at(at + 2)? as usize, keys.u32_at(at + 4)? as usize);
                let times: Vec<u16> = keys.sub(at + 8, 2 * count)?.as_chunks::<2>().0.iter().map(|t| u16::from_le_bytes(*t)).collect();
                at += (8 + 2 * count).next_multiple_of(4);
                let target = match kind {
                    0 => Target::Rotation,
                    1 => Target::Translation,
                    2 => Target::Scale,
                    _ => continue,
                };
                ensure!(times.is_sorted(), "ungeordnete Zeiten");
                let pieces = values.sub(first.saturating_mul(32), 32 * count)?.as_chunks::<32>().0;
                let pieces = pieces.iter().map(|p| Ok([p.u64_at(0)?, p.u64_at(8)?, p.u64_at(16)?, p.u64_at(24)?])).collect::<Result<_>>()?;
                tracks.push(Track { joint, target, times, pieces });
            }
        }
        Ok(Self { frames: frames as f32, fps, tracks, bones: count })
    }

    /// Whether the clip was made for this skeleton. Some species have more
    /// than one, whose bones share the numbers but not the places.
    pub fn fits(&self, rest: &[Joint]) -> bool {
        let places = self.tracks.iter().filter(|t| t.target == Target::Translation);
        let (mut all, mut off) = (0, 0);
        for t in places {
            let (Some(v), Some(r)) = (t.sample(0.0, self.frames), rest.get(t.joint)) else { continue };
            all += 1;
            off += (v.distance(r.trans) > 1.0 + 0.1 * r.trans.length()) as usize;
        }
        self.bones.1 * 10 <= self.bones.0 && off * 20 <= all * 13
    }

    /// Whether every bone of an object is where the clip expects it. That says
    /// little about bones at the origin, so some have to be elsewhere.
    pub fn fits_exactly(&self, rest: &[Joint]) -> bool {
        let mut known = vec![false; rest.len()];
        let mut distant = 0;
        for t in self.tracks.iter().filter(|t| t.target == Target::Translation) {
            let (Some(v), Some(r)) = (t.sample(0.0, self.frames), rest.get(t.joint)) else { continue };
            known[t.joint] = true;
            if v.distance(r.trans) > 0.5 + 0.02 * r.trans.length() {
                if t.pieces.len() == 1 {
                    return false;
                }
            } else {
                distant += (r.trans.length() > 1.0) as usize;
            }
        }
        // The root is not animated.
        self.bones.1 == 0 && distant > 0 && known.iter().skip(1).all(|k| *k)
    }
}

impl Clip for G2aClip {
    fn frames(&self) -> f32 {
        self.frames
    }
    fn fps(&self) -> f32 {
        self.fps
    }
    fn matches(&self, model: &Model) -> usize {
        self.tracks.iter().filter(|t| t.joint < model.rest.len()).count()
    }
    fn apply(&self, model: &Model, frame: f32, pose: &mut Pose) {
        let Rig::Tree(rig) = &model.rig else { return };
        // Scales in the pose include the ones of the parents.
        let own = |(j, p): (&Joint, &Option<usize>)| match p.and_then(|p| pose.joints.get(p)) {
            Some(p) if p.scale.abs().min_element() > 1e-6 => j.scale / p.scale,
            _ => j.scale,
        };
        let mut scales: Vec<Vec3> = pose.joints.iter().zip(&rig.parents).map(own).collect();
        for t in &self.tracks {
            let (Some(joint), Some(v)) = (pose.joints.get_mut(t.joint), t.sample(frame, self.frames)) else { continue };
            match t.target {
                Target::Rotation => joint.rot = Mat3::from_quat(Quat::from_scaled_axis(v)),
                Target::Translation => joint.trans = v,
                Target::Scale => scales[t.joint] = v,
            }
        }
        set_scales(&rig.parents, &scales, &mut pose.joints);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Opposite of [`unpack`] for whole numbers below 16
    fn pack(v: [i64; 3]) -> u64 {
        let part = |n: i64| (n << 15) as u64 & 0xF_FFFF;
        part(v[0]) << 40 | part(v[1]) << 20 | part(v[2])
    }

    /// A track: kind, times and the factors of every piece
    type Curve<'a> = (u16, &'a [u16], &'a [[[i64; 3]; 4]]);

    /// An animation of one track per bone.
    pub fn file(frames: u32, bones: &[(u32, Curve)]) -> Vec<u8> {
        let (mut list, mut keys, mut values) = (Vec::new(), Vec::new(), Vec::new());
        for (id, (kind, times, pieces)) in bones {
            list.extend((1 | (id & 0x3FF) << 4 | (keys.len() as u32) << 14).to_le_bytes());
            [*kind, times.len() as u16].iter().for_each(|n| keys.extend(n.to_le_bytes()));
            keys.extend((values.len() as u32 / 32).to_le_bytes());
            times.iter().for_each(|t| keys.extend(t.to_le_bytes()));
            keys.resize(keys.len().next_multiple_of(4), 0);
            pieces.iter().flatten().for_each(|v| values.extend(pack(*v).to_le_bytes()));
        }
        let mut out = b"_A2G0400\0\0\0\0".to_vec();
        out.extend(60f32.to_le_bytes());
        [frames | (list.len() as u32) << 18, keys.len() as u32, 0, 0].iter().for_each(|n| out.extend(n.to_le_bytes()));
        [out, list, keys, values].concat()
    }

    fn model() -> Model {
        crate::katana::g1m::load(&crate::katana::g1m::tests::triangle(), None, "t").unwrap().model
    }

    const Z: [i64; 3] = [0; 3];

    #[test]
    fn curves_move_the_bones() {
        // One piece rises evenly to 4, the next one is t³ on top of it.
        let place: Curve = (1, &[0, 4], &[[[0, 5, 0], [4, 0, 0], Z, Z], [[4, 5, 0], Z, Z, [1, 0, 0]]]);
        let d = file(8, &[(3, (0, &[0], &[[[0, 0, 1], Z, Z, Z]])), (0x402, place)]);
        let clip = G2aClip::load(&d, &HashMap::from([(3, 0), (0x402, 1)])).unwrap();
        let m = model();
        let at = |frame| {
            let mut p = m.rest_pose();
            clip.apply(&m, frame, &mut p);
            p.joints
        };
        assert_eq!((clip.frames(), clip.fps(), clip.matches(&m)), (8.0, 60.0, 2));
        assert_eq!([at(0.0)[1].trans, at(2.0)[1].trans, at(8.0)[1].trans].map(|v| v.x), [0.0, 2.0, 5.0]);
        assert!((at(6.0)[1].trans.x - 4.125).abs() < 1e-6);
        assert!((at(3.0)[0].rot * Vec3::X).abs_diff_eq(Vec3::new(1f32.cos(), 1f32.sin(), 0.0), 1e-5));
        assert!(clip.fits(&m.rest));
    }

    #[test]
    fn bones_are_stretched_along_their_own_axes() {
        // The first bone is squeezed along x. The second one is turned by a
        // quarter and stretched to its former size along its own x.
        let still = |v| [[v, Z, Z, Z]];
        let squeeze: Curve = (2, &[0], &still([1, 8, 8]));
        let stretch: Curve = (2, &[0], &still([8, 1, 1]));
        let bones = HashMap::from([(1, 0), (2, 1)]);
        let m = model();
        let mut p = m.rest_pose();
        p.joints[1].rot = Mat3::from_rotation_z(std::f32::consts::FRAC_PI_2);
        for clip in [file(1, &[(1, squeeze)]), file(1, &[(2, stretch)])] {
            G2aClip::load(&clip, &bones).unwrap().apply(&m, 0.0, &mut p);
        }
        assert_eq!((p.joints[0].scale, p.joints[1].scale), (Vec3::new(1.0, 8.0, 8.0), Vec3::splat(8.0)));
        let Rig::Tree(rig) = &m.rig else { panic!() };
        let world = rig.world(&p.joints)[1];
        assert!(world.transform_vector3(Vec3::X).abs_diff_eq(Vec3::Y * 8.0, 1e-4));
        // The place of the second bone, five above the first, moves along.
        assert!(world.transform_point3(Vec3::ZERO).abs_diff_eq(Vec3::Y * 40.0, 1e-4));
    }

    #[test]
    fn clips_of_other_skeletons_do_not_fit() {
        let still = |v| [[v, Z, Z, Z]];
        let load = |id, v| G2aClip::load(&file(1, &[(id, (1, &[0], &still(v)))]), &HashMap::from([(1, 1)])).unwrap();
        let rest = model().rest;
        assert_eq!([load(1, [0, 5, 0]).fits(&rest), load(1, [9, 0, 0]).fits(&rest), load(2, [0, 5, 0]).fits(&rest)], [true, false, false]);
    }

    #[test]
    fn damaged_files_are_errors() {
        let d = file(8, &[(1, (1, &[0, 4], &[[Z; 4], [Z; 4]]))]);
        let bones = HashMap::from([(1, 0)]);
        for n in 0..d.len() {
            assert!(G2aClip::load(&d[..n], &bones).is_err(), "{n}");
        }
        for i in (12..d.len()).step_by(2) {
            let mut d = d.clone();
            d[i..i + 2].copy_from_slice(&[0xFF; 2]);
            let _ = G2aClip::load(&d, &bones);
        }
    }
}
