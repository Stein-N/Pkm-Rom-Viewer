//! Models of MikuMikuDance (PMX 2.0).

use crate::bytes::Bytes;
use crate::scene::{Alpha, Cull, Joint, Material, Mesh, Model, Rig, Texture, TreeRig, Vertex};
use anyhow::{Context, Result, bail};
use glam::{Mat4, Vec3};
use std::collections::{HashMap, HashSet};

struct Reader<'a> {
    d: &'a [u8],
    at: usize,
    utf8: bool,
}

impl Reader<'_> {
    fn skip(&mut self, n: usize) -> Result<&[u8]> {
        let s = self.d.sub(self.at, n)?;
        self.at += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.skip(1)?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        self.skip(2)?.u16_at(0)
    }
    fn i32(&mut self) -> Result<i32> {
        self.skip(4)?.i32_at(0)
    }
    /// Number of entries; each takes at least one byte.
    fn count(&mut self) -> Result<usize> {
        let n = self.i32()?;
        match usize::try_from(n) {
            Ok(n) if n <= self.d.len() - self.at => Ok(n),
            _ => bail!("{n} entries do not fit into the file"),
        }
    }
    fn floats<const N: usize>(&mut self) -> Result<[f32; N]> {
        let s = self.skip(4 * N)?;
        let mut out = [0.0; N];
        for (i, v) in out.iter_mut().enumerate() {
            *v = s.f32_at(4 * i)?;
        }
        Ok(out)
    }
    /// Reference to another entry; -1 stands for none.
    fn index(&mut self, size: u8) -> Result<Option<usize>> {
        let v = match size {
            1 => self.u8()? as i8 as i32,
            2 => self.u16()? as i16 as i32,
            4 => self.i32()?,
            _ => bail!("index of {size} bytes"),
        };
        Ok(usize::try_from(v).ok())
    }
    /// References to vertices have no sign.
    fn vertex(&mut self, size: u8) -> Result<u32> {
        Ok(match size {
            1 => self.u8()? as u32,
            2 => self.u16()? as u32,
            _ => self.i32()? as u32,
        })
    }
    fn text(&mut self) -> Result<String> {
        let (n, utf8) = (self.count()?, self.utf8);
        let s = self.skip(n)?;
        Ok(if utf8 {
            String::from_utf8_lossy(s).into_owned()
        } else {
            String::from_utf16_lossy(&s.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>())
        })
    }
}

struct Bone {
    name: String,
    pos: Vec3,
    parent: Option<usize>,
}

/// The format looks along the other direction of the third axis.
fn flip(v: [f32; 3]) -> [f32; 3] {
    [v[0], v[1], -v[2]]
}

/// Reads a model. `image` finds a texture by the path written in the file.
pub fn load(d: &[u8], image: &mut dyn FnMut(&str) -> Option<Texture>) -> Result<Model> {
    if !d.magic(b"PMX ") {
        bail!("not a PMX file");
    }
    let mut r = Reader { d, at: 8, utf8: false };
    let n = r.u8()? as usize;
    let sizes = r.skip(n)?.to_vec();
    let &[encoding, extra, vertex, texture, _, bone, _, _, ..] = &sizes[..] else { bail!("short header") };
    r.utf8 = encoding == 1;
    let name = r.text()?;
    for _ in 0..3 {
        r.text()?;
    }

    let mut vertices = Vec::new();
    for _ in 0..r.count()? {
        let mut v = Vertex { pos: flip(r.floats()?), ..Default::default() };
        v.normal = Vec3::from(flip(r.floats()?)).normalize_or(Vec3::Y).into();
        v.uv = r.floats()?;
        r.skip(16 * extra as usize)?;
        let kind = r.u8()?;
        let joints = match kind {
            0 => 1,
            1 | 3 => 2,
            2 | 4 => 4,
            _ => bail!("unknown kind of weights {kind}"),
        };
        let mut used = [None; 4];
        for j in &mut used[..joints] {
            *j = r.index(bone)?;
        }
        let mut weights = [1.0, 0.0, 0.0, 0.0];
        match joints {
            2 => {
                let [w] = r.floats()?;
                weights = [w, 1.0 - w, 0.0, 0.0];
            }
            4 => weights = r.floats()?,
            _ => {}
        }
        if kind == 3 {
            // Hints against thin elbows
            r.skip(36)?;
        }
        for k in 0..4 {
            let w = if used[k].is_some() { weights[k].max(0.0) } else { 0.0 };
            (v.joints[k], v.weights[k]) = (used[k].unwrap_or(0) as u32, w);
        }
        let sum: f32 = v.weights.iter().sum();
        if sum > 1e-6 { v.weights.iter_mut().for_each(|w| *w /= sum) } else { v.weights = [1.0, 0.0, 0.0, 0.0] }
        // Width of the outline
        r.skip(4)?;
        vertices.push(v);
    }

    let mut indices = Vec::new();
    for _ in 0..r.count()? {
        let i = r.vertex(vertex)?;
        if i as usize >= vertices.len() {
            bail!("vertex {i} does not exist");
        }
        indices.push(i);
    }
    // Mirroring turned the triangles around.
    indices.as_chunks_mut::<3>().0.iter_mut().for_each(|t| t.swap(1, 2));

    let mut textures = Vec::new();
    let mut slots = Vec::new();
    for _ in 0..r.count()? {
        let path = r.text()?;
        slots.push(image(&path).map(|t| {
            textures.push(t);
            textures.len() - 1
        }));
    }

    let (mut materials, mut meshes) = (Vec::new(), Vec::new());
    let mut start = 0u32;
    for _ in 0..r.count()? {
        let label = r.text()?;
        r.text()?;
        let [red, green, blue, alpha] = r.floats()?;
        // Highlights and light from the surroundings
        r.skip(28)?;
        let flags = r.u8()?;
        r.skip(20)?;
        let picture = r.index(texture)?.and_then(|i| slots.get(i).copied().flatten());
        r.index(texture)?;
        r.skip(1)?;
        if r.u8()? == 1 { _ = r.u8()? } else { _ = r.index(texture)? }
        r.text()?;
        // Checked below: this counts corners listed before, not entries here.
        let end = start.saturating_add(r.i32()?.max(0) as u32);
        let part = indices.get(start as usize..end as usize).context("triangles of a material")?;
        let look = picture.map_or(Alpha::Opaque, |t| transparency(&textures[t], part, &vertices));
        meshes.push(Mesh { name: label.clone(), material: materials.len(), indices: start..end });
        materials.push(Material {
            name: label,
            texture: picture,
            color: if picture.is_some() { [1.0, 1.0, 1.0, alpha] } else { [red, green, blue, alpha] },
            alpha: look,
            cull: if flags & 1 != 0 { Cull::None } else { Cull::Back },
            ..Default::default()
        });
        start = end;
    }

    let mut bones = Vec::new();
    for _ in 0..r.count()? {
        let name = r.text()?;
        r.text()?;
        let pos = Vec3::from(flip(r.floats()?));
        let parent = r.index(bone)?;
        r.skip(4)?;
        let flags = r.u16()?;
        if flags & 1 != 0 { _ = r.index(bone)? } else { _ = r.skip(12)? }
        if flags & 0x300 != 0 {
            r.index(bone)?;
            r.skip(4)?;
        }
        r.skip(if flags & 0x400 != 0 { 12 } else { 0 })?;
        r.skip(if flags & 0x800 != 0 { 24 } else { 0 })?;
        r.skip(if flags & 0x2000 != 0 { 4 } else { 0 })?;
        if flags & 0x20 != 0 {
            r.index(bone)?;
            r.skip(8)?;
            for _ in 0..r.count()? {
                r.index(bone)?;
                if r.u8()? == 1 {
                    r.skip(24)?;
                }
            }
        }
        bones.push(Bone { name, pos, parent });
    }
    if let Some(p) = bones.iter().filter_map(|b| b.parent).find(|&p| p >= bones.len()) {
        bail!("bone {p} does not exist");
    }

    let (joint_names, rest, rig) = skeleton(bones, &mut vertices)?;
    Ok(Model { name, vertices, indices, meshes, materials, textures, joint_names, rest, rig: Rig::Tree(rig) })
}

/// Leaves out the markers of the game that move nothing and lie at the origin.
fn skeleton(bones: Vec<Bone>, vertices: &mut [Vertex]) -> Result<(Vec<String>, Vec<Joint>, TreeRig)> {
    let mut needed: HashSet<usize> = bones.iter().filter_map(|b| b.parent).collect();
    for v in vertices.iter() {
        needed.extend((0..4).filter(|&k| v.weights[k] > 0.0).map(|k| v.joints[k] as usize));
    }
    let marker = |b: &Bone| b.name.starts_with("G_") || b.name == "CamPos";
    let kept: Vec<usize> = (0..bones.len()).filter(|i| needed.contains(i) || !marker(&bones[*i])).collect();
    let place: HashMap<usize, usize> = kept.iter().enumerate().map(|(new, old)| (*old, new)).collect();
    for v in vertices {
        for k in 0..4 {
            v.joints[k] = match place.get(&(v.joints[k] as usize)) {
                Some(&j) => j as u32,
                None if v.weights[k] > 0.0 => bail!("bone {} does not exist", v.joints[k]),
                None => 0,
            };
        }
    }
    let (mut names, mut rest, mut rig) = (Vec::new(), Vec::new(), TreeRig::default());
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (new, &old) in kept.iter().enumerate() {
        let b = &bones[old];
        let origin = b.parent.map_or(Vec3::ZERO, |p| bones[p].pos);
        rest.push(Joint { trans: b.pos - origin, ..Default::default() });
        rig.parents.push(b.parent.map(|p| place[&p]));
        rig.scale_compensate.push(false);
        rig.skin.push((new, Mat4::from_translation(-b.pos)));
        // Other programs need unique names.
        let count = seen.entry(b.name.clone()).or_default();
        *count += 1;
        names.push(if *count > 1 { format!("{}_{count}", b.name) } else { b.name.clone() });
    }
    Ok((names, rest, rig))
}

/// Judges by the part of the texture the triangles cover, as all materials
/// share one picture.
fn transparency(t: &Texture, indices: &[u32], vertices: &[Vertex]) -> Alpha {
    let pixels = t.rgba.as_chunks::<4>().0;
    if pixels.iter().all(|p| p[3] >= 250) {
        return Alpha::Opaque;
    }
    let at = |v: f32, n: u32| ((v.rem_euclid(1.0) * n as f32) as u32).min(n - 1);
    let (mut clear, mut soft, mut total) = (0, 0, 0);
    for i in indices.as_chunks::<3>().0 {
        let uv = i.map(|i| glam::Vec2::from(vertices[i as usize].uv));
        for (a, b) in [(0.33, 0.33), (0.6, 0.2), (0.2, 0.6), (0.2, 0.2)] {
            let p = uv[0] * (1.0 - a - b) + uv[1] * a + uv[2] * b;
            let alpha = pixels[(at(p.y, t.height) * t.width + at(p.x, t.width)) as usize][3];
            total += 1;
            clear += (alpha < 10) as usize;
            soft += (10..245).contains(&alpha) as usize;
        }
    }
    match () {
        _ if clear + soft == 0 => Alpha::Opaque,
        // Lenses are see-through everywhere, cut-outs only at the edge.
        _ if soft * 5 > total => Alpha::Blend,
        _ => Alpha::Mask,
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// One triangle with two bones and a marker, written like the files of the pack
    pub fn sample() -> Vec<u8> {
        fn text(d: &mut Vec<u8>, s: &str) {
            let b: Vec<u8> = s.encode_utf16().flat_map(u16::to_le_bytes).collect();
            d.extend((b.len() as i32).to_le_bytes());
            d.extend(b);
        }
        fn floats(d: &mut Vec<u8>, v: &[f32]) {
            v.iter().for_each(|v| d.extend(v.to_le_bytes()));
        }
        let mut d = b"PMX ".to_vec();
        floats(&mut d, &[2.0]);
        d.extend([8, 0, 0, 1, 1, 1, 1, 1, 1]);
        ["Probe", "", "", ""].iter().for_each(|s| text(&mut d, s));
        d.extend(3i32.to_le_bytes());
        for p in [[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [0.0, 10.0, 1.0]] {
            floats(&mut d, &p);
            floats(&mut d, &[0.0, 0.0, 1.0, 0.5, 0.5]);
            // Two bones with weights
            d.extend([1, 1, 0]);
            floats(&mut d, &[0.75, 1.0]);
        }
        d.extend(3i32.to_le_bytes());
        d.extend([0, 1, 2]);
        d.extend(1i32.to_le_bytes());
        text(&mut d, "Tex\\Body.png");
        d.extend(1i32.to_le_bytes());
        ["Body", ""].iter().for_each(|s| text(&mut d, s));
        floats(&mut d, &[0.8, 0.8, 0.8, 1.0]);
        floats(&mut d, &[0.0; 7]);
        d.push(1);
        floats(&mut d, &[0.0; 5]);
        d.extend([0, 255, 0, 1, 0]);
        text(&mut d, "");
        d.extend(3i32.to_le_bytes());
        d.extend(3i32.to_le_bytes());
        for (name, y, parent) in [("Hips", 5.0, 255u8), ("Hips", 8.0, 0), ("G_marker", 0.0, 0)] {
            [name, ""].iter().for_each(|s| text(&mut d, s));
            floats(&mut d, &[0.0, y, 2.0]);
            d.push(parent);
            d.extend(0i32.to_le_bytes());
            d.extend(0u16.to_le_bytes());
            floats(&mut d, &[0.0; 3]);
        }
        d
    }

    fn picture(alpha: u8) -> Texture {
        Texture { name: "Body".into(), width: 1, height: 1, rgba: vec![9, 9, 9, alpha], format: "PNG".into() }
    }

    #[test]
    fn reads_geometry_and_skeleton() {
        let mut asked = Vec::new();
        let m = load(&sample(), &mut |p| {
            asked.push(p.to_owned());
            Some(picture(255))
        })
        .unwrap();
        assert_eq!((m.name.as_str(), &asked[..]), ("Probe", &["Tex\\Body.png".to_owned()][..]));
        assert_eq!((m.vertices[1].pos, m.vertices[1].normal), ([1.0, 0.0, -1.0], [0.0, 0.0, -1.0]));
        assert_eq!((&m.indices[..], m.materials[0].cull, m.materials[0].texture), (&[0, 2, 1][..], Cull::None, Some(0)));
        assert_eq!((m.vertices[0].joints[..2].to_vec(), m.vertices[0].weights), (vec![1, 0], [0.75, 0.25, 0.0, 0.0]));
        assert_eq!(m.joint_names, ["Hips", "Hips_2"]);
        assert_eq!(m.rest[1].trans, Vec3::new(0.0, 3.0, 0.0));
        // At rest nothing moves.
        assert!(m.resolve(&m.rest_pose()).palette.iter().all(|p| p.abs_diff_eq(Mat4::IDENTITY, 1e-5)));
    }

    #[test]
    fn transparency_follows_the_texture() {
        for (alpha, look) in [(255, Alpha::Opaque), (120, Alpha::Blend), (0, Alpha::Mask)] {
            let m = load(&sample(), &mut |_| Some(picture(alpha))).unwrap();
            assert_eq!(m.materials[0].alpha, look);
        }
    }

    #[test]
    fn damaged_files_are_errors() {
        let d = sample();
        for n in 0..d.len() {
            assert!(load(&d[..n], &mut |_| None).is_err(), "{n}");
        }
        for i in 8..d.len() {
            // Must not panic, whatever comes out
            let mut x = d.clone();
            x[i] = 0xFF;
            let _ = load(&x, &mut |_| Some(picture(9)));
        }
    }
}
