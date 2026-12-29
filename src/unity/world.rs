//! Maps as worlds: the outside put together from its areas, and single rooms.

use super::files::{At, Files, Library};
use super::model;
use crate::scene::{Alpha, Cull, Model};
use crate::world::{Builder, FieldGrid, Layer, Piece, World};
use anyhow::{Result, bail};
use glam::{Mat4, Vec3};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

/// A bundle of a world and the names of the places in it that belong to others
pub struct Part {
    pub bundle: String,
    pub others: HashSet<String>,
    /// Names of the places it is there for
    pub own: HashSet<String>,
}

/// "R205a" and "R205b" are halves of a route that other areas have as a whole.
pub fn plain(name: &str) -> String {
    name.trim_end_matches(['a', 'b', 'A', 'B']).to_uppercase()
}

/// Which area shows a place that several of them contain: `zones` are the names
/// of zones with their bundles.
pub fn parts(bundles: &[String], zones: &[(String, String)]) -> Vec<Part> {
    let mut owner: HashMap<String, &str> = HashMap::new();
    for (zone, bundle) in zones {
        owner.entry(zone.to_uppercase()).or_insert(bundle);
        owner.entry(plain(zone)).or_insert(bundle);
    }
    bundles.iter().map(|b| {
        let (own, others) = owner.iter().partition::<Vec<_>, _>(|(_, o)| o.eq_ignore_ascii_case(b));
        let names = |l: Vec<(&String, &&str)>| l.into_iter().map(|(n, _)| n.clone()).collect();
        Part { bundle: b.clone(), others: names(others), own: names(own) }
    }).collect()
}

enum Loaded {
    Room(Model, Mat4),
    /// Name, meshes, places and layer of its parts
    Area(Model, Vec<(String, Range<usize>, Vec<Mat4>, Layer)>),
}

/// `root` finds the object that a bundle is there for. Rooms are in one piece,
/// the outside has thousands of equal trees and stones.
pub fn load(library: &Library, name: &str, parts: &[Part], matrix: usize, is_room: bool, root: &(dyn Fn(&Files, usize) -> Result<At> + Sync)) -> Result<World> {
    let mut b = Builder::default();
    // Each area is large, so only a few of them at the same time
    for some in parts.chunks(4) {
        let read = |part: &Part| -> Result<Loaded> {
            let mut files = Files::new(library);
            let file = files.open(&part.bundle)?;
            let top = root(&files, file)?;
            if is_room {
                let model = model::load(&mut files, top, name, 0, &[])?.model;
                return Ok(Loaded::Room(model, Mat4::from_translation(model::corner(&mut files, top))));
            }
            let (model, shapes) = model::load_map(&mut files, top, name, &|n| part.others.contains(&n.to_uppercase()), &|n| part.own.contains(&n.to_uppercase()))?;
            let list = shapes.into_iter().map(|s| {
                let layer = if s.spots.len() == 1 { Layer::Ground } else { Layer::Objects };
                (s.name, s.meshes, s.spots, layer)
            });
            Ok(Loaded::Area(model, list.collect()))
        };
        for loaded in some.par_iter().map(read).collect::<Result<Vec<_>>>()? {
            match loaded {
                Loaded::Room(model, transform) => b.cell(vec![Piece { backdrop: Vec::new(), model, motions: Vec::new(), transform, layer: Layer::Ground }]),
                Loaded::Area(model, list) => b.parts(model, list),
            }
        }
    }
    let mut world = b.finish();
    if is_room {
        // One looks at them from above, through the ceiling.
        world.materials.iter_mut().filter(|m| m.cull == Cull::None).for_each(|m| m.cull = Cull::Back);
    }
    spread(&mut world);
    order(&mut world);
    if world.props.is_empty() && world.cells.is_empty() {
        bail!("Zu diesem Ort gibt es keine Modelle.");
    }
    world.name = name.to_owned();
    world.matrix = Some(matrix);
    let ground = Arc::new(Ground::new(&world));
    // The data do not say how high the fields are.
    let place = move |p: Vec3| if p.y == 0.0 { Vec3::new(p.x, ground.at(p.x, p.z).unwrap_or(0.0), p.z) } else { p };
    world.grids = vec![FieldGrid { matrix, unit: 1.0, place: Arc::new(place), shown: Arc::new(|_| true) }];
    Ok(world)
}

/// Rugs and shadows are exactly as high as the floor, which the game draws
/// first. Without that order they need a little distance.
fn spread(world: &mut World) {
    const RUG: f32 = 0.006;
    const SHADOW: f32 = 0.003;
    let height = |m: usize| match world.materials.get(m) {
        // Second layers have the triangles of the first ones.
        Some(m) if m.texture.is_none() || m.name.ends_with("_layer") => 0.0,
        Some(m) if m.alpha == Alpha::Mask => RUG,
        Some(m) if m.alpha == Alpha::Blend => SHADOW,
        _ => 0.0,
    };
    for c in &mut world.cells {
        let mut lifts: Vec<Option<f32>> = vec![None; c.vertices.len()];
        for b in &c.batches {
            let h = height(b.material);
            for t in c.indices[b.indices.start as usize..b.indices.end as usize].as_chunks::<3>().0 {
                let flat = t.iter().all(|i| c.vertices[*i as usize].normal[1] > 0.999);
                // What belongs to something else, too, stays where it is.
                let h = if flat { h } else { 0.0 };
                t.iter().for_each(|i| lifts[*i as usize] = Some(lifts[*i as usize].map_or(h, |l| l.min(h))));
            }
        }
        c.vertices.iter_mut().zip(lifts).for_each(|(v, l)| v.pos[1] += l.unwrap_or(0.0));
    }
    for p in &mut world.props {
        let Some(l) = p.levels.first() else { continue };
        let first = l.vertices.first().map_or(0.0, |v| v.pos[1]);
        let flat = l.vertices.iter().all(|v| v.normal[1] > 0.999 && (v.pos[1] - first).abs() < 1e-3);
        let h = l.batches.iter().map(|b| height(b.0)).fold(f32::MAX, f32::min);
        if flat && h > 0.0 && h < f32::MAX {
            p.spots.iter_mut().for_each(|s| *s = Mat4::from_translation(Vec3::Y * h) * *s);
        }
    }
}

/// Second layers of the ground are drawn first, then shadows and at last the
/// water that lies above them.
fn order(world: &mut World) {
    let rank: Vec<u8> = world.materials.iter().map(|m| match m.alpha {
        Alpha::Blend if m.texture.is_none() => 2,
        Alpha::Blend if !m.name.ends_with("_layer") => 1,
        _ => 0,
    }).collect();
    let of = |m: usize| rank.get(m).copied().unwrap_or(0);
    world.cells.iter_mut().for_each(|c| c.batches.sort_by_key(|b| (b.layer, of(b.material))));
    world.props.sort_by_key(|p| p.levels.iter().flat_map(|l| &l.batches).map(|b| of(b.0)).max());
}

/// Height of the lowest surface that one could stand on, for each field
struct Ground {
    corner: [i32; 2],
    size: [usize; 2],
    heights: Vec<f32>,
}

impl Ground {
    fn new(world: &World) -> Self {
        let points = || world.props.iter().filter(|p| p.radius < 2000.0).flat_map(|p| p.spots.iter().map(|s| s.transform_point3(p.middle))).chain(world.cells.iter().filter_map(|c| c.bounds).flat_map(|b| [b.0, b.1]));
        let ends = |f: &dyn Fn(f32, f32) -> f32, start: f32| points().fold([start; 2], |a, m| [f(a[0], m.x), f(a[1], m.z)]);
        let (lo, hi) = (ends(&f32::min, f32::MAX), ends(&f32::max, f32::MIN));
        let corner = lo.map(|v| v.floor().max(-1100.0) as i32 - 40);
        let size: [usize; 2] = std::array::from_fn(|k| (hi[k].ceil().min(1100.0) as i32 + 40 - corner[k]).clamp(1, 2200) as usize);
        let mut out = Self { corner, size, heights: vec![f32::MAX; size[0] * size[1]] };
        let seen = |m: usize| world.materials.get(m).is_some_and(|m| !m.hidden && m.alpha != Alpha::Blend);
        for c in &world.cells {
            for b in c.batches.iter().filter(|b| seen(b.material)) {
                for t in c.indices[b.indices.start as usize..b.indices.end as usize].as_chunks::<3>().0 {
                    out.add(t.map(|i| Vec3::from(c.vertices[i as usize].pos)));
                }
            }
        }
        for p in &world.props {
            let Some(level) = p.levels.first() else { continue };
            for (material, range) in &level.batches {
                if !seen(*material) {
                    continue;
                }
                for t in level.indices[range.start as usize..range.end as usize].as_chunks::<3>().0 {
                    let corners = t.map(|i| Vec3::from(level.vertices[i as usize].pos));
                    p.spots.iter().for_each(|s| out.add(corners.map(|c| s.transform_point3(c))));
                }
            }
        }
        out
    }

    /// Notes the height of a triangle at the middles of the fields it covers.
    fn add(&mut self, [a, b, c]: [Vec3; 3]) {
        let normal = (b - a).cross(c - a);
        // Walls and what is turned over do not count.
        if normal.y.abs() < 0.5 * normal.length() || normal.y == 0.0 {
            return;
        }
        let range = |k: usize| {
            let (lo, hi) = ((a[k].min(b[k]).min(c[k]) - 0.5).ceil() as i32, (a[k].max(b[k]).max(c[k]) - 0.5).floor() as i32);
            lo..=hi
        };
        for z in range(2) {
            for x in range(0) {
                let (dx, dz) = (x as f32 + 0.5, z as f32 + 0.5);
                let side = |p: Vec3, q: Vec3| (q.x - p.x) * (dz - p.z) - (q.z - p.z) * (dx - p.x);
                let s = [side(a, b), side(b, c), side(c, a)];
                if s.iter().any(|v| *v < -1e-4) && s.iter().any(|v| *v > 1e-4) {
                    continue;
                }
                let h = a.y - (normal.x * (dx - a.x) + normal.z * (dz - a.z)) / normal.y;
                if let Some(i) = self.index(x, z) {
                    self.heights[i] = self.heights[i].min(h);
                }
            }
        }
    }

    fn index(&self, x: i32, z: i32) -> Option<usize> {
        let (x, z) = (usize::try_from(x - self.corner[0]).ok()?, usize::try_from(z - self.corner[1]).ok()?);
        (x < self.size[0] && z < self.size[1]).then_some(z * self.size[0] + x)
    }

    fn at(&self, x: f32, z: f32) -> Option<f32> {
        self.index(x.floor() as i32, z.floor() as i32).map(|i| self.heights[i]).filter(|h| *h != f32::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_shown_by_its_area() {
        let zones = [("R205A", "fields/a3"), ("R204A", "fields/a1"), ("R204B", "fields/a3"), ("C01", "fields/a1")].map(|(a, b)| (a.to_owned(), b.to_owned()));
        let p = parts(&["fields/a1".to_owned(), "fields/a3".to_owned()], &zones);
        let others = |i: usize, n: &str| p[i].others.contains(&n.to_uppercase());
        assert_eq!((others(0, "R204"), others(1, "R204"), others(0, "R205a"), others(1, "R205a"), others(1, "C01"), others(1, "Trees")), (false, true, true, false, true, false));
    }

    #[test]
    fn a_rug_lies_on_the_floor() {
        use crate::scene::{Material, Vertex};
        use crate::world::{Batch, Cell};
        let mut w = World { materials: vec![Material::default(), Material { alpha: Alpha::Mask, texture: Some(0), ..Material::default() }], ..World::default() };
        let vertex = |y: f32| Vertex { pos: [0.0, 1.0, 0.0], normal: [0.0, y, 0.0], ..bytemuck::Zeroable::zeroed() };
        let batch = |material, indices| Batch { layer: Layer::Ground, material, indices };
        w.cells.push(Cell { vertices: vec![vertex(1.0); 6], indices: vec![0, 1, 2, 2, 3, 4], batches: vec![batch(0, 0..3), batch(1, 3..6)], ..Cell::default() });
        spread(&mut w);
        let heights: Vec<f32> = w.cells[0].vertices.iter().map(|v| v.pos[1]).collect();
        assert_eq!(heights, [1.0, 1.0, 1.0, 1.006, 1.006, 1.0]);
    }

    #[test]
    fn the_ground_has_a_height_at_each_field() {
        let mut g = Ground { corner: [0, 0], size: [4, 4], heights: vec![f32::MAX; 16] };
        g.add([Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 3.0), Vec3::new(3.0, 1.5, 0.0)]);
        g.add([Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 5.0, 0.0), Vec3::new(1.0, 0.0, 3.0)]);
        assert_eq!((g.at(0.5, 1.0), g.at(1.2, 0.1), g.at(3.0, 3.0), g.at(9.0, 0.0)), (Some(0.25), Some(0.75), None, None));
    }
}
