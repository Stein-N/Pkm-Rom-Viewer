//! Maps as worlds: the outside put together from its areas, and single rooms.

use super::files::{At, Files, Library};
use super::model;
use crate::scene::{Alpha, Cull};
use crate::world::{Builder, FieldGrid, Layer, Piece, World};
use anyhow::{Result, bail};
use glam::{Mat4, Vec3};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// A bundle of a world and the names of the places in it that belong to others
pub struct Part {
    pub bundle: String,
    pub others: HashSet<String>,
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
        let others = owner.iter().filter(|(_, o)| !o.eq_ignore_ascii_case(b)).map(|(n, _)| n.clone()).collect();
        Part { bundle: b.clone(), others }
    }).collect()
}

/// `root` finds the object that a bundle is there for. Rooms are in one piece,
/// the outside has thousands of equal trees and stones.
pub fn load(library: &Library, name: &str, parts: &[Part], matrix: usize, is_room: bool, root: &dyn Fn(&Files, usize) -> Result<At>) -> Result<World> {
    let mut b = Builder::default();
    for part in parts {
        let mut files = Files::new(library);
        let file = files.open(&part.bundle)?;
        let top = root(&files, file)?;
        if is_room {
            let model = model::load(&mut files, top, name, 0, &[])?.model;
            let transform = Mat4::from_translation(model::corner(&mut files, top));
            b.cell(vec![Piece { backdrop: Vec::new(), model, motions: Vec::new(), transform, layer: Layer::Ground }]);
            continue;
        }
        let (model, shapes) = model::load_map(&mut files, top, name, &|n| part.others.contains(&n.to_uppercase()))?;
        let list = shapes.into_iter().map(|s| {
            let layer = if s.spots.len() == 1 { Layer::Ground } else { Layer::Objects };
            (s.name, s.meshes, s.spots, layer)
        }).collect();
        b.parts(model, list);
    }
    let mut world = b.finish();
    if is_room {
        // One looks at them from above, through the ceiling.
        world.materials.iter_mut().filter(|m| m.cull == Cull::None).for_each(|m| m.cull = Cull::Back);
    }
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
    fn the_ground_has_a_height_at_each_field() {
        let mut g = Ground { corner: [0, 0], size: [4, 4], heights: vec![f32::MAX; 16] };
        g.add([Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 3.0), Vec3::new(3.0, 1.5, 0.0)]);
        g.add([Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 5.0, 0.0), Vec3::new(1.0, 0.0, 3.0)]);
        assert_eq!((g.at(0.5, 1.0), g.at(1.2, 0.1), g.at(3.0, 3.0), g.at(9.0, 0.0)), (Some(0.25), Some(0.75), None, None));
    }
}
