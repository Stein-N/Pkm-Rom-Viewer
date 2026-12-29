//! Geometry of meshes, turned from Unity's left-handed space to the viewer's
//! by mirroring the X axis.

use super::files::{At, Files};
use super::value::Value;
use crate::bytes::Bytes;
use crate::switch::bntx::half;
use anyhow::{Context, Result, ensure};
use glam::{Mat4, Quat, Vec3};

/// Sheets of texture coordinates the viewer keeps
const SHEETS: usize = 2;

#[derive(Default)]
pub struct Geometry {
    pub name: String,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub colors: Vec<[f32; 4]>,
    pub uvs: [Vec<[f32; 2]>; SHEETS],
    /// Bones and weights; empty for rigid parts
    pub bones: Vec<([u32; 4], [f32; 4])>,
    /// Triangles of every material
    pub parts: Vec<Vec<u32>>,
    pub binds: Vec<Mat4>,
}

pub fn mirror(v: Vec3) -> Vec3 {
    Vec3::new(-v.x, v.y, v.z)
}
pub fn mirror_rotation(q: Quat) -> Quat {
    Quat::from_xyzw(q.x, -q.y, -q.z, q.w)
}
/// Moves the space on both sides of a matrix.
fn mirror_matrix(m: Mat4) -> Mat4 {
    let s = Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0));
    s * m * s
}

/// Size and reader of a component of a vertex
fn component(format: i64) -> Option<(usize, fn(&[u8]) -> f32)> {
    Some(match format {
        0 => (4, |b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
        1 => (2, |b| half(u16::from_le_bytes([b[0], b[1]]))),
        2 => (1, |b| b[0] as f32 / 255.0),
        3 => (1, |b| (b[0] as i8 as f32 / 127.0).max(-1.0)),
        4 => (2, |b| u16::from_le_bytes([b[0], b[1]]) as f32 / 65535.0),
        5 => (2, |b| (i16::from_le_bytes([b[0], b[1]]) as f32 / 32767.0).max(-1.0)),
        6 => (1, |b| b[0] as f32),
        7 => (1, |b| b[0] as i8 as f32),
        8 => (2, |b| u16::from_le_bytes([b[0], b[1]]) as f32),
        9 => (2, |b| i16::from_le_bytes([b[0], b[1]]) as f32),
        10 | 11 => (4, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32),
        _ => return None,
    })
}

struct Channel {
    at: usize,
    stride: usize,
    size: usize,
    count: usize,
    read: fn(&[u8]) -> f32,
}

impl Channel {
    /// The values of a vertex; components the mesh lacks are zero.
    fn get<const N: usize>(&self, d: &[u8], vertex: usize) -> Result<[f32; N]> {
        let b = d.sub(self.at + vertex * self.stride, self.count * self.size)?;
        Ok(std::array::from_fn(|i| if i < self.count { (self.read)(&b[i * self.size..]) } else { 0.0 }))
    }
}

/// Channels follow each other inside of a vertex, streams one behind the other.
fn channels(v: &Value, vertices: usize) -> Result<Vec<Option<Channel>>> {
    let list = v.list();
    let info = |c: &Value| Some((component(c.get("format").int())?, c.get("dimension").size() & 15));
    let mut start = 0usize;
    let mut places = Vec::new();
    for stream in 0..4 {
        let within = || list.iter().filter(|c| c.get("stream").int() == stream && c.get("dimension").size() & 15 > 0);
        let stride: usize = within().filter_map(info).map(|((size, _), n)| size * n).sum();
        places.push((start, stride));
        start = (start + stride * vertices).next_multiple_of(16);
    }
    list.iter()
        .map(|c| {
            let ((size, read), count) = info(c).context("vertex format")?;
            let (start, stride) = *places.get(c.get("stream").size()).context("vertex stream")?;
            Ok((count > 0).then_some(Channel { at: start + c.get("offset").size(), stride, size, count, read }))
        })
        .collect()
}

/// File number of the meshes that Unity itself brings, which are in no bundle
const OWN: usize = usize::MAX;
const PLANE: i64 = 10209;
const QUAD: i64 = 10210;

/// The mesh for a reference to one of Unity's own
pub fn own(pointer: &Value) -> Option<At> {
    let id = pointer.get("m_PathID").int();
    (pointer.get("m_FileID").int() > 0 && [PLANE, QUAD].contains(&id)).then_some(At { file: OWN, id })
}

pub fn is_own(at: At) -> bool {
    at.file == OWN
}

/// A plane of ten meters that lies on the ground, or an upright one of a meter
fn flat(id: i64) -> Geometry {
    let corners = [[0.0f32, 0.0f32], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]];
    let place = |[u, v]: [f32; 2]| if id == PLANE { Vec3::new(10.0 * u - 5.0, 0.0, 10.0 * v - 5.0) } else { Vec3::new(u - 0.5, v - 0.5, 0.0) };
    let up = if id == PLANE { Vec3::Y } else { Vec3::NEG_Z };
    Geometry {
        name: "Plane".into(),
        positions: corners.map(place).to_vec(),
        normals: vec![up; 4],
        uvs: [corners.map(|[u, v]| [u, 1.0 - v]).to_vec(), Vec::new()],
        parts: vec![vec![0, 2, 1, 1, 2, 3]],
        ..Default::default()
    }
}

pub fn load(files: &Files, at: At) -> Result<Geometry> {
    if at.file == OWN {
        return Ok(flat(at.id));
    }
    let v = files.read(at)?;
    let data = files.data(at, v.get("m_VertexData.m_DataSize"), v.get("m_StreamData"));
    parse(&v, &data?).with_context(|| format!("mesh {}", v.get("m_Name").text()))
}

fn parse(v: &Value, data: &[u8]) -> Result<Geometry> {
    let n = v.get("m_VertexData.m_VertexCount").size();
    ensure!(n <= data.len(), "implausible number of vertices");
    let list = channels(v.get("m_VertexData.m_Channels"), n)?;
    let channel = |i: usize| list.get(i).and_then(Option::as_ref);
    let mut out = Geometry { name: v.get("m_Name").text().to_owned(), ..Default::default() };

    let place = channel(0).context("mesh without positions")?;
    out.positions = (0..n).map(|i| Ok(mirror(Vec3::from(place.get(data, i)?)))).collect::<Result<_>>()?;
    if let Some(c) = channel(1) {
        out.normals = (0..n).map(|i| Ok(mirror(Vec3::from(c.get(data, i)?)))).collect::<Result<_>>()?;
    }
    if let Some(c) = channel(3) {
        out.colors = (0..n).map(|i| c.get(data, i)).collect::<Result<_>>()?;
    }
    for (sheet, uv) in out.uvs.iter_mut().enumerate() {
        if let Some(c) = channel(4 + sheet) {
            // Pictures are turned upside down, too.
            *uv = (0..n).map(|i| c.get(data, i).map(|[u, v]| [u, 1.0 - v])).collect::<Result<_>>()?;
        }
    }
    if let Some(bones) = channel(13) {
        out.bones = (0..n)
            .map(|i| {
                let weights = match channel(12) {
                    Some(c) => c.get(data, i)?,
                    // A single bone needs no weight.
                    None => [1.0, 0.0, 0.0, 0.0],
                };
                Ok((bones.get::<4>(data, i)?.map(|b| b as u32), weights))
            })
            .collect::<Result<_>>()?;
    }
    let matrix = |m: &Value| mirror_matrix(Mat4::from_cols_array(&m.vector()).transpose());
    out.binds = v.get("m_BindPose").list().iter().map(matrix).collect();

    let index = v.get("m_IndexBuffer").bytes();
    let wide = v.get("m_IndexFormat").int() == 1;
    for part in v.get("m_SubMeshes").list() {
        let (first, count, base) = (part.get("firstByte").size(), part.get("indexCount").size(), part.get("baseVertex").size());
        // Lines and points have no surface.
        let count = if part.get("topology").int() == 0 { count / 3 * 3 } else { 0 };
        let size = if wide { 4 } else { 2 };
        let list = index.sub(first, count.checked_mul(size).context("index count")?)?;
        let read = |b: &[u8]| if wide { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) } else { u16::from_le_bytes([b[0], b[1]]) as u32 };
        let mut list: Vec<u32> = list.chunks_exact(size).map(|b| read(b).saturating_add(base as u32)).collect();
        ensure!(list.iter().all(|i| (*i as usize) < n), "index out of range");
        // The front shows its corners clockwise here.
        list.as_chunks_mut::<3>().0.iter_mut().for_each(|t| t.swap(1, 2));
        out.parts.push(list);
    }
    if out.normals.is_empty() {
        out.normals = normals(&out.positions, out.parts.iter().flatten());
    }
    Ok(out)
}

fn normals<'a>(positions: &[Vec3], indices: impl Iterator<Item = &'a u32>) -> Vec<Vec3> {
    let mut out = vec![Vec3::ZERO; positions.len()];
    let list: Vec<usize> = indices.map(|i| *i as usize).collect();
    for t in list.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| positions[i]);
        t.iter().for_each(|i| out[*i] += (b - a).cross(c - a));
    }
    out.into_iter().map(|n| n.normalize_or(Vec3::Y)).collect()
}
