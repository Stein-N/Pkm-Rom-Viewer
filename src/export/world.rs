//! Export of assembled maps. Every placed model stays an object of its own,
//! and copies of the same model share their geometry.

use super::*;
use crate::world::{Cell, Layer, Motion, Terrain, Tile, World};
use glam::Vec2;
use std::collections::BTreeMap;

/// Takes a finished file: what follows the path of the map, and the content.
pub type Save<'a> = dyn Fn(&str, Exported) -> Result<()> + Sync + 'a;

/// Pixels along the edge of a baked terrain texture
const GROUND: u32 = 4096;
/// Tiles converted at the same time; each needs a few hundred megabytes.
const AT_ONCE: usize = 4;
/// Longest common period of all moving materials, in frames
const LONGEST: usize = 1800;

/// Writes a map as one file. Open worlds with a terrain are too large for
/// that and get a folder with a file for each tile. All tiles keep their
/// position, so that they fit together. The painted backdrop is left out.
pub fn world(w: &World, name: &str, scale: f32, save: &Save) -> Result<()> {
    if w.terrain.tiles.is_empty() {
        let mut map = Map::new(w, scale);
        w.cells.iter().for_each(|c| map.cell(c));
        w.props.iter().enumerate().for_each(|(i, p)| p.spots.iter().for_each(|m| map.prop(i, m)));
        return save(".glb", map.finish(name)?);
    }
    let (names, mut spots) = (tile_names(w), split(w));
    let rest = spots.pop().unwrap_or_default();
    let tiles: Vec<_> = w.terrain.tiles.iter().zip(names).zip(spots).collect();
    for some in tiles.chunks(AT_ONCE) {
        some.par_iter().try_for_each(|((tile, name), spots)| {
            let mut map = Map::new(w, scale);
            map.tile(tile);
            spots.iter().for_each(|(i, m)| map.prop(*i, m));
            save(&format!("/{name}.glb"), map.finish(name)?)
        })?;
    }
    if !rest.is_empty() || !w.cells.is_empty() {
        let mut map = Map::new(w, scale);
        w.cells.iter().for_each(|c| map.cell(c));
        rest.iter().for_each(|(i, m)| map.prop(*i, m));
        save("/Umgebung.glb", map.finish("Umgebung")?)?;
    }
    Ok(())
}

/// "Kachel 04-07 Mesalona City": column, row and the largest place in it
fn tile_names(w: &World) -> Vec<String> {
    let t = &w.terrain;
    let first = t.tiles.iter().map(|i| i.corner).reduce(Vec2::min).unwrap_or_default();
    let name = |i: &Tile| {
        let at = ((i.corner - first) / t.size).round();
        let inside = w.places.iter().filter(|p| holds(t, i, p.position));
        let place = inside.max_by(|a, b| a.radius.total_cmp(&b.radius)).map_or(String::new(), |p| format!(" {}", p.name));
        crate::batch::file_name(&format!("Kachel {:02}-{:02}{place}", at.x as u32, at.y as u32))
    };
    t.tiles.iter().map(name).collect()
}

fn holds(t: &Terrain, tile: &Tile, p: Vec3) -> bool {
    let d = Vec2::new(p.x, p.z) - tile.corner;
    d.min_element() >= 0.0 && d.max_element() < t.size
}

/// Models by the tile they stand on. The last list has those that belong to
/// no tile or, like the sea, to many.
fn split(w: &World) -> Vec<Vec<(usize, Mat4)>> {
    let t = &w.terrain;
    let mut out = vec![Vec::new(); t.tiles.len() + 1];
    for (i, p) in w.props.iter().enumerate() {
        for m in &p.spots {
            let size = p.radius * m.x_axis.length().max(m.y_axis.length()).max(m.z_axis.length());
            let middle = m.transform_point3(p.middle);
            let tile = t.tiles.iter().position(|k| holds(t, k, middle)).filter(|_| size < t.size);
            out[tile.unwrap_or(t.tiles.len())].push((i, *m));
        }
    }
    out
}

/// What a material shows on a surface.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Side {
    /// Its own texture
    Plain,
    /// One of several textures that take turns
    Turn(Option<usize>),
    /// The second texture, fading in over the first one
    Second,
}

#[derive(PartialEq, Eq, Hash)]
struct Key {
    material: usize,
    side: Side,
    tiling: Tiling,
}

/// Indices by material
type Lists = BTreeMap<usize, Vec<u32>>;

/// One file in the making
struct Map<'a> {
    w: &'a World,
    scale: f32,
    out: Writer,
    images: Images,
    materials: Vec<Value>,
    known: HashMap<Key, usize>,
    /// Moving materials: number in the file, in the world and what they show
    driven: Vec<(usize, usize, Side, Place)>,
    meshes: Vec<Value>,
    /// Mesh of each shape in cells, and of each prop. Some have no geometry.
    shapes: HashMap<u64, Option<usize>>,
    props: HashMap<usize, Option<usize>>,
    ground: Vec<Value>,
    objects: Vec<Value>,
    names: HashMap<String, usize>,
    notes: Vec<String>,
}

impl<'a> Map<'a> {
    fn new(w: &'a World, scale: f32) -> Self {
        Self {
            w, scale, out: Writer::default(), images: Images::default(), materials: Vec::new(), known: HashMap::new(),
            driven: Vec::new(), meshes: Vec::new(), shapes: HashMap::new(), props: HashMap::new(), ground: Vec::new(),
            objects: Vec::new(), names: HashMap::new(), notes: Vec::new(),
        }
    }

    fn cell(&mut self, c: &Cell) {
        // Batches mix the triangles of all models with the same material.
        let mut lists: Vec<Lists> = c.parts.iter().map(|_| Lists::new()).collect();
        for b in c.batches.iter().filter(|b| b.layer != Layer::Backdrop) {
            for t in c.indices[b.indices.start as usize..b.indices.end as usize].as_chunks::<3>().0 {
                let part = c.parts.partition_point(|p| p.vertices.end <= t[0]);
                if let Some(p) = c.parts.get(part) {
                    lists[part].entry(b.material).or_default().extend(t.map(|i| i - p.vertices.start));
                }
            }
        }
        for (p, lists) in c.parts.iter().zip(&lists).filter(|(_, l)| !l.is_empty()) {
            let vertices = &c.vertices[p.vertices.start as usize..p.vertices.end as usize];
            let mut at = p.transform;
            if at == Mat4::IDENTITY || at.determinant().abs() < 1e-9 {
                // Without a known origin, take the middle of the underside.
                let used = lists.values().flatten().map(|&i| Vec3::from(vertices[i as usize].pos)).filter(|p| p.is_finite());
                let Some((lo, hi)) = used.map(|p| (p, p)).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))) else { continue };
                at = Mat4::from_translation(((lo + hi) * 0.5).with_y(lo.y));
            }
            let mesh = match self.shapes.get(&p.shape) {
                Some(m) => *m,
                None => {
                    let back = at.inverse();
                    let local = vertices.iter().map(|v| Vertex {
                        pos: back.transform_point3(v.pos.into()).to_array(),
                        normal: (Mat3::from_mat4(back) * Vec3::from(v.normal)).normalize_or(Vec3::Y).to_array(),
                        ..*v
                    });
                    let m = self.mesh(&p.name, local.collect(), lists);
                    self.shapes.insert(p.shape, m);
                    m
                }
            };
            self.place(mesh, &p.name, p.layer, &at);
        }
    }

    fn prop(&mut self, i: usize, at: &Mat4) {
        let p = &self.w.props[i];
        let mesh = match self.props.get(&i) {
            Some(m) => *m,
            None => {
                let fine = &p.levels[0];
                let mut lists = Lists::new();
                for (material, range) in &fine.batches {
                    let list = &fine.indices[range.start as usize..range.end as usize];
                    lists.entry(*material).or_default().extend(list);
                }
                let m = self.mesh(&p.name, fine.vertices.clone(), &lists);
                self.props.insert(i, m);
                m
            }
        };
        if at.determinant().abs() > 1e-9 {
            self.place(mesh, &p.name, p.layer, at);
        }
    }

    fn place(&mut self, mesh: Option<usize>, name: &str, layer: Layer, at: &Mat4) {
        let Some(mesh) = mesh else { return };
        let (s, r, t) = at.to_scale_rotation_translation();
        let name = self.unique(if name.is_empty() { "Modell" } else { name });
        let mut node = json!({"name": name, "mesh": mesh, "translation": (t * self.scale).to_array()});
        if r.dot(Quat::IDENTITY).abs() < 0.999_999_9 {
            node["rotation"] = json!(r.normalize().to_array());
        }
        if s.distance(Vec3::ONE) > 1e-5 {
            node["scale"] = json!(s.to_array());
        }
        if layer == Layer::Ground { &mut self.ground } else { &mut self.objects }.push(node);
    }

    /// Engines rename nodes with equal names in their own way.
    fn unique(&mut self, name: &str) -> String {
        let n = self.names.entry(name.to_owned()).or_default();
        *n += 1;
        if *n > 1 { format!("{name}_{n}") } else { name.to_owned() }
    }

    /// Geometry around its own origin
    fn mesh(&mut self, name: &str, mut vertices: Vec<Vertex>, lists: &Lists) -> Option<usize> {
        let w = self.w;
        vertices.iter_mut().for_each(|v| v.pos = (Vec3::from(v.pos) * self.scale).to_array());
        // Some games store every corner of every triangle on its own.
        let mut first: HashMap<&[u8], u32> = HashMap::new();
        let same: Vec<u32> =
            (0..).zip(&vertices).map(|(i, v)| *first.entry(bytemuck::bytes_of(v)).or_insert(i)).collect();
        let baked = Baked { vertices, size: 1.0 };
        let finite = |i: u32| baked.vertices.get(i as usize).is_some_and(|v| Vec3::from(v.pos).is_finite());
        let mut primitives = Vec::new();
        for (&material, list) in lists {
            let m = &w.materials[material];
            let mut indices: Vec<u32> = Vec::with_capacity(list.len());
            for t in list.as_chunks::<3>().0.iter().filter(|t| !m.hidden && t.iter().all(|i| finite(*i))) {
                let t = t.map(|i| same[i as usize]);
                indices.extend(if m.cull == Cull::Front { [t[0], t[2], t[1]] } else { t });
            }
            if indices.is_empty() {
                continue;
            }
            if let Some((_, size)) = m.second.filter(|s| s.0 < w.textures.len()) {
                primitives.extend(self.layered(&baked, material, size, &indices));
                continue;
            }
            let motion = w.motions.iter().find(|x| x.material == material);
            let looks = motion.map_or_else(Vec::new, looks);
            let sides = if looks.len() > 1 { looks.into_iter().map(Side::Turn).collect() } else { vec![Side::Plain] };
            for side in sides {
                primitives.push(self.primitive(&baked, material, side, m.uv, &indices));
            }
        }
        if primitives.is_empty() {
            return None;
        }
        self.meshes.push(json!({"name": name, "primitives": primitives}));
        Some(self.meshes.len() - 1)
    }

    /// Two textures that blend by a share stored in each vertex. The format
    /// knows only one, so the second one lies on top with a soft edge.
    fn layered(&mut self, baked: &Baked, material: usize, size: [f32; 2], indices: &[u32]) -> Vec<Value> {
        /// Keeps the upper layer from flickering, in meters
        const LIFT: f32 = 0.01;
        let share = |i: u32| baked.vertices[i as usize].joints[0];
        let uv = self.w.materials[material].uv;
        let scaled = UvTransform { x: uv.x.map(|v| v * size[0]), y: uv.y.map(|v| v * size[1]) };
        let (mut below, mut above) = (Vec::new(), Vec::new());
        for t in indices.as_chunks::<3>().0 {
            below.extend(t);
            if t.iter().any(|i| share(*i) > 2) {
                above.extend(t);
            }
        }
        let mut out = vec![self.primitive(baked, material, Side::Plain, uv, &below)];
        if !above.is_empty() {
            let vertices = baked.vertices.iter().map(|v| Vertex {
                pos: (Vec3::from(v.pos) + Vec3::from(v.normal) * LIFT).to_array(),
                color: [1.0, 1.0, 1.0, v.joints[0] as f32 / 255.0],
                ..*v
            });
            let upper = Baked { vertices: vertices.collect(), size: 1.0 };
            out.push(self.primitive(&upper, material, Side::Second, scaled, &above));
        }
        out
    }

    fn primitive(&mut self, baked: &Baked, material: usize, side: Side, uv: UvTransform, indices: &[u32]) -> Value {
        let moves = side != Side::Second && self.moves(material);
        let used = (!moves).then(|| baked.uv_range(indices, &uv));
        let tiling = Tiling::new(self.w.materials[material].wrap, used);
        let place = tiling.place();
        let id = self.material(material, side, tiling, moves);
        baked.primitive(&mut self.out, indices, id, (!moves).then_some((uv, place)), false)
    }

    /// Whether the texture of a material travels. Turning ones cannot be
    /// expressed and stand still.
    fn moves(&mut self, material: usize) -> bool {
        let Some(m) = self.w.motions.iter().find(|x| x.material == material) else { return false };
        if m.frames.iter().any(|f| f.0.x[1].abs() + f.0.y[0].abs() > 1e-3) {
            let name = texture_name(self.w, material);
            self.notes.push(format!("Drehende Textur „{name}“ bleibt unbewegt"));
            return false;
        }
        m.frames.iter().any(|f| uv_distance(&f.0, &m.frames[0].0) > 1e-4)
    }

    fn material(&mut self, material: usize, side: Side, tiling: Tiling, moves: bool) -> usize {
        let key = Key { material, side, tiling };
        if let Some(&i) = self.known.get(&key) {
            return i;
        }
        let w = self.w;
        let id = self.materials.len();
        let mut m = w.materials[material].clone();
        let texture = match side {
            Side::Plain => m.texture,
            Side::Turn(t) => t,
            Side::Second => m.second.map(|s| s.0),
        };
        if side == Side::Second {
            m.normal_map = None;
        }
        // Blender 5.3 fails to import moving textures of unlit or colored
        // materials. They get light, and their color becomes part of the texture.
        m.unlit &= !moves;
        let tinted = texture.and_then(|t| w.textures.get(t)).filter(|_| moves && side == Side::Plain && m.color != [1.0; 4]);
        let mut v = if let Some(t) = tinted {
            let t = [tint(t, std::mem::replace(&mut m.color, [1.0; 4]))];
            m.normal_map = None;
            super::material(&t, &m, Some(0), &tiling, false, &mut self.images)
        } else {
            super::material(&w.textures, &m, texture, &tiling, side == Side::Second, &mut self.images)
        };
        let name = texture.and_then(|t| w.textures.get(t)).map_or("", |t| t.name.as_str());
        v["name"] = json!(self.unique(if name.is_empty() { "Material" } else { name }));
        if let Side::Turn(t) = side {
            if v["alphaMode"] == "OPAQUE" {
                v["alphaMode"] = json!("MASK");
            }
            if t != m.texture {
                v["pbrMetallicRoughness"]["baseColorFactor"][3] = json!(0.0);
            }
        }
        let place = tiling.place();
        if moves {
            let (offset, factor) = offset_scale(&m.uv, place);
            let transform = json!({"KHR_texture_transform": {"offset": offset, "scale": factor}});
            for slot in ["/pbrMetallicRoughness/baseColorTexture", "/normalTexture"] {
                if let Some(t) = v.pointer_mut(slot) {
                    t["extensions"] = transform.clone();
                }
            }
        }
        if moves || matches!(side, Side::Turn(_)) {
            self.driven.push((id, material, side, place));
        }
        self.materials.push(v);
        self.known.insert(key, id);
        id
    }

    /// Ground of a terrain tile with its blended textures in a single one
    fn tile(&mut self, tile: &Tile) {
        let (t, n) = (&self.w.terrain, tile.samples as usize);
        if n < 2 {
            return;
        }
        let step = t.size / (n - 1) as f32;
        let height = |x: i32, z: i32| {
            let inside = |v: i32| (0..n as i32).contains(&v);
            let own = |x: i32, z: i32| tile.heights[z as usize * n + x as usize] as f32 * t.height / 65535.0;
            if inside(x) && inside(z) {
                return own(x, z);
            }
            // Slopes at the edge continue on the neighboring tile.
            let at = tile.corner + Vec2::new(x as f32, z as f32) * step;
            t.at(at.x, at.y).unwrap_or_else(|| own(x.clamp(0, n as i32 - 1), z.clamp(0, n as i32 - 1)))
        };
        let spots = || (0..n as i32).flat_map(|z| (0..n as i32).map(move |x| (x, z)));
        let k = self.scale;
        let positions: Vec<f32> =
            spots().flat_map(|(x, z)| [x as f32 * step * k, height(x, z) * k, z as f32 * step * k]).collect();
        let normals: Vec<f32> = spots()
            .flat_map(|(x, z)| {
                let slope = |a, b| height(a, z) - height(b, z);
                let (dx, dz) = (slope(x + 1, x - 1), height(x, z + 1) - height(x, z - 1));
                Vec3::new(-dx, 2.0 * step, -dz).normalize().to_array()
            })
            .collect();
        let uvs: Vec<f32> = spots().flat_map(|(x, z)| [x, z].map(|v| v as f32 / (n - 1) as f32)).collect();
        let mut indices: Vec<u8> = Vec::with_capacity((n - 1) * (n - 1) * 24);
        for (x, z) in (0..n - 1).flat_map(|z| (0..n - 1).map(move |x| (x, z))) {
            let [a, b, c, d] = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(i, j)| ((z + j) * n + x + i) as u32);
            indices.extend([a, c, b, b, c, d].iter().flat_map(|i| i.to_le_bytes()));
        }
        let w = &mut self.out;
        let attributes = json!({
            "POSITION": w.accessor(&positions, "VEC3", true, Some(34962)),
            "NORMAL": w.accessor(&normals, "VEC3", false, Some(34962)),
            "TEXCOORD_0": w.accessor(&uvs, "VEC2", false, Some(34962)),
        });
        let indices = w.raw(&indices, (n - 1) * (n - 1) * 6, 5125, "SCALAR", Some(34963));
        let texture = self.images.ground(bake(t, tile, GROUND), GROUND);
        self.materials.push(json!({
            "name": "Gelaende",
            "pbrMetallicRoughness": {"baseColorTexture": {"index": texture}, "metallicFactor": 0.0, "roughnessFactor": 0.95},
        }));
        let primitive = json!({"attributes": attributes, "indices": indices, "material": self.materials.len() - 1});
        self.meshes.push(json!({"name": "Gelaende", "primitives": [primitive]}));
        let at = Vec3::new(tile.corner.x, 0.0, tile.corner.y);
        self.place(Some(self.meshes.len() - 1), "Gelaende", Layer::Ground, &Mat4::from_translation(at));
    }

    /// All moving materials in one endless animation
    fn animation(&mut self) -> Option<Value> {
        let of = |material: usize| self.w.motions.iter().find(|m| m.material == material);
        let motions: Vec<&Motion> = self.driven.iter().filter_map(|d| of(d.1)).collect();
        let (fps, frames) = common_period(&motions)?;
        let mut a = Animation::new(fps);
        for (&(id, _, side, place), m) in self.driven.iter().zip(motions) {
            let looks = (0..=frames).map(|k| m.frames[(k as f32 * m.fps / fps).round() as usize % m.frames.len()]);
            let base = format!("/materials/{id}/pbrMetallicRoughness");
            if self.materials[id].pointer("/pbrMetallicRoughness/baseColorTexture/extensions").is_some() {
                let v: Vec<_> = looks.clone().map(|f| offset_scale(&f.0, place)).collect();
                let parts = [("offset", v.iter().map(|v| v.0).collect::<Vec<_>>()), ("scale", v.iter().map(|v| v.1).collect())];
                for (part, values) in parts {
                    let keys = reduce(&values, mix, |a, b| far(a, b) < 1e-4, |a, b| far(a, b) > 0.12);
                    let target = format!("{base}/baseColorTexture/extensions/KHR_texture_transform/{part}");
                    a.pointer(&mut self.out, &target, &keys, "VEC2");
                }
            }
            if let Side::Turn(texture) = side {
                let color = linear(self.w.materials[m.material].color);
                let v: Vec<[f32; 4]> =
                    looks.map(|f| [color[0], color[1], color[2], if f.1 == texture { color[3] } else { 0.0 }]).collect();
                let keys = reduce(&v, mix, |a, b| far(a, b) < 2e-3, |a, b| a[3] != b[3]);
                a.pointer(&mut self.out, &format!("{base}/baseColorFactor"), &keys, "VEC4");
            }
        }
        // Godot repeats animations with this ending.
        Some(json!({"name": "Umgebung_loop", "channels": a.channels, "samplers": a.samplers}))
    }

    fn finish(mut self, name: &str) -> Result<Exported> {
        if self.meshes.is_empty() {
            anyhow::bail!("enthält keine Modelle");
        }
        let animation = self.animation();
        // Godot animates the first user of a material. These invisible meshes
        // take that place, so that all visible ones can be moved or deleted.
        // It also limits the number of surfaces in a mesh.
        let ids: Vec<usize> = self.driven.iter().map(|d| d.0).collect();
        let helpers: Vec<Value> = ids
            .chunks(200)
            .map(|ids| {
                let points: Vec<Value> = ids.iter().map(|&i| point(&mut self.out, i)).collect();
                json!({"name": "Material_Animation", "primitives": points})
            })
            .collect();
        let shift = helpers.len();
        let mut nodes = vec![json!({"name": name})];
        let mut top: Vec<usize> = Vec::new();
        for i in 0..shift {
            top.push(nodes.len());
            let end = if i > 0 { format!("_{}", i + 1) } else { String::new() };
            nodes.push(json!({"name": format!("Material_Animation{end}"), "mesh": i}));
        }
        for (name, list) in [("Boden", &mut self.ground), ("Objekte", &mut self.objects)] {
            if list.is_empty() {
                continue;
            }
            let first = nodes.len() + 1;
            top.push(nodes.len());
            nodes.push(json!({"name": name, "children": (first..first + list.len()).collect::<Vec<_>>()}));
            nodes.extend(list.drain(..).map(|mut n| {
                n["mesh"] = json!(n["mesh"].as_u64().unwrap_or(0) as usize + shift);
                n
            }));
        }
        nodes[0]["children"] = json!(top);
        let meshes: Vec<Value> = helpers.into_iter().chain(self.meshes).collect();
        let mut root = json!({
            "asset": {"version": "2.0", "generator": "pkm-rom-viewer"},
            "scene": 0,
            "scenes": [{"nodes": [0]}],
            "nodes": nodes,
            "meshes": meshes,
            "materials": self.materials,
        });
        let animations = usize::from(animation.is_some());
        if let Some(a) = animation {
            root["animations"] = json!([a]);
        }
        self.images.write(&mut self.out, &mut root)?;
        declare_extensions(&mut root);
        self.notes.sort();
        self.notes.dedup();
        if self.out.bin.len() + self.out.curves.len() > u32::MAX as usize - (1 << 28) {
            anyhow::bail!("Karte ist zu groß für eine GLB-Datei");
        }
        Ok(Exported { glb: self.out.finish(root), animations, notes: self.notes })
    }
}

/// Multiplies the pixels of a texture with a color, like a material does.
fn tint(t: &Texture, color: [f32; 4]) -> Texture {
    let factor = linear(color);
    let mut t = t.clone();
    for p in t.rgba.as_chunks_mut::<4>().0 {
        let c = linear(p.map(|v| v as f32 / 255.0));
        *p = std::array::from_fn(|k| {
            let v = (c[k] * factor[k]).clamp(0.0, 1.0);
            ((if k < 3 { encode(v) } else { v }) * 255.0).round() as u8
        });
    }
    t
}

fn texture_name(w: &World, material: usize) -> &str {
    w.materials[material].texture.and_then(|t| w.textures.get(t)).map_or("ohne Namen", |t| &t.name)
}

/// The textures a material switches between
fn looks(m: &Motion) -> Vec<Option<usize>> {
    let mut out = Vec::new();
    for f in &m.frames {
        if !out.contains(&f.1) {
            out.push(f.1);
        }
    }
    out
}

/// Frame rate and length after which as many motions as possible start over
/// together.
fn common_period(motions: &[&Motion]) -> Option<(f32, usize)> {
    let fps = motions.iter().map(|m| m.fps).reduce(f32::max)?;
    let gcd = |mut a: usize, mut b: usize| {
        while b > 0 {
            (a, b) = (b, a % b);
        }
        a
    };
    let mut lengths: Vec<usize> = motions.iter().map(|m| ((m.frames.len() as f32 * fps / m.fps).round() as usize).max(1)).collect();
    lengths.sort_by_key(|l| std::cmp::Reverse(*l));
    let longest = lengths[0];
    let frames = lengths.into_iter().fold(longest, |all, l| {
        let both = all / gcd(all, l) * l;
        if both <= LONGEST.max(longest) { both } else { all }
    });
    Some((fps, frames))
}

/// Blends the ground textures of a tile like the shader does, as RGB.
fn bake(t: &Terrain, tile: &Tile, size: u32) -> Vec<u8> {
    let pixel = t.size / size as f32;
    let repeat = |layer: u8| t.repeat.get(layer as usize).copied().filter(|r| *r > 0.0).unwrap_or(5.0);
    let layers: Vec<Option<Small>> = t
        .layers
        .par_iter()
        .enumerate()
        .map(|(i, l)| {
            let used = tile.blend.as_chunks::<4>().0.iter().any(|b| b[0] as usize == i || b[1] as usize == i);
            used.then(|| Small::new(l, (repeat(i as u8) / pixel) as u32))
        })
        .collect();
    let color = |layer: u8, at: Vec2| -> Vec3 {
        let Some(Some(l)) = layers.get(layer as usize) else { return Vec3::splat(0.2) };
        l.at(at / repeat(layer))
    };
    let n = tile.blend_size as i32;
    let blend = tile.blend.as_chunks::<4>().0;
    let mut out = vec![0u8; (size * size * 3) as usize];
    out.par_chunks_exact_mut(size as usize * 3).enumerate().for_each(|(y, row)| {
        for (x, px) in row.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            let part = (Vec2::new(x as f32, y as f32) + 0.5) / size as f32;
            let at = tile.corner + part * t.size;
            let p = part * n as f32 - 0.5;
            let (base, f) = (p.floor(), p - p.floor());
            let mut sum = Vec3::ZERO;
            for (i, j) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let near = |k: i32, f: f32| if k == 1 { f } else { 1.0 - f };
                let share = near(i, f.x) * near(j, f.y);
                let (a, b) = ((base.x as i32 + i).clamp(0, n - 1), (base.y as i32 + j).clamp(0, n - 1));
                let Some(b) = blend.get((b * n + a) as usize).filter(|_| share > 0.0) else { continue };
                let k = b[3] as f32 / 255.0;
                if k > 0.0 {
                    sum += color(b[1], at) * share * k;
                }
                if k < 1.0 {
                    sum += color(b[0], at) * share * (1.0 - k);
                }
            }
            *px = sum.to_array().map(|v| (encode(v) * 255.0).round() as u8);
        }
    });
    out
}

/// Inverse of `linear`
fn encode(v: f32) -> f32 {
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.min(1.0).powf(1.0 / 2.4) - 0.055 }
}

/// A repeating texture in linear colors, reduced to about the size at which it
/// gets drawn.
struct Small {
    width: u32,
    height: u32,
    pixels: Vec<Vec3>,
}

impl Small {
    fn new(t: &Texture, wanted: u32) -> Self {
        let table: Vec<f32> = (0..256).map(|v| linear([v as f32 / 255.0; 4])[0]).collect();
        let pixels = t.rgba.as_chunks::<4>().0.iter().map(|p| Vec3::new(table[p[0] as usize], table[p[1] as usize], table[p[2] as usize]));
        let mut s = Self { width: t.width, height: t.height, pixels: pixels.collect() };
        while s.width > wanted.max(1) && s.width % 2 == 0 && s.height % 2 == 0 {
            let (w, h) = (s.width / 2, s.height / 2);
            let at = |x: u32, y: u32| s.pixels[(y * s.width + x) as usize];
            let mean = |x: u32, y: u32| (at(2 * x, 2 * y) + at(2 * x + 1, 2 * y) + at(2 * x, 2 * y + 1) + at(2 * x + 1, 2 * y + 1)) * 0.25;
            let pixels = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| mean(x, y)).collect();
            s = Self { width: w, height: h, pixels };
        }
        s
    }

    fn at(&self, uv: Vec2) -> Vec3 {
        let p = uv * Vec2::new(self.width as f32, self.height as f32) - 0.5;
        let (base, f) = (p.floor(), p - p.floor());
        let get = |i: i32, j: i32| {
            let x = (base.x as i32 + i).rem_euclid(self.width as i32) as u32;
            let y = (base.y as i32 + j).rem_euclid(self.height as i32) as u32;
            self.pixels[(y * self.width + x) as usize]
        };
        get(0, 0).lerp(get(1, 0), f.x).lerp(get(0, 1).lerp(get(1, 1), f.x), f.y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{Level, Place as Spot, Prop};
    use std::sync::Mutex;

    fn picture(rgb: [u8; 3]) -> Texture {
        Texture { name: "t".into(), width: 2, height: 2, rgba: [rgb[0], rgb[1], rgb[2], 255].repeat(4), format: String::new() }
    }

    /// Two tiles side by side with one slope and two ground textures
    fn land() -> World {
        let tile = |x: f32, heights: [u16; 4]| Tile {
            corner: Vec2::new(x, -10.0), samples: 2, heights: heights.to_vec(), blend_size: 1, blend: vec![0, 1, 0, 0],
        };
        let vertices = [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]].map(|pos| Vertex { pos, joints: [255, 0, 0, 0], ..Default::default() });
        let level = Level { vertices: vertices.to_vec(), indices: vec![0, 1, 2], batches: vec![(0, 0..3)] };
        let at = |x: f32| Mat4::from_translation(Vec3::new(x, 0.0, -5.0));
        let prop = |name: &str, radius, spots| Prop {
            name: name.into(), layer: Layer::Objects, levels: Vec::new(), spots, middle: Vec3::ZERO, radius,
        };
        let mut w = World {
            textures: vec![picture([255, 0, 0]), picture([0, 0, 255])],
            materials: vec![Material { texture: Some(0), second: Some((1, [1.0; 2])), ..Default::default() }],
            terrain: Terrain {
                size: 10.0, height: 65535.0, tiles: vec![tile(0.0, [0, 10, 0, 10]), tile(10.0, [10, 20, 10, 20])],
                layers: vec![picture([255, 0, 0]), picture([0, 0, 255])], repeat: vec![5.0; 2],
            },
            props: vec![prop("baum", 1.0, vec![at(1.0), at(15.0), at(16.0)]), prop("meer", 100.0, vec![at(1.0)])],
            places: vec![Spot { name: "Dorf".into(), position: Vec3::new(12.0, 0.0, -3.0), radius: 1.0 }],
            ..Default::default()
        };
        w.props[0].levels.push(level);
        let vertices = vertices.to_vec();
        w.props[1].levels.push(Level { vertices, indices: vec![0, 1, 2], batches: vec![(0, 0..3)] });
        w
    }

    #[test]
    fn open_worlds_become_tiles() {
        let w = land();
        let files = Mutex::new(BTreeMap::new());
        world(&w, "Land", 1.0, &|end, out| {
            let length = u32::from_le_bytes(out.glb[12..16].try_into().unwrap()) as usize;
            files.lock().unwrap().insert(end.to_owned(), serde_json::from_slice::<Value>(&out.glb[20..20 + length])?);
            gltf::Gltf::from_slice(&out.glb)?;
            Ok(())
        })
        .unwrap();
        let files = files.into_inner().unwrap();
        let nodes = |f: &str| files[f]["nodes"].as_array().unwrap().iter().map(|n| n["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        assert_eq!(files.keys().collect::<Vec<_>>(), ["/Kachel 00-00.glb", "/Kachel 01-00 Dorf.glb", "/Umgebung.glb"]);
        assert_eq!(nodes("/Kachel 01-00 Dorf.glb"), ["Kachel 01-00 Dorf", "Boden", "Gelaende", "Objekte", "baum", "baum_2"]);
        // What reaches over many tiles has its own file.
        assert_eq!(nodes("/Umgebung.glb"), ["Umgebung", "Objekte", "meer"]);
        // The second texture lies on top as another surface.
        assert_eq!(files["/Umgebung.glb"]["meshes"][0]["primitives"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn ground_blends_in_linear_light() {
        let mut t = land().terrain;
        assert_eq!(bake(&t, &t.tiles[0], 4)[..3], [255, 0, 0]);
        t.tiles[0].blend[3] = 128;
        // Half of the light is far more than half of the value.
        assert_eq!(bake(&t, &t.tiles[0], 4)[..3], [187, 0, 188]);
    }

    #[test]
    fn periods_fit_together() {
        let m = |fps, n| Motion { material: 0, fps, frames: vec![(UvTransform::default(), None); n] };
        let of = |list: &[Motion]| common_period(&list.iter().collect::<Vec<_>>());
        assert_eq!(of(&[m(30.0, 20), m(30.0, 30)]), Some((30.0, 60)));
        assert_eq!(of(&[m(30.0, 20), m(60.0, 30)]), Some((60.0, 120)));
        // Without a common period of bearable length, the longest one counts.
        assert_eq!(of(&[m(30.0, 1799), m(30.0, 1000)]), Some((30.0, 1799)));
        assert_eq!(of(&[]), None);
    }
}
