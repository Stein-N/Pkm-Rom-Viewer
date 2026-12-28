//! Collision shapes (TRCOL), which are Havok tag files.
//!
//! The files describe their own types. Everything is found by the names of
//! types and members, so other versions with moved fields work as well.

use crate::bytes::Bytes;
use anyhow::{Context, Result, bail, ensure};
use glam::Vec3;
use std::collections::HashMap;

/// Triangles of a shape
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub vertices: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
}

#[derive(Default)]
struct Type {
    name: String,
    parent: usize,
    size: usize,
    members: Vec<(String, usize)>,
}

/// A row of objects of the same type in the data
struct Item {
    kind: usize,
    at: usize,
    count: usize,
}

struct File<'a> {
    data: &'a [u8],
    types: Vec<Type>,
    items: Vec<Item>,
}

/// Contents of the first section with a name. Sections that hold others have
/// no mark in their size.
fn section<'a>(d: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> {
    let mut at = 0;
    while let Ok(head) = d.sub(at, 8) {
        let size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
        let (leaf, size) = (size >> 30 & 1 != 0, (size & 0x3FFF_FFFF) as usize);
        let body = d.get(at + 8..at + size)?;
        if &head[4..] == name {
            return Some(body);
        }
        if let Some(found) = (!leaf).then(|| section(body, name)).flatten() {
            return Some(found);
        }
        at += size;
    }
    None
}

struct Reader<'a> {
    d: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn byte(&mut self) -> Result<u64> {
        self.at += 1;
        Ok(self.d.u8_at(self.at - 1)? as u64)
    }

    /// Numbers of different lengths: the first bits tell how many bytes follow.
    fn number(&mut self) -> Result<usize> {
        let first = self.byte()?;
        let (mut value, more) = match first {
            0..0x80 => (first, 0),
            0x80..0xC0 => (first & 0x3F, 1),
            0xC0..0xE0 => (first & 0x1F, 2),
            0xE0..0xE8 => (first & 7, 3),
            0xE8..0xF0 => (first & 7, 4),
            _ => bail!("number of unknown length"),
        };
        for _ in 0..more {
            value = value << 8 | self.byte()?;
        }
        Ok(value as usize)
    }

    fn done(&self) -> bool {
        // The rest is filled up.
        self.d.get(self.at).is_none_or(|b| *b == 0xFF)
    }
}

fn words(d: Option<&[u8]>) -> Vec<String> {
    d.unwrap_or_default().split(|b| *b == 0).map(|w| String::from_utf8_lossy(w).into_owned()).collect()
}

impl<'a> File<'a> {
    fn read(d: &'a [u8]) -> Result<Self> {
        let start = d.windows(4).take(64).position(|w| w == b"TAG0").and_then(|i| i.checked_sub(4)).context("not a tag file")?;
        let d = &d[start..];
        let get = |n: &[u8; 4]| section(d, n).with_context(|| format!("section {}", String::from_utf8_lossy(n)));
        let (texts, fields) = (words(section(d, b"TST1").or(section(d, b"TSTR"))), words(section(d, b"FST1").or(section(d, b"FSTR"))));
        let mut r = Reader { d: section(d, b"TNA1").or(section(d, b"TNAM")).context("type names")?, at: 0 };
        let count = r.number()?;
        ensure!(count < 10_000, "too many types");
        // Types are counted from 1.
        let mut types = vec![Type::default()];
        for _ in 1..count {
            let name = texts.get(r.number()?).cloned().unwrap_or_default();
            for _ in 0..r.number()? {
                r.number()?;
                r.number()?;
            }
            types.push(Type { name, ..Type::default() });
        }
        let mut r = Reader { d: get(b"TBDY")?, at: 0 };
        while !r.done() {
            let i = r.number()?;
            if i == 0 {
                continue;
            }
            let mut t = Type { parent: r.number()?, ..Type::default() };
            let has = r.number()?;
            for bit in [1, 2, 4] {
                if has & bit != 0 {
                    r.number()?;
                }
            }
            if has & 8 != 0 {
                t.size = r.number()?;
                r.number()?;
            }
            if has & 0x10 != 0 {
                r.number()?;
            }
            if has & 0x20 != 0 {
                // The upper half counts properties, which are not stored.
                for _ in 0..r.number()? & 0xFFFF {
                    let name = fields.get(r.number()?).cloned().unwrap_or_default();
                    // Some members say how they are aligned.
                    if r.number()? & 0x80 != 0 {
                        r.number()?;
                    }
                    t.members.push((name, r.number()?));
                    r.number()?;
                }
            }
            if has & 0x40 != 0 {
                for _ in 0..r.number()? {
                    r.number()?;
                    r.number()?;
                }
            }
            if has & 0x80 != 0 {
                r.number()?;
            }
            if let Some(known) = types.get_mut(i) {
                (known.parent, known.size, known.members) = (t.parent, t.size, t.members);
            }
        }
        let list = get(b"ITEM")?;
        let items = list.as_chunks::<12>().0.iter().map(|e| Item {
            kind: (u32::from_le_bytes([e[0], e[1], e[2], 0])) as usize,
            at: u32::from_le_bytes([e[4], e[5], e[6], e[7]]) as usize,
            count: u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize,
        });
        Ok(Self { data: get(b"DATA")?, types, items: items.collect() })
    }

    /// Position of a member inside of a type or what it is derived from
    fn member(&self, kind: usize, name: &str) -> Option<usize> {
        let mut kind = kind;
        for _ in 0..20 {
            let t = self.types.get(kind)?;
            if let Some(m) = t.members.iter().find(|m| m.0 == name) {
                return Some(m.1);
            }
            kind = t.parent;
        }
        None
    }

    fn kind(&self, name: &str) -> Option<usize> {
        self.types.iter().position(|t| t.name == name)
    }

    /// Pointers and lists hold the number of an item.
    fn list(&self, at: usize) -> Result<&Item> {
        let i = self.data.u32_at(at)? as usize;
        let item = self.items.get(i).context("item")?;
        ensure!(item.at <= self.data.len() && item.count <= self.data.len(), "item out of range");
        Ok(item)
    }

    fn vector(&self, at: usize) -> Result<Vec3> {
        Ok(Vec3::new(self.data.f32_at(at)?, self.data.f32_at(at + 4)?, self.data.f32_at(at + 8)?))
    }
}

const TREE: &str = "hknpCompressedMeshShapeTree";
const SECTION: &str = "hkcdStaticMeshTree::Section";

/// Meshes of newer files: sections with up to 256 points of their own
fn sections(f: &File, out: &mut Mesh) -> Result<()> {
    let Some(kind) = f.kind("hknpMeshShape::GeometrySection") else { return Ok(()) };
    let size = f.types[kind].size.max(1);
    let of = |n: &str| f.member(kind, n).with_context(|| n.to_owned());
    for shape in f.items.iter().filter(|i| f.types.get(i.kind).is_some_and(|t| t.name == "hknpMeshShape")) {
        let list = f.list(shape.at + f.member(shape.kind, "geometrySections").context("geometrySections")?)?;
        // The scale is 16 bits to the whole, the inverse comes behind it.
        let inverse = f.kind("hknpMeshShapeVertexConversionUtil").and_then(|k| f.member(k, "bitScale16Inv")).unwrap_or(16);
        let scale = f.vector(shape.at + f.member(shape.kind, "vertexConversionUtil").context("vertexConversionUtil")? + inverse)?;
        for s in 0..list.count {
            let b = list.at + size * s;
            let (faces, points) = (f.list(b + of("primitives")?)?, f.list(b + of("vertexBuffer")?)?);
            let corner = b + of("sectionOffset")?;
            let offset = [0, 4, 8].map(|k| f.data.u32_at(corner + k).map(|v| v as i32));
            let [x, y, z] = [offset[0].as_ref(), offset[1].as_ref(), offset[2].as_ref()].map(|v| v.ok().copied().unwrap_or(0));
            let mut known: HashMap<u8, u32> = HashMap::new();
            let mut vertex = |i: u8| -> Result<u32> {
                if let Some(v) = known.get(&i) {
                    return Ok(*v);
                }
                let k = i as usize;
                let p = if x == i32::MAX {
                    // Not packed
                    ensure!(12 * k + 12 <= points.count, "point");
                    f.vector(points.at + 12 * k)?
                } else {
                    ensure!(6 * k + 6 <= points.count, "point");
                    let part = |n: usize| f.data.u16_at(points.at + 6 * k + 2 * n).map(f64::from);
                    // Large places need more digits than the scaled number has.
                    let whole = [part(0)? + x as f64, part(1)? + y as f64, part(2)? + z as f64];
                    Vec3::new((whole[0] * scale.x as f64) as f32, (whole[1] * scale.y as f64) as f32, (whole[2] * scale.z as f64) as f32)
                };
                out.vertices.push(p);
                known.insert(i, out.vertices.len() as u32 - 1);
                Ok(out.vertices.len() as u32 - 1)
            };
            for i in 0..faces.count {
                let q = f.data.sub(faces.at + 4 * i, 4)?;
                let [a, b, c, d] = [vertex(q[0])?, vertex(q[1])?, vertex(q[2])?, vertex(q[3])?];
                out.triangles.push([a, b, c]);
                if q[2] != q[3] {
                    out.triangles.push([a, c, d]);
                }
            }
        }
    }
    Ok(())
}

/// The triangles of all meshes of a file. Simple shapes such as spheres have none.
pub fn mesh(d: &[u8]) -> Result<Mesh> {
    let f = File::read(d)?;
    let mut out = Mesh::default();
    sections(&f, &mut out)?;
    let (Some(tree), Some(part)) = (f.kind(TREE), f.kind(SECTION)) else { return Ok(out) };
    // Without a description there are no sections either.
    if f.types[part].members.is_empty() {
        return Ok(out);
    }
    let size = f.types[part].size.max(1);
    let of_tree = |n: &str| f.member(tree, n).with_context(|| n.to_owned());
    let of_part = |n: &str| f.member(part, n).with_context(|| n.to_owned());
    let domain = of_tree("domain")?;
    let [sections, primitives, indices] = [of_tree("sections")?, of_tree("primitives")?, of_tree("sharedVerticesIndex")?];
    let [packed, shared] = [of_tree("packedVertices")?, of_tree("sharedVertices")?];
    let codec = of_part("codecParms")?;
    let first = [of_part("firstPackedVertexIndex")?, of_part("firstSharedVertexIndex")?, of_part("firstPrimitiveIndex")?];
    let counts = [of_part("numPackedVertices")?, of_part("numPrimitives")?];
    for item in f.items.iter().filter(|i| f.types.get(i.kind).is_some_and(|t| t.name == "hknpCompressedMeshShapeData")) {
        let at = item.at + f.member(item.kind, "meshTree").unwrap_or(0);
        let (low, high) = (f.vector(at + domain)?, f.vector(at + domain + 16)?);
        let (sections, primitives, indices) = (f.list(at + sections)?, f.list(at + primitives)?, f.list(at + indices)?);
        let (packed, shared) = (f.list(at + packed)?, f.list(at + shared)?);
        let mut known: HashMap<(usize, usize), u32> = HashMap::new();
        for s in 0..sections.count {
            let b = sections.at + size * s;
            let (origin, scale) = (f.vector(b + codec)?, f.vector(b + codec + 12)?);
            let [own, others, start] = [first[0], first[1], first[2]].map(|o| f.data.u32_at(b + o).map(|v| v as usize));
            let (own, others, start) = (own?, others?, start?);
            let (count, faces) = (f.data.u8_at(b + counts[0])? as usize, f.data.u8_at(b + counts[1])? as usize);
            let mut vertex = |i: usize| -> Result<u32> {
                // Vertices of a section are packed with 11, 11 and 10 bits.
                let (key, position) = if i < count {
                    let v = f.data.u32_at(packed.at + 4 * (own + i))?;
                    let v = Vec3::new((v & 0x7FF) as f32, (v >> 11 & 0x7FF) as f32, (v >> 22) as f32);
                    ((0, own + i), origin + v * scale)
                } else {
                    // Those at the border belong to several sections: 21, 21 and 22 bits of the whole.
                    let k = f.data.u16_at(indices.at + 2 * (others + i - count))? as usize;
                    ensure!(k < shared.count, "shared vertex");
                    let v = f.data.u64_at(shared.at + 8 * k)?;
                    let part = |shift: u32, bits: u32| (v >> shift & ((1 << bits) - 1)) as f32 / ((1u64 << bits) - 1) as f32;
                    ((1, k), low + (high - low) * Vec3::new(part(0, 21), part(21, 21), part(42, 22)))
                };
                Ok(*known.entry(key).or_insert_with(|| {
                    out.vertices.push(position);
                    out.vertices.len() as u32 - 1
                }))
            };
            for i in 0..faces {
                let q = f.data.sub(primitives.at + 4 * (start + i), 4)?;
                let [a, b, c, d] = [vertex(q[0] as usize)?, vertex(q[1] as usize)?, vertex(q[2] as usize)?, vertex(q[3] as usize)?];
                out.triangles.push([a, b, c]);
                // Two triangles that share a side
                if q[2] != q[3] {
                    out.triangles.push([a, c, d]);
                }
            }
        }
    }
    Ok(out)
}

/// Types with their members, and the items of a file, for the probe tool
pub fn outline(d: &[u8]) -> Result<Vec<String>> {
    let f = File::read(d)?;
    let mut out = Vec::new();
    for (i, t) in f.types.iter().enumerate().filter(|(_, t)| !t.members.is_empty()) {
        let list: Vec<String> = t.members.iter().map(|m| format!("{}@{:x}", m.0, m.1)).collect();
        out.push(format!("type {i} {} <- {} size {:x}: {}", t.name, f.types.get(t.parent).map_or("", |p| &p.name), t.size, list.join(" ")));
    }
    for (i, e) in f.items.iter().enumerate() {
        let end = (e.at + 64).min(f.data.len());
        out.push(format!("item {i} {} x{} @{:x} {:02x?}", f.types.get(e.kind).map_or("", |t| &t.name), e.count, e.at, f.data.get(e.at..end).unwrap_or_default()));
    }
    Ok(out)
}

/// Names of the shapes in a file, such as `hknpSphereShape`
pub fn shapes(d: &[u8]) -> Result<Vec<String>> {
    let f = File::read(d)?;
    let name = |i: &Item| f.types.get(i.kind).map(|t| t.name.clone()).filter(|n| n.ends_with("Shape"));
    Ok(f.items.iter().filter_map(name).collect())
}

impl Mesh {
    /// Corners of the box around it
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let first = *self.vertices.first()?;
        Some(self.vertices.iter().fold((first, first), |(a, b), v| (a.min(*v), b.max(*v))))
    }

    /// Whether a point lies above or below one of the triangles. Areas of the
    /// games are outlines without a height.
    pub fn covers(&self, x: f32, z: f32) -> bool {
        self.triangles.iter().any(|t| {
            let [a, b, c] = t.map(|i| self.vertices[i as usize]);
            let side = |p: Vec3, q: Vec3| (q.x - p.x) * (z - p.z) - (q.z - p.z) * (x - p.x);
            let s = [side(a, b), side(b, c), side(c, a)];
            s.iter().all(|v| *v >= 0.0) || s.iter().all(|v| *v <= 0.0)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(n: usize) -> Vec<u8> {
        if n < 0x80 { vec![n as u8] } else { vec![0x80 | (n >> 8) as u8, n as u8] }
    }

    fn part(name: &[u8; 4], leaf: bool, body: &[u8]) -> Vec<u8> {
        let size = (body.len() as u32 + 8) | if leaf { 1 << 30 } else { 0 };
        [&size.to_be_bytes()[..], name, body].concat()
    }

    /// Two triangles as one primitive: three vertices of the section and one shared
    fn file() -> Vec<u8> {
        let names = ["hknpCompressedMeshShapeData", TREE, SECTION, "x"];
        let fields = [
            "meshTree", "domain", "sections", "primitives", "sharedVerticesIndex", "packedVertices", "sharedVertices", "codecParms",
            "firstPackedVertexIndex", "firstSharedVertexIndex", "firstPrimitiveIndex", "numPackedVertices", "numPrimitives",
        ];
        let text = |l: &[&str]| l.iter().flat_map(|w| [w.as_bytes(), &[0]].concat()).collect::<Vec<u8>>();
        let mut type_names = number(5);
        (0..4).for_each(|i| type_names.extend([i, 0]));
        let body = |i: usize, size: usize, members: &[(usize, usize)]| {
            let mut b = [number(i), number(0), number(0x28), number(size), number(4), number(members.len())].concat();
            members.iter().for_each(|(n, at)| b.extend([number(*n), number(0), number(*at), number(4)].concat()));
            b
        };
        let bodies = [
            body(1, 64, &[(0, 0)]), body(2, 64, &[(1, 0), (2, 32), (3, 36), (4, 40), (5, 44), (6, 48)]),
            body(3, 40, &[(7, 0), (8, 24), (9, 28), (10, 32), (11, 36), (12, 37)]), vec![0xFF, 0xFF],
        ].concat();
        let floats = |v: &[f32]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        let ints = |v: &[u32]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        let mut data = [floats(&[0.0, 0.0, 0.0, 0.0, 10.0, 0.0, 10.0, 0.0]), ints(&[2, 3, 4, 5, 6, 0, 0, 0])].concat();
        let section = data.len();
        data.extend([floats(&[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]), ints(&[0, 0, 0]), vec![3, 1, 0, 0]].concat());
        let primitives = data.len();
        data.extend([0, 1, 2, 3]);
        let index = data.len();
        data.extend([0, 0, 0, 0]);
        let packed = data.len();
        data.extend(ints(&[0, 10, 10 | 10 << 22]));
        let shared = data.len();
        data.extend((((1u64 << 22) - 1) << 42).to_le_bytes());
        let items = [(0, 0, 0), (1, 0, 1), (3, section, 1), (4, primitives, 1), (4, index, 1), (4, packed, 3), (4, shared, 1)];
        let items: Vec<u8> = items.iter().flat_map(|(k, at, n)| ints(&[*k, *at as u32, *n])).collect();
        let types = [part(b"TST1", true, &text(&names)), part(b"TNA1", true, &type_names), part(b"FST1", true, &text(&fields)), part(b"TBDY", true, &bodies)].concat();
        let all = [part(b"DATA", true, &data), part(b"TYPE", false, &types), part(b"INDX", false, &part(b"ITEM", true, &items))].concat();
        [vec![0; 4], part(b"TAG0", false, &all)].concat()
    }

    /// Two sections of a newer file: packed points and floats
    fn sectioned() -> Vec<u8> {
        let names = ["hknpMeshShape", "hknpMeshShapeVertexConversionUtil", "hknpMeshShape::GeometrySection", "x"];
        let fields = ["vertexConversionUtil", "geometrySections", "bitScale16Inv", "primitives", "vertexBuffer", "sectionOffset"];
        let text = |l: &[&str]| l.iter().flat_map(|w| [w.as_bytes(), &[0]].concat()).collect::<Vec<u8>>();
        let mut type_names = number(5);
        (0..4).for_each(|i| type_names.extend([i, 0]));
        // The first member of each type also says how it is aligned.
        let body = |i: usize, size: usize, members: &[(usize, usize)]| {
            let mut b = [number(i), number(0), number(0x28), number(size), number(4), number(members.len())].concat();
            for (k, (n, at)) in members.iter().enumerate() {
                let flags = if k == 0 { [number(0xA0), number(3)].concat() } else { number(0x20) };
                b.extend([number(*n), flags, number(*at), number(4)].concat());
            }
            b
        };
        let bodies = [body(1, 36, &[(0, 0), (1, 32)]), body(2, 32, &[(2, 16)]), body(3, 20, &[(3, 0), (4, 4), (5, 8)]), vec![0xFF, 0xFF]].concat();
        let ints = |v: &[i32]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        let floats = |v: &[f32]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        let mut data = [floats(&[2.0, 2.0, 2.0, 0.0, 0.5, 0.5, 0.5, 0.0]), ints(&[2])].concat();
        let list = data.len();
        data.extend(ints(&[3, 4, -2, 0, 10, 3, 5, i32::MAX, i32::MAX, i32::MAX]));
        let faces = data.len();
        data.extend([0, 1, 2, 2]);
        let packed = data.len();
        data.extend([2u16, 0, 0, 4, 0, 0, 4, 6, 0].iter().flat_map(|v| v.to_le_bytes()));
        let plain = data.len();
        data.extend(floats(&[7.0, 8.0, 9.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0]));
        let items = [(0, 0, 0), (1, 0, 1), (3, list, 2), (4, faces, 1), (4, packed, 18), (4, plain, 36)];
        let items: Vec<u8> = items.iter().flat_map(|(k, at, n)| ints(&[*k, *at as i32, *n])).collect();
        let types = [part(b"TST1", true, &text(&names)), part(b"TNA1", true, &type_names), part(b"FST1", true, &text(&fields)), part(b"TBDY", true, &bodies)].concat();
        let all = [part(b"DATA", true, &data), part(b"TYPE", false, &types), part(b"INDX", false, &part(b"ITEM", true, &items))].concat();
        [vec![0; 4], part(b"TAG0", false, &all)].concat()
    }

    #[test]
    fn newer_meshes_have_points_in_their_sections() {
        let d = sectioned();
        let m = mesh(&d).unwrap();
        assert_eq!(m.triangles, [[0, 1, 2], [3, 4, 5]]);
        assert_eq!(m.vertices[..4], [Vec3::new(0.0, 0.0, 5.0), Vec3::new(1.0, 0.0, 5.0), Vec3::new(1.0, 3.0, 5.0), Vec3::new(7.0, 8.0, 9.0)]);
        (0..d.len()).step_by(3).for_each(|n| _ = mesh(&d[..n]));
        for i in 0..d.len() {
            let mut broken = d.clone();
            broken[i] ^= 0xFF;
            _ = mesh(&broken);
        }
    }

    #[test]
    fn meshes_are_read_by_the_names_of_their_types() {
        let d = file();
        let m = mesh(&d).unwrap();
        assert_eq!(m.triangles, [[0, 1, 2], [0, 2, 3]]);
        assert_eq!(m.vertices, [Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 10.0), Vec3::new(0.0, 0.0, 10.0)]);
        assert_eq!(m.bounds(), Some((Vec3::ZERO, Vec3::new(10.0, 0.0, 10.0))));
        assert!(m.covers(5.0, 1.0) && m.covers(1.0, 9.0) && !m.covers(11.0, 5.0));
        // Damaged files give an error and nothing worse.
        (0..d.len()).step_by(3).for_each(|n| _ = mesh(&d[..n]));
        for i in 0..d.len() {
            let mut broken = d.clone();
            broken[i] ^= 0xFF;
            _ = mesh(&broken);
        }
        assert!(mesh(&[1, 2, 3]).is_err());
    }
}
