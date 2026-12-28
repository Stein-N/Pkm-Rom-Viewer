//! Game Freak's own format for models and textures in Sun, Moon, Ultra Sun and
//! Ultra Moon. Shaders lie next to the models and say how a material mixes its
//! textures. The layout follows the documentation of the public domain SPICA project.

use super::bch::{BchClip, Layout, Look, Paint, Skin, Slot, commands, decode_texture, finish, wrap};
use super::combiner::rgba;
use super::gfmotion;
use super::rom::package;
use crate::bytes::Bytes;
use crate::scene::*;
use anyhow::{Context, Result, bail, ensure};
use glam::{EulerRot, Mat4, Quat, Vec3};
use std::collections::HashMap;

const MODEL: u32 = 0x1512_2117;
const TEXTURE: u32 = 0x1504_1213;
const PACK: u32 = 0x0001_0000;

/// What a file of this format holds
#[derive(Default)]
pub struct Parts<'a> {
    pub models: Vec<GfModel<'a>>,
    pub textures: Vec<GfTexture<'a>>,
    pub shaders: Vec<Shader>,
    pub motions: Vec<BchClip>,
}

pub struct GfModel<'a> {
    d: &'a [u8],
    /// Name in a pack; others are called like their first bone
    name: String,
}

pub struct GfTexture<'a> {
    pub name: String,
    d: &'a [u8],
    size: [usize; 2],
    format: u8,
}

/// Mixing of colors: writes to the registers of the GPU
pub struct Shader {
    name: String,
    commands: Vec<(u32, u32)>,
}

/// Reads one value after the other.
struct Reader<'a> {
    d: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn u8(&mut self) -> Result<u8> {
        self.at += 1;
        self.d.u8_at(self.at - 1)
    }
    fn u32(&mut self) -> Result<u32> {
        self.at += 4;
        self.d.u32_at(self.at - 4)
    }
    fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_bits(self.u32()?))
    }
    fn vec3(&mut self) -> Result<Vec3> {
        Ok(Vec3::new(self.f32()?, self.f32()?, self.f32()?))
    }
    /// Text with its length in front
    fn text(&mut self) -> Result<String> {
        let n = self.u8()? as usize;
        self.at += n;
        Ok(String::from_utf8_lossy(self.d.sub(self.at - n, n)?).into_owned())
    }
    /// The same behind a checksum
    fn name(&mut self) -> Result<String> {
        self.at += 4;
        self.text()
    }
    /// Text that fills a fixed room
    fn wide(&mut self) -> Result<String> {
        self.at += 64;
        self.d.fixed_str(self.at - 64, 64)
    }
    /// Checksums and names
    fn list(&mut self) -> Result<Vec<String>> {
        let n = self.u32()?;
        ensure!(n < 4096, "too many names");
        (0..n).map(|_| {
            self.at += 4;
            self.wide()
        }).collect()
    }
    fn align(&mut self) {
        self.at = self.at.next_multiple_of(16);
    }
    /// Starts a section and returns where it ends.
    fn section(&mut self, name: &str) -> Result<usize> {
        self.align();
        let head = self.d.sub(self.at, 16)?;
        ensure!(head.starts_with(name.as_bytes()), "no section {name}");
        self.at += 16;
        Ok(self.at + head.u32_at(8)? as usize)
    }
    fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        self.at += n;
        self.d.sub(self.at - n, n)
    }
}

/// Collects models, textures and shaders in a file, however deeply nested.
pub fn collect<'a>(d: &'a [u8], out: &mut Parts<'a>) {
    match d.u32_at(0) {
        Ok(MODEL) => out.models.push(GfModel { d, name: String::new() }),
        Ok(TEXTURE) => match (GfTexture::parse(d), Shader::parse(d)) {
            (Ok(t), _) => out.textures.push(t),
            (_, Ok(s)) => out.shaders.push(s),
            _ => {}
        },
        Ok(gfmotion::MAGIC) => out.motions.extend(gfmotion::parse(d)),
        Ok(PACK) => _ = pack(d, out),
        _ => {
            if let Some((_, parts)) = package(d) {
                parts.into_iter().for_each(|p| collect(p, out));
            }
        }
    }
}

/// Models, textures and shaders with names, each kind with its own list
fn pack<'a>(d: &'a [u8], out: &mut Parts<'a>) -> Result<()> {
    let counts: Vec<usize> = (0..5).map(|i| Ok(d.u32_at(4 + 4 * i)? as usize)).collect::<Result<_>>()?;
    ensure!(counts.iter().all(|n| *n < 4096), "no pack");
    let mut list = 24;
    for (kind, n) in counts.into_iter().enumerate() {
        for i in 0..n {
            let mut r = Reader { d, at: d.u32_at(list + 4 * i)? as usize };
            let (name, at) = (r.text()?, r.u32()? as usize);
            let d = d.get(at..).context("entry")?;
            match kind {
                0 if d.u32_at(0)? == MODEL => out.models.push(GfModel { d, name }),
                1 => out.textures.extend(GfTexture::parse(d)),
                2 => out.shaders.extend(Shader::parse(d)),
                _ => {}
            }
        }
        list += 4 * n;
    }
    Ok(())
}

/// Texture names carry the ending of the file they came from.
fn stem(name: &str) -> &str {
    name.trim_end_matches(".tga")
}

impl<'a> GfTexture<'a> {
    fn parse(d: &'a [u8]) -> Result<Self> {
        ensure!(d.sub(8, 8)?.starts_with(b"texture"), "no texture");
        let length = d.u32_at(24)? as usize;
        let size = [d.u16_at(104)? as usize, d.u16_at(106)? as usize];
        let format = match d.u16_at(108)? {
            2 => 3,
            3 => 1,
            4 => 0,
            0x16 => 4,
            0x17 => 2,
            0x23 => 5,
            0x24 => 6,
            0x25 => 7,
            0x26 => 8,
            0x27 => 9,
            0x28 => 10,
            0x29 => 11,
            0x2A => 12,
            0x2B => 13,
            f => bail!("texture format {f:#x}"),
        };
        Ok(Self { name: stem(&d.fixed_str(40, 64)?).to_owned(), d: d.get(128..).context("texture data")?.get(..length).context("texture data")?, size, format })
    }

    pub fn decode(&self) -> Result<Texture> {
        let [w, h] = self.size;
        let (rgba, label) = decode_texture(self.d, w, h, self.format)?;
        Ok(Texture { name: self.name.clone(), width: w as u32, height: h as u32, rgba, format: label.into() })
    }
}

impl Shader {
    fn parse(d: &[u8]) -> Result<Self> {
        let mut r = Reader { d, at: 8 };
        r.section("shader")?;
        let name = r.wide()?;
        // A checksum, how many parts follow and their size
        r.at += 4;
        let count = r.u32()?;
        r.align();
        let mut out = Vec::new();
        for _ in 0..count.min(64) {
            let length = r.u32()? as usize;
            r.at += 12 + 64;
            out.extend(commands(r.bytes(length)?)?);
        }
        Ok(Self { name, commands: out })
    }
}

impl GfModel<'_> {
    /// Name of the model: in its pack, or the one of the first bone
    pub fn name(&self) -> String {
        if !self.name.is_empty() {
            return self.name.clone();
        }
        self.head().map(|h| h.bones.first().map_or(String::new(), |b| b.0.clone())).unwrap_or_default()
    }

    fn head(&self) -> Result<Head> {
        let mut r = Reader { d: self.d, at: 8 };
        let end = r.section("gfmodel")?;
        let (_shaders, _textures, materials, meshes) = (r.list()?, r.list()?, r.list()?, r.list()?);
        // Bounds and a matrix
        r.at += 32 + 64;
        let (length, offset) = (r.u32()? as usize, r.u32()? as usize);
        r.at += 8 + length + offset;
        let count = r.u32()?;
        r.at += 12;
        ensure!(count < 4096, "too many bones");
        let bones = (0..count).map(|_| Ok((r.text()?, r.text()?, r.u8()?, [r.vec3()?, r.vec3()?, r.vec3()?]))).collect::<Result<_>>()?;
        Ok(Head { bones, materials: materials.len(), meshes: meshes.len(), end })
    }

    /// `find` supplies textures, `shaders` all shaders that are at hand.
    pub fn model(&self, shaders: &[&Shader], find: &mut dyn FnMut(&str) -> Option<Texture>) -> Result<Model> {
        let head = self.head()?;
        let (mut joint_names, mut rest) = (Vec::new(), Vec::new());
        let mut rig = TreeRig::default();
        for (name, parent, flags, [scale, turn, at]) in &head.bones {
            rig.parents.push(joint_names.iter().position(|n| n == parent));
            rig.scale_compensate.push(flags & 1 != 0);
            joint_names.push(name.clone());
            rest.push(Joint::new(*scale, Quat::from_euler(EulerRot::ZYX, turn.z, turn.y, turn.x), *at));
        }
        let world = rig.world(&rest);
        let n = rest.len();
        rig.skin = world.iter().enumerate().map(|(j, m)| (j, if m.determinant().abs() > 1e-12 { m.inverse() } else { Mat4::IDENTITY })).collect();
        rig.skin.extend((0..n).map(|j| (j, Mat4::IDENTITY)));

        let mut known: HashMap<String, Option<Texture>> = HashMap::new();
        let mut get = |name: &str| known.entry(name.to_owned()).or_insert_with(|| find(name)).clone();
        let mut r = Reader { d: self.d, at: head.end };
        // Tables of light may come first.
        r.align();
        while r.d.sub(r.at, 16).is_ok_and(|h| !h.starts_with(b"material") && !h.starts_with(b"mesh") && r.at < r.d.len()) {
            r.at += 16;
        }
        let mut starts = Vec::new();
        for _ in 0..head.materials {
            let end = r.section("material")?;
            starts.push(r.at);
            r.at = end;
        }
        let mut out = Model { name: self.name(), vertices: Vec::new(), indices: Vec::new(), meshes: Vec::new(), materials: Vec::new(), textures: Vec::new(), joint_names, rest, rig: Rig::Tree(rig) };
        let (mut colored, mut paints) = (Vec::new(), Vec::new());
        for at in &starts {
            let paint = self.paint(*at, shaders)?;
            let (mut m, image, colors) = paint.clone().bake(&mut get, Look::default());
            if let Some(t) = image {
                let same = |x: &Texture| x.name == t.name && x.rgba == t.rgba;
                m.texture = Some(out.textures.iter().position(same).unwrap_or_else(|| {
                    out.textures.push(t);
                    out.textures.len() - 1
                }));
            }
            out.materials.push(m);
            colored.push(colors);
            paints.push(paint);
        }
        if out.materials.is_empty() {
            out.materials.push(Material::default());
        }
        for _ in 0..head.meshes {
            let end = r.section("mesh")?;
            mesh(&mut r, n, &mut out)?;
            r.at = end;
        }
        finish(&mut out, &colored, &mut |k, look| Ok(paints[k].clone().bake(&mut get, look).1))?;
        Ok(out)
    }

    /// Settings of a material
    fn paint(&self, at: usize, shaders: &[&Shader]) -> Result<Paint> {
        let mut r = Reader { d: self.d, at };
        let mut out = Paint { name: r.name()?, ..Default::default() };
        let (_, shader, _) = (r.name()?, r.name()?, r.name()?);
        // Tables of light, and the number of the texture with bumps
        r.at += 16 + 1;
        let assigned = r.bytes(6)?;
        r.at += 1;
        // Six constants, two highlights, a color for blending, glow, ambient and diffuse light
        let colors: Vec<u32> = (0..12).map(|_| r.u32()).collect::<Result<_>>()?;
        // Edges, projection, rim light and highlights, baked textures and constants, parameters
        r.at += 4 * (10 + 9 + 1 + 4);
        let units = r.u32()?;
        ensure!(units <= 3, "too many textures");
        for _ in 0..units {
            let name = r.name()?;
            let (unit, mapping) = (r.u8()? as usize, r.u8()?);
            let scale = [r.f32()?, r.f32()?];
            let rotation = r.f32()?;
            let translation = [r.f32()?, r.f32()?];
            let wrapped = [wrap(r.u32()?), wrap(r.u32()?)];
            r.at += 12;
            let slot = out.units.get_mut(unit).context("texture unit")?;
            *slot = Slot { texture: stem(&name).to_owned(), placement: Placement { tool: 1, scale, rotation, translation }, wrap: wrapped, mapped: mapping == 0 };
        }
        r.align();
        let length = r.u32()? as usize;
        r.at += 28;
        let shader = shaders.iter().find(|s| s.name == shader).with_context(|| format!("shader {shader} missing"))?;
        shader.commands.iter().for_each(|&(reg, v)| out.command(reg, v));
        commands(r.bytes(length)?)?.into_iter().for_each(|(reg, v)| out.command(reg, v));
        for (stage, n) in assigned.iter().enumerate() {
            let color = match n {
                0..=5 => colors[*n as usize],
                // Glow, ambient and diffuse light, two highlights
                6 => colors[9],
                7 => colors[10],
                8 => colors[11],
                9 => colors[6],
                10 => colors[7],
                _ => continue,
            };
            out.combiner.set_constant(stage, rgba(color));
        }
        out.diffuse = colors[11].to_le_bytes();
        Ok(out)
    }
}

struct Head {
    /// Name, parent, flags; size, turn and place
    bones: Vec<(String, String, u8, [Vec3; 3])>,
    materials: usize,
    meshes: usize,
    /// End of the section with all of this
    end: usize,
}

/// A mesh with a part for each material
fn mesh(r: &mut Reader, bones: usize, out: &mut Model) -> Result<()> {
    /// Factors for signed and unsigned bytes, words and floats
    const SCALES: [f32; 4] = [1.0 / 127.0, 1.0 / 255.0, 1.0 / 32767.0, 1.0];
    r.at += 4;
    let name = r.wide()?;
    // An empty word, then bounds
    r.at += 4 + 32;
    let (parts, _) = (r.u32()?, r.u32()?);
    ensure!(parts < 1024, "too many parts");
    r.at += 16;
    let mut lists = Vec::new();
    loop {
        let (length, i, count) = (r.u32()? as usize, r.u32()?, r.u32()?);
        r.at += 4;
        lists.push(commands(r.bytes(length)?)?);
        if i + 1 >= count {
            break;
        }
    }
    struct Part {
        material: String,
        table: Vec<u16>,
        vertices: usize,
        indices: usize,
        count: usize,
    }
    let parts: Vec<Part> = (0..parts).map(|_| {
        r.at += 4;
        let n = r.u32()? as usize;
        let text = r.bytes(n)?;
        let material = text.fixed_str(0, n)?;
        let used = r.u8()? as usize;
        let table = r.bytes(31)?.iter().take(used).map(|b| u16::from(*b)).collect();
        r.at += 4;
        let count = r.u32()? as usize;
        Ok(Part { material, table, count, vertices: r.u32()? as usize, indices: r.u32()? as usize })
    }).collect::<Result<_>>()?;
    for (i, p) in parts.iter().enumerate() {
        let (vertices, indices) = (r.bytes(p.vertices)?, r.bytes(p.indices)?);
        let layout = Layout::parse(lists.get(3 * i).context("commands")?, Some(SCALES));
        let draw = lists.get(3 * i + 2).context("commands")?;
        let wide = draw.iter().find(|c| c.0 == 0x227).is_some_and(|c| c.1 >> 31 != 0);
        let raw: Vec<u32> = (0..p.count).map(|k| Ok(if wide { indices.u16_at(2 * k)? as u32 } else { indices.u8_at(k)? as u32 })).collect::<Result<_>>()?;
        let material = out.materials.iter().position(|m| m.name == p.material).unwrap_or(0);
        let unit = out.materials[material].unit as u64;
        let skin = if bones == 0 { Skin::Fixed } else { Skin::Smooth(bones) };
        layout.add(vertices, &raw, 0, &p.table, skin, (&name, material, unit), out)?;
    }
    Ok(())
}
