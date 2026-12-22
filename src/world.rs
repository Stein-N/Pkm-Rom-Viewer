//! Large static scenes made of many placed models, independent of the game.
//!
//! All geometry is moved to its final position and grouped by material, so a
//! whole region draws with a few batches per cell.

use crate::scene::*;
use glam::{Mat3, Mat4, Vec2, Vec3};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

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

#[derive(Default)]
pub struct Cell {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub batches: Vec<Batch>,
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

#[derive(Default)]
pub struct World {
    pub name: String,
    pub textures: Vec<Texture>,
    pub materials: Vec<Material>,
    pub motions: Vec<Motion>,
    pub cells: Vec<Cell>,
    pub places: Vec<Place>,
    /// Alternative looks such as seasons
    pub variants: Vec<String>,
    /// Placed objects
    pub objects: usize,
}

impl World {
    pub fn bounds(&self) -> (Vec3, Vec3) {
        let all = self.cells.iter().filter_map(|c| c.bounds);
        all.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))).unwrap_or((Vec3::NEG_ONE, Vec3::ONE))
    }

    pub fn has_backdrop(&self) -> bool {
        self.cells.iter().any(|c| c.batches.iter().any(|b| b.layer == Layer::Backdrop))
    }

    pub fn triangles(&self) -> usize {
        self.cells.iter().map(|c| c.indices.len() / 3).sum()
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

/// Ground covered by some pieces, as a set of small squares.
#[derive(Default)]
pub struct Footprint {
    size: f32,
    /// Lowest ground per square
    tiles: HashMap<(i32, i32), f32>,
}

impl Footprint {
    pub fn new(size: f32) -> Self {
        Self { size, tiles: HashMap::new() }
    }

    fn tile(&self, x: f32, z: f32) -> (i32, i32) {
        ((x / self.size).floor() as i32, (z / self.size).floor() as i32)
    }

    /// Marks every square whose middle lies below or above a triangle.
    pub fn add(&mut self, p: &Piece) {
        for (m, t) in p.triangles() {
            if p.backdrop.contains(&m) {
                continue;
            }
            let [a, b, c] = t.map(|v| Vec2::new(v.x, v.z));
            let area = (b - a).perp_dot(c - a);
            if area.abs() < 1e-3 {
                continue;
            }
            let (lo, hi) = (a.min(b).min(c), a.max(b).max(c));
            let (first, last) = (self.tile(lo.x, lo.y), self.tile(hi.x, hi.y));
            for x in first.0..=last.0 {
                for z in first.1..=last.1 {
                    let p = (Vec2::new(x as f32, z as f32) + 0.5) * self.size;
                    let inside = [(a, b), (b, c), (c, a)].iter().all(|(u, v)| (*v - *u).perp_dot(p - *u) * area >= 0.0);
                    if inside {
                        let y = t[0].y.min(t[1].y).min(t[2].y);
                        self.tiles.entry((x, z)).and_modify(|h| *h = h.min(y)).or_insert(y);
                    }
                }
            }
        }
    }

    /// Removes what rises more than `height` over covered ground, like trees.
    /// Flat ground stays, so that no gaps open.
    pub fn cut(&self, p: &mut Piece, height: f32) {
        let gone: Vec<bool> = p
            .triangles()
            .map(|(_, t)| {
                let middle = (t[0] + t[1] + t[2]) / 3.0;
                let ground = self.tiles.get(&self.tile(middle.x, middle.z));
                let (lo, hi) = (t[0].y.min(t[1].y).min(t[2].y), t[0].y.max(t[1].y).max(t[2].y));
                // Terraces are flat as well, but a little higher.
                let flat = hi - lo < 1.0;
                ground.is_some_and(|g| hi > g + if flat { 10.0 * height } else { height })
            })
            .collect();
        let mut gone = gone.into_iter();
        let mut indices = Vec::with_capacity(p.model.indices.len());
        for m in &mut p.model.meshes {
            let start = indices.len() as u32;
            let range = m.indices.start as usize..m.indices.end as usize;
            for t in p.model.indices[range].chunks_exact(3) {
                if !gone.next().unwrap_or(false) {
                    indices.extend(t);
                }
            }
            m.indices = start..indices.len() as u32;
        }
        p.model.indices = indices;
    }
}

impl Piece {
    /// Material and corners of every triangle at its place in the world.
    fn triangles(&self) -> impl Iterator<Item = (usize, [Vec3; 3])> + '_ {
        let palette = self.model.resolve(&self.model.rest_pose()).palette;
        let at: Vec<Vec3> =
            self.model.vertices.iter().map(|v| Vec3::from(place(v, &palette, &self.transform).pos)).collect();
        self.model.meshes.iter().flat_map(move |m| {
            let list = &self.model.indices[m.indices.start as usize..m.indices.end as usize];
            let corners: Vec<[Vec3; 3]> = list.chunks_exact(3).map(|t| [0, 1, 2].map(|k| at[t[k] as usize])).collect();
            corners.into_iter().map(move |c| (m.material, c))
        })
    }
}

/// Collects pieces and merges equal textures and materials.
#[derive(Default)]
pub struct Builder {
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
    fn covered_ground_is_cut_out() {
        let piece = |x: f32| Piece {
            backdrop: Vec::new(),
            model: quad(1),
            motions: Vec::new(),
            transform: Mat4::from_scale_rotation_translation(Vec3::splat(10.0), Default::default(), Vec3::X * x),
            layer: Layer::Ground,
        };
        let mut town = Footprint::new(1.0);
        town.add(&piece(0.0));
        let left = |x: f32, y: f32, tilt: f32| {
            let mut p = piece(x);
            p.transform = Mat4::from_translation(Vec3::Y * y) * Mat4::from_rotation_z(tilt) * p.transform;
            town.cut(&mut p, 3.0);
            p.model.meshes[0].indices.len()
        };
        // A tree in town, its ground, a terrace and a tree elsewhere
        let shape = [left(0.5, 9.0, 0.5), left(0.5, 0.0, 0.0), left(0.5, 9.0, 0.0), left(20.0, 9.0, 0.5)];
        assert_eq!(shape, [0, 3, 3, 3]);
    }

    #[test]
    fn towns_come_before_routes() {
        let place = |n: &str| Place { name: n.into(), position: Vec3::ZERO, radius: 1.0 };
        let mut list = ["Route 10", "Orion City", "Route 9", "Avenitia"].map(place);
        Place::sort(&mut list);
        assert_eq!(list.map(|p| p.name), ["Avenitia", "Orion City", "Route 9", "Route 10"]);
    }

    #[test]
    fn motions_repeat() {
        let look = |x: f32| (UvTransform { x: [1.0, 0.0, x], ..Default::default() }, None);
        let m = Motion { material: 0, fps: 2.0, frames: vec![look(0.0), look(0.5)] };
        assert_eq!([m.at(0.0), m.at(0.6), m.at(1.1)], [look(0.0), look(0.5), look(0.0)]);
    }
}
