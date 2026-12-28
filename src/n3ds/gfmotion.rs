//! Motions in Game Freak's own format of Sun, Moon, Ultra Sun and Ultra Moon.
//! One file moves bones, textures and the visibility of meshes. The layout
//! follows the documentation of the public domain SPICA project.

use super::bch::{BchClip, BoneTrack, Curve, Dense, Key};
use crate::bytes::Bytes;
use anyhow::{Result, ensure};
use glam::{Quat, Vec3};

pub const MAGIC: u32 = 0x0006_0000;

/// Motion with the number of frames it lasts
pub fn parse(d: &[u8]) -> Result<BchClip> {
    ensure!(d.u32_at(0)? == MAGIC, "no motion");
    let count = d.u32_at(4)?;
    ensure!(count < 16, "too many sections");
    let mut out = BchClip::default();
    let mut frames = 0;
    for i in 0..count as usize {
        let (kind, at) = (d.u32_at(8 + 12 * i)?, d.u32_at(16 + 12 * i)? as usize);
        match kind {
            0 => {
                frames = d.u32_at(at)?;
                ensure!(frames < 65536, "too long");
                out.frames = frames as f32;
            }
            1 => bones(d, at, frames, &mut out)?,
            3 => textures(d, at, frames, &mut out)?,
            6 => meshes(d, at, frames, &mut out)?,
            _ => {}
        }
    }
    Ok(out)
}

/// Names with their length in front, and where the data behind them starts
fn names(d: &[u8], at: usize, count: usize, length: usize) -> Result<(Vec<String>, usize)> {
    ensure!(count < 4096, "too many names");
    let mut p = at;
    let list = (0..count).map(|_| {
        let n = d.u8_at(p)? as usize;
        p += 1 + n;
        Ok(String::from_utf8_lossy(d.sub(p - n, n)?).into_owned())
    });
    Ok((list.collect::<Result<_>>()?, at + length))
}

/// Curves of a list of channels; three bits say how each is stored.
fn curves<const N: usize>(d: &[u8], p: &mut usize, frames: u32) -> Result<([Curve; N], u32)> {
    let (flags, length) = (d.u32_at(*p)?, d.u32_at(*p + 4)? as usize);
    *p += 8;
    let end = *p + length;
    let mut out: [Curve; N] = std::array::from_fn(|_| Curve::default());
    for (i, c) in out.iter_mut().enumerate() {
        *c = curve(d, p, flags >> (3 * i) & 7, frames)?;
    }
    *p = end;
    Ok((out, flags))
}

fn curve(d: &[u8], p: &mut usize, code: u32, frames: u32) -> Result<Curve> {
    let mut float = |p: &mut usize| {
        *p += 4;
        d.f32_at(*p - 4)
    };
    if code == 3 {
        return Ok(Curve { keys: vec![Key { frame: 0.0, value: float(p)?, slopes: [0.0; 2] }], mode: 0 });
    }
    if code != 4 && code != 5 {
        return Ok(Curve::default());
    }
    let count = d.u32_at(*p)? as usize;
    ensure!(count < 65536, "too many keys");
    *p += 4;
    let wide = frames > 255;
    let mut times = Vec::with_capacity(count);
    for i in 0..count {
        times.push(if wide { d.u16_at(*p + 2 * i)? as f32 } else { d.u8_at(*p + i)? as f32 });
    }
    *p = (*p + count * if wide { 2 } else { 1 }).next_multiple_of(4);
    let mut keys = Vec::with_capacity(count);
    if code == 5 {
        for frame in times {
            let (value, slope) = (float(p)?, float(p)?);
            keys.push(Key { frame, value, slopes: [slope; 2] });
        }
    } else {
        let [scale, offset, steep, flat] = [float(p)?, float(p)?, float(p)?, float(p)?];
        for frame in times {
            let part = |at: usize| Ok::<_, anyhow::Error>(d.u16_at(at)? as f32 / 65535.0);
            let (value, slope) = (part(*p)? * scale + offset, part(*p + 2)? * steep + flat);
            *p += 4;
            keys.push(Key { frame, value, slopes: [slope; 2] });
        }
    }
    Ok(Curve { keys, mode: 2 })
}

fn bones(d: &[u8], at: usize, frames: u32, out: &mut BchClip) -> Result<()> {
    let (list, mut p) = names(d, at + 8, d.u32_at(at)? as usize, d.u32_at(at + 4)? as usize)?;
    for name in list {
        let (c, flags) = curves::<9>(d, &mut p, frames)?;
        let [sx, sy, sz, rx, ry, rz, tx, ty, tz] = c;
        let mut rot = [rx, ry, rz];
        // Without this bit the three values are an axis as long as half of the angle.
        if flags >> 31 == 0 && rot.iter().any(|c| !c.keys.is_empty()) {
            let turn = |f: u32| {
                let v = Vec3::from(rot.each_ref().map(|c| c.at(f as f32).unwrap_or(0.0)));
                Quat::from_scaled_axis(2.0 * v)
            };
            let still = rot.iter().all(|c| c.keys.len() < 2);
            let turns = (0..if still { 1 } else { frames + 1 }).map(|f| Dense { rot: Some(turn(f)), ..Dense::default() }).collect();
            out.dense.push((name.clone(), turns));
            rot = Default::default();
        }
        out.bones.push((name, BoneTrack { scale: [sx, sy, sz], rot, trans: [tx, ty, tz] }));
    }
    Ok(())
}

fn textures(d: &[u8], at: usize, frames: u32, out: &mut BchClip) -> Result<()> {
    let count = d.u32_at(at)? as usize;
    ensure!(count < 4096, "too many materials");
    let (list, mut p) = names(d, at + 8 + 4 * count, count, d.u32_at(at + 4)? as usize)?;
    for (i, name) in list.into_iter().enumerate() {
        for _ in 0..d.u32_at(at + 8 + 4 * i)?.min(3) {
            let unit = d.u32_at(p)? as usize;
            p += 4;
            let (curves, _) = curves::<5>(d, &mut p, frames)?;
            if unit < 3 {
                out.uv.push((name.clone(), unit, curves));
            }
        }
    }
    Ok(())
}

fn meshes(d: &[u8], at: usize, frames: u32, out: &mut BchClip) -> Result<()> {
    let (list, mut p) = names(d, at + 8, d.u32_at(at)? as usize, d.u32_at(at + 4)? as usize)?;
    let count = frames as usize + 1;
    for name in list {
        let bits = d.sub(p, count.div_ceil(8))?;
        out.visible.push((name, (0..count).map(|f| bits[f / 8] >> (f % 8) & 1 != 0).collect()));
        p += count.div_ceil(8);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bones_textures_and_meshes_move() {
        let word = |v: u32| v.to_le_bytes();
        let float = |v: f32| v.to_le_bytes();
        let mut d: Vec<u8> = [MAGIC, 4, 0, 4, 56, 1, 0, 60, 3, 0, 0, 6, 0, 0].iter().flat_map(|v| word(*v)).collect();
        d.extend(word(10));
        // A bone: constant scale x, turned around y by half a turn, x from 0 to 1 in two keys
        let codes = 3 | 3 << 12 | 5 << 18;
        for part in [&word(1)[..], &word(4), b"\x03Hip", &word(codes), &word(32), &float(2.0), &float(std::f32::consts::FRAC_PI_2), &word(2), &[0, 10, 0, 0], &float(0.0), &float(0.1), &float(1.0), &float(0.1)] {
            d.extend(part);
        }
        let at = d.len() as u32;
        d[40..44].copy_from_slice(&word(at));
        for part in [&word(1)[..], &word(4), &word(1), b"\x03Eye", &word(1), &word(3 << 9), &word(4), &float(0.5)] {
            d.extend(part);
        }
        let at = d.len() as u32;
        d[52..56].copy_from_slice(&word(at));
        for part in [&word(1)[..], &word(4), b"\x03Lid", &[0b11, 0b100]] {
            d.extend(part);
        }
        let c = parse(&d).unwrap();
        let track = &c.bones[0].1;
        assert_eq!((c.frames, track.scale[0].at(3.0), track.scale[1].at(3.0)), (10.0, Some(2.0), None));
        assert!((track.trans[0].at(5.0).unwrap() - 0.5).abs() < 1e-4);
        let turned = c.dense[0].1[0].rot.unwrap() * Vec3::X;
        assert!((turned + Vec3::X).length() < 1e-4);
        assert_eq!((c.uv[0].0.as_str(), c.uv[0].1, c.uv[0].2[3].at(0.0)), ("Eye", 1, Some(0.5)));
        assert_eq!((c.visible[0].1[1], c.visible[0].1[2], c.visible[0].1[10]), (true, false, true));
    }
}
