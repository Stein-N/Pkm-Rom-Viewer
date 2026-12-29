//! Large static scenes made of many placed models, independent of the game.
//!
//! All geometry is moved to its final position and grouped by material, so a
//! whole region draws with a few batches per cell.

use crate::scene::*;
use glam::{Mat3, Mat4, Vec2, Vec3};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

/// What a batch belongs to, so that parts can be hidden.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Layer {
    Ground,
    /// Buildings, trees and other placed models
    Objects,
    /// Painted sky and distant scenery, meant for the game's camera only
    Backdrop,
}

pub struct Batch {
    pub layer: Layer,
    pub material: usize,
    pub indices: Range<u32>,
}

/// A placed model within a cell.
pub struct Part {
    pub name: String,
    pub layer: Layer,
    pub vertices: Range<u32>,
    /// Already applied to the vertices
    pub transform: Mat4,
    /// Equal for the same model in different places
    pub shape: u64,
}

#[derive(Default)]
pub struct Cell {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub batches: Vec<Batch>,
    pub parts: Vec<Part>,
    pub bounds: Option<(Vec3, Vec3)>,
}

/// Texture coordinates and texture of a material at one frame.
pub type Look = (UvTransform, Option<usize>);

/// A material that changes over time, such as water.
#[derive(Clone)]
pub struct Motion {
    pub material: usize,
    pub fps: f32,
    pub frames: Vec<Look>,
}

impl Motion {
    pub fn at(&self, seconds: f32) -> Look {
        self.frames[(seconds * self.fps) as usize % self.frames.len()]
    }

    /// Material changes that `clip` causes in a model.
    pub fn of_clip(model: &Model, clip: &dyn Clip) -> Vec<Self> {
        let frames = (clip.frames() as usize).clamp(1, 1200);
        let poses: Vec<Pose> = (0..frames)
            .map(|f| {
                let mut p = model.rest_pose();
                clip.apply(model, f as f32, &mut p);
                p
            })
            .collect();
        (0..model.materials.len())
            .map(|m| Motion { material: m, fps: clip.fps(), frames: poses.iter().map(|p| (p.uv[m], p.texture[m])).collect() })
            .filter(|x| x.frames.iter().any(|f| *f != x.frames[0]))
            .collect()
    }
}

#[derive(Clone, Debug)]
pub struct Place {
    pub name: String,
    pub position: Vec3,
    /// Extent of the area in world units
    pub radius: f32,
}

impl Place {
    fn number(&self) -> Option<u32> {
        self.name.rsplit(' ').next()?.parse().ok()
    }

    /// Whether this is a numbered way between towns.
    pub fn is_route(&self) -> bool {
        self.number().is_some()
    }

    /// Towns by name, then routes by number.
    pub fn sort(list: &mut [Self]) {
        list.sort_by(|a, b| a.number().cmp(&b.number()).then_with(|| a.name.cmp(&b.name)));
    }
}

/// Ground made of square tiles with a height map and blended materials.
#[derive(Default)]
pub struct Terrain {
    /// Edge length of a tile in world units
    pub size: f32,
    /// Height of the largest value in a height map
    pub height: f32,
    pub tiles: Vec<Tile>,
    /// Ground textures of equal size
    pub layers: Vec<Texture>,
    /// World units covered by one repetition of each layer
    pub repeat: Vec<f32>,
}

pub struct Tile {
    /// Corner with the smallest coordinates
    pub corner: Vec2,
    /// Samples per side; neighbors share their edge samples.
    pub samples: u32,
    pub heights: Vec<u16>,
    pub blend_size: u32,
    /// Two layers, their mixture and an unused byte per pixel
    pub blend: Vec<u8>,
}

impl Terrain {
    /// Height of the ground, if there is any.
    pub fn at(&self, x: f32, z: f32) -> Option<f32> {
        let t = self.tiles.iter().find(|t| {
            let d = Vec2::new(x, z) - t.corner;
            d.min_element() >= 0.0 && d.max_element() < self.size
        })?;
        let n = t.samples as usize;
        let p = (Vec2::new(x, z) - t.corner) / self.size * (n - 1) as f32;
        let (i, j) = ((p.x as usize).min(n - 2), (p.y as usize).min(n - 2));
        let (u, v) = (p.x - i as f32, p.y - j as f32);
        let h = |a: usize, b: usize| t.heights[b * n + a] as f32 * self.height / 65535.0;
        let (near, far) = (h(i, j) * (1.0 - u) + h(i + 1, j) * u, h(i, j + 1) * (1.0 - u) + h(i + 1, j + 1) * u);
        Some(near * (1.0 - v) + far * v)
    }
}

impl Terrain {
    /// The two layers at a place and the share of the second one
    pub fn blend(&self, x: f32, z: f32) -> Option<(u8, u8, f32)> {
        let t = self.tiles.iter().find(|t| {
            let d = Vec2::new(x, z) - t.corner;
            d.min_element() >= 0.0 && d.max_element() < self.size
        })?;
        let p = (Vec2::new(x, z) - t.corner) / self.size * t.blend_size as f32;
        let at = 4 * (p.y as usize * t.blend_size as usize + p.x as usize);
        let [a, b, _, mix] = *t.blend.get(at..at + 4)? else { return None };
        Some((a, b, mix as f32 / 255.0))
    }
}

/// Geometry of one level of detail.
#[derive(Default)]
pub struct Level {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub batches: Vec<(usize, Range<u32>)>,
}

/// A model that stands in many places.
pub struct Prop {
    pub name: String,
    pub layer: Layer,
    /// From fine to coarse
    pub levels: Vec<Level>,
    pub spots: Vec<Mat4>,
    /// Bounding sphere in model space
    pub middle: Vec3,
    pub radius: f32,
}

/// Triangles one cannot walk through or stands on, sorted into squares
#[derive(Default)]
pub struct Collision {
    squares: HashMap<(i32, i32), Vec<[Vec3; 3]>>,
}

impl Collision {
    const SIDE: f32 = 32.0;

    fn square(x: f32, z: f32) -> (i32, i32) {
        ((x / Self::SIDE).floor() as i32, (z / Self::SIDE).floor() as i32)
    }

    pub fn add(&mut self, t: [Vec3; 3]) {
        let middle = (t[0] + t[1] + t[2]) / 3.0;
        if middle.is_finite() {
            self.squares.entry(Self::square(middle.x, middle.z)).or_default().push(t);
        }
    }

    pub fn len(&self) -> usize {
        self.squares.values().map(Vec::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.squares.is_empty()
    }

    /// Triangles around a place
    pub fn near(&self, at: Vec3, reach: f32) -> impl Iterator<Item = &[Vec3; 3]> {
        let (a, b) = (Self::square(at.x - reach, at.z - reach), Self::square(at.x + reach, at.z + reach));
        (a.0..=b.0).flat_map(move |x| (a.1..=b.1).map(move |z| (x, z))).filter_map(|k| self.squares.get(&k)).flatten()
    }
}

/// Where the maps of a grid are in a world
#[derive(Clone)]
pub struct FieldGrid {
    /// Its number in the data
    pub matrix: usize,
    /// World units of a field
    pub unit: f32,
    /// Moves a position in the grid to the one in the world
    pub place: Arc<dyn Fn(Vec3) -> Vec3 + Send + Sync>,
    /// Whether the ground at a position in the world is the one of this grid.
    /// Grids may lie on top of each other, of which only one is to be seen.
    pub shown: Arc<dyn Fn(Vec3) -> bool + Send + Sync>,
}

impl FieldGrid {
    /// A grid that is a world of its own
    pub fn alone(matrix: usize, unit: f32) -> Self {
        Self { matrix, unit, place: Arc::new(|p| p), shown: Arc::new(|_| true) }
    }
}

#[derive(Default)]
pub struct World {
    pub name: String,
    pub textures: Vec<Texture>,
    pub materials: Vec<Material>,
    pub motions: Vec<Motion>,
    pub cells: Vec<Cell>,
    pub terrain: Terrain,
    pub props: Vec<Prop>,
    /// Height of the sea around the land
    pub sea: Option<f32>,
    pub places: Vec<Place>,
    /// Alternative looks such as seasons
    pub variants: Vec<String>,
    /// Placed objects
    pub objects: usize,
    /// Number of the map matrix, where the data of a DS game belong to it
    pub matrix: Option<usize>,
    /// Id of the map in the data of games that measure in meters
    pub map: Option<String>,
    /// Grids of fields in it, for games whose fields differ from those of the DS
    pub grids: Vec<FieldGrid>,
    /// Corners of the part to show first, where scenery reaches far beyond it
    pub focus: Option<(Vec3, Vec3)>,
}

impl World {
    pub fn bounds(&self) -> (Vec3, Vec3) {
        let t = &self.terrain;
        let tiles = t.tiles.iter().filter_map(|i| {
            let (lo, hi) = (*i.heights.iter().min()?, *i.heights.iter().max()?);
            let y = |h: u16| h as f32 * t.height / 65535.0;
            let far = i.corner + t.size;
            Some((Vec3::new(i.corner.x, y(lo), i.corner.y), Vec3::new(far.x, y(hi), far.y)))
        });
        let props = self.props.iter().filter(|_| t.tiles.is_empty()).flat_map(|p| {
            p.spots.iter().map(|m| {
                let c = m.transform_point3(p.middle);
                (c - p.radius, c + p.radius)
            })
        });
        let all = self.cells.iter().filter_map(|c| c.bounds).chain(tiles).chain(props);
        all.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))).unwrap_or((Vec3::NEG_ONE, Vec3::ONE))
    }

    pub fn has_backdrop(&self) -> bool {
        self.cells.iter().any(|c| c.batches.iter().any(|b| b.layer == Layer::Backdrop))
    }

    pub fn triangles(&self) -> usize {
        let cells: usize = self.cells.iter().map(|c| c.indices.len() / 3).sum();
        let tiles: usize = self.terrain.tiles.iter().map(|t| 2 * (t.samples as usize - 1).pow(2)).sum();
        let props = self.props.iter().map(|p| p.levels.first().map_or(0, |l| l.indices.len() / 3) * p.spots.len());
        cells + tiles + props.sum::<usize>()
    }
}

/// A model with its place in the world.
pub struct Piece {
    /// Materials that belong to the backdrop
    pub backdrop: Vec<usize>,
    pub model: Model,
    pub motions: Vec<Motion>,
    pub transform: Mat4,
    pub layer: Layer,
}

impl Piece {
    /// Moves the vertices to their final place, so that the model needs
    /// neither a pose nor a transform.
    pub fn bake(&mut self) {
        let palette = self.model.resolve(&self.model.rest_pose()).palette;
        for v in &mut self.model.vertices {
            *v = place(v, &palette, &self.transform);
        }
        self.transform = Mat4::IDENTITY;
        self.model.rest = vec![Joint::default()];
        self.model.joint_names = vec![String::new()];
        let skin = vec![(0, Mat4::IDENTITY)];
        self.model.rig = Rig::Tree(TreeRig { parents: vec![None], scale_compensate: vec![false], skin });
    }
}

impl Piece {
    /// Drops triangles by the position of their corners in the model.
    pub fn keep(&mut self, wanted: impl Fn([Vec3; 3]) -> bool) {
        let m = &mut self.model;
        let mut indices = Vec::with_capacity(m.indices.len());
        for mesh in &mut m.meshes {
            let start = indices.len() as u32;
            for t in m.indices[mesh.indices.start as usize..mesh.indices.end as usize].as_chunks::<3>().0 {
                if wanted(t.map(|i| m.vertices[i as usize].pos.into())) {
                    indices.extend(t);
                }
            }
            mesh.indices = start..indices.len() as u32;
        }
        m.indices = indices;
    }
}

/// Collects pieces and merges equal textures and materials.
#[derive(Default)]
pub struct Builder {
    /// Vertex colors of props are what they look like, not the share of a second texture.
    pub tinted: bool,
    world: World,
    textures: HashMap<u64, usize>,
    materials: HashMap<u64, usize>,
}

impl Builder {
    pub fn cell(&mut self, pieces: Vec<Piece>) {
        let mut cell = Cell::default();
        let mut lists: HashMap<(Layer, usize), Vec<u32>> = HashMap::new();
        for mut p in pieces {
            self.world.objects += usize::from(p.layer == Layer::Objects);
            let materials = self.materials(&mut p);
            let first = cell.vertices.len() as u32;
            let palette = p.model.resolve(&p.model.rest_pose()).palette;
            cell.vertices.extend(p.model.vertices.iter().map(|v| place(v, &palette, &p.transform)));
            let mut shape = DefaultHasher::new();
            (bytemuck::cast_slice::<_, u8>(&p.model.vertices), &p.model.indices).hash(&mut shape);
            p.model.meshes.iter().for_each(|m| (materials[m.material], &m.indices).hash(&mut shape));
            cell.parts.push(Part {
                name: p.model.name.clone(),
                layer: p.layer,
                vertices: first..cell.vertices.len() as u32,
                transform: p.transform,
                shape: shape.finish(),
            });
            for m in &p.model.meshes {
                let layer = if p.backdrop.contains(&m.material) { Layer::Backdrop } else { p.layer };
                let list = lists.entry((layer, materials[m.material])).or_default();
                let range = m.indices.start as usize..m.indices.end as usize;
                list.extend(p.model.indices.get(range).unwrap_or(&[]).iter().map(|i| first + i));
            }
        }
        let mut lists: Vec<_> = lists.into_iter().filter(|(_, l)| !l.is_empty()).collect();
        lists.sort_by_key(|(k, _)| *k);
        for ((layer, material), list) in lists {
            let start = cell.indices.len() as u32;
            cell.indices.extend(list);
            cell.batches.push(Batch { layer, material, indices: start..cell.indices.len() as u32 });
        }
        // The backdrop surrounds everything and would spoil the overview.
        let solid = cell.batches.iter().filter(|b| b.layer != Layer::Backdrop);
        let used = solid.flat_map(|b| &cell.indices[b.indices.start as usize..b.indices.end as usize]);
        let used = used.map(|&i| Vec3::from(cell.vertices[i as usize].pos)).filter(|p| p.is_finite());
        cell.bounds = used.map(|p| (p, p)).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
        if cell.bounds.is_some() {
            self.world.cells.push(cell);
        }
    }

    /// Adds a model with levels of detail in many places. All levels use the
    /// materials and textures of the first one.
    pub fn prop(&mut self, levels: Vec<Model>, spots: Vec<Mat4>, layer: Layer) {
        let mut levels = levels.into_iter();
        let Some(first) = levels.next() else { return };
        let name = first.name.clone();
        let piece = |model| Piece { backdrop: Vec::new(), model, motions: Vec::new(), transform: Mat4::IDENTITY, layer };
        let mut first = piece(first);
        let materials = self.materials(&mut first);
        let tinted = self.tinted;
        let levels = std::iter::once(first).chain(levels.map(piece));
        let levels: Vec<Level> = levels.map(|p| level(p, &materials, tinted)).filter(|l| !l.indices.is_empty()).collect();
        let Some(fine) = levels.first() else { return };
        let points = || fine.vertices.iter().map(|v| Vec3::from(v.pos)).filter(|p| p.is_finite());
        let (lo, hi) = points().fold((Vec3::MAX, Vec3::MIN), |a, p| (a.0.min(p), a.1.max(p)));
        if spots.is_empty() || lo.x > hi.x {
            return;
        }
        let middle = (lo + hi) * 0.5;
        let radius = points().map(|p| p.distance(middle)).fold(0.0, f32::max);
        self.world.objects += spots.len();
        self.world.props.push(Prop { name, layer, levels, spots, middle, radius });
    }

    /// Adds parts of a model, each in many places. `parts` are a name, the
    /// meshes, the places and the layer.
    pub fn parts(&mut self, model: Model, parts: Vec<(String, Range<usize>, Vec<Mat4>, Layer)>) {
        let mut piece = Piece { backdrop: Vec::new(), model, motions: Vec::new(), transform: Mat4::IDENTITY, layer: Layer::Objects };
        let materials = self.materials(&mut piece);
        let palette = piece.model.resolve(&piece.model.rest_pose()).palette;
        let m = &piece.model;
        for (name, meshes, spots, layer) in parts {
            let mut out = Level::default();
            let mut known: HashMap<u32, u32> = HashMap::new();
            let mut list: Vec<&crate::scene::Mesh> = m.meshes.get(meshes).unwrap_or_default().iter().collect();
            list.sort_by_key(|m| materials[m.material]);
            for part in list {
                let start = out.indices.len() as u32;
                for i in m.indices.get(part.indices.start as usize..part.indices.end as usize).unwrap_or_default() {
                    let Some(v) = m.vertices.get(*i as usize) else { continue };
                    let at = *known.entry(*i).or_insert_with(|| {
                        out.vertices.push(Vertex { joints: [0; 4], ..place(v, &palette, &Mat4::IDENTITY) });
                        out.vertices.len() as u32 - 1
                    });
                    out.indices.push(at);
                }
                match out.batches.last_mut().filter(|b| b.0 == materials[part.material]) {
                    Some(b) => b.1.end = out.indices.len() as u32,
                    None => out.batches.push((materials[part.material], start..out.indices.len() as u32)),
                }
            }
            let points = || out.vertices.iter().map(|v| Vec3::from(v.pos)).filter(|p| p.is_finite());
            let (lo, hi) = points().fold((Vec3::MAX, Vec3::MIN), |a, p| (a.0.min(p), a.1.max(p)));
            if out.indices.is_empty() || spots.is_empty() || lo.x > hi.x {
                continue;
            }
            let middle = (lo + hi) * 0.5;
            let radius = points().map(|p| p.distance(middle)).fold(0.0, f32::max);
            self.world.objects += spots.len();
            self.world.props.push(Prop { name, layer, levels: vec![out], spots, middle, radius });
        }
    }

    fn materials(&mut self, p: &mut Piece) -> Vec<usize> {
        let textures: Vec<usize> = std::mem::take(&mut p.model.textures)
            .into_iter()
            .map(|t| {
                let mut h = DefaultHasher::new();
                (t.width, t.height, &t.rgba).hash(&mut h);
                *self.textures.entry(h.finish()).or_insert_with(|| {
                    self.world.textures.push(t);
                    self.world.textures.len() - 1
                })
            })
            .collect();
        let shared = |t: Option<usize>| t.and_then(|t| textures.get(t).copied());
        let list = std::mem::take(&mut p.model.materials);
        let ids = list.iter().enumerate().map(|(i, m)| {
            let m = Material {
                name: String::new(),
                texture: shared(m.texture),
                normal_map: shared(m.normal_map),
                second: m.second.and_then(|(t, s)| Some((shared(Some(t))?, s))),
                expressions: None,
                ..m.clone()
            };
            let motion = p.motions.iter().find(|x| x.material == i);
            let frames: Vec<Look> = motion.into_iter().flat_map(|x| &x.frames).map(|f| (f.0, shared(f.1))).collect();
            let mut h = DefaultHasher::new();
            format!("{m:?}").hash(&mut h);
            for (uv, t) in &frames {
                (uv.x.map(f32::to_bits), uv.y.map(f32::to_bits), t).hash(&mut h);
            }
            *self.materials.entry(h.finish()).or_insert_with(|| {
                let id = self.world.materials.len();
                self.world.materials.push(m);
                if let Some(x) = motion {
                    self.world.motions.push(Motion { material: id, fps: x.fps, frames });
                }
                id
            })
        });
        let ids = ids.collect();
        p.model.materials = list;
        ids
    }

    pub fn finish(self) -> World {
        self.world
    }
}

/// Bakes a model into one level, with a batch for each material.
fn level(p: Piece, materials: &[usize], tinted: bool) -> Level {
    let palette = p.model.resolve(&p.model.rest_pose()).palette;
    let mut lists: std::collections::BTreeMap<usize, Vec<u32>> = Default::default();
    for m in &p.model.meshes {
        let range = m.indices.start as usize..m.indices.end as usize;
        let list = lists.entry(materials.get(m.material).copied().unwrap_or(0)).or_default();
        list.extend(p.model.indices.get(range).unwrap_or(&[]));
    }
    let mut out = Level {
        vertices: p.model.vertices.iter().map(|v| {
            if tinted {
                return Vertex { joints: [0; 4], ..place(v, &palette, &p.transform) };
            }
            // Vertex colors hold the share of the second texture here.
            let share = (v.color[0].clamp(0.0, 1.0) * 255.0) as u32;
            Vertex { joints: [share, 0, 0, 0], color: [1.0; 4], ..place(v, &palette, &p.transform) }
        }).collect(),
        ..Default::default()
    };
    for (material, list) in lists.into_iter().filter(|(_, l)| !l.is_empty()) {
        let start = out.indices.len() as u32;
        out.indices.extend(list);
        out.batches.push((material, start..out.indices.len() as u32));
    }
    out
}

/// Applies the resting pose and the placement to a vertex.
fn place(v: &Vertex, palette: &[Mat4], transform: &Mat4) -> Vertex {
    let mut m = Mat4::ZERO;
    for k in 0..4 {
        if v.weights[k] > 0.0 {
            m += palette.get(v.joints[k] as usize).copied().unwrap_or(Mat4::IDENTITY) * v.weights[k];
        }
    }
    let m = *transform * m;
    Vertex {
        pos: m.transform_point3(v.pos.into()).to_array(),
        normal: (Mat3::from_mat4(m) * Vec3::from(v.normal)).normalize_or(Vec3::Y).to_array(),
        joints: [0; 4],
        weights: [1.0, 0.0, 0.0, 0.0],
        ..*v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad(texture: u8) -> Model {
        let v = |x: f32, z: f32| Vertex { pos: [x, 0.0, z], ..Default::default() };
        Model {
            name: String::new(),
            vertices: vec![v(0.0, 0.0), v(1.0, 0.0), v(0.0, 1.0)],
            indices: vec![0, 1, 2],
            meshes: vec![Mesh { name: String::new(), material: 0, indices: 0..3 }],
            materials: vec![Material { texture: Some(0), ..Default::default() }],
            textures: vec![Texture { width: 1, height: 1, rgba: vec![texture; 4], ..Default::default() }],
            joint_names: Vec::new(),
            rest: vec![Joint::default()],
            rig: Rig::Tree(TreeRig { parents: vec![None], scale_compensate: vec![false], skin: vec![(0, Mat4::IDENTITY)] }),
        }
    }

    #[test]
    fn equal_materials_share_a_batch() {
        let piece = |t, x: f32, layer| Piece {
            backdrop: Vec::new(),
            model: quad(t),
            motions: Vec::new(),
            transform: Mat4::from_translation(Vec3::X * x),
            layer,
        };
        let mut b = Builder::default();
        b.cell(vec![piece(1, 0.0, Layer::Ground), piece(1, 10.0, Layer::Ground), piece(1, 20.0, Layer::Objects)]);
        b.cell(vec![piece(2, 30.0, Layer::Ground)]);
        let w = b.finish();
        assert_eq!((w.textures.len(), w.materials.len(), w.objects), (2, 2, 1));
        let batches: Vec<_> = w.cells[0].batches.iter().map(|b| (b.layer, b.indices.clone())).collect();
        assert_eq!(batches, [(Layer::Ground, 0..6), (Layer::Objects, 6..9)]);
        assert_eq!(w.bounds(), (Vec3::ZERO, Vec3::new(31.0, 0.0, 1.0)));
    }

    #[test]
    fn towns_come_before_routes() {
        let place = |n: &str| Place { name: n.into(), position: Vec3::ZERO, radius: 1.0 };
        let mut list = ["Route 10", "Orion City", "Route 9", "Avenitia"].map(place);
        Place::sort(&mut list);
        assert_eq!(list.map(|p| p.name), ["Avenitia", "Orion City", "Route 9", "Route 10"]);
    }

    #[test]
    fn terrain_heights_are_interpolated() {
        let tile = Tile {
            corner: Vec2::new(100.0, 0.0), samples: 2, heights: vec![0, 65535, 0, 65535], blend_size: 0, blend: Vec::new(),
        };
        let t = Terrain { size: 10.0, height: 50.0, tiles: vec![tile], ..Default::default() };
        assert_eq!([t.at(105.0, 3.0), t.at(100.0, 9.0), t.at(50.0, 3.0)], [Some(25.0), Some(0.0), None]);
    }

    #[test]
    fn props_keep_their_levels() {
        let mut b = Builder::default();
        let spots = vec![Mat4::IDENTITY, Mat4::from_translation(Vec3::X * 5.0)];
        b.prop(vec![quad(1), quad(1)], spots, Layer::Objects);
        let w = b.finish();
        assert_eq!((w.props[0].levels.len(), w.objects, w.textures.len()), (2, 2, 1));
        assert_eq!(w.bounds().1.x, 5.5 + w.props[0].radius);
    }

    #[test]
    fn motions_repeat() {
        let look = |x: f32| (UvTransform { x: [1.0, 0.0, x], ..Default::default() }, None);
        let m = Motion { material: 0, fps: 2.0, frames: vec![look(0.0), look(0.5)] };
        assert_eq!([m.at(0.0), m.at(0.6), m.at(1.1)], [look(0.0), look(0.5), look(0.0)]);
    }
}
