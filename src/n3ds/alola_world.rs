//! World view of Sun, Moon, Ultra Sun and Ultra Moon: the cells of a world with the
//! pictures of their areas, and the objects that stand on them.

use super::alola::Stock;
use super::data::islands::{self, Islands, cells, entries, place, things, triangles};
use super::gf::{self, Parts};
use super::gfmotion;
use super::rom::{Garc, Rom, package};
use crate::bytes::Bytes;
use crate::cast::readable;
use crate::scene::Model;
use crate::world::{Builder, Collision, Layer, Motion, Piece, Place, World};
use anyhow::{Context, Result};
use glam::{Mat4, Quat, Vec2, Vec3};
use rayon::prelude::*;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Everything is in centimeters in the game and in meters here.
pub const METER: f32 = 0.01;
/// Size of an object in its list
const OBJECT: usize = 56;

pub struct Entry {
    pub world: usize,
    pub group: &'static str,
    pub name: String,
}

pub fn entries_of(islands: &Islands) -> Vec<Entry> {
    islands.used().map(|world| {
        let title = islands.title(world);
        let (group, name) = if islands.worlds[world].areas.len() > 1 { ("Overworld", title) } else { ("Innenräume & Sonderkarten", format!("{world:03} {title}")) };
        Entry { world, group, name: name.trim_end().to_owned() }
    }).collect()
}

fn collect(d: &[u8]) -> Parts<'_> {
    let mut parts = Parts::default();
    gf::collect(d, &mut parts);
    parts
}

/// Everything of one area
struct Area {
    number: usize,
    ground: Vec<u8>,
    objects: Vec<u8>,
    things: Vec<u8>,
    cells: Vec<[Option<usize>; 2]>,
}

/// The area that each square of a world and the sea around it belongs to
struct Owners {
    side: f32,
    corner: Vec2,
    columns: usize,
    areas: Vec<Option<usize>>,
}

impl Owners {
    fn new(w: &islands::World) -> Self {
        /// Squares along the side of a cell, and cells around the world
        const PARTS: usize = 12;
        const AROUND: f32 = 4.0;
        if w.areas.len() < 2 {
            return Self { side: 1.0, corner: Vec2::ZERO, columns: 1, areas: vec![w.areas.first().copied()] };
        }
        let side = w.cell / PARTS as f32;
        let [columns, rows] = w.size.map(|n| (n + 2 * AROUND as usize) * PARTS);
        let corner = Vec2::splat(-AROUND * w.cell);
        let areas = (0..columns * rows).into_par_iter().map(|i| w.area_at(corner + (Vec2::new((i % columns) as f32, (i / columns) as f32) + 0.5) * side)).collect();
        Self { side, corner, columns, areas }
    }

    fn square(&self, p: Vec3) -> usize {
        let q = ((Vec2::new(p.x, p.z) - self.corner) / self.side).max(Vec2::ZERO);
        let (x, y) = ((q.x as usize).min(self.columns - 1), q.y as usize);
        y.min(self.areas.len() / self.columns - 1) * self.columns + x
    }

    /// Squares around a triangle, which is seen from above
    fn around(&self, t: &[Vec2; 3]) -> impl Iterator<Item = usize> {
        let (lo, hi) = (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]));
        let [from, to] = [lo, hi].map(|p| self.square(Vec3::new(p.x, 0.0, p.y)));
        let columns = self.columns;
        (from / columns..=to / columns).flat_map(move |y| (from % columns..=to % columns).map(move |x| y * columns + x))
    }

    /// Keeps of the land of each area what belongs to it, and what no other area has. The
    /// land goes from fine to coarse, so that a piece of the sea does not hide a mountain.
    fn share(&self, land: &mut [(usize, &mut Piece)]) {
        /// Squares around a triangle of the land at most
        const FINE: usize = 60;
        let all: Vec<Vec<[Vec2; 3]>> = land.par_iter().map(|(_, p)| {
            let m = &p.model;
            let triangles = m.meshes.iter().flat_map(|x| m.indices[x.indices.start as usize..x.indices.end as usize].as_chunks::<3>().0);
            triangles.map(|t| t.map(|i| Vec2::new(m.vertices[i as usize].pos[0], m.vertices[i as usize].pos[2]))).collect()
        }).collect();
        let middle = |t: &[Vec2; 3]| (t[0] + t[1] + t[2]) / 3.0;
        let owner = |t: &[Vec2; 3]| self.areas[self.square(Vec3::new(middle(t).x, 0.0, middle(t).y))];
        let mut wanted: Vec<Vec<bool>> = all.iter().zip(land.iter()).map(|(l, (area, _))| l.iter().map(|t| owner(t) == Some(*area)).collect()).collect();
        // What is there already, by square
        let mut there: Vec<Vec<[Vec2; 3]>> = vec![Vec::new(); self.areas.len()];
        for t in all.iter().zip(&wanted).flat_map(|(l, w)| l.iter().zip(w)).filter(|t| *t.1).map(|t| t.0) {
            self.around(t).for_each(|s| there[s].push(*t));
        }
        let inside = |t: &[Vec2; 3], p: Vec2| {
            let s = [0, 1, 2].map(|i| (t[(i + 1) % 3] - t[i]).perp_dot(p - t[i]));
            s.iter().any(|v| *v != 0.0) && (s.iter().all(|v| *v >= 0.0) || s.iter().all(|v| *v <= 0.0))
        };
        for fine in [true, false] {
            for (l, w) in all.iter().zip(&mut wanted) {
                let more: Vec<usize> = (0..l.len()).into_par_iter().filter(|i| {
                    let t = &l[*i];
                    if w[*i] || (self.around(t).take(FINE + 1).count() <= FINE) != fine {
                        return false;
                    }
                    let (m, side) = (middle(t), self.side);
                    // The middle, between it and the corners, and for a large one the squares in it
                    let mut spots = vec![m, (m + t[0]) / 2.0, (m + t[1]) / 2.0, (m + t[2]) / 2.0];
                    if !fine {
                        let center = |s: usize| self.corner + (Vec2::new((s % self.columns) as f32, (s / self.columns) as f32) + 0.5) * side;
                        spots.extend(self.around(t).map(center).filter(|p| inside(t, *p)));
                    }
                    spots.iter().any(|p| !there[self.square(Vec3::new(p.x, 0.0, p.y))].iter().any(|o| inside(o, *p)))
                }).collect();
                for i in more {
                    w[i] = true;
                    self.around(&l[i]).for_each(|s| there[s].push(l[i]));
                }
            }
        }
        for ((_, p), w) in land.iter_mut().zip(wanted) {
            let next = Cell::new(0);
            p.keep(|_| w[next.replace(next.get() + 1)]);
        }
    }
}

/// Where a piece belongs: the cell it stands in
fn cell_of(at: Vec3, size: f32) -> (i32, i32) {
    ((at.x / size).floor() as i32, (at.z / size).floor() as i32)
}

fn motions(parts: &Parts, model: &Model) -> Vec<Motion> {
    let clips = parts.motions.iter().filter_map(|m| gfmotion::parse(m.1).ok()).filter(|c| !c.uv.is_empty());
    let mut out: Vec<Motion> = Vec::new();
    for m in clips.flat_map(|c| Motion::of_clip(model, &c)) {
        if !out.iter().any(|o| o.material == m.material) {
            out.push(m);
        }
    }
    out
}

pub fn load(rom: &Rom, stock: &Stock, islands: &Islands, world: usize) -> Result<World> {
    let w = islands.worlds.get(world).context("no such world")?;
    let (areas, files) = (Garc::parse(rom.data(islands.at.areas))?, Garc::parse(rom.data(islands.at.cells))?);
    let file = |area: usize, what: usize| area * islands::PER_AREA + what;
    let list: Vec<Area> = w.areas.par_iter().map(|&a| {
        let get = |what: usize| areas.get(file(a, what)).into_owned();
        Area { number: a, ground: get(islands::GROUND), objects: get(islands::OBJECTS), things: get(islands::THINGS), cells: cells(&get(islands::CELLS)) }
    }).collect();
    let to_meters = Mat4::from_scale(Vec3::splat(METER));

    // Every cell of the ground once, with the pictures of the first area that has it
    let mut seen = BTreeSet::new();
    let grounds: Vec<(usize, usize)> = list.iter().enumerate().flat_map(|(n, a)| a.cells.iter().filter_map(move |c| Some((n, c[0]?)))).filter(|c| seen.insert(c.1)).collect();
    let pieces: Vec<(Vec3, Piece)> = grounds.par_iter().flat_map(|&(n, cell)| {
        let d = files.get(cell);
        let mut own = collect(&d);
        let models = std::mem::take(&mut own.models);
        let area = &list[n];
        let mut shared = collect(&area.ground);
        shared.models.clear();
        let build = |m: &gf::GfModel| {
            let model = stock.build(rom, m, &shared, (islands.at.areas, file(area.number, islands::GROUND))).ok()?;
            piece(model, &shared, to_meters, Layer::Ground)
        };
        models.iter().filter_map(build).collect::<Vec<_>>()
    }).collect();

    // What an area adds to its cells, the land it is on, and the objects. Each area has the
    // land of its neighbors as well, so only what belongs to it counts.
    let owners = Owners::new(w);
    // Cells whose ground is there. For these an area may have a coarse model as well, which
    // the game shows from far away. The last model of an area is always its land.
    let full: BTreeSet<usize> = list.iter().flat_map(|a| a.cells.iter().enumerate().filter(|(_, c)| c[0].is_some()).map(|c| c.0)).collect();
    let mut others: Vec<(Option<usize>, Vec3, Piece)> = list.par_iter().flat_map(|a| {
        let shared = collect(&a.ground);
        let near: BTreeSet<usize> = a.cells.iter().filter_map(|c| c[1]).collect();
        let coarse: BTreeSet<usize> = a.cells.iter().enumerate().filter(|(i, _)| full.contains(i)).filter_map(|(_, c)| c[1]).filter(|m| m + 1 < shared.models.len()).collect();
        let place_of = (islands.at.areas, file(a.number, islands::GROUND));
        let mut out: Vec<(Option<usize>, Vec3, Piece)> = shared.models.par_iter().enumerate().filter(|(i, _)| !coarse.contains(i)).filter_map(|(i, m)| {
            let model = stock.build(rom, m, &shared, place_of).ok()?;
            let is_near = near.contains(&i);
            let (at, p) = piece(model, &shared, to_meters, if is_near { Layer::Objects } else { Layer::Ground })?;
            Some(((!is_near).then_some(a.number), at, p))
        }).collect();
        out.extend(objects(rom, stock, a, (islands.at.areas, file(a.number, islands::OBJECTS)), to_meters).into_iter().map(|o| (None, o.0, o.1)));
        out
    }).collect();
    if w.areas.len() > 1 {
        let mut land: Vec<(usize, &mut Piece)> = others.iter_mut().filter_map(|(area, _, p)| Some(((*area)?, p))).collect();
        owners.share(&mut land);
    }

    let mut sorted: BTreeMap<(i32, i32), Vec<Piece>> = BTreeMap::new();
    for (at, p) in pieces.into_iter().chain(others.into_iter().map(|o| (o.1, o.2))) {
        sorted.entry(cell_of(at, w.cell * METER)).or_default().push(p);
    }
    let mut b = Builder::default();
    sorted.into_values().for_each(|c| b.cell(c));
    let mut out = b.finish();
    out.map = Some(islands.map(world));
    for z in islands.zones.iter().filter(|z| z.world == world) {
        if let Some(name) = islands.places.get(z.name).filter(|n| readable(n) && !out.places.iter().any(|p| p.name == **n)) {
            out.places.push(Place { name: name.clone(), position: z.spot * METER, radius: 30.0 });
        }
    }
    Place::sort(&mut out.places);
    Ok(out)
}

/// A piece with the middle of its geometry
fn piece(model: Model, parts: &Parts, transform: Mat4, layer: Layer) -> Option<(Vec3, Piece)> {
    let (lo, hi) = model.bounds(&model.rest_pose());
    if model.indices.is_empty() || !lo.is_finite() || !hi.is_finite() {
        return None;
    }
    let motions = motions(parts, &model);
    Some((transform.transform_point3((lo + hi) * 0.5), Piece { backdrop: Vec::new(), model, motions, transform, layer }))
}

/// Doors, items and everything else that has a model of its own, by its number
fn objects(rom: &Rom, stock: &Stock, a: &Area, place_of: (usize, usize), to_meters: Mat4) -> Vec<(Vec3, Piece)> {
    const LIST: usize = 4;
    let Some((_, files)) = package(&a.objects) else { return Vec::new() };
    let by_number: HashMap<u32, &[u8]> = files.into_iter().filter_map(|f| Some((u32::from(package(f)?.1.first()?.u16_at(0).ok()?), f))).collect();
    let mut models: HashMap<u32, Option<Model>> = HashMap::new();
    let all = collect(&a.objects);
    let mut out = Vec::new();
    let things = things(&a.things);
    for e in things.get(LIST).into_iter().flatten().flat_map(|l| entries(l, OBJECT)) {
        let (Some((at, turn)), Ok(number)) = (place(e), e.u32_at(0x30)) else { continue };
        let Some(file) = by_number.get(&number) else { continue };
        let own = collect(file);
        let model = models.entry(number).or_insert_with(|| {
            let shared = Parts { models: Vec::new(), textures: all.textures.clone(), shaders: all.shaders.clone(), motions: Vec::new() };
            stock.build(rom, own.models.first()?, &shared, place_of).ok()
        });
        let Some(model) = model.clone() else { continue };
        let transform = to_meters * Mat4::from_rotation_translation(Quat::from_rotation_y(turn), at);
        out.extend(piece(model, &own, transform, Layer::Objects).map(|p| (at * METER, p.1)));
    }
    out
}

/// Corners of a world in meters: what its zones cover, or for a single one the ground and
/// everything on it, as its shape reaches far beyond
pub fn extent(rom: &Rom, islands: &Islands, world: usize) -> Option<(Vec3, Vec3)> {
    let w = islands.worlds.get(world)?;
    let around = |l: &mut dyn Iterator<Item = Vec3>| l.fold((Vec3::MAX, Vec3::MIN), |b, p| (b.0.min(p), b.1.max(p)));
    let ground = ground(rom, islands, world).ok()?;
    let mut corners = ground.iter().flatten().copied();
    let (mut lo, mut hi) = around(&mut corners);
    if w.zones.len() > 1 {
        let (a, b) = around(&mut w.zones.iter().flat_map(|z| z.2.iter().flatten()).map(|p| Vec3::new(p.x, 0.0, p.y) * METER));
        ((lo.x, lo.z), (hi.x, hi.z)) = ((a.x, a.z), (b.x, b.z));
    } else {
        /// Kinds of things and the size of an entry
        const LISTS: [(usize, usize); 6] = [(0, 60), (1, 120), (2, 88), (3, 60), (7, 84), (10, 64)];
        let areas = Garc::parse(rom.data(islands.at.areas)).ok()?;
        let d = areas.get(w.zones.first()?.1 * islands::PER_AREA + islands::THINGS);
        let all = things(&d);
        let spots = LISTS.iter().flat_map(|(kind, size)| all.get(*kind).into_iter().flatten().flat_map(|l| entries(l, *size))).filter_map(|e| Some(place(e)?.0 * METER));
        let (a, b) = around(&mut spots.collect::<Vec<_>>().into_iter());
        (lo, hi) = (lo.min(a - 1.0), hi.max(b + 1.0));
    }
    // Without any ground the heights are unknown.
    if lo.y > hi.y {
        (lo.y, hi.y) = (0.0, 0.0);
    }
    (lo.x < hi.x && lo.z < hi.z).then_some((lo, hi))
}

/// What one stands on, of all cells and areas of a world
pub fn collision(rom: &Rom, islands: &Islands, world: usize) -> Result<Collision> {
    let mut out = Collision::default();
    ground(rom, islands, world)?.into_iter().for_each(|t| out.add(t));
    Ok(out)
}

/// The triangles of the above in meters
pub fn ground(rom: &Rom, islands: &Islands, world: usize) -> Result<Vec<[Vec3; 3]>> {
    let w = islands.worlds.get(world).context("no such world")?;
    let (areas, files) = (Garc::parse(rom.data(islands.at.areas))?, Garc::parse(rom.data(islands.at.cells))?);
    let get = |a: usize, what: usize| areas.get(a * islands::PER_AREA + what);
    let read = |d: &[u8]| -> Vec<[Vec3; 3]> { package(d).map(|p| p.1.into_iter().flat_map(triangles).collect()).unwrap_or_default() };
    let used: BTreeSet<usize> = w.areas.iter().flat_map(|a| cells(&get(*a, islands::CELLS))).filter_map(|c| c[0]).collect();
    let mut list: Vec<[Vec3; 3]> = used.into_par_iter().flat_map(|c| read(&files.get(c))).collect();
    list.extend(w.areas.iter().flat_map(|a| read(&get(*a, islands::SHAPES))));
    Ok(list.into_iter().map(|t| t.map(|c| c * METER)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn land_goes_to_its_area_or_to_whoever_has_it() {
        // Two by two squares, the left ones of area 1, the right ones of area 2
        let owners = Owners { side: 10.0, corner: Vec2::ZERO, columns: 2, areas: vec![Some(1), Some(2), Some(1), Some(2)] };
        let c = |x: f32, z: f32| Vec3::new(x, 0.0, z);
        let around = |t: [[f32; 2]; 3]| owners.around(&t.map(Vec2::from)).collect::<Vec<_>>();
        assert_eq!(around([[0.0, 0.0], [40.0, 0.0], [0.0, 40.0]]), [0, 1, 2, 3]);
        assert_eq!(around([[11.0, 1.0], [12.0, 1.0], [11.0, 2.0]]), [1]);
        assert_eq!(owners.square(c(-5.0, 99.0)), 2);
        let land = |spots: &[[f32; 2]]| {
            let vertices = spots.iter().flat_map(|s| [[s[0], s[1]], [s[0] + 1.0, s[1]], [s[0], s[1] + 1.0]]).map(|p| crate::scene::Vertex { pos: [p[0], 0.0, p[1]], ..Default::default() }).collect::<Vec<_>>();
            let indices: Vec<u32> = (0..vertices.len() as u32).collect();
            let meshes = vec![crate::scene::Mesh { name: String::new(), material: 0, indices: 0..indices.len() as u32 }];
            Piece { backdrop: Vec::new(), model: Model { name: String::new(), vertices, indices, meshes, materials: Vec::new(), textures: Vec::new(), joint_names: Vec::new(), rest: Vec::new(), rig: crate::scene::Rig::Tree(Default::default()) }, motions: Vec::new(), transform: Mat4::IDENTITY, layer: Layer::Ground }
        };
        // Area 1 has all of it but its own lower half, area 2 only the lower half.
        let (mut a, mut b) = (land(&[[1.0, 1.0], [11.0, 1.0], [11.0, 11.0]]), land(&[[1.0, 11.0], [11.0, 11.0]]));
        owners.share(&mut [(1, &mut a), (2, &mut b)]);
        assert_eq!((a.model.indices, b.model.indices), (vec![0, 1, 2, 3, 4, 5], vec![0, 1, 2, 3, 4, 5]));
    }
}
