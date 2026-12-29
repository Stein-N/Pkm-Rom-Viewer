//! BCH, the binary CTR H3D format of Nintendo's 3DS SDK: models, textures and
//! animations. Geometry and textures are described by GPU command lists.
//! The layout follows the documentation of the public domain SPICA project.

use super::combiner::{self, Combiner, Share, Unit, rgba};
use crate::bytes::Bytes;
use crate::scene::*;
use anyhow::{Context, Result, bail};
use glam::{EulerRot, Mat3, Mat4, Quat, Vec3};
use std::collections::HashMap;

/// A BCH file with all pointers made absolute.
pub struct Bch {
    d: Vec<u8>,
    contents: usize,
    commands: std::ops::Range<usize>,
    /// X and Y keep the settings of the textures inside of a material.
    old: bool,
}

/// Content tables in file order.
#[derive(Clone, Copy)]
pub enum Kind {
    Model = 0,
    Texture = 3,
    Skeletal = 8,
    Material = 9,
    Visibility = 10,
}

impl Bch {
    pub fn parse(src: &[u8]) -> Result<Self> {
        if !src.magic(b"BCH\0") {
            bail!("not a BCH file");
        }
        let version = src.u8_at(4)?;
        let ext = version >= 0x21;
        if version < 7 {
            bail!("BCH version {version:#x} is not supported");
        }
        let at = |i: usize| src.u32_at(8 + 4 * i).map(|v| v as usize);
        let (contents, strings, commands, raw) = (at(0)?, at(1)?, at(2)?, at(3)?);
        let (raw_ext, reloc, sizes) = if ext { (at(4)?, at(5)?, 6) } else { (0, at(4)?, 5) };
        let command_len = at(sizes + 2)?;
        let reloc_len = at(sizes + if ext { 5 } else { 4 })?;
        let mut d = src.to_vec();
        for i in 0..reloc_len / 4 {
            let v = src.u32_at(reloc + 4 * i)?;
            let (mut p, target, source) = ((v & 0x1FF_FFFF) as usize, v >> 25 & 15, v >> 29);
            if target != 1 {
                p *= 4;
            }
            let base = match source {
                0 => contents,
                1 => strings,
                2 | 3 => commands,
                _ => continue,
            };
            let (add, wide) = match target {
                0 => (contents, false),
                1 => (strings, false),
                2 | 3 => (commands, false),
                4..=6 | 8 => (raw, false),
                7 => (raw, true),
                9..=11 | 13 => (raw_ext, false),
                12 => (raw_ext, true),
                _ => continue,
            };
            let p = base + p;
            // The top bit marks 16-bit index buffers.
            let new = (d.u32_at(p)?.wrapping_add(add as u32)) | if wide { 1 << 31 } else { 0 };
            d[p..p + 4].copy_from_slice(&new.to_le_bytes());
        }
        Ok(Self { d, contents, commands: commands..commands + command_len, old: !ext })
    }

    fn ptr(&self, p: usize) -> Result<usize> {
        Ok(self.d.u32_at(p)? as usize)
    }
    fn string(&self, p: usize) -> Result<String> {
        let at = self.ptr(p)?;
        if at == 0 {
            return Ok(String::new());
        }
        let s = self.d.get(at..).context("string")?;
        let end = s.iter().take(256).position(|&b| b == 0).unwrap_or(0);
        Ok(String::from_utf8_lossy(&s[..end]).into_owned())
    }
    fn vec3(&self, p: usize) -> Result<Vec3> {
        Ok(Vec3::new(self.d.f32_at(p)?, self.d.f32_at(p + 4)?, self.d.f32_at(p + 8)?))
    }

    pub fn count(&self, kind: Kind) -> usize {
        self.d.u32_at(self.contents + 12 * kind as usize + 4).unwrap_or(0).min(4096) as usize
    }
    fn entry(&self, kind: Kind, i: usize) -> Result<usize> {
        if i >= self.count(kind) {
            bail!("no such entry");
        }
        self.ptr(self.ptr(self.contents + 12 * kind as usize)? + 4 * i)
    }

    pub fn model_names(&self) -> Vec<String> {
        (0..self.count(Kind::Model)).filter_map(|i| self.string(self.entry(Kind::Model, i).ok()? + 132).ok()).collect()
    }
    pub fn texture_names(&self) -> Vec<String> {
        (0..self.count(Kind::Texture)).filter_map(|i| self.string(self.entry(Kind::Texture, i).ok()? + 28).ok()).collect()
    }

    fn commands(&self, p: usize) -> Result<Vec<(u32, u32)>> {
        let (at, words) = (self.ptr(p)?, self.d.u32_at(p + 4)? as usize);
        commands(self.d.sub(at, words * 4)?)
    }

    // ------------------------------------------------------------ textures

    pub fn texture(&self, i: usize) -> Result<Texture> {
        let e = self.entry(Kind::Texture, i)?;
        let name = self.string(e + 28)?;
        let (mut size, mut at) = (0, 0);
        for (reg, v) in self.commands(e)? {
            match reg {
                0x82 => size = v,
                0x85 => at = v as usize,
                _ => {}
            }
        }
        let (w, h) = ((size >> 16 & 0x7FF) as usize, (size & 0x7FF) as usize);
        if w == 0 || h == 0 || w % 8 != 0 || h % 8 != 0 {
            bail!("{name}: size {w}x{h}");
        }
        let format = self.d.u8_at(e + 24)?;
        let (rgba, label) = decode_texture(self.d.get(at..).context("texture data")?, w, h, format)?;
        Ok(Texture { name, width: w as u32, height: h as u32, rgba, format: label.into() })
    }

    // -------------------------------------------------------------- models

    /// `find` supplies textures that are stored elsewhere.
    pub fn model(&self, i: usize, find: &mut dyn FnMut(&str) -> Option<Texture>) -> Result<Model> {
        let m = self.entry(Kind::Model, i)?;
        let name = self.string(m + 132)?;

        let (bones, n) = (self.ptr(m + 112)?, self.d.u32_at(m + 116)?.min(1024) as usize);
        let (mut joint_names, mut rest) = (Vec::new(), Vec::new());
        let mut rig = TreeRig::default();
        for b in (0..n).map(|k| bones + 100 * k) {
            let r = self.vec3(b + 20)?;
            let rot = Quat::from_euler(EulerRot::ZYX, r.z, r.y, r.x);
            let parent = self.d.i16_at(b + 4)?;
            joint_names.push(self.string(b + 92)?);
            rest.push(Joint::new(self.vec3(b + 8)?, rot, self.vec3(b + 32)?));
            rig.parents.push((parent >= 0 && (parent as usize) < n).then_some(parent as usize));
            rig.scale_compensate.push(self.d.u32_at(b)? >> 22 & 1 != 0);
        }
        // Slots 0..n deform vertices given in the rest pose, n..2n move
        // vertices given in the space of a bone.
        let world = rig.world(&rest);
        let inverse = |m: &Mat4| if m.determinant().abs() > 1e-12 { m.inverse() } else { Mat4::IDENTITY };
        rig.skin = world.iter().enumerate().map(|(j, m)| (j, inverse(m))).collect();
        rig.skin.extend((0..n).map(|j| (j, Mat4::IDENTITY)));

        let mut known: HashMap<String, Option<Texture>> = HashMap::new();
        let mut get = |name: &str| known.entry(name.to_owned()).or_insert_with(|| find(name)).clone();
        let (list, count) = (self.ptr(m + 52)?, self.d.u32_at(m + 56)?.min(1024) as usize);
        let materials_at = list;
        let (mut materials, mut textures) = (Vec::new(), Vec::new());
        let mut vertex_colors = Vec::new();
        for k in 0..count {
            let (mut material, image, colored) = self.material(list + self.material_size() * k, &mut get, Look::default())?;
            if let Some(t) = image {
                // Materials often differ only in their lighting.
                let same = |x: &Texture| x.name == t.name && x.rgba == t.rgba;
                material.texture = Some(textures.iter().position(same).unwrap_or_else(|| {
                    textures.push(t);
                    textures.len() - 1
                }));
            }
            materials.push(material);
            vertex_colors.push(colored);
        }
        if materials.is_empty() {
            materials.push(Material::default());
        }

        let node_names = self.names(self.ptr(m + 140)?).unwrap_or_default();
        let (list, count) = (self.ptr(m + 64)?, self.d.u32_at(m + 68)?.min(4096) as usize);
        let mut out = Model {
            name, vertices: Vec::new(), indices: Vec::new(), meshes: Vec::new(), materials, textures, joint_names,
            rest, rig: Rig::Tree(rig),
        };
        for k in 0..count {
            self.mesh(list + 56 * k, n, &node_names, &mut out).with_context(|| format!("mesh {k}"))?;
        }
        finish(&mut out, &vertex_colors, &mut |k, look| Ok(self.material(materials_at + self.material_size() * k, &mut get, look)?.1))?;
        Ok(out)
    }

    /// Names stored in a Patricia tree, in index order.
    fn names(&self, tree: usize) -> Result<Vec<String>> {
        let (mut out, mut last, mut i) = (Vec::new(), 0, 0);
        while tree != 0 && i <= last && i < 4096 {
            let node = tree + 12 * i;
            last = last.max(self.d.u16_at(node + 4)? as usize).max(self.d.u16_at(node + 6)? as usize);
            if i > 0 {
                out.push(self.string(node + 8)?);
            }
            i += 1;
        }
        Ok(out)
    }

    fn material_size(&self) -> usize {
        if self.old { 88 } else { 44 }
    }

    /// Textures, constants and combiner stages of the materials of a model, for the probe tool
    pub fn explain(&self, i: usize) -> Result<String> {
        let m = self.entry(Kind::Model, i)?;
        let (list, count) = (self.ptr(m + 52)?, self.d.u32_at(m + 56)?.min(1024) as usize);
        let mut out = String::new();
        for p in (0..count).map(|k| list + self.material_size() * k) {
            let params = self.ptr(p)?;
            let names = p + if self.old { 72 } else { 28 };
            out += &format!("{}\n", self.string(names + 12)?);
            for t in 0..3 {
                let c = params + 12 + 24 * t;
                out += &format!("  unit {t} {:?} mapping {} scale {} {}\n", self.string(names + 4 * t)?, self.d.u8_at(c + 2)?, self.d.f32_at(c + 4)?, self.d.f32_at(c + 8)?);
            }
            let words: Vec<String> = (0..11).map(|k| Ok(format!("{:08x}", self.d.u32_at(params + 88 + 4 * k)?))).collect::<Result<_>>()?;
            out += &format!("  constants {}\n", words.join(" "));
            let state = (164..240).step_by(4).map(|o| params + o).find(|&o| {
                let at = self.d.u32_at(o).unwrap_or(0) as usize;
                self.commands.contains(&at) && self.d.u32_at(o + 4).is_ok_and(|n| n > 0 && n < 4096)
            });
            let Some(o) = state else { continue };
            out += &format!("  assigned {:08x}\n", self.d.u32_at(o - 8)?);
            for (reg, v) in self.commands(o)?.into_iter().filter(|c| (0xC0..=0x104).contains(&c.0) || (0x1C0..0x1E0).contains(&c.0)) {
                out += &format!("  {reg:03x}={v:08x}");
            }
            out.push('\n');
        }
        Ok(out)
    }

    fn placement(&self, c: usize) -> Result<Placement> {
        Ok(Placement {
            tool: self.d.u8_at(c + 1)?,
            scale: [self.d.f32_at(c + 4)?, self.d.f32_at(c + 8)?],
            rotation: self.d.f32_at(c + 12)?,
            translation: [self.d.f32_at(c + 16)?, self.d.f32_at(c + 20)?],
        })
    }

    /// Returns the material, its flattened texture and whether vertex colors
    /// contribute.
    fn material(
        &self, p: usize, get: &mut dyn FnMut(&str) -> Option<Texture>, look: Look,
    ) -> Result<(Material, Option<Texture>, Colors)> {
        let params = self.ptr(p)?;
        // Settings of the textures, then the names
        let (mapper, names) = if self.old { (p + 24, p + 72) } else { (self.ptr(p + 24)?, p + 28) };
        let mut paint = Paint { name: self.string(names + 12)?, ..Default::default() };
        for (i, u) in paint.units.iter_mut().enumerate() {
            let c = params + 12 + 24 * i;
            *u = Slot {
                texture: self.string(names + 4 * i)?,
                placement: self.placement(c)?,
                wrap: [1, 2].map(|o| wrap(self.d.u8_at(mapper + 16 * i + o).unwrap_or(2) as u32)),
                mapped: self.d.u8_at(c + 2)? == 0,
            };
        }
        // The render state is a command list whose position depends on the
        // converter version, so look for the first pointer to one.
        let state = (164..240).step_by(4).map(|o| params + o).find(|&o| {
            let at = self.d.u32_at(o).unwrap_or(0) as usize;
            self.commands.contains(&at) && self.d.u32_at(o + 4).is_ok_and(|n| n > 0 && n < 4096)
        });
        let commands = state.map(|o| self.commands(o)).transpose()?.unwrap_or_default();
        commands.into_iter().for_each(|(reg, v)| paint.command(reg, v));
        // Constant colors are assigned to stages in the word before the
        // polygon offset, which precedes the command list.
        if let Some(o) = state {
            let assigned = self.d.u32_at(o - 8)?;
            for stage in 0..6 {
                let slot = match assigned >> (4 * stage) & 15 {
                    n @ 0..=5 => 5 + n,
                    n @ 6..=10 => n - 6,
                    _ => continue,
                };
                paint.combiner.set_constant(stage, rgba(self.d.u32_at(params + 88 + 4 * slot as usize)?));
            }
        }
        paint.diffuse = self.d.u32_at(params + 92)?.to_le_bytes();
        Ok(paint.bake(get, look))
    }

    fn mesh(&self, p: usize, bones: usize, nodes: &[String], out: &mut Model) -> Result<()> {
        let material = (self.d.u16_at(p)? as usize).min(out.materials.len() - 1);
        let node = self.d.u16_at(p + 4)? as usize;
        let unit = out.materials[material].unit as u64;
        let name = nodes.get(node).cloned().unwrap_or_else(|| format!("mesh_{node}"));

        let layout = Layout::parse(&self.commands(p + 8)?, None);
        if layout.stride == 0 {
            return Ok(());
        }

        let (list, count) = (self.ptr(p + 16)?, self.d.u32_at(p + 20)?.min(1024) as usize);
        for s in (0..count).map(|k| list + 52 * k) {
            let smooth = self.d.u8_at(s)? == 1;
            let table = (0..20).map(|i| self.d.u16_at(s + 4 + 2 * i)).collect::<Result<Vec<_>>>()?;
            let (mut at, mut n, mut mode) = (0u32, 0usize, 0);
            for (reg, v) in self.commands(s + 44)? {
                match reg {
                    0x227 => at = v,
                    0x228 => n = v as usize,
                    0x25E => mode = v >> 8 & 3,
                    _ => {}
                }
            }
            let (wide, at) = (at >> 31 != 0, (at & 0x7FFF_FFFF) as usize);
            let raw = (0..n)
                .map(|i| {
                    Ok(if wide { self.d.u16_at(at + 2 * i)? as u32 } else { self.d.u8_at(at + i)? as u32 })
                })
                .collect::<Result<Vec<u32>>>()?;
            let skin = match (bones, smooth) {
                (0, _) => Skin::Fixed,
                (n, true) => Skin::Smooth(n),
                (n, false) => Skin::Rigid(n),
            };
            layout.add(&self.d[layout.address.min(self.d.len())..], &raw, mode, &table, skin, (&name, material, unit), out)?;
        }
        Ok(())
    }

    // ---------------------------------------------------------- animations

    pub fn clips(&self) -> Vec<(String, BchClip)> {
        [Kind::Skeletal, Kind::Material, Kind::Visibility]
            .into_iter()
            .flat_map(|k| (0..self.count(k)).filter_map(move |i| self.clip(k, i).ok()))
            .collect()
    }

    fn clip(&self, kind: Kind, i: usize) -> Result<(String, BchClip)> {
        let a = self.entry(kind, i)?;
        let mut clip = BchClip { frames: self.d.f32_at(a + 8)?, ..Default::default() };
        if matches!(kind, Kind::Material) {
            let (list, n) = (self.ptr(a + 24)?, self.d.u32_at(a + 28)?.min(1024) as usize);
            clip.textures = (0..n).map(|k| self.string(list + 4 * k)).collect::<Result<_>>()?;
        }
        let (list, n) = (self.ptr(a + 12)?, self.d.u32_at(a + 16)?.min(8192) as usize);
        for k in 0..n {
            let e = self.ptr(list + 4 * k)?;
            let name = self.string(e)?;
            let (target, form) = (self.d.u16_at(e + 4)?, self.d.u16_at(e + 6)?);
            let content = e + 8;
            match (target, form) {
                (0, 4) => {
                    let flags = self.d.u32_at(content)?;
                    let mut t = BoneTrack::default();
                    for c in 0..9 {
                        let constant = if c < 6 { 6 + c } else { 7 + c };
                        let curve = self.curve(content + 4 + 4 * c, flags >> constant & 1 != 0, flags >> (16 + c) & 1 != 0)?;
                        [&mut t.scale, &mut t.rot, &mut t.trans][c / 3][c % 3] = curve;
                    }
                    clip.bones.push((name, t));
                }
                (0, 7) => clip.dense.push((name, self.dense(content)?)),
                (0, 9) => {
                    let (at, n) = (self.ptr(content + 12)?, self.d.u32_at(content + 16)? as usize);
                    let frames = (0..n.min(8192)).map(|f| self.matrix(at + 48 * f)).collect::<Result<Vec<_>>>()?;
                    clip.dense.push((name, frames));
                }
                (13, 0 | 6) => clip.pattern.push((name, self.vector(content, 1)?.remove(0))),
                (19..=27, _) => {
                    let (unit, target) = ((target as usize - 19) / 3, 19 + (target - 19) % 3);
                    let n = if target == 20 { 1 } else { 2 };
                    let curves = self.vector(content, n)?;
                    let i = clip.uv.iter().position(|u| u.0 == name && u.1 == unit).unwrap_or_else(|| {
                        clip.uv.push((name, unit, Default::default()));
                        clip.uv.len() - 1
                    });
                    for (k, c) in curves.into_iter().enumerate() {
                        clip.uv[i].2[[0, 2, 3][target as usize - 19] + k] = c;
                    }
                }
                (49, 8) => {
                    let (at, n) = (self.ptr(content + 12)?, self.d.u32_at(content + 16)? as usize);
                    let bits = (0..n.min(65536)).map(|b| Ok(self.d.u8_at(at + b / 8)? >> (b % 8) & 1 != 0));
                    clip.visible.push((name, bits.collect::<Result<_>>()?));
                }
                _ => {}
            }
        }
        Ok((self.string(a)?, clip))
    }

    fn vector(&self, p: usize, n: usize) -> Result<Vec<Curve>> {
        let flags = self.d.u32_at(p)?;
        (0..n).map(|i| self.curve(p + 4 + 4 * i, flags >> i & 1 != 0, flags >> (8 + i) & 1 != 0)).collect()
    }

    fn curve(&self, p: usize, constant: bool, missing: bool) -> Result<Curve> {
        if missing {
            return Ok(Curve::default());
        }
        if constant {
            return Ok(Curve { keys: vec![Key { frame: 0.0, value: self.d.f32_at(p)?, slopes: [0.0; 2] }], mode: 0 });
        }
        let g = self.ptr(p)?;
        let (mode, quant) = (self.d.u8_at(g + 12)?, self.d.u8_at(g + 13)?);
        let n = self.d.u16_at(g + 14)? as usize;
        let [scale, offset, step] = [16, 20, 24].map(|o| self.d.f32_at(g + o).unwrap_or(1.0));
        let at = self.ptr(g + 32)?;
        let keys = (0..n)
            .map(|i| {
                let mut k = self.key(at, i, quant)?;
                k.frame *= step;
                k.value = k.value * scale + offset;
                Ok(k)
            })
            .collect::<Result<_>>()?;
        Ok(Curve { keys, mode })
    }

    fn key(&self, base: usize, i: usize, quant: u8) -> Result<Key> {
        let d = &self.d;
        let signed12 = |v: u32| ((v << 20) as i32 >> 20) as f32 / 32.0;
        let at = |size: usize| base + size * i;
        let (frame, value, slopes) = match quant {
            0 => (d.f32_at(at(16))?, d.f32_at(at(16) + 4)?, [d.f32_at(at(16) + 8)?, d.f32_at(at(16) + 12)?]),
            1 => {
                let v = d.u32_at(at(8))?;
                let s = [4, 6].map(|o| d.i16_at(at(8) + o).unwrap_or(0) as f32 / 256.0);
                ((v & 0xFFF) as f32, (v >> 12) as f32, s)
            }
            2 => {
                let s = d.u16_at(at(6) + 3)? as u32 | (d.u8_at(at(6) + 5)? as u32) << 16;
                (d.u8_at(at(6))? as f32, d.u16_at(at(6) + 1)? as f32, [signed12(s), signed12(s >> 12)])
            }
            3 => (d.f32_at(at(12))?, d.f32_at(at(12) + 4)?, [d.f32_at(at(12) + 8)?; 2]),
            4 => {
                let s = d.i16_at(at(6) + 4)? as f32 / 256.0;
                (d.u16_at(at(6))? as f32 / 32.0, d.u16_at(at(6) + 2)? as f32, [s; 2])
            }
            5 => {
                let v = d.u32_at(at(4))?;
                ((v & 0xFF) as f32, (v >> 8 & 0xFFF) as f32, [signed12(v >> 20); 2])
            }
            6 => (d.f32_at(at(8))?, d.f32_at(at(8) + 4)?, [0.0; 2]),
            7 => {
                let v = d.u32_at(at(4))?;
                ((v & 0xFFF) as f32, (v >> 12) as f32, [0.0; 2])
            }
            q => bail!("key format {q}"),
        };
        Ok(Key { frame, value, slopes })
    }

    /// Scale, rotation and translation stored for every frame.
    fn dense(&self, p: usize) -> Result<Vec<Dense>> {
        let flags = self.d.u32_at(p)?;
        let mut out: Vec<Dense> = Vec::new();
        for part in 0..3 {
            if flags >> (5 - part) & 1 != 0 {
                continue;
            }
            let mut at = self.ptr(p + 4 + 4 * part)?;
            let mut n = 1;
            if flags >> (2 - part) & 1 == 0 {
                n = self.d.u32_at(at + 16)?.clamp(1, 8192) as usize;
                at = self.ptr(at + 12)?;
            }
            if out.len() < n {
                let last = out.last().copied().unwrap_or_default();
                out.resize(n, last);
            }
            for (f, o) in out.iter_mut().enumerate() {
                let f = f.min(n - 1);
                match part {
                    0 => o.scale = Some(self.vec3(at + 12 * f)?),
                    1 => {
                        let v = self.vec3(at + 16 * f)?;
                        o.rot = Some(Quat::from_xyzw(v.x, v.y, v.z, self.d.f32_at(at + 16 * f + 12)?).normalize());
                    }
                    _ => o.trans = Some(self.vec3(at + 12 * f)?),
                }
            }
        }
        Ok(out)
    }

    fn matrix(&self, p: usize) -> Result<Dense> {
        let mut m = [[0.0f32; 4]; 3];
        for (r, row) in m.iter_mut().enumerate() {
            for (c, v) in row.iter_mut().enumerate() {
                *v = self.d.f32_at(p + 16 * r + 4 * c)?;
            }
        }
        let axis = |c: usize| Vec3::new(m[0][c], m[1][c], m[2][c]);
        let (s, r) = {
            let s = Vec3::new(axis(0).length(), axis(1).length(), axis(2).length());
            let unit = |c: usize| axis(c).normalize_or(Vec3::AXES[c]);
            (s, Quat::from_mat3(&Mat3::from_cols(unit(0), unit(1), unit(2))))
        };
        Ok(Dense { scale: Some(s), rot: Some(r), trans: Some(axis(3)) })
    }
}

pub fn wrap(v: u32) -> Wrap {
    match v {
        0 | 1 => Wrap::Clamp,
        2 => Wrap::Repeat,
        _ => Wrap::Mirror,
    }
}

/// A texture of a material and where it lies
#[derive(Clone, Default)]
pub struct Slot {
    pub texture: String,
    pub placement: Placement,
    pub wrap: [Wrap; 2],
    /// Reflections and projected shadows have no place in the image.
    pub mapped: bool,
}

/// What a material needs to be flattened into one image
#[derive(Clone, Default)]
pub struct Paint {
    pub name: String,
    pub units: [Slot; 3],
    pub combiner: Combiner,
    pub cull: Cull,
    pub diffuse: [u8; 4],
    pub operation: u32,
    pub blend: u32,
    pub test: u32,
    /// Takes the test of the opacity and layers that darken what lies behind as the
    /// hardware does. The older games look right without.
    pub exact: bool,
    /// Which coordinates of the vertices each unit takes, where the material says so
    pub sets: Option<[usize; 3]>,
}

impl Paint {
    /// Takes over a GPU register of the render state.
    pub fn command(&mut self, reg: u32, v: u32) {
        match reg {
            0x40 => {
                self.cull = match v & 3 {
                    1 => Cull::Front,
                    2 => Cull::Back,
                    _ => Cull::None,
                }
            }
            0xC0..=0xFF => self.combiner.register(reg, v),
            0x100 => self.operation = v,
            0x101 => self.blend = v,
            0x104 => self.test = v,
            _ => {}
        }
    }

    /// Returns the material, its flattened texture and whether vertex colors
    /// contribute.
    pub fn bake(mut self, get: &mut dyn FnMut(&str) -> Option<Texture>, look: Look) -> (Material, Option<Texture>, Colors) {
        let mut images: [Option<Texture>; 3] = [None, None, None];
        let mut around = [None; 3];
        let mut uvs = [UvTransform::default(); 3];
        for (i, u) in self.units.iter().enumerate() {
            uvs[i] = texture_matrix(&u.placement);
            if i == IRIS_MASK {
                uvs[i].x[2] += look.mask[0];
                uvs[i].y[2] += look.mask[1];
            }
            if u.mapped && !u.texture.is_empty() {
                images[i] = get(&u.texture);
            } else if !u.texture.is_empty() {
                around[i] = get(&u.texture).map(|t| combiner::mean(&t));
            }
        }
        let placements = std::array::from_fn(|i| self.units[i].placement.clone());
        let mut m = Material { name: self.name, cull: self.cull, placements, ..Default::default() };
        self.combiner.around = around;
        let combiner = self.combiner.clone();
        // Source and destination color factors other than one and zero.
        let blends = self.operation >> 8 & 1 != 0 && (self.blend >> 16 & 0xFF) != 0x01;
        m.alpha = match (blends, self.test & 1 != 0) {
            (true, _) => Alpha::Blend,
            (_, true) => Alpha::Mask,
            _ => Alpha::Opaque,
        };
        let main = (0..3).find(|&i| images[i].is_some() && combiner.uses_unit(i));
        let main = main.or_else(|| (0..3).find(|&i| images[i].is_some()));
        let mut baked = None;
        let has = [0, 1, 2].map(|i| images[i].is_some());
        let share = self.exact.then_some(look.share).flatten();
        let main = if self.exact {
            // A picture of one color comes last, as it has no room for others.
            let plain = |i: usize| images[i].as_ref().is_some_and(|t| t.width <= 8 && t.height <= 8);
            let seen = || (0..3).filter(|&i| has[i] && combiner.shows_unit(i, has, share));
            seen().find(|i| !plain(*i)).or_else(|| seen().next()).or(main)
        } else {
            main
        };
        // What has other coordinates than the main picture has no fixed place in it. Its mean
        // stands for it. One with a single color is the same everywhere.
        if let (Some(i), Some(sets)) = (main, self.sets) {
            for o in (0..3).filter(|&o| sets[o] != sets[i]) {
                if let Some(t) = images[o].take_if(|t| t.rgba.as_chunks::<4>().0.windows(2).any(|p| p[0] != p[1])) {
                    around[o] = Some(combiner::mean(&t));
                }
            }
            self.combiner.around = around;
        }
        let combiner = self.combiner;
        let has = [0, 1, 2].map(|i| images[i].is_some());
        if let Some(i) = main.filter(|_| self.exact) {
            (m.unit, m.wrap) = (i, self.units[i].wrap);
            let unit = |i: usize| images[i].as_ref().map(|image| Unit { image, wrap: self.units[i].wrap, uv: uvs[i] });
            // Other pictures may be smaller or larger than this one.
            let others: Vec<usize> = (0..3).filter(|&o| o != i && has[o] && combiner.shows_unit(o, has, share)).collect();
            let straight = |o: usize| [uvs[o].x[1], uvs[o].y[0]].iter().all(|v| v.abs() < 1e-4);
            let mut repeat = [1; 2];
            if straight(i) && others.iter().all(|o| straight(*o)) {
                let size = images[i].as_ref().map_or([0; 2], |t| [t.width, t.height]);
                for (k, r) in repeat.iter_mut().enumerate().filter(|(k, _)| m.wrap[*k] == Wrap::Repeat) {
                    let part = |u: usize| if k == 0 { uvs[u].x[0] } else { uvs[u].y[1] };
                    let ratios: Vec<f32> = others.iter().filter(|o| self.units[**o].wrap[k] != Wrap::Clamp).map(|o| part(*o) / part(i)).collect();
                    *r = combiner::repeats(&ratios, size[k]);
                }
            }
            m.uv = squeeze(uvs[i], repeat.map(|n| n as f32));
            baked = combiner.bake_layer(&[unit(0), unit(1), unit(2)], i, look.tile, share, repeat);
        } else if let Some(i) = main {
            (m.unit, m.uv, m.wrap) = (i, uvs[i], self.units[i].wrap);
            let unit = |i: usize| images[i].as_ref().map(|image| Unit { image, wrap: self.units[i].wrap, uv: uvs[i] });
            baked = combiner.bake(&[unit(0), unit(1), unit(2)], i, look.tile);
        }
        // Nothing but a reflection: one color for all of it
        if main.is_none() && around.iter().any(Option::is_some) {
            let color = combiner.flat().map(|c| (c * 255.0 + 0.5) as u8);
            baked = Some(Texture { name: format!("{}_color", m.name), width: 1, height: 1, rgba: color.to_vec(), format: "RGBA8".into(), ..Default::default() });
        }
        // Light that is added to what lies behind: black adds nothing.
        if blends && self.blend >> 20 & 15 == 1 {
            // Such a layer is as bright as the part of white light that it gives back.
            let shade = if combiner.uses_light() { self.diffuse } else { [255; 4] };
            baked.iter_mut().flat_map(|t| t.rgba.as_chunks_mut::<4>().0).for_each(|p| {
                (0..3).for_each(|k| p[k] = (p[k] as u32 * shade[k] as u32 / 255) as u8);
                glow(p);
            });
        }
        if m.alpha == Alpha::Opaque {
            baked.iter_mut().for_each(|t| t.rgba.chunks_exact_mut(4).for_each(|p| p[3] = 255));
        }
        let added = blends && self.blend >> 20 & 15 == 1;
        let least = (self.test >> 8 & 0xFF) as f32 / 255.0;
        if self.exact {
            let pixels = baked.iter_mut().flat_map(|t| t.rgba.as_chunks_mut::<4>().0);
            if m.alpha == Alpha::Mask {
                pixels.for_each(|p| p[3] = if f32::from(p[3]) > least * 255.0 { 255 } else { 0 });
            } else if blends && matches!(self.blend >> 16 & 0xFF, 0x04 | 0x20) {
                pixels.for_each(shade);
            }
        }
        (m, baked, Colors { whole: combiner.uses_vertex_color(), alpha: combiner.uses_vertex_alpha(), added, least })
    }
}

/// Vertex attribute: meaning, data type, element count and scale.
struct Attribute {
    name: u64,
    format: u64,
    n: usize,
    scale: f32,
}

/// How vertices are stored
pub struct Layout {
    pub address: usize,
    pub stride: usize,
    attributes: Vec<Attribute>,
    constant: Vec<(u64, [f32; 4])>,
    shift: [f32; 4],
    /// Whether values are bytes and words with a fixed range
    bytes: bool,
}

/// How vertices follow bones: not at all, several of them given in the rest
/// pose, or a single one in whose space they are given
#[derive(Clone, Copy)]
pub enum Skin {
    Fixed,
    Smooth(usize),
    Rigid(usize),
}

impl Layout {
    /// Reads the commands that set up the vertices. Game Freak's own format has
    /// fixed `scales` for each data type.
    pub fn parse(commands: &[(u32, u32)], scales: Option<[f32; 4]>) -> Self {
        let (mut address, mut formats, mut layout, mut order) = (0usize, 0u64, 0u64, 0u64);
        let (mut stride, mut total) = (0usize, 0usize);
        let mut fixed = [[0u32; 3]; 16];
        let mut slot = 0usize;
        let mut uniforms = Uniforms::default();
        for &(reg, v) in commands {
            match reg {
                0x201 => formats |= v as u64,
                0x202 => formats |= (v as u64) << 32,
                0x203 => address = v as usize,
                0x204 => layout |= v as u64,
                0x205 => {
                    layout |= (v as u64 & 0xFFFF) << 32;
                    stride = (v >> 16 & 0xFF) as usize;
                }
                0x232 => slot = (v & 15) as usize,
                0x233..=0x235 => fixed[slot][reg as usize - 0x233] = v,
                0x242 => total = (v & 15) as usize + 1,
                0x2BB => order |= v as u64,
                0x2BC => order |= (v as u64) << 32,
                _ => uniforms.command(reg, v),
            }
        }
        let (scale0, scale1, shift) = (uniforms.v[7], uniforms.v[8], uniforms.v[6]);
        let (mut attributes, mut constant) = (Vec::new(), Vec::new());
        for i in 0..total {
            if formats >> (48 + i) & 1 != 0 {
                constant.push((order >> (4 * i) & 15, float24(fixed[i])));
                continue;
            }
            let k = layout >> (4 * i) & 15;
            let (name, f) = (order >> (4 * k) & 15, formats >> (4 * k) & 15);
            let scale = match (scales, name) {
                (Some(_), 7) => 1.0,
                (Some(s), _) => s[(f & 3) as usize],
                (_, 0..=3) => scale0[name as usize],
                (_, 4..=6) => scale1[name as usize - 4],
                (_, 8) => scale1[3],
                _ => 1.0,
            };
            attributes.push(Attribute { name, format: f & 3, n: (f >> 2) as usize + 1, scale });
        }
        Self { address, stride, attributes, constant, shift: if scales.is_some() { [0.0; 4] } else { shift }, bytes: scales.is_some() }
    }

    /// Whether all vertices share one normal
    pub fn has_one_normal(&self) -> bool {
        self.constant.iter().any(|c| c.0 == 1)
    }

    /// Whether a texture unit has coordinates of its own
    pub fn has_coordinates(&self, unit: usize) -> bool {
        self.attributes.iter().any(|a| a.name == 4 + unit as u64)
    }

    /// Coordinates for all three texture units of the vertices that `add` makes of a list
    /// of triangles, in the same order
    pub fn coordinates(&self, data: &[u8], raw: &[u32]) -> Result<Vec<[[f32; 2]; 3]>> {
        let mut seen = std::collections::HashSet::new();
        let read = |i: u32| -> Result<[[f32; 2]; 3]> {
            let first = i as usize * self.stride;
            let (mut o, mut out) = (first, [None; 3]);
            for a in &self.attributes {
                let size = [1, 1, 2, 4][a.format as usize & 3];
                if a.format >= 2 {
                    o = first + (o - first).next_multiple_of(2);
                }
                if (4..=6).contains(&a.name) && a.n > 1 {
                    let value = |at: usize| Ok::<f32, anyhow::Error>(a.scale * match a.format {
                        0 => data.u8_at(at)? as i8 as f32,
                        1 => data.u8_at(at)? as f32,
                        2 => data.i16_at(at)? as f32,
                        _ => data.f32_at(at)?,
                    });
                    out[a.name as usize - 4] = Some([value(o)?, 1.0 - value(o + size)?]);
                }
                o += a.n * size;
            }
            Ok(out.map(|c| c.or(out[0]).unwrap_or([0.0, 1.0])))
        };
        raw[..raw.len() / 3 * 3].iter().filter(|i| seen.insert(**i)).map(|i| read(*i)).collect()
    }

    /// Adds triangles to a model. `data` holds the vertices, `table` the bones
    /// that they name, and `place` is the name, the material and its texture unit.
    #[allow(clippy::too_many_arguments)]
    pub fn add(&self, data: &[u8], raw: &[u32], mode: u32, table: &[u16], skinned: Skin, place: (&str, usize, u64), out: &mut Model) -> Result<()> {
        let (name, material, unit) = place;
        let mut map: HashMap<u32, u32> = HashMap::new();
        // Every texture unit reads its own coordinates if present.
        let own = self.attributes.iter().any(|a| a.name == 4 + unit);
        let mut index = |i: u32| -> Result<u32> {
            if let Some(&k) = map.get(&i) {
                return Ok(k);
            }
            let mut v = Vertex { weights: [0.0; 4], ..Default::default() };
            let first = i as usize * self.stride;
            let mut o = first;
            let mut skin = [0usize; 4];
            for a in &self.attributes {
                let mut e = [0.0f32; 4];
                if a.format >= 2 {
                    o = first + (o - first).next_multiple_of(2);
                }
                for x in e.iter_mut().take(a.n) {
                    let (value, size) = match a.format {
                        0 => (data.u8_at(o)? as i8 as f32, 1),
                        1 => (data.u8_at(o)? as f32, 1),
                        2 => (data.i16_at(o)? as f32, 2),
                        _ => (data.f32_at(o)?, 4),
                    };
                    *x = value * a.scale;
                    o += size;
                }
                if !(4..=6).contains(&a.name) {
                    set(&mut v, &mut skin, a.name, e, a.n);
                } else if a.name == 4 + if own { unit } else { 0 } {
                    v.uv = [e[0], e[1]];
                }
            }
            for (name, e) in &self.constant {
                // Game Freak's own format gives colors in bytes here.
                let color = self.bytes && *name == 3;
                set(&mut v, &mut skin, *name, if color { e.map(|c| c / 255.0) } else { *e }, 3);
            }
            if self.bytes {
                v.color = v.color.map(|c| c.clamp(0.0, 1.0));
            }
            v.pos = std::array::from_fn(|k| v.pos[k] + self.shift[k]);
            v.uv[1] = 1.0 - v.uv[1];
            let bone = |k: usize| table.get(skin[k]).copied().unwrap_or(0) as usize;
            match skinned {
                Skin::Fixed => (v.joints, v.weights) = ([0; 4], [1.0, 0.0, 0.0, 0.0]),
                Skin::Smooth(bones) => {
                    let sum: f32 = v.weights.iter().sum();
                    if sum > 1e-3 {
                        v.weights = v.weights.map(|w| w / sum);
                    } else {
                        v.weights = [1.0, 0.0, 0.0, 0.0];
                    }
                    v.joints = [0, 1, 2, 3].map(|k| bone(k).min(bones - 1) as u32);
                }
                Skin::Rigid(bones) => {
                    v.joints = [(bones + bone(0).min(bones - 1)) as u32, 0, 0, 0];
                    v.weights = [1.0, 0.0, 0.0, 0.0];
                }
            }
            out.vertices.push(v);
            map.insert(i, out.vertices.len() as u32 - 1);
            Ok(out.vertices.len() as u32 - 1)
        };
        let start = out.indices.len() as u32;
        let mut triangles = Vec::with_capacity(raw.len());
        match mode {
            1 => raw.windows(3).enumerate().for_each(|(k, t)| {
                triangles.extend(if k % 2 == 0 { [t[0], t[1], t[2]] } else { [t[1], t[0], t[2]] });
            }),
            2 => (1..raw.len().saturating_sub(1)).for_each(|k| triangles.extend([raw[0], raw[k], raw[k + 1]])),
            _ => triangles.extend(&raw[..raw.len() / 3 * 3]),
        }
        for i in triangles {
            out.indices.push(index(i)?);
        }
        out.meshes.push(Mesh { name: name.to_owned(), material, indices: start..out.indices.len() as u32 });
        Ok(())
    }
}

fn set(v: &mut Vertex, skin: &mut [usize; 4], name: u64, e: [f32; 4], n: usize) {
    match name {
        0 => v.pos = [e[0], e[1], e[2]],
        1 => v.normal = [e[0], e[1], e[2]],
        3 => v.color = [e[0], e[1], e[2], if n > 3 { e[3] } else { 1.0 }],
        7 => (0..n.min(4)).for_each(|k| skin[k] = e[k].max(0.0) as usize),
        8 => v.weights[..n.min(4)].copy_from_slice(&e[..n.min(4)]),
        _ => {}
    }
}

/// Flattens a PICA200 command list into (register, value) pairs. Repeated
/// writes to one register appear once per value.
pub fn commands(d: &[u8]) -> Result<Vec<(u32, u32)>> {
    let words = d.len() / 4;
    let mut out = Vec::with_capacity(words / 2);
    let mut i = 0;
    while i + 1 < words {
        let (first, head) = (d.u32_at(4 * i)?, d.u32_at(4 * i + 4)?);
        i += 2;
        let (reg, extra, consecutive) = (head & 0xFFFF, head >> 20 & 0x7FF, head >> 31);
        out.push((reg, first));
        for k in 1..=extra {
            if i >= words {
                break;
            }
            out.push((reg + k * consecutive, d.u32_at(4 * i)?));
            i += 1;
        }
        i = i.next_multiple_of(2);
    }
    Ok(out)
}

/// Vertex shader constants set through commands.
struct Uniforms {
    v: [[f32; 4]; 96],
    index: usize,
    full: bool,
    pending: [u32; 3],
}
impl Default for Uniforms {
    fn default() -> Self {
        let mut v = [[0.0; 4]; 96];
        (v[7], v[8]) = ([1.0; 4], [1.0; 4]);
        Self { v, index: 0, full: false, pending: [0; 3] }
    }
}
impl Uniforms {
    fn command(&mut self, reg: u32, value: u32) {
        match reg {
            0x2C0 => (self.index, self.full) = (4 * (value & 0xFF) as usize, value >> 31 != 0),
            0x2C1..=0x2C8 => {
                let (u, k) = (self.index / 4, self.index % 4);
                if u < 96 {
                    if self.full {
                        // Components arrive in reverse order.
                        self.v[u][3 - k] = f32::from_bits(value);
                    } else {
                        self.pending[k.min(2)] = value;
                        if k == 2 {
                            self.v[u] = float24(self.pending);
                            self.index += 1;
                        }
                    }
                }
                self.index += 1;
            }
            _ => {}
        }
    }
}

/// Four 24-bit floats packed into three words, last component first.
fn float24(w: [u32; 3]) -> [f32; 4] {
    let f = |v: u32| {
        let v = v & 0xFF_FFFF;
        if v & 0x7F_FFFF == 0 {
            return 0.0;
        }
        f32::from_bits((v >> 23) << 31 | ((v >> 16 & 0x7F) + 64) << 23 | (v & 0xFFFF) << 7)
    };
    [f(w[2]), f(w[2] >> 24 | w[1] << 8), f(w[1] >> 16 | w[0] << 16), f(w[0] >> 8)]
}

/// Turns a color that is added into one that covers: its brightness becomes opacity.
fn glow(p: &mut [u8; 4]) {
    let most = p[0].max(p[1]).max(p[2]);
    if most == 0 {
        *p = [0; 4];
        return;
    }
    let full = |v: u8| (v as u32 * 255 / most as u32) as u8;
    *p = [full(p[0]), full(p[1]), full(p[2]), (p[3] as u32 * most as u32 / 255) as u8];
}

/// Turns a color that what lies behind is multiplied with into one that covers
fn shade(p: &mut [u8; 4]) {
    // What lies behind is taken to be a bit lighter than half.
    const BEHIND: u32 = 150;
    let least = p[0].min(p[1]).min(p[2]);
    let cover = 255 - u32::from(least);
    let part = |v: u8| if cover == 0 { 0 } else { (u32::from(v - least) * BEHIND / cover) as u8 };
    *p = [part(p[0]), part(p[1]), part(p[2]), cover as u8];
}

/// Texture coordinate transform of a DCC tool, adapted to V pointing down.
pub fn texture_matrix(p: &Placement) -> UvTransform {
    let (sin, cos) = p.rotation.sin_cos();
    let ([sx, sy], t) = (p.scale, p.translation);
    let (m11, m12, m21, m22) = (sx * cos, sy * sin, sx * -sin, sy * cos);
    let (m41, m42) = match p.tool {
        0 => (sx * (0.5 * sin - 0.5 * cos + 0.5 - t[0]), sy * (-0.5 * sin - 0.5 * cos + 0.5 - t[1])),
        1 => (sx * (-cos * t[0] - sin * t[1]), sy * (sin * t[0] - cos * t[1])),
        _ => (
            sx * cos * (-t[0] - 0.5) - sx * sin * (t[1] - 0.5) + 0.5,
            sy * sin * (-t[0] - 0.5) + sy * cos * (t[1] - 0.5) + 0.5,
        ),
    };
    UvTransform { x: [m11, -m21, m21 + m41], y: [-m12, m22, 1.0 - m22 - m42] }
}

/// Fits a transform to a picture that holds the original one several times.
fn squeeze(uv: UvTransform, repeat: [f32; 2]) -> UvTransform {
    let [a, b] = repeat;
    UvTransform { x: uv.x.map(|v| v / a), y: [uv.y[0] / b, uv.y[1] / b, 1.0 - (1.0 - uv.y[2]) / b] }
}

/// The `repeat` of the above that led from one transform to another
fn squeezed(from: &UvTransform, to: &UvTransform) -> [f32; 2] {
    let ratio = |a: [f32; 3], b: [f32; 3]| {
        let k = usize::from(a[1].abs() > a[0].abs());
        if b[k].abs() > 1e-6 && a[k] != b[k] { (a[k] / b[k]).round().max(1.0) } else { 1.0 }
    };
    [ratio(from.x, to.x), ratio(from.y, to.y)]
}

/// Decodes a texture in one of the formats of the GPU.
pub fn decode_texture(d: &[u8], w: usize, h: usize, format: u8) -> Result<(Vec<u8>, &'static str)> {
    let (bits, label) = match format {
        0 => (32, "RGBA8"),
        1 => (24, "RGB8"),
        2 => (16, "RGBA5551"),
        3 => (16, "RGB565"),
        4 => (16, "RGBA4"),
        5 => (16, "LA8"),
        6 => (16, "HILO8"),
        7 => (8, "L8"),
        8 => (8, "A8"),
        9 => (8, "LA4"),
        10 => (4, "L4"),
        11 => (4, "A4"),
        12 => (4, "ETC1"),
        13 => (8, "ETC1A4"),
        f => bail!("texture format {f}"),
    };
    let d = d.sub(0, w * h * bits / 8)?;
    let mut out = vec![0u8; w * h * 4];
    let mut put = |x: usize, y: usize, c: [u8; 4]| out[4 * (y * w + x)..][..4].copy_from_slice(&c);
    let tiles = (0..h / 8).flat_map(|ty| (0..w / 8).map(move |tx| (8 * tx, 8 * ty)));
    if format >= 12 {
        let step = if format == 13 { 16 } else { 8 };
        for (t, (tx, ty)) in tiles.enumerate() {
            for b in 0..4 {
                let block = &d[(4 * t + b) * step..][..step];
                let alpha = if step == 16 { block.u64_at(0)? } else { u64::MAX };
                let texels = etc1(block.u64_at(step - 8)?);
                for (i, c) in texels.iter().enumerate() {
                    let (x, y) = (i % 4, i / 4);
                    let a = (alpha >> (4 * (4 * x + y)) & 15) as u8;
                    put(tx + 4 * (b % 2) + x, ty + 4 * (b / 2) + y, [c[0], c[1], c[2], a * 17]);
                }
            }
        }
        return Ok((out, label));
    }
    for (t, (tx, ty)) in tiles.enumerate() {
        for i in 0..64 {
            // Texels follow a Z-order curve inside each tile.
            let (x, y) = ((i & 1) | (i >> 1 & 2) | (i >> 2 & 4), (i >> 1 & 1) | (i >> 2 & 2) | (i >> 3 & 4));
            let n = 64 * t + i;
            let p = &d[n * bits / 8..];
            let v = if bits == 16 { u16::from_le_bytes([p[0], p[1]]) } else { 0 };
            let e = |v: u16, bits: u32| (v as u32 * 255 / ((1 << bits) - 1)) as u8;
            let nibble = if bits == 4 { (p[0] >> (4 * (n & 1)) & 15) * 17 } else { 0 };
            let c = match format {
                0 => [p[3], p[2], p[1], p[0]],
                1 => [p[2], p[1], p[0], 255],
                2 => [e(v >> 11, 5), e(v >> 6 & 31, 5), e(v >> 1 & 31, 5), (v & 1) as u8 * 255],
                3 => [e(v >> 11, 5), e(v >> 5 & 63, 6), e(v & 31, 5), 255],
                4 => [e(v >> 12, 4), e(v >> 8 & 15, 4), e(v >> 4 & 15, 4), e(v & 15, 4)],
                5 => [p[1], p[1], p[1], p[0]],
                6 => [p[1], p[0], 0, 255],
                7 => [p[0], p[0], p[0], 255],
                8 => [255, 255, 255, p[0]],
                9 => [(p[0] >> 4) * 17, (p[0] >> 4) * 17, (p[0] >> 4) * 17, (p[0] & 15) * 17],
                10 => [nibble, nibble, nibble, 255],
                _ => [255, 255, 255, nibble],
            };
            put(tx + x, ty + y, c);
        }
    }
    Ok((out, label))
}

/// Decodes a 4x4 ETC1 block given as a little-endian number, row by row.
fn etc1(block: u64) -> [[u8; 3]; 16] {
    const TABLE: [[i32; 2]; 8] = [[2, 8], [5, 17], [9, 29], [13, 42], [18, 60], [24, 80], [33, 106], [47, 183]];
    let (low, high) = (block as u32, (block >> 32) as u32);
    let (flip, diff) = (high & 1 != 0, high & 2 != 0);
    let base: [[i32; 3]; 2] = if diff {
        let a = [27, 19, 11].map(|s| (high >> s & 31) as i32);
        let delta = [24, 16, 8].map(|s| ((high >> s & 7) << 29) as i32 >> 29);
        let five = |v: i32| (v << 3 | v >> 2) & 255;
        [a.map(five), std::array::from_fn(|k| five((a[k] + delta[k]) & 31))]
    } else {
        [[28, 20, 12], [24, 16, 8]].map(|s| s.map(|s| (high >> s & 15) as i32 * 17))
    };
    let tables = [high >> 5 & 7, high >> 2 & 7].map(|t| TABLE[t as usize]);
    std::array::from_fn(|i| {
        let (x, y) = (i % 4, i / 4);
        let half = usize::from(if flip { y >= 2 } else { x >= 2 });
        let bit = 4 * x + y;
        let step = tables[half][(low >> bit & 1) as usize];
        let step = if low >> (16 + bit) & 1 != 0 { -step } else { step };
        base[half].map(|c| (c + step).clamp(0, 255) as u8)
    })
}

// ------------------------------------------------------------- animation

#[derive(Clone, Copy)]
pub struct Key {
    pub frame: f32,
    pub value: f32,
    /// Incoming and outgoing slope
    pub slopes: [f32; 2],
}

/// Step (0), linear (1) or Hermite (2) interpolated values.
#[derive(Default, Clone)]
pub struct Curve {
    pub keys: Vec<Key>,
    pub mode: u8,
}

impl Curve {
    pub fn at(&self, frame: f32) -> Option<f32> {
        let i = self.keys.partition_point(|k| k.frame <= frame);
        let (Some(a), Some(b)) = (self.keys.get(i.wrapping_sub(1)), self.keys.get(i)) else {
            return if i == 0 { self.keys.first() } else { self.keys.last() }.map(|k| k.value);
        };
        let (d, span) = (frame - a.frame, (b.frame - a.frame).max(1e-6));
        let t = d / span;
        Some(match self.mode {
            0 => a.value,
            1 => a.value + (b.value - a.value) * t,
            _ => {
                a.value
                    + (a.value - b.value) * (2.0 * t - 3.0) * t * t
                    + d * (t - 1.0) * (a.slopes[1] * (t - 1.0) + b.slopes[0] * t)
            }
        })
    }
}

#[derive(Default, Clone)]
pub struct BoneTrack {
    pub scale: [Curve; 3],
    pub rot: [Curve; 3],
    pub trans: [Curve; 3],
}

impl BoneTrack {
    /// Overwrites the animated parts of a joint. `rest` holds the Euler
    /// angles used for axes without a curve.
    pub fn apply(&self, j: &mut Joint, frame: f32) {
        for k in 0..3 {
            if let Some(v) = self.scale[k].at(frame) {
                j.scale[k] = v;
            }
            if let Some(v) = self.trans[k].at(frame) {
                j.trans[k] = v;
            }
        }
        if self.rot.iter().any(|c| !c.keys.is_empty()) {
            let (z, y, x) = Quat::from_mat3(&j.rot).to_euler(EulerRot::ZYX);
            let v = [x, y, z].iter().zip(&self.rot).map(|(d, c)| c.at(frame).unwrap_or(*d)).collect::<Vec<_>>();
            j.rot = Mat3::from_quat(Quat::from_euler(EulerRot::ZYX, v[2], v[1], v[0]));
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Dense {
    pub scale: Option<Vec3>,
    pub rot: Option<Quat>,
    pub trans: Option<Vec3>,
}

/// Ending of the names of materials that lie on top of another
pub const UPPER: &str = "_upper";
/// Texture unit with the eyelids in iris materials.
const IRIS_MASK: usize = 2;

/// What the colors of the vertices do in a material
#[derive(Clone, Copy)]
pub struct Colors {
    whole: bool,
    pub alpha: bool,
    /// The material is light that is added to what lies behind.
    added: bool,
    /// Without blending, everything with more opacity than this is solid.
    least: f32,
}

/// Keeps of the colors of the vertices what their materials use, and tells which
/// materials one can look through because of them.
fn color(out: &mut Model, colors: &[Colors]) -> Vec<bool> {
    let mut soft = vec![false; out.materials.len()];
    // Haunter and Gengar fade out, but an unseen copy of their body hides what is inside
    // of them. Without it one would look into them, so they stay solid.
    let hidden = out.materials.iter().any(|m| m.name.to_ascii_lowercase().ends_with("_mask"));
    for m in &out.meshes {
        let Some(c) = colors.get(m.material) else { continue };
        let mut done = std::collections::HashSet::new();
        let list = &out.indices[m.indices.start as usize..m.indices.end as usize];
        // Triangles are cut out as a whole, or not at all.
        let mut seen: std::collections::HashSet<u32> = Default::default();
        for t in list.as_chunks::<3>().0 {
            if t.iter().any(|i| out.vertices[*i as usize].color[3] > c.least) {
                seen.extend(t);
            }
        }
        for &i in list {
            if !done.insert(i) {
                continue;
            }
            let v = &mut out.vertices[i as usize].color;
            if !c.whole {
                v[..3].fill(1.0);
            }
            if !c.alpha || hidden || out.materials[m.material].alpha == Alpha::Opaque {
                v[3] = 1.0;
            }
            if c.added {
                // Dark light covers little.
                let most = v[0].max(v[1]).max(v[2]);
                (0..3).for_each(|k| v[k] = if most > 0.0 { v[k] / most } else { 1.0 });
                v[3] *= most;
            }
            if out.materials[m.material].alpha == Alpha::Mask && c.alpha && !hidden {
                v[3] = if seen.contains(&i) { 1.0 } else { 0.0 };
            }
            soft[m.material] |= v[3] < 0.98;
        }
    }
    // A solid texture tells everyone that there is nothing to look through, so make it a hair less than solid.
    for (m, _) in out.materials.iter_mut().zip(&soft).filter(|(_, soft)| **soft) {
        let Some(t) = m.texture else { continue };
        if out.textures[t].rgba.chunks_exact(4).all(|p| p[3] >= 250) {
            let mut copy = out.textures[t].clone();
            copy.rgba.chunks_exact_mut(4).for_each(|p| p[3] = 249);
            m.texture = Some(out.textures.iter().position(|x| x.name == copy.name && x.rgba == copy.rgba).unwrap_or_else(|| {
                out.textures.push(copy);
                out.textures.len() - 1
            }));
        }
    }
    soft
}

/// Last steps for a model with all its materials and meshes. `colored` says for
/// which materials vertex colors count, `make` bakes one of them again.
pub fn finish(out: &mut Model, colored: &[Colors], make: &mut dyn FnMut(usize, Look) -> Result<Option<Texture>>) -> Result<()> {
    let soft = color(out, colored);
    for k in 0..out.materials.len() {
        if let Some(e) = expressions(k, make, out)? {
            out.materials[k].texture = Some(e.textures[0]);
            out.materials[k].expressions = Some(e);
        }
    }
    solidify(out, &soft);
    Ok(())
}

/// Fully solid textures need no blending, nor do solid vertices. `soft` tells
/// which materials have others.
fn solidify(out: &mut Model, soft: &[bool]) {
    for (m, _) in out.materials.iter_mut().zip(soft).filter(|(_, soft)| !**soft) {
        let clear = |t: usize| out.textures[t].rgba.chunks_exact(4).any(|p| p[3] < 250);
        if m.alpha != Alpha::Opaque && !m.texture.is_some_and(clear) && m.color[3] > 0.99 {
            m.alpha = Alpha::Opaque;
        }
    }
    for m in out.meshes.iter().filter(|m| out.materials[m.material].alpha == Alpha::Opaque) {
        for &i in &out.indices[m.indices.start as usize..m.indices.end as usize] {
            out.vertices[i as usize].color[3] = 1.0;
        }
    }
}

/// Bakes an iris once per facial expression. The eyelids hide parts of it
/// through the alpha channel of another texture, a sheet of expressions.
fn expressions(k: usize, make: &mut dyn FnMut(usize, Look) -> Result<Option<Texture>>, out: &mut Model) -> Result<Option<Expressions>> {
    let m = &out.materials[k];
    if m.alpha == Alpha::Opaque || !m.name.contains("Iris") || m.unit == IRIS_MASK {
        return Ok(None);
    }
    // The sheet is laid out for the part of the texture space in use.
    let used = out.meshes.iter().filter(|x| x.material == k);
    let used = used.flat_map(|x| &out.indices[x.indices.start as usize..x.indices.end as usize]);
    let (mut sum, mut n) = ([0.0; 2], 0.0f32);
    for &i in used {
        let [u, v] = out.vertices[i as usize].uv;
        sum[0] += m.uv.x[0] * u + m.uv.x[1] * v + m.uv.x[2];
        sum[1] += m.uv.y[0] * u + m.uv.y[1] * v + m.uv.y[2];
        n += 1.0;
    }
    let tile = sum.map(|s| (s / n.max(1.0)).floor() as i32);
    let mut textures = [0; 8];
    for (i, slot) in textures.iter_mut().enumerate() {
        let cell = [(i % 2) as f32, (i / 2) as f32];
        let look = Look { tile, mask: [0, 1].map(|a| cell[a] * Expressions::STEP[a]), share: None };
        let Some(t) = make(k, look)? else { return Ok(None) };
        *slot = out.textures.iter().position(|x| x.name == t.name && x.rgba == t.rgba).unwrap_or_else(|| {
            out.textures.push(t);
            out.textures.len() - 1
        });
    }
    let rest = texture_matrix(&out.materials[k].placements[IRIS_MASK]);
    Ok(Some(Expressions { unit: IRIS_MASK, rest: [rest.x[2], rest.y[2]], textures }))
}

/// Which part of its textures a material shows.
#[derive(Clone, Copy, Default)]
pub struct Look {
    pub tile: [i32; 2],
    /// Offset of the eyelids
    pub mask: [f32; 2],
    /// How much there is of a picture that fades into another
    pub share: Option<Share>,
}

#[derive(Default)]
pub struct BchClip {
    pub frames: f32,
    pub bones: Vec<(String, BoneTrack)>,
    pub dense: Vec<(String, Vec<Dense>)>,
    pub visible: Vec<(String, Vec<bool>)>,
    /// Material, texture unit and curves for scale x, scale y, rotation,
    /// translation x, translation y
    pub uv: Vec<(String, usize, [Curve; 5])>,
    pattern: Vec<(String, Curve)>,
    /// Texture names referred to by `pattern`.
    pub textures: Vec<String>,
}

impl BchClip {
    pub fn kind(&self) -> &'static str {
        if !self.bones.is_empty() || !self.dense.is_empty() {
            "Skelett"
        } else if !self.visible.is_empty() {
            "Sichtbarkeit"
        } else {
            "Material"
        }
    }
}

impl Clip for BchClip {
    fn frames(&self) -> f32 {
        self.frames.max(1.0)
    }
    fn fps(&self) -> f32 {
        30.0
    }
    fn apply(&self, model: &Model, frame: f32, pose: &mut Pose) {
        let joint = |n: &str| model.joint_names.iter().position(|j| j == n);
        for (name, t) in &self.bones {
            if let Some(j) = joint(name) {
                t.apply(&mut pose.joints[j], frame);
            }
        }
        for (name, frames) in &self.dense {
            let (Some(j), Some(last)) = (joint(name), frames.len().checked_sub(1)) else { continue };
            let (a, b) = (frames[(frame as usize).min(last)], frames[(frame as usize + 1).min(last)]);
            let (t, j) = (frame.fract(), &mut pose.joints[j]);
            if let (Some(a), Some(b)) = (a.scale, b.scale) {
                j.scale = a.lerp(b, t);
            }
            if let (Some(a), Some(b)) = (a.rot, b.rot) {
                j.rot = Mat3::from_quat(a.slerp(b, t));
            }
            if let (Some(a), Some(b)) = (a.trans, b.trans) {
                j.trans = a.lerp(b, t);
            }
        }
        for (name, v) in &self.visible {
            let on = v.get(frame as usize).or(v.last()).copied().unwrap_or(true);
            for (i, _) in model.meshes.iter().enumerate().filter(|(_, m)| m.name == *name) {
                pose.mesh_visible[i] = on;
            }
        }
        let material = |n: &str| model.materials.iter().position(|m| m.name == n);
        for (name, unit, c) in &self.uv {
            // A material may have a second layer.
            let upper = model.materials.iter().position(|m| m.name.strip_suffix(UPPER) == Some(name));
            for m in material(name).into_iter().chain(upper) {
                let v = |k: usize, d: f32| c[k].at(frame).unwrap_or(d);
                let p = &model.materials[m].placements[*unit];
                let uv = texture_matrix(&Placement {
                    tool: p.tool,
                    scale: [v(0, p.scale[0]), v(1, p.scale[1])],
                    rotation: v(2, p.rotation),
                    translation: [v(3, p.translation[0]), v(4, p.translation[1])],
                });
                if model.materials[m].unit == *unit {
                    let repeat = squeezed(&texture_matrix(p), &model.materials[m].uv);
                    pose.uv[m] = if repeat == [1.0; 2] { uv } else { squeeze(uv, repeat) };
                }
                if let Some(e) = model.materials[m].expressions.as_ref().filter(|e| e.unit == *unit) {
                    pose.texture[m] = Some(e.at([uv.x[2], uv.y[2]]));
                }
            }
        }
        for (name, c) in &self.pattern {
            let index = c.at(frame).map(|v| v.round().max(0.0) as usize);
            let texture = index.and_then(|i| self.textures.get(i));
            let texture = texture.and_then(|n| model.textures.iter().position(|t| t.name == *n));
            if let (Some(m), Some(t)) = (material(name), texture) {
                pose.texture[m] = Some(t);
            }
        }
    }
    fn matches(&self, model: &Model) -> usize {
        let joints = self.bones.iter().map(|b| &b.0).chain(self.dense.iter().map(|b| &b.0));
        let materials = self.uv.iter().map(|u| &u.0).chain(self.pattern.iter().map(|p| &p.0));
        joints.filter(|n| model.joint_names.contains(n)).count()
            + materials.filter(|n| model.materials.iter().any(|m| m.name == **n)).count()
            + self.visible.iter().filter(|(n, _)| model.meshes.iter().any(|m| m.name == *n)).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opacity_of_vertices_fits_the_material() {
        // Each material has two triangles: a faint and an unseen one.
        let model = |alpha| {
            let vertex = |a: f32| Vertex { color: [1.0, 1.0, 1.0, a], ..Default::default() };
            Model {
                name: String::new(),
                vertices: [0.05, 0.5, 0.0, 0.0, 0.0, 0.0].map(vertex).into(),
                indices: (0..6).collect(),
                meshes: vec![Mesh { name: String::new(), material: 0, indices: 0..6 }],
                materials: vec![Material { alpha, texture: Some(0), ..Default::default() }],
                textures: vec![Texture { width: 1, height: 1, rgba: vec![255; 4], ..Default::default() }],
                joint_names: Vec::new(),
                rest: Vec::new(),
                rig: Rig::Tree(TreeRig::default()),
            }
        };
        let run = |alpha, used, least, n: u32| {
            let mut m = model(alpha);
            m.meshes[0].indices = 0..n;
            let soft = color(&mut m, &[Colors { whole: true, alpha: used, added: false, least }]);
            solidify(&mut m, &soft);
            let list: Vec<f32> = m.vertices.iter().take(n as usize).map(|v| v.color[3]).collect();
            (m.materials[0].alpha, list)
        };
        assert_eq!(run(Alpha::Opaque, true, 0.0, 6), (Alpha::Opaque, vec![1.0; 6]));
        // Only what is fully clear is cut out, and without that there is nothing to test.
        assert_eq!(run(Alpha::Mask, true, 0.0, 6), (Alpha::Mask, vec![1.0, 1.0, 1.0, 0.0, 0.0, 0.0]));
        assert_eq!(run(Alpha::Mask, true, 0.0, 3), (Alpha::Opaque, vec![1.0; 3]));
        assert_eq!(run(Alpha::Mask, true, 0.6, 3), (Alpha::Mask, vec![0.0; 3]));
        assert_eq!(run(Alpha::Blend, true, 0.0, 3), (Alpha::Blend, vec![0.05, 0.5, 0.0]));
        assert_eq!(run(Alpha::Blend, false, 0.0, 3), (Alpha::Opaque, vec![1.0; 3]));
    }

    #[test]
    fn command_lists_expand() {
        let word = |v: u32| v.to_le_bytes();
        // Two consecutive registers, then one repeated register.
        let list = [7, 0x8010_0082, 9, 0, 1, 0x0020_02C1, 2, 3].map(word).concat();
        assert_eq!(commands(&list).unwrap(), [(0x82, 7), (0x83, 9), (0x2C1, 1), (0x2C1, 2), (0x2C1, 3)]);
    }

    #[test]
    fn packed_floats() {
        // 1.0 is 0x3F0000 with a 7-bit exponent.
        let one = 0x3F_0000u32;
        let w = [one << 8 | one >> 16, one << 16 | one >> 8, one << 24 | one];
        assert_eq!(float24(w), [1.0; 4]);
        assert_eq!(float24([0; 3]), [0.0; 4]);
    }

    #[test]
    fn pictures_can_hold_others_several_times() {
        let uv = texture_matrix(&Placement { tool: 1, scale: [2.0, 1.0], translation: [0.25, 0.5], ..Default::default() });
        let small = squeeze(uv, [5.0, 3.0]);
        assert_eq!(squeezed(&uv, &small), [5.0, 3.0]);
        assert_eq!((squeezed(&uv, &uv), squeeze(uv, [1.0; 2])), ([1.0; 2], uv));
        // The lower edge stays where it is.
        assert!((small.y[2] - (1.0 - (1.0 - uv.y[2]) / 3.0)).abs() < 1e-6);
    }

    #[test]
    fn hermite_hits_keys_and_slopes() {
        let k = |frame, value, s| Key { frame, value, slopes: [s; 2] };
        let c = Curve { keys: vec![k(0.0, 0.0, 1.0), k(10.0, 10.0, 1.0)], mode: 2 };
        assert_eq!(c.at(0.0), Some(0.0));
        assert!((c.at(5.0).unwrap() - 5.0).abs() < 1e-5);
        assert_eq!(c.at(99.0), Some(10.0));
    }

    #[test]
    fn identity_texture_matrix() {
        assert_eq!(texture_matrix(&Placement::default()), UvTransform::default());
    }

    #[test]
    fn texture_animation_keeps_the_resting_scale() {
        let placement = Placement { scale: [2.0, 1.0], translation: [1.0, 0.0], ..Default::default() };
        let expressions = Expressions { unit: IRIS_MASK, rest: [0.0; 2], textures: [0, 1, 2, 3, 4, 5, 6, 7] };
        let model = Model {
            materials: vec![Material {
                name: "Eye".into(),
                placements: [placement; 3],
                uv: texture_matrix(&placement),
                expressions: Some(expressions),
                ..Default::default()
            }],
            name: String::new(),
            vertices: Vec::new(),
            indices: Vec::new(),
            meshes: Vec::new(),
            textures: Vec::new(),
            joint_names: Vec::new(),
            rest: Vec::new(),
            rig: Rig::Tree(TreeRig::default()),
        };
        // Only the vertical offset moves, by one row of the sheet.
        let curve = |v: f32| Curve { keys: vec![Key { frame: 0.0, value: v, slopes: [0.0; 2] }], mode: 0 };
        let curves = [Curve::default(), Curve::default(), Curve::default(), Curve::default(), curve(0.25)];
        let clip = BchClip { uv: vec![("Eye".into(), 0, curves)], ..Default::default() };
        let mut pose = model.rest_pose();
        clip.apply(&model, 0.0, &mut pose);
        assert_eq!(pose.uv[0].x, model.materials[0].uv.x);
        assert_eq!(pose.uv[0].y[2], 0.25);
        let at = |x, y| model.materials[0].expressions.as_ref().unwrap().at([x, y]);
        assert_eq!([at(0.0, 0.0), at(0.5, 0.0), at(0.0, 0.25), at(0.5, 1.75)], [0, 1, 2, 7]);
    }
}
