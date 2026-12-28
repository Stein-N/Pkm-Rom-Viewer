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
    islands.worlds.iter().enumerate().filter(|(w, _)| islands.zones.iter().any(|z| z.world == *w)).map(|(world, w)| {
        let title = islands.title(world);
        let (group, name) = if w.areas.len() > 1 { ("Overworld", title) } else { ("Innenräume & Sonderkarten", format!("{world:03} {title}")) };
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

    fn at(&self, p: Vec3) -> Option<usize> {
        let q = ((Vec2::new(p.x, p.z) - self.corner) / self.side).max(Vec2::ZERO);
        let (x, y) = ((q.x as usize).min(self.columns - 1), q.y as usize);
        self.areas.get(y.min(self.areas.len() / self.columns - 1) * self.columns + x).copied().flatten()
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
    let others: Vec<(Vec3, Piece)> = list.par_iter().flat_map(|a| {
        let shared = collect(&a.ground);
        let near: BTreeSet<usize> = a.cells.iter().filter_map(|c| c[1]).collect();
        let place_of = (islands.at.areas, file(a.number, islands::GROUND));
        let mut out: Vec<(Vec3, Piece)> = shared.models.par_iter().enumerate().filter_map(|(i, m)| {
            let model = stock.build(rom, m, &shared, place_of).ok()?;
            let is_near = near.contains(&i);
            let (at, mut p) = piece(model, &shared, to_meters, if is_near { Layer::Objects } else { Layer::Ground })?;
            if !is_near && w.areas.len() > 1 {
                p.keep(|t| owners.at((t[0] + t[1] + t[2]) / 3.0) == Some(a.number));
            }
            Some((at, p))
        }).collect();
        out.extend(objects(rom, stock, a, (islands.at.areas, file(a.number, islands::OBJECTS)), to_meters));
        out
    }).collect();

    let mut sorted: BTreeMap<(i32, i32), Vec<Piece>> = BTreeMap::new();
    for (at, p) in pieces.into_iter().chain(others) {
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
