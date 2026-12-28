//! Joins maps that were never meant to be seen together.
//!
//! Each map continues as plain scenery far beyond its walkable part and covers
//! its neighbors there. Three steps make one landscape of them: a [`Sheet`]
//! stretches a map a little so that its exits meet those of the neighbors,
//! [`Owners`] give every spot to exactly one map, and [`Owners::trim`] cuts
//! away what a map has on foreign ground.

use crate::scene::*;
use crate::world::Piece;
use glam::{Vec2, Vec3};
use std::collections::HashMap;

/// Position of a map, stretched like a rubber sheet between its pins.
#[derive(Clone, Debug, Default)]
pub struct Sheet {
    pub origin: Vec3,
    /// Point on the map and its displacement
    pub pins: Vec<(Vec3, Vec3)>,
}

impl Sheet {
    fn shift(&self, p: Vec3) -> Vec3 {
        // Close to a pin the map moves as a whole, so that gates stay straight.
        const CORE: f32 = 60.0;
        let (mut sum, mut total) = (Vec3::ZERO, 0.0);
        for (at, d) in &self.pins {
            let w = 1.0 / ((p.x - at.x).powi(2) + (p.z - at.z).powi(2) + CORE * CORE);
            sum += *d * w;
            total += w;
        }
        if total > 0.0 { sum / total } else { Vec3::ZERO }
    }

    /// From the map to the world.
    pub fn place(&self, p: Vec3) -> Vec3 {
        self.origin + p + self.shift(p)
    }

    /// From the world to the map; the height is not used.
    pub fn locate(&self, w: Vec3) -> Vec3 {
        let mut p = w - self.origin;
        for _ in 0..5 {
            p = w - self.origin - self.shift(p);
        }
        p
    }
}

/// Walkable part of a map, in tiles.
#[derive(Clone)]
pub struct Ground {
    pub width: usize,
    /// Steps to the next walkable tile, `NONE` outside of the map
    reach: Vec<u8>,
}

const NONE: u8 = u8::MAX;

impl Ground {
    /// `tiles` tells for each tile whether it can be walked on, or `None`
    /// where the map has no ground.
    pub fn new(width: usize, tiles: &[Option<bool>]) -> Self {
        let width = width.max(1);
        let mut reach: Vec<u8> = tiles.iter().map(|t| if *t == Some(true) { 0 } else { NONE - 1 }).collect();
        let height = tiles.len() / width;
        // Two sweeps of a distance transform with steps in eight directions
        let relax = |reach: &mut Vec<u8>, x: usize, y: usize, back: bool| {
            let i = y * width + x;
            let steps = [(-1, 0), (-1, -1), (0, -1), (1, -1)];
            for (dx, dy) in steps.map(|(a, b)| if back { (-a, -b) } else { (a, b) }) {
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                if (0..width as i32).contains(&nx) && (0..height as i32).contains(&ny) {
                    let n = reach[ny as usize * width + nx as usize].saturating_add(1).min(NONE - 1);
                    reach[i] = reach[i].min(n);
                }
            }
        };
        for y in 0..height {
            for x in 0..width {
                relax(&mut reach, x, y, false);
            }
        }
        for y in (0..height).rev() {
            for x in (0..width).rev() {
                relax(&mut reach, x, y, true);
            }
        }
        reach.iter_mut().zip(tiles).filter(|(_, t)| t.is_none()).for_each(|(r, _)| *r = NONE);
        Self { width, reach }
    }

    pub fn height(&self) -> usize {
        self.reach.len() / self.width
    }

    fn at(&self, x: i32, y: i32) -> Option<u8> {
        if x < 0 || y < 0 || x as usize >= self.width {
            return None;
        }
        self.reach.get(y as usize * self.width + x as usize).copied().filter(|r| *r != NONE)
    }

    pub fn walkable(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        let spot = |i: usize| ((i % self.width) as i32, (i / self.width) as i32);
        self.reach.iter().enumerate().filter(|(_, r)| **r == 0).map(move |(i, _)| spot(i))
    }

    /// First and last walkable column and row.
    pub fn bounds(&self) -> Option<[i32; 4]> {
        self.walkable().map(|(x, y)| [x, y, x, y]).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])
    }

    /// Tiles that could be walked on in both maps if the other one lay at an
    /// offset of (`dx`, `dy`) tiles.
    pub fn conflicts(&self, other: &Ground, dx: i32, dy: i32) -> usize {
        let mut n = 0;
        for y in dy.max(0)..(self.height() as i32).min(dy + other.height() as i32) {
            for x in dx.max(0)..(self.width as i32).min(dx + other.width as i32) {
                n += usize::from(self.at(x, y).is_some_and(|r| r <= 1) && other.at(x - dx, y - dy) == Some(0));
            }
        }
        n
    }
}

/// A map in the common landscape.
pub struct Claim<'a> {
    pub id: u16,
    pub sheet: &'a Sheet,
    pub ground: &'a Ground,
    /// Lead over other maps in tiles
    pub lead: i32,
    /// Nothing farther than this from walkable ground is used, not even
    /// where no other map is.
    pub limit: Option<u8>,
}

/// Which map each spot belongs to.
pub struct Owners {
    tile: f32,
    first: (i32, i32),
    width: usize,
    who: Vec<u16>,
    /// Maps that may only use their own ground
    limited: Vec<u16>,
}

const NOBODY: u16 = u16::MAX;

enum Share {
    All,
    Part,
    Nothing,
}

impl Owners {
    /// Every spot goes to the map with walkable ground closest to it.
    pub fn new(claims: &[Claim], tile: f32) -> Self {
        use rayon::prelude::*;
        let corners = claims.iter().flat_map(|c| {
            let (w, h) = (c.ground.width as f32 * tile, c.ground.height() as f32 * tile);
            // The edges bend, so look at a few points on each.
            (0..=8).flat_map(move |i| {
                let t = i as f32 / 8.0;
                [(w * t, 0.0), (w * t, h), (0.0, h * t), (w, h * t)].map(|(x, z)| c.sheet.place(Vec3::new(x, 0.0, z)))
            })
        });
        let limited = claims.iter().filter(|c| c.limit.is_some()).map(|c| c.id).collect();
        let (lo, hi) = corners.fold((Vec3::MAX, Vec3::MIN), |a, p| (a.0.min(p), a.1.max(p)));
        if lo.x > hi.x {
            return Self { tile, first: (0, 0), width: 1, who: Vec::new(), limited };
        }
        let first = ((lo.x / tile).floor() as i32, (lo.z / tile).floor() as i32);
        let width = ((hi.x / tile).ceil() as i32 - first.0).max(1) as usize;
        let height = ((hi.z / tile).ceil() as i32 - first.1).max(1) as usize;
        let who = (0..width * height)
            .into_par_iter()
            .map(|i| {
                let x = (first.0 + (i % width) as i32) as f32 + 0.5;
                let z = (first.1 + (i / width) as i32) as f32 + 0.5;
                let spot = Vec3::new(x, 0.0, z) * tile;
                let bids = claims.iter().filter_map(|c| {
                    let p = c.sheet.locate(spot) / tile;
                    let r = c.ground.at(p.x.floor() as i32, p.z.floor() as i32).filter(|r| c.limit.is_none_or(|l| *r <= l))?;
                    Some((r as i32 - c.lead, c.id))
                });
                bids.min().map_or(NOBODY, |b| b.1)
            })
            .collect();
        Self { tile, first, width, who, limited }
    }

    fn at(&self, x: i32, z: i32) -> u16 {
        let (x, z) = (x - self.first.0, z - self.first.1);
        if x < 0 || z < 0 || x as usize >= self.width {
            return NOBODY;
        }
        self.who.get(z as usize * self.width + x as usize).copied().unwrap_or(NOBODY)
    }

    fn tile_of(&self, p: Vec3) -> (i32, i32) {
        ((p.x / self.tile).floor() as i32, (p.z / self.tile).floor() as i32)
    }

    /// Whether a map is the one to be seen at a position in the world
    pub fn shows(&self, p: Vec3, id: u16) -> bool {
        let (x, z) = self.tile_of(p);
        self.at(x, z) == id
    }

    fn free(&self, x: i32, z: i32, id: u16) -> bool {
        let who = self.at(x, z);
        who == id || (who == NOBODY && !self.limited.contains(&id))
    }

    fn share(&self, a: (i32, i32), b: (i32, i32), id: u16) -> Share {
        let (mut yes, mut no) = (false, false);
        for z in a.1..=b.1 {
            for x in a.0..=b.0 {
                if self.free(x, z, id) { yes = true } else { no = true }
                if yes && no {
                    return Share::Part;
                }
            }
        }
        if no { Share::Nothing } else { Share::All }
    }

    /// Removes everything of a piece on ground of other maps. The piece has to
    /// be at its place in the world already.
    pub fn trim(&self, p: &mut Piece, id: u16) {
        let mut vertices = Vec::with_capacity(p.model.vertices.len());
        let mut indices = Vec::with_capacity(p.model.indices.len());
        let old = &p.model;
        let mut meshes = old.meshes.clone();
        for m in &mut meshes {
            let list = &old.indices[m.indices.start as usize..m.indices.end as usize];
            let start = indices.len() as u32;
            let mut add = |polygon: &[Vertex]| {
                let first = vertices.len() as u32;
                vertices.extend_from_slice(polygon);
                (2..polygon.len() as u32).for_each(|k| indices.extend([first, first + k - 1, first + k]));
            };
            let scenery = p.backdrop.contains(&m.material);
            for (part, whole) in parts(&old.vertices, list) {
                let keep = whole.map(|middle| {
                    let (x, z) = self.tile_of(middle);
                    self.free(x, z, id)
                });
                for t in part {
                    let t = t.map(|i| old.vertices[i as usize]);
                    match keep {
                        _ if scenery => add(&t),
                        Some(true) => add(&t),
                        Some(false) => {}
                        None => self.cut(t.to_vec(), id, &mut add),
                    }
                }
            }
            m.indices = start..indices.len() as u32;
        }
        (p.model.vertices, p.model.indices, p.model.meshes) = (vertices, indices, meshes);
    }

    /// Splits a polygon along tile edges until each part has one owner.
    fn cut(&self, polygon: Vec<Vertex>, id: u16, add: &mut impl FnMut(&[Vertex])) {
        if polygon.len() < 3 {
            return;
        }
        let points = polygon.iter().map(|v| Vec3::from(v.pos));
        let (lo, hi) = points.fold((Vec3::MAX, Vec3::MIN), |a, p| (a.0.min(p), a.1.max(p)));
        if !(lo.is_finite() && hi.is_finite()) {
            return;
        }
        // Points exactly on an edge belong to the tile the polygon covers.
        let inset = Vec3::splat(self.tile * 1e-3).min((hi - lo) * 0.5);
        let (a, b) = (self.tile_of(lo + inset), self.tile_of(hi - inset));
        match self.share(a, b, id) {
            Share::All => add(&polygon),
            Share::Nothing => {}
            Share::Part if a == b => {}
            Share::Part => {
                let axis = if b.0 - a.0 >= b.1 - a.1 { 0 } else { 2 };
                let (from, to) = if axis == 0 { (a.0, b.0) } else { (a.1, b.1) };
                let line = (from + (to - from + 1) / 2) as f32 * self.tile;
                for side in [-1.0, 1.0] {
                    self.cut(half(&polygon, axis, line, side), id, add);
                }
            }
        }
    }
}

/// Part of a polygon on one side of a line across the ground.
fn half(polygon: &[Vertex], axis: usize, line: f32, side: f32) -> Vec<Vertex> {
    let depth = |v: &Vertex| (v.pos[axis] - line) * side;
    let mut out = Vec::with_capacity(polygon.len() + 1);
    for (i, a) in polygon.iter().enumerate() {
        let b = &polygon[(i + 1) % polygon.len()];
        let (da, db) = (depth(a), depth(b));
        if da >= 0.0 {
            out.push(*a);
        }
        if (da > 0.0 && db < 0.0) || (da < 0.0 && db > 0.0) {
            let t = da / (da - db);
            let mix = |x: f32, y: f32| x + (y - x) * t;
            out.push(Vertex {
                pos: std::array::from_fn(|k| if k == axis { line } else { mix(a.pos[k], b.pos[k]) }),
                normal: std::array::from_fn(|k| mix(a.normal[k], b.normal[k])),
                uv: std::array::from_fn(|k| mix(a.uv[k], b.uv[k])),
                color: std::array::from_fn(|k| mix(a.color[k], b.color[k])),
                ..*a
            });
        }
    }
    out
}

type Part = (Vec<[u32; 3]>, Option<Vec3>);

/// Connected parts of a mesh. Small upright ones, such as trees and houses,
/// come with their middle because they must not be cut in half.
fn parts(vertices: &[Vertex], list: &[u32]) -> Vec<Part> {
    const SMALL: f32 = 200.0;
    const FLAT: f32 = 6.0;
    let mut group: Vec<usize> = Vec::new();
    fn root(group: &mut [usize], mut i: usize) -> usize {
        while group[i] != i {
            group[i] = group[group[i]];
            i = group[i];
        }
        i
    }
    let mut known: HashMap<[i32; 3], usize> = HashMap::new();
    let mut spot = |i: u32| {
        let key = vertices[i as usize].pos.map(|v| (v * 8.0).round() as i32);
        *known.entry(key).or_insert_with(|| {
            group.push(group.len());
            group.len() - 1
        })
    };
    let corners: Vec<[usize; 3]> = list.as_chunks::<3>().0.iter().map(|t| t.map(&mut spot)).collect();
    for [a, b, c] in &corners {
        for (x, y) in [(*a, *b), (*b, *c)] {
            let (x, y) = (root(&mut group, x), root(&mut group, y));
            group[x] = y;
        }
    }
    let mut order: HashMap<usize, usize> = HashMap::new();
    let mut out: Vec<(Vec<[u32; 3]>, Vec3, Vec3)> = Vec::new();
    for (t, c) in list.as_chunks::<3>().0.iter().zip(&corners) {
        let k = *order.entry(root(&mut group, c[0])).or_insert_with(|| {
            out.push((Vec::new(), Vec3::MAX, Vec3::MIN));
            out.len() - 1
        });
        let g = &mut out[k];
        g.0.push(*t);
        for i in t {
            let p = Vec3::from(vertices[*i as usize].pos);
            (g.1, g.2) = (g.1.min(p), g.2.max(p));
        }
    }
    let upright = |lo: Vec3, hi: Vec3| Vec2::new(hi.x - lo.x, hi.z - lo.z).max_element() < SMALL && hi.y - lo.y > FLAT;
    out.into_iter().map(|(t, lo, hi)| (t, upright(lo, hi).then_some((lo + hi) * 0.5))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::Layer;
    use glam::Mat4;

    #[test]
    fn sheets_meet_their_pins() {
        let s = Sheet {
            origin: Vec3::X * 1000.0,
            pins: vec![(Vec3::ZERO, Vec3::X * 90.0), (Vec3::X * 2000.0, Vec3::X * -90.0)],
        };
        assert!((s.place(Vec3::ZERO).x - 1090.0).abs() < 1.0);
        assert!((s.place(Vec3::X * 1000.0).x - 2000.0).abs() < 1.0);
        let p = Vec3::new(700.0, 0.0, 300.0);
        assert!(s.locate(s.place(p)).distance(p) < 1.0);
    }

    /// Two maps of 10 × 1 tiles, walkable at the outer ends, half on top of
    /// each other.
    fn owners() -> Owners {
        let ground = |at: usize| Ground::new(10, &(0..10).map(|x| Some(x == at)).collect::<Vec<_>>());
        let (left, right) = (ground(0), ground(9));
        let sheets = [Sheet::default(), Sheet { origin: Vec3::X * 50.0, pins: Vec::new() }];
        let claim = |id: u16, ground| Claim { id, sheet: &sheets[id as usize], ground, lead: 0, limit: None };
        Owners::new(&[claim(0, &left), claim(1, &right)], 10.0)
    }

    #[test]
    fn padding_is_shared_in_the_middle() {
        let o = owners();
        let who: Vec<u16> = (0..15).map(|x| o.at(x, 0)).collect();
        assert_eq!(who, [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1]);
    }

    fn piece(points: [[f32; 3]; 3]) -> Piece {
        let vertices = points.map(|pos| Vertex { pos, ..Default::default() }).to_vec();
        Piece {
            backdrop: Vec::new(),
            model: Model {
                name: String::new(),
                vertices,
                indices: vec![0, 1, 2],
                meshes: vec![Mesh { name: String::new(), material: 0, indices: 0..3 }],
                materials: vec![Material::default()],
                textures: Vec::new(),
                joint_names: Vec::new(),
                rest: Vec::new(),
                rig: Rig::Tree(TreeRig::default()),
            },
            motions: Vec::new(),
            transform: Mat4::IDENTITY,
            layer: Layer::Ground,
        }
    }

    #[test]
    fn ground_is_cut_and_trees_stay_whole() {
        let o = owners();
        let area = |p: &Piece| -> f32 {
            let v = |i: u32| Vec3::from(p.model.vertices[i as usize].pos);
            p.model.indices.as_chunks::<3>().0.iter().map(|t| (v(t[1]) - v(t[0])).cross(v(t[2]) - v(t[0])).length() / 2.0).sum()
        };
        // Flat, over the border at x = 80: both maps together keep all of it.
        let flat = [[10.0, 0.0, 1.0], [140.0, 0.0, 1.0], [140.0, 0.0, 9.0]];
        let (mut a, mut b) = (piece(flat), piece(flat));
        let whole = area(&a);
        o.trim(&mut a, 0);
        o.trim(&mut b, 1);
        assert!(area(&a) > 1.0 && area(&b) > 1.0 && (area(&a) + area(&b) - whole).abs() < 0.01);
        assert!(a.model.vertices.iter().all(|v| v.pos[0] <= 80.001));
        // A tree next to the border leans over it.
        let tree = [[70.0, 0.0, 5.0], [84.0, 0.0, 5.0], [75.0, 40.0, 5.0]];
        let (mut a, mut b) = (piece(tree), piece(tree));
        o.trim(&mut a, 0);
        o.trim(&mut b, 1);
        assert_eq!((a.model.indices.len(), b.model.indices.len()), (3, 0));
    }

    #[test]
    fn conflicts_count_shared_paths() {
        let g = Ground::new(4, &[Some(true), Some(true), Some(false), Some(false)]);
        assert_eq!([g.conflicts(&g, 0, 0), g.conflicts(&g, 3, 0), g.conflicts(&g, 0, 1)], [2, 0, 0]);
    }
}
