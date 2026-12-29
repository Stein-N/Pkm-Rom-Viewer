//! Game Freak's own format for models and textures in Sun, Moon, Ultra Sun and
//! Ultra Moon. Shaders lie next to the models and say how a material mixes its
//! textures. The layout follows the documentation of the public domain SPICA project.

use super::bch::{Colors, Layout, Look, Paint, Skin, Slot, UPPER, commands, decode_texture, finish, texture_matrix, wrap};
use super::combiner::{Share, rgba};
use super::gfmotion;
use super::rom::package;
use crate::bytes::Bytes;
use crate::scene::*;
use anyhow::{Context, Result, bail, ensure};
use glam::{EulerRot, Mat4, Quat, Vec3};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

const MODEL: u32 = 0x1512_2117;
const TEXTURE: u32 = 0x1504_1213;
const PACK: u32 = 0x0001_0000;

/// What a file of this format holds
#[derive(Default)]
pub struct Parts<'a> {
    pub models: Vec<GfModel<'a>>,
    pub textures: Vec<GfTexture<'a>>,
    pub shaders: Vec<Shader>,
    /// Names made of their place, and the files, which take a while to read
    pub motions: Vec<(String, &'a [u8])>,
}

impl Parts<'_> {
    /// Motions that fit a model
    pub fn clips(&self, model: &Model) -> Vec<NamedClip> {
        let read = |(name, d): &(String, &[u8])| Some((name.clone(), gfmotion::parse(d).ok().filter(|c| c.matches(model) > 0)?));
        self.motions.iter().filter_map(read).map(|(name, c)| NamedClip { name, kind: c.kind(), clip: Arc::new(c) }).collect()
    }
}

pub struct GfModel<'a> {
    d: &'a [u8],
    /// Name in a pack; others are called like their first bone
    name: String,
}

#[derive(Clone)]
pub struct GfTexture<'a> {
    pub name: String,
    d: &'a [u8],
    size: [usize; 2],
    format: u8,
}

/// Mixing of colors: writes to the registers of the GPU
#[derive(Clone)]
pub struct Shader {
    pub name: String,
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

/// Motions by number: how many there may be, then the place of each, counted from
/// behind the first word, and 0 where there is none
pub fn motion_table(d: &[u8]) -> Option<Vec<(usize, &[u8])>> {
    let count = d.u32_at(0).ok().filter(|n| (1..4096).contains(n))? as usize;
    let places: Vec<usize> = (0..count).map(|i| d.u32_at(4 + 4 * i).map(|p| p as usize)).collect::<Result<_>>().ok()?;
    let used = || places.iter().enumerate().filter(|p| *p.1 != 0);
    let end = |from: usize| places.iter().copied().filter(|p| *p > from).min().map_or(d.len(), |p| p + 4);
    let list = used().map(|(i, p)| Some((i, d.get(p + 4..end(*p))?))).collect::<Option<Vec<_>>>()?;
    let fits = used().next().is_some_and(|p| *p.1 == 4 * count) && list.iter().all(|m| m.1.u32_at(0).is_ok_and(|n| n == gfmotion::MAGIC));
    fits.then_some(list)
}

/// Collects models, textures and shaders in a file, however deeply nested.
pub fn collect<'a>(d: &'a [u8], out: &mut Parts<'a>) {
    gather(d, "", out);
}

fn gather<'a>(d: &'a [u8], place: &str, out: &mut Parts<'a>) {
    match d.u32_at(0) {
        Ok(MODEL) => out.models.push(GfModel { d, name: String::new() }),
        Ok(TEXTURE) => match (GfTexture::parse(d), Shader::parse(d)) {
            (Ok(t), _) => out.textures.push(t),
            (_, Ok(s)) => out.shaders.push(s),
            _ => {}
        },
        Ok(gfmotion::MAGIC) => out.motions.push((format!("motion{place}"), d)),
        Ok(PACK) => _ = pack(d, out),
        _ => {
            if let Some((_, parts)) = package(d) {
                // What nearly every file has around it says nothing.
                let place = if parts.len() == 1 { String::new() } else { format!("{place}_") };
                parts.iter().enumerate().for_each(|(i, p)| gather(p, &if place.is_empty() { String::new() } else { format!("{place}{i:02}") }, out));
            } else if let Some(list) = motion_table(d) {
                out.motions.extend(list.into_iter().map(|(i, m)| (format!("motion_{i:03}"), m)));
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
                // Three lists: whole ones, those for vertices and those that mix colors
                2..=4 => out.shaders.extend(Shader::parse(d)),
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
    /// Names of the shaders and textures it uses
    pub fn needs(&self) -> Result<[Vec<String>; 2]> {
        let mut r = Reader { d: self.d, at: 8 };
        r.section("gfmodel")?;
        let (shaders, textures) = (r.list()?, r.list()?);
        Ok([shaders, textures.iter().map(|t| stem(t).to_owned()).collect()])
    }

    /// The same for a copy of the model somewhere else
    pub fn mark(&self) -> u64 {
        let mut h = DefaultHasher::new();
        let end = self.head().map_or(0, |h| h.end) + 0x2000;
        (self.name(), &self.d[..end.min(self.d.len())]).hash(&mut h);
        h.finish()
    }

    /// Its bytes, and maybe those behind it
    pub fn data(&self) -> &[u8] {
        self.d
    }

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
    /// `plain_sea` is for Sun and Moon, whose sea has one color and waves with coordinates of
    /// their own.
    pub fn model(&self, shaders: &[&Shader], plain_sea: bool, find: &mut dyn FnMut(&str) -> Option<Texture>) -> Result<Model> {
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
        let mut get = |name: &str| known.entry(name.to_owned()).or_insert_with(|| find(name).map(noon)).clone();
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
        // Materials with a second picture on top, and the ones for it
        let mut layers: Vec<Layered> = Vec::new();
        for at in &starts {
            let paint = self.paint(*at, shaders, plain_sea)?;
            // A mask has its own coordinates, so it cannot be a part of the other pictures.
            let mask = paint.combiner.mask().and_then(|(unit, channel, shades)| Mask::new(&paint.units[unit], unit, (channel, shades), get(&paint.units[unit].texture)?));
            let by = mask.as_ref().map(|m| m.unit);
            let shares = if by.is_some() || paint.combiner.has_layers() { [0.0, 1.0].map(|value| Some(Share { unit: by, value })).to_vec() } else { vec![None] };
            for share in shares {
                let (mut m, image, colors) = paint.clone().bake(&mut get, Look { share, ..Look::default() });
                if let Some(t) = image {
                    let same = |x: &Texture| x.name == t.name && x.rgba == t.rgba;
                    m.texture = Some(out.textures.iter().position(same).unwrap_or_else(|| {
                        out.textures.push(t);
                        out.textures.len() - 1
                    }));
                }
                if share.is_some_and(|s| s.value == 1.0) {
                    m.name += UPPER;
                    layers.push(Layered { lower: out.materials.len() - 1, mask: mask.clone() });
                }
                out.materials.push(m);
                colored.push(colors);
                paints.push((paint.clone(), share));
            }
        }
        if out.materials.is_empty() {
            out.materials.push(Material::default());
        }
        let mut uvs = Vec::new();
        for _ in 0..head.meshes {
            let end = r.section("mesh")?;
            mesh(&mut r, n, &mut out, &mut uvs, &|m| paints.get(m).and_then(|p: &(Paint, Option<Share>)| p.0.sets).unwrap_or([0, 1, 2]))?;
            r.at = end;
        }
        split(&mut out, &layers, &mut colored, uvs);
        // Some parts only hide what is behind them: nothing of their own color, all of what
        // is there. Without them the rest is what one sees. The low sun shines red on the sea
        // of Ultra Sun and Ultra Moon, but here it is always noon.
        let unseen = |m: &Mesh| paints.get(m.material).is_some_and(|p| p.0.operation >> 8 & 1 == 1 && (p.0.blend >> 16 & 0xFF == 0x10 || p.0.units[0].texture == "sky_shine"));
        if !out.meshes.iter().all(unseen) {
            out.meshes.retain(|m| !unseen(m));
        }
        finish(&mut out, &colored, &mut |k, look| Ok(paints[k].0.clone().bake(&mut get, Look { share: paints[k].1, ..look }).1))?;
        Ok(out)
    }

    /// Settings of a material
    fn paint(&self, at: usize, shaders: &[&Shader], plain_sea: bool) -> Result<Paint> {
        let mut r = Reader { d: self.d, at };
        let mut out = Paint { name: r.name()?, exact: true, ..Default::default() };
        // Its set of shaders, the one for vertices, and the one that mixes colors
        let (_, _, shader) = (r.name()?, r.name()?, r.name()?);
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
        let own = commands(r.bytes(length)?)?;
        out.sets = coordinate_sets(&own).filter(|s| has_waves_apart(*s, [0, 1].map(|u| out.units[u].texture.as_str()), plain_sea));
        own.into_iter().for_each(|(reg, v)| out.command(reg, v));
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
        out.combiner.follows_rim = true;
        out.diffuse = colors[11].to_le_bytes();
        Ok(out)
    }
}

/// Which coordinates of the vertices each unit takes. The first value of the program for
/// vertices tells it, the first unit last. Other numbers stand for reflections.
fn coordinate_sets(commands: &[(u32, u32)]) -> Option<[usize; 3]> {
    let i = commands.iter().position(|c| *c == (0x2C0, 1 << 31))?;
    let [_, z, y, x] = commands.get(i + 1..i + 5)? else { return None };
    let sets = [x, y, z].map(|c| f32::from_bits(c.1) as usize);
    sets.iter().all(|s| *s < 3).then_some(sets)
}

/// Whether it is water with a picture that has its color by depth and another one with its
/// waves. Other materials look right without their own coordinates.
fn has_waves_apart(sets: [usize; 3], [color, waves]: [&str; 2], plain_sea: bool) -> bool {
    let water = color.contains("water") || color.starts_with("com_sea_");
    // Rivers in Ultra Space, whose maps are number 7, have the waves of the sea.
    let river = color.starts_with("f07") && waves == "com_seabase";
    let sea = plain_sea && color == "com_seacolor" && waves == "com_seabase";
    sets == [1, 0, 1] && (water || sea) || sets[..2] == [1, 0] && river
}

/// The color of the sea is a picture of a whole day, from noon to noon, and from deep
/// water to the shore. The program moves it; here it is always noon.
fn noon(t: Texture) -> Texture {
    if !t.name.starts_with("com_seacolor") {
        return t;
    }
    let at = 4 * (t.height * 3 / 4 * t.width) as usize;
    let color = t.rgba.get(at..at + 4).unwrap_or(&[0; 4]).repeat(64);
    Texture { width: 8, height: 8, rgba: color, ..t }
}

/// Coordinates of a vertex for each texture unit
type Coordinates = [[f32; 2]; 3];

/// A material with another one on top, which follows it in the list
struct Layered {
    lower: usize,
    /// What says how much there is of the upper one, if it is not the vertices
    mask: Option<Mask>,
}

/// A picture that says how much there is of two others
#[derive(Clone)]
struct Mask {
    unit: usize,
    /// Part of the color as the hardware counts them
    channel: u32,
    /// Whether its color shades the pictures
    shades: bool,
    image: Texture,
    uv: UvTransform,
    wrap: [Wrap; 2],
}

impl Mask {
    fn new(slot: &Slot, unit: usize, (channel, shades): (u32, bool), image: Texture) -> Option<Self> {
        (slot.mapped && image.width > 0 && image.height > 0).then(|| Self { unit, channel, shades, image, uv: texture_matrix(&slot.placement), wrap: slot.wrap })
    }

    /// How much there is of the upper picture at a place
    fn at(&self, c: [f32; 2]) -> f32 {
        let part = [3, 0, 1, 2][[1, 2, 4, 6].iter().position(|c| *c == self.channel >> 1).unwrap_or(0)];
        let v = self.part(c, part);
        if self.channel & 1 != 0 { 1.0 - v } else { v }
    }

    /// Opacity and color for a vertex at a place
    fn color(&self, c: [f32; 2], vertex: &mut Vertex) {
        vertex.color[3] = self.at(c);
        if self.shades {
            (0..3).for_each(|k| vertex.color[k] *= self.part(c, k));
        }
    }

    /// A part of its color at a place, smooth between the pixels
    fn part(&self, c: [f32; 2], part: usize) -> f32 {
        let t = &self.image;
        let size = [t.width as i32, t.height as i32];
        let p = [self.uv.x, self.uv.y].map(|r| r[0] * c[0] + r[1] * c[1] + r[2]);
        let p: [f32; 2] = std::array::from_fn(|k| p[k] * size[k] as f32 - 0.5);
        let pixel = |k: usize, v: i32| match self.wrap[k] {
            Wrap::Clamp => v.clamp(0, size[k] - 1),
            Wrap::Repeat => v.rem_euclid(size[k]),
            Wrap::Mirror => {
                let v = v.rem_euclid(2 * size[k]);
                if v < size[k] { v } else { 2 * size[k] - 1 - v }
            }
        };
        let value = |x: i32, y: i32| t.rgba[(4 * (pixel(1, y) * size[0] + pixel(0, x))) as usize + part] as f32 / 255.0;
        let ([x, y], [u, v]) = (p.map(|v| v.floor() as i32), p.map(|v| v - v.floor()));
        let row = |y: i32| value(x, y) * (1.0 - u) + value(x + 1, y) * u;
        row(y) * (1.0 - v) + row(y + 1) * v
    }

    /// Splits triangles until their corners tell what the picture shows between them, and
    /// makes it the opacity of the vertices.
    fn apply(&self, list: Vec<u32>, vertices: &mut Vec<Vertex>, uvs: &mut Vec<Coordinates>) -> Vec<u32> {
        const DEPTH: u32 = 4;
        const NEAR: f32 = 0.15;
        /// Smaller triangles are fine as they are, in centimeters.
        const SMALL: f32 = 50.0;
        // Vertices of other materials may be the same.
        let mut copies: HashMap<u32, u32> = HashMap::new();
        let mut middles: HashMap<(u32, u32), u32> = HashMap::new();
        let mut open: Vec<([u32; 3], u32)> = list.as_chunks::<3>().0.iter().map(|t| (t.map(|v| *copies.entry(v).or_insert_with(|| {
            vertices.push(vertices[v as usize]);
            uvs.push(uvs[v as usize]);
            vertices.last_mut().unwrap().color[3] = self.at(uvs[v as usize][self.unit]);
            vertices.len() as u32 - 1
        })), 0)).collect();
        let first = (vertices.len() - copies.len()) as u32;
        let mut out = Vec::new();
        while let Some((t, depth)) = open.pop() {
            let mix = |a: u32, b: u32| std::array::from_fn(|u| std::array::from_fn(|k| (uvs[a as usize][u][k] + uvs[b as usize][u][k]) * 0.5));
            let sides = [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])];
            let alpha = |v: u32| vertices[v as usize].color[3];
            let wrong = || {
                let center: [f32; 2] = std::array::from_fn(|k| t.iter().map(|v| uvs[*v as usize][self.unit][k]).sum::<f32>() / 3.0);
                let off = (self.at(center) - t.iter().map(|v| alpha(*v)).sum::<f32>() / 3.0).abs();
                off > NEAR || sides.iter().any(|&(a, b)| {
                    let c: Coordinates = mix(a, b);
                    (self.at(c[self.unit]) - (alpha(a) + alpha(b)) * 0.5).abs() > NEAR
                })
            };
            let corner = |v: u32| Vec3::from(vertices[v as usize].pos);
            let small = sides.iter().all(|&(a, b)| corner(a).distance(corner(b)) < SMALL);
            if depth == DEPTH || small || !wrong() {
                out.extend(t);
                continue;
            }
            let [ab, bc, ca] = sides.map(|(a, b)| *middles.entry((a.min(b), a.max(b))).or_insert_with(|| {
                let c: Coordinates = std::array::from_fn(|u| std::array::from_fn(|k| (uvs[a as usize][u][k] + uvs[b as usize][u][k]) * 0.5));
                let mut new = middle(&vertices[a as usize], &vertices[b as usize]);
                new.color[3] = self.at(c[self.unit]);
                vertices.push(new);
                uvs.push(c);
                vertices.len() as u32 - 1
            }));
            open.extend([[t[0], ab, ca], [ab, t[1], bc], [ca, bc, t[2]], [ab, bc, ca]].map(|t| (t, depth + 1)));
        }
        // The color comes last, so that new vertices take the one of the model.
        (first as usize..vertices.len()).for_each(|v| self.color(uvs[v][self.unit], &mut vertices[v]));
        out
    }
}

/// The vertex half way between two others
fn middle(a: &Vertex, b: &Vertex) -> Vertex {
    fn mix<const N: usize>(a: [f32; N], b: [f32; N]) -> [f32; N] {
        std::array::from_fn(|k| (a[k] + b[k]) * 0.5)
    }
    let normal = Vec3::from(mix(a.normal, b.normal)).normalize_or(Vec3::Y).to_array();
    Vertex { pos: mix(a.pos, b.pos), normal, uv: mix(a.uv, b.uv), color: mix(a.color, b.color), ..*a }
}

/// Puts the second picture of a material on top as a layer of its own.
fn split(out: &mut Model, layers: &[Layered], colored: &mut [Colors], mut uvs: Vec<Coordinates>) {
    for l in layers {
        let (lower, upper) = (l.lower, l.lower + 1);
        let mut more = Vec::new();
        for i in (0..out.meshes.len()).filter(|i| out.meshes[*i].material == lower).collect::<Vec<_>>() {
            let mut list = out.indices[out.meshes[i].indices.start as usize..out.meshes[i].indices.end as usize].to_vec();
            if let Some(m) = &l.mask {
                list = m.apply(list, &mut out.vertices, &mut uvs);
            }
            let alpha = |t: &[u32; 3]| t.map(|i| out.vertices[i as usize].color[3]);
            let all = list.as_chunks::<3>().0;
            // The lower one stays below all of it. Only it is solid: where it is missing, water
            // that is drawn later covers the upper one.
            let below: Vec<u32> = list.clone();
            let above: Vec<u32> = all.iter().filter(|t| alpha(t).iter().any(|a| *a > 0.01)).flatten().copied().collect();
            // The upper one has vertices of its own, as only they fade out.
            let unit = out.materials[upper].unit;
            let mut copies: HashMap<u32, u32> = HashMap::new();
            let above: Vec<u32> = above.into_iter().map(|v| *copies.entry(v).or_insert_with(|| {
                out.vertices.push(Vertex { uv: uvs[v as usize][unit], ..out.vertices[v as usize] });
                uvs.push(uvs[v as usize]);
                out.vertices.len() as u32 - 1
            })).collect();
            let name = out.meshes[i].name.clone();
            let mut add = |l: Vec<u32>| {
                let start = out.indices.len() as u32;
                out.indices.extend(l);
                start..out.indices.len() as u32
            };
            out.meshes[i].indices = add(below);
            more.push(Mesh { name, material: upper, indices: add(above) });
        }
        out.meshes.extend(more);
        if out.materials[upper].alpha == Alpha::Opaque {
            out.materials[upper].alpha = Alpha::Blend;
        }
        // The lower one is as solid as its material says.
        if out.materials[lower].alpha == Alpha::Opaque || l.mask.is_some() {
            colored[lower].alpha = false;
        }
        colored[upper].alpha = true;
    }
    if layers.is_empty() {
        return;
    }
    out.meshes.retain(|m| !m.indices.is_empty());
    let old = std::mem::take(&mut out.indices);
    let mut used: HashMap<u32, u32> = HashMap::new();
    let mut vertices = Vec::new();
    for m in &mut out.meshes {
        let start = out.indices.len() as u32;
        out.indices.extend(old[m.indices.start as usize..m.indices.end as usize].iter().map(|v| *used.entry(*v).or_insert_with(|| {
            vertices.push(out.vertices[*v as usize]);
            vertices.len() as u32 - 1
        })));
        m.indices = start..out.indices.len() as u32;
    }
    out.vertices = vertices;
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
fn mesh(r: &mut Reader, bones: usize, out: &mut Model, uvs: &mut Vec<Coordinates>, sets: &dyn Fn(usize) -> [usize; 3]) -> Result<()> {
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
        let sets = sets(material);
        let unit = sets[out.materials[material].unit] as u64;
        let skin = if bones == 0 { Skin::Fixed } else { Skin::Smooth(bones) };
        let first = out.vertices.len();
        layout.add(vertices, &raw, 0, &p.table, skin, (&name, material, unit), out)?;
        if layout.has_one_normal() {
            face_forward(out, first);
        }
        uvs.extend(layout.coordinates(vertices, &raw)?.into_iter().map(|c| sets.map(|s| c[s])));
    }
    Ok(())
}

/// Some eyes have a single normal that points into the head. The game does not shade them;
/// here they have to face the way their triangles do. They are the last mesh of the model.
fn face_forward(out: &mut Model, first: usize) {
    let Some(mesh) = out.meshes.last() else { return };
    let list = &out.indices[mesh.indices.start as usize..mesh.indices.end as usize];
    let faces: Vec3 = list.as_chunks::<3>().0.iter().map(|t| {
        let [a, b, c] = t.map(|i| Vec3::from(out.vertices[i as usize].pos));
        (b - a).cross(c - a)
    }).sum();
    for v in &mut out.vertices[first..] {
        let n = Vec3::from(v.normal);
        // Many walls and floors have one that points up on purpose, for even light.
        if n.y.abs() < 0.5 && n.dot(faces.normalize_or_zero()) < -0.7 {
            v.normal = (-n).to_array();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn water_has_its_color_apart_from_its_waves() {
        let value = |v: [f32; 4]| -> Vec<(u32, u32)> { [(0x2C0, 1 << 31)].into_iter().chain((0..).zip(v).map(|(k, v)| (0x2C1 + k, v.to_bits()))).collect() };
        let sets = coordinate_sets(&[vec![(0x40, 2)], value([0.0, 1.0, 0.0, 1.0])].concat());
        assert_eq!(sets, Some([1, 0, 1]));
        assert_eq!(coordinate_sets(&value([0.0, 2.0, 1.0, 0.0])), Some([0, 1, 2]));
        // A reflection, and none at all
        assert_eq!(coordinate_sets(&value([0.0, 0.0, 4.0, 0.0])), None);
        assert_eq!(coordinate_sets(&value([0.0; 4])[..3]), None);
        assert!(has_waves_apart([1, 0, 1], ["f9_water02", "x"], false) && !has_waves_apart([0, 1, 2], ["f9_water02", "x"], true) && !has_waves_apart([1, 0, 1], ["f9_rock01", "x"], true));
        assert!(has_waves_apart([1, 0, 0], ["f0701_gr06", "com_seabase"], false) && !has_waves_apart([1, 0, 1], ["sea_m", "com_seabase"], true));
        // The sea of Sun and Moon, and the same material in the other games
        assert_eq!([true, false].map(|s| has_waves_apart([1, 0, 1], ["com_seacolor", "com_seabase"], s)), [true, false]);
        // The color comes from the first picture, and the waves are its mean in all places.
        let image = |name: &str, p: [[u8; 4]; 2]| Texture { name: name.into(), width: 2, height: 1, rgba: p.concat(), ..Default::default() };
        let mut paint = Paint { exact: true, sets, ..Default::default() };
        for (unit, name) in paint.units.iter_mut().zip(["color", "waves"]) {
            (unit.texture, unit.mapped) = (name.into(), true);
        }
        // Stage 0: the first picture times the second one
        paint.command(0xC0, 0x000F_0043);
        paint.command(0xC2, 1);
        let mut get = |n: &str| Some(if n == "color" { image(n, [[200, 0, 0, 255], [0, 200, 0, 255]]) } else { image(n, [[255; 4], [1, 1, 1, 255]]) });
        let (m, baked, _) = paint.clone().bake(&mut get, Look::default());
        let p = baked.unwrap().rgba;
        assert_eq!(m.unit, 0);
        // Where the color is the same everywhere, the picture is the one of the waves with
        // their coordinates.
        let mut get = |n: &str| Some(if n == "color" { Texture { width: 8, height: 8, rgba: [0, 0, 255, 255].repeat(64), ..image(n, [[0; 4]; 2]) } } else { Texture { width: 16, height: 1, rgba: [[255; 4], [51, 51, 51, 255]].concat().repeat(8), ..image(n, [[0; 4]; 2]) } });
        let (sea, waves, _) = paint.clone().bake(&mut get, Look::default());
        let waves = waves.unwrap();
        assert_eq!((sea.unit, waves.width, waves.rgba[2], waves.rgba[6]), (1, 16, 255, 51));
        assert!((95..=105).contains(&p[0]) && (95..=105).contains(&p[5]), "{p:?}");
    }

    #[test]
    fn single_normals_face_the_way_of_the_triangles() {
        let v = |x: f32, y: f32| Vertex { pos: [x, y, 0.0], normal: [0.0, 0.0, -1.0], ..Default::default() };
        let mut m = Model { name: String::new(), vertices: vec![v(9.0, 9.0), v(0.0, 0.0), v(1.0, 0.0), v(0.0, 1.0)], indices: vec![1, 2, 3], meshes: vec![Mesh { name: String::new(), material: 0, indices: 0..3 }], materials: Vec::new(), textures: Vec::new(), joint_names: Vec::new(), rest: Vec::new(), rig: crate::scene::Rig::Tree(Default::default()) };
        face_forward(&mut m, 1);
        assert_eq!(m.vertices.iter().map(|v| v.normal[2]).collect::<Vec<_>>(), [-1.0, 1.0, 1.0, 1.0]);
        m.indices = vec![1, 3, 2];
        face_forward(&mut m, 1);
        assert_eq!(m.vertices[1].normal[2], -1.0);
        // One that points up stays, even on a ceiling.
        for (i, z) in [1, 2, 3].into_iter().zip([0.0, 0.0, 1.0]) {
            (m.vertices[i].pos, m.vertices[i].normal) = ([m.vertices[i].pos[0], 0.0, z], [0.0, 1.0, 0.0]);
        }
        m.indices = vec![1, 2, 3];
        face_forward(&mut m, 1);
        assert_eq!(m.vertices[1].normal, [0.0, 1.0, 0.0]);
    }

    #[test]
    fn masks_split_triangles_where_they_change() {
        // Left half dark, right half light
        let rgba: Vec<u8> = (0..64).flat_map(|i| [0, 0, 0, if i % 8 < 4 { 0 } else { 255 }]).collect();
        let slot = Slot { placement: Placement { tool: 1, ..Default::default() }, wrap: [Wrap::Clamp; 2], mapped: true, ..Default::default() };
        let mask = Mask::new(&slot, 2, (2, false), Texture { width: 8, height: 8, rgba, ..Default::default() }).unwrap();
        assert_eq!([0.1, 0.5, 0.9].map(|x| mask.at([x, 0.5])), [0.0, 0.5, 1.0]);
        let corners = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [0.1, 0.0], [0.2, 0.0], [0.1, 0.1]];
        let mut vertices: Vec<Vertex> = corners.iter().map(|c| Vertex { pos: [c[0] * 1000.0, 0.0, c[1] * 1000.0], ..Default::default() }).collect();
        let mut uvs: Vec<Coordinates> = corners.iter().map(|c| [[0.0; 2], [0.0; 2], *c]).collect();
        let large = mask.apply(vec![0, 1, 2], &mut vertices, &mut uvs);
        assert!(large.len() > 3 * 16 && large.iter().all(|v| (*v as usize) < vertices.len()) && vertices.len() == uvs.len());
        // Every new corner has the value of its place.
        assert!(large.iter().all(|v| (vertices[*v as usize].color[3] - mask.at([vertices[*v as usize].pos[0] / 1000.0, 0.5])).abs() < 1e-5));
        assert_eq!(mask.apply(vec![3, 4, 5], &mut vertices, &mut uvs).len(), 3);
    }
}
