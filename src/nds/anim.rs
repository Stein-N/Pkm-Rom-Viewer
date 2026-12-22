//! Nitro animations: NSBCA (joints), NSBTA (texture matrix), NSBTP (texture
//! pattern), NSBMA (material color) and NSBVA (visibility).

use super::nitro::{TexSet, block, dict, fx16, fx32, pivot, rgb5, texture_matrix};
use crate::bytes::Bytes;
use crate::scene::*;
use anyhow::{Context, Result, bail};
use glam::{Mat3, Quat, Vec3};
use std::sync::Arc;

/// Loads every clip in a Nitro animation file. Pattern clips add the
/// textures they need to `textures`.
pub fn load(file: &[u8], set: Option<&TexSet>, textures: &mut Vec<Texture>) -> Result<Vec<NamedClip>> {
    let (magic, kind): (&[u8], _) = match file.get(..4) {
        Some(b"BCA0") => (b"JNT0", "Skelett"),
        Some(b"BTA0") => (b"SRT0", "Textur-UV"),
        Some(b"BTP0") => (b"PAT0", "Texturwechsel"),
        Some(b"BMA0") => (b"MAT0", "Material"),
        Some(b"BVA0") => (b"VIS0", "Sichtbarkeit"),
        _ => bail!("not a Nitro animation"),
    };
    let b = block(file, magic)?.context("animation block missing")?;
    let mut out = Vec::new();
    for (name, p) in dict(b, 8)? {
        let a = b.get(b.u32_at(p)? as usize..).context("animation out of range")?;
        let clip: Arc<dyn Clip> = match magic {
            b"JNT0" => Arc::new(JointClip::parse(a)?),
            b"SRT0" => Arc::new(SrtClip::parse(a)?),
            b"PAT0" => Arc::new(PatternClip::parse(a, set, textures)?),
            b"MAT0" => Arc::new(MaterialClip::parse(a)?),
            _ => Arc::new(VisClip { frames: a.u16_at(4)?, nodes: a.u16_at(6)?, bits: a[12.min(a.len())..].to_vec() }),
        };
        out.push(NamedClip { name, kind, clip });
    }
    Ok(out)
}

/// DS animations run at 30 fps in the 3D scenes of these games.
const FPS: f32 = 30.0;

/// Key frames stored every 1, 2 or 4 frames, dense after `last`.
fn keyed(info: u32, frames: u16) -> (usize, usize, usize) {
    let step = 1usize << (info >> 30);
    let last = (info >> 16 & 0x1FFF) as usize;
    let n = frames as usize;
    let count = match step {
        1 => n,
        2 => last / 2 + 1 + usize::from(n > last + 1),
        _ => last / 4 + 1 + n.saturating_sub(last + 1),
    };
    (step.min(4), last, count.max(1))
}

/// Expands keyed data to one value per frame.
fn expand<T: Copy>(keys: &[T], step: usize, last: usize, frames: u16, mix: impl Fn(T, T, f32) -> T) -> Vec<T> {
    let at = |i: usize| keys[i.min(keys.len() - 1)];
    (0..frames.max(1) as usize)
        .map(|f| {
            if step == 1 || f % step == 0 && f <= last {
                at(f / step)
            } else if f > last {
                at(last / step + (f - last))
            } else {
                mix(at(f / step), at(f / step + 1), (f % step) as f32 / step as f32)
            }
        })
        .collect()
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

enum Channel<T> {
    /// Keep the model's rest value.
    Base,
    Const(T),
    Frames(Vec<T>),
}
impl<T: Copy> Channel<T> {
    fn at(&self, frame: f32, mix: impl Fn(T, T, f32) -> T) -> Option<T> {
        match self {
            Channel::Base => None,
            Channel::Const(v) => Some(*v),
            Channel::Frames(v) => {
                let i = (frame.max(0.0) as usize).min(v.len() - 1);
                let j = (i + 1).min(v.len() - 1);
                Some(mix(v[i], v[j], frame.fract()))
            }
        }
    }
}

struct JointTrack {
    trans: [Channel<f32>; 3],
    rot: Channel<Quat>,
    scale: [Channel<f32>; 3],
}

struct JointClip {
    frames: u16,
    nodes: Vec<JointTrack>,
}

impl JointClip {
    fn parse(a: &[u8]) -> Result<Self> {
        let frames = a.u16_at(4)?;
        let (rot3, rot5) = (a.u32_at(12)? as usize, a.u32_at(16)? as usize);
        let rotation = |idx: u16| -> Result<Quat> {
            let i = (idx & 0x7FFF) as usize;
            let m = if idx & 0x8000 != 0 {
                let p = rot3 + 6 * i;
                let f = a.u16_at(p)?;
                pivot((f & 15) as usize, fx16(a, p + 2)?, fx16(a, p + 4)?, f & 16 != 0, f & 32 != 0, f & 64 != 0)
            } else {
                let mut v = [0i16; 5];
                for (k, x) in v.iter_mut().enumerate() {
                    *x = a.i16_at(rot5 + 10 * i + 2 * k)?;
                }
                let low = [4, 0, 1, 2, 3].iter().fold(0i16, |acc, &k| acc << 3 | (v[k] & 7));
                let f = |x: i16| x as f32 / 4096.0;
                let r0 = Vec3::new(f(v[0] >> 3), f(v[1] >> 3), f(v[2] >> 3));
                let r1 = Vec3::new(f(v[3] >> 3), f(v[4] >> 3), f((low << 3) >> 3));
                Mat3::from_cols(r0, r1, r0.cross(r1))
            };
            Ok(to_quat(m))
        };
        let mut nodes = Vec::new();
        for n in 0..a.u16_at(6)? as usize {
            let mut p = a.u16_at(20 + 2 * n)? as usize;
            let tag = a.u32_at(p)?;
            p += 4;
            let bit = |b: u32| tag >> b & 1 != 0;
            let mut t = JointTrack {
                trans: [Channel::Base, Channel::Base, Channel::Base],
                rot: Channel::Base,
                scale: [Channel::Base, Channel::Base, Channel::Base],
            };
            if bit(0) {
                t.trans = [Channel::Const(0.0), Channel::Const(0.0), Channel::Const(0.0)];
                t.rot = Channel::Const(Quat::IDENTITY);
                t.scale = [Channel::Const(1.0), Channel::Const(1.0), Channel::Const(1.0)];
                nodes.push(t);
                continue;
            }
            // `pairs`: scale entries also store their reciprocal.
            let scalar = |p: usize, pairs: bool| -> Result<Channel<f32>> {
                let (info, ofs) = (a.u32_at(p)?, a.u32_at(p + 4)? as usize);
                let (step, last, count) = keyed(info, frames);
                let small = info >> 29 & 1 != 0;
                let stride = if small { 2 } else { 4 } * if pairs { 2 } else { 1 };
                let keys = (0..count)
                    .map(|i| if small { fx16(a, ofs + stride * i) } else { fx32(a, ofs + stride * i) })
                    .collect::<Result<Vec<_>>>()?;
                Ok(Channel::Frames(expand(&keys, step, last, frames, lerp)))
            };
            if bit(1) {
                t.trans = [Channel::Const(0.0), Channel::Const(0.0), Channel::Const(0.0)];
            } else if !bit(2) {
                for k in 0..3 {
                    if bit(3 + k as u32) {
                        t.trans[k] = Channel::Const(fx32(a, p)?);
                        p += 4;
                    } else {
                        t.trans[k] = scalar(p, false)?;
                        p += 8;
                    }
                }
            }
            if bit(6) {
                t.rot = Channel::Const(Quat::IDENTITY);
            } else if !bit(7) {
                if bit(8) {
                    t.rot = Channel::Const(rotation(a.u16_at(p)?)?);
                    p += 4;
                } else {
                    let (info, ofs) = (a.u32_at(p)?, a.u32_at(p + 4)? as usize);
                    let (step, last, count) = keyed(info, frames);
                    let keys = (0..count).map(|i| rotation(a.u16_at(ofs + 2 * i)?)).collect::<Result<Vec<_>>>()?;
                    t.rot = Channel::Frames(expand(&keys, step, last, frames, |a, b, t| a.slerp(b, t)));
                    p += 8;
                }
            }
            if bit(9) {
                t.scale = [Channel::Const(1.0), Channel::Const(1.0), Channel::Const(1.0)];
            } else if !bit(10) {
                for k in 0..3 {
                    t.scale[k] = if bit(11 + k as u32) { Channel::Const(fx32(a, p)?) } else { scalar(p, true)? };
                    p += 8;
                }
            }
            nodes.push(t);
        }
        Ok(Self { frames, nodes })
    }
}

fn to_quat(m: Mat3) -> Quat {
    // Fixed-point matrices are slightly off; orthonormalize first.
    let x = m.x_axis.normalize_or(Vec3::X);
    let z = x.cross(m.y_axis).normalize_or(Vec3::Z);
    let flip = m.determinant() < 0.0;
    let q = Quat::from_mat3(&Mat3::from_cols(x, z.cross(x), z));
    if flip { q.normalize() } else { q }
}

impl Clip for JointClip {
    fn frames(&self) -> f32 {
        self.frames as f32
    }
    fn fps(&self) -> f32 {
        FPS
    }
    fn apply(&self, _: &Model, frame: f32, pose: &mut Pose) {
        for (j, t) in pose.joints.iter_mut().zip(&self.nodes) {
            for k in 0..3 {
                if let Some(v) = t.trans[k].at(frame, lerp) {
                    j.trans[k] = v;
                }
                if let Some(v) = t.scale[k].at(frame, lerp) {
                    j.scale[k] = v;
                }
            }
            if let Some(q) = t.rot.at(frame, |a, b, t| a.slerp(b, t)) {
                j.rot = Mat3::from_quat(q);
            }
        }
    }
    fn matches(&self, model: &Model) -> usize {
        if self.nodes.len() == model.rest.len() { self.nodes.len() } else { 0 }
    }
}

struct SrtTrack {
    material: String,
    /// scale s, scale t, trans s, trans t
    v: [Channel<f32>; 4],
    rot: Channel<[f32; 2]>,
}

struct SrtClip {
    frames: u16,
    tracks: Vec<SrtTrack>,
}

impl SrtClip {
    fn parse(a: &[u8]) -> Result<Self> {
        let frames = a.u16_at(4)?;
        // In this format bit 28 selects 16-bit data and bit 29 constants.
        let key_info = |info: u32| keyed(info & 0xC000_0000 | (info & 0x1FFF) << 16, frames);
        let scalar = |p: usize| -> Result<Channel<f32>> {
            let (info, ofs) = (a.u32_at(p)?, a.u32_at(p + 4)? as usize);
            if info >> 29 & 1 != 0 {
                return Ok(Channel::Const(fx32(a, p + 4)?));
            }
            let (step, last, count) = key_info(info);
            let small = info >> 28 & 1 != 0;
            let keys = (0..count)
                .map(|i| if small { fx16(a, ofs + 2 * i) } else { fx32(a, ofs + 4 * i) })
                .collect::<Result<Vec<_>>>()?;
            Ok(Channel::Frames(expand(&keys, step, last, frames, lerp)))
        };
        let tracks = dict(a, 8)?
            .into_iter()
            .map(|(material, p)| {
                let (info, ofs) = (a.u32_at(p + 16)?, a.u32_at(p + 20)? as usize);
                let rot = if info >> 29 & 1 != 0 {
                    Channel::Const([fx16(a, p + 20)?, fx16(a, p + 22)?])
                } else {
                    let (step, last, count) = key_info(info);
                    let keys = (0..count)
                        .map(|i| Ok([fx16(a, ofs + 4 * i)?, fx16(a, ofs + 4 * i + 2)?]))
                        .collect::<Result<Vec<_>>>()?;
                    Channel::Frames(expand(&keys, step, last, frames, mix2))
                };
                let v = [scalar(p)?, scalar(p + 8)?, scalar(p + 24)?, scalar(p + 32)?];
                Ok(SrtTrack { material, v, rot })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self { frames, tracks })
    }
}

fn mix2(a: [f32; 2], b: [f32; 2], t: f32) -> [f32; 2] {
    [lerp(a[0], b[0], t), lerp(a[1], b[1], t)]
}

impl Clip for SrtClip {
    fn frames(&self) -> f32 {
        self.frames as f32
    }
    fn fps(&self) -> f32 {
        FPS
    }
    fn apply(&self, model: &Model, frame: f32, pose: &mut Pose) {
        // Offsets jump back when a scroll wraps, so do not blend frames.
        let frame = frame.floor();
        for t in &self.tracks {
            for (i, _) in model.materials.iter().enumerate().filter(|(_, m)| m.name == t.material) {
                let v = |k: usize, d| t.v[k].at(frame, lerp).unwrap_or(d);
                let r = t.rot.at(frame, mix2).unwrap_or([0.0, 1.0]);
                pose.uv[i] = texture_matrix([v(0, 1.0), v(1, 1.0)], r[0], r[1], [v(2, 0.0), v(3, 0.0)]);
            }
        }
    }
    fn matches(&self, model: &Model) -> usize {
        self.tracks.iter().filter(|t| model.materials.iter().any(|m| m.name == t.material)).count()
    }
}

struct PatternClip {
    frames: u16,
    /// Material name and (start frame, texture index) keys.
    tracks: Vec<(String, Vec<(u16, Option<usize>)>)>,
}

impl PatternClip {
    fn parse(a: &[u8], set: Option<&TexSet>, textures: &mut Vec<Texture>) -> Result<Self> {
        let frames = a.u16_at(4)?;
        let (n_tex, n_pal) = (a.u8_at(6)? as usize, a.u8_at(7)? as usize);
        let (tex_at, pal_at) = (a.u16_at(8)? as usize, a.u16_at(10)? as usize);
        let name = |base: usize, i: usize| a.fixed_str(base + 16 * i, 16);
        let mut cache = std::collections::HashMap::new();
        let mut tracks = Vec::new();
        for (material, p) in dict(a, 12)? {
            let (n, ofs) = (a.u16_at(p)? as usize, a.u16_at(p + 6)? as usize);
            let mut keys = Vec::new();
            for k in 0..n {
                let e = ofs + 4 * k;
                let (t, pl) = (a.u8_at(e + 2)? as usize, a.u8_at(e + 3)? as usize);
                let tex = *cache.entry((t, pl)).or_insert_with(|| {
                    let tex = (t < n_tex).then(|| name(tex_at, t).ok()).flatten()?;
                    let pal = (pl < n_pal).then(|| name(pal_at, pl).ok()).flatten();
                    let (image, _) = set?.decode_named(&tex, pal.as_deref()).ok()?;
                    textures.push(image);
                    Some(textures.len() - 1)
                });
                keys.push((a.u16_at(e)?, tex));
            }
            tracks.push((material, keys));
        }
        Ok(Self { frames, tracks })
    }
}

impl Clip for PatternClip {
    fn frames(&self) -> f32 {
        self.frames as f32
    }
    fn fps(&self) -> f32 {
        FPS
    }
    fn apply(&self, model: &Model, frame: f32, pose: &mut Pose) {
        for (name, keys) in &self.tracks {
            let i = keys.partition_point(|k| k.0 as f32 <= frame);
            let Some((_, Some(tex))) = keys.get(i.saturating_sub(1)) else { continue };
            for (m, _) in model.materials.iter().enumerate().filter(|(_, m)| m.name == *name) {
                pose.texture[m] = Some(*tex);
            }
        }
    }
    fn matches(&self, model: &Model) -> usize {
        self.tracks
            .iter()
            .filter(|t| t.1.iter().any(|k| k.1.is_some()) && model.materials.iter().any(|m| m.name == t.0))
            .count()
    }
}

struct MaterialClip {
    frames: u16,
    tracks: Vec<(String, Channel<[f32; 3]>, Channel<f32>)>,
}

impl MaterialClip {
    fn parse(a: &[u8]) -> Result<Self> {
        let frames = a.u16_at(4)?;
        let tracks = dict(a, 8)?
            .into_iter()
            .map(|(name, p)| {
                let info = a.u32_at(p)?;
                let diffuse = if info >> 29 & 1 != 0 {
                    Channel::Const(rgb5(info as u16))
                } else {
                    let (step, last, count) = keyed(info, frames);
                    let ofs = (info & 0xFFFF) as usize;
                    let keys = (0..count).map(|i| Ok(rgb5(a.u16_at(ofs + 2 * i)?))).collect::<Result<Vec<_>>>()?;
                    Channel::Frames(expand(&keys, step, last, frames, |a, b, t| {
                        std::array::from_fn(|k| lerp(a[k], b[k], t))
                    }))
                };
                let info = a.u32_at(p + 16)?;
                let alpha = if info >> 29 & 1 != 0 {
                    Channel::Const((info & 31) as f32 / 31.0)
                } else {
                    let (step, last, count) = keyed(info, frames);
                    let ofs = (info & 0xFFFF) as usize;
                    let keys =
                        (0..count).map(|i| Ok((a.u8_at(ofs + i)? & 31) as f32 / 31.0)).collect::<Result<Vec<_>>>()?;
                    Channel::Frames(expand(&keys, step, last, frames, lerp))
                };
                Ok((name, diffuse, alpha))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self { frames, tracks })
    }
}

impl Clip for MaterialClip {
    fn frames(&self) -> f32 {
        self.frames as f32
    }
    fn fps(&self) -> f32 {
        FPS
    }
    fn apply(&self, model: &Model, frame: f32, pose: &mut Pose) {
        for (name, diffuse, alpha) in &self.tracks {
            for (i, m) in model.materials.iter().enumerate().filter(|(_, m)| m.name == *name) {
                if let (false, Some(c)) = (m.unlit, diffuse.at(frame, |a, _, _| a)) {
                    pose.color[i][..3].copy_from_slice(&c);
                }
                if let Some(a) = alpha.at(frame, lerp) {
                    pose.color[i][3] = a;
                }
            }
        }
    }
    fn matches(&self, model: &Model) -> usize {
        self.tracks.iter().filter(|t| model.materials.iter().any(|m| m.name == t.0)).count()
    }
}

struct VisClip {
    frames: u16,
    nodes: u16,
    bits: Vec<u8>,
}

impl Clip for VisClip {
    fn frames(&self) -> f32 {
        self.frames as f32
    }
    fn fps(&self) -> f32 {
        FPS
    }
    fn apply(&self, model: &Model, frame: f32, pose: &mut Pose) {
        let Rig::Nitro(rig) = &model.rig else { return };
        let frame = (frame as usize).min(self.frames.saturating_sub(1) as usize);
        for (mesh, &node) in rig.mesh_node.iter().enumerate() {
            let bit = frame * self.nodes as usize + node;
            if let Some(b) = self.bits.get(bit / 8) {
                pose.mesh_visible[mesh] = b >> (bit % 8) & 1 != 0;
            }
        }
    }
    fn matches(&self, model: &Model) -> usize {
        if self.nodes as usize == model.rest.len() { self.nodes as usize } else { 0 }
    }
}
