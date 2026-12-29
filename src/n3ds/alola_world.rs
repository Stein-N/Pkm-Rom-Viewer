//! World view of Sun, Moon, Ultra Sun and Ultra Moon: the cells of a world with the
//! pictures of their areas, and the objects that stand on them.

use super::alola::Stock;
use super::data::islands::{self, Islands, cells, entries, place, things, triangles};
use super::gf::{self, Parts};
use super::gfmotion;
use super::rom::{Garc, Rom, package};
use crate::bytes::Bytes;
use crate::cast::readable;
use crate::scene::{Alpha, Model, Vertex};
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
    /// All areas by their distance to the middle of the square
    areas: Vec<Vec<(f32, usize)>>,
}

impl Owners {
    fn new(w: &islands::World) -> Self {
        /// Squares along the side of a cell, and cells around the world
        const PARTS: usize = 12;
        const AROUND: f32 = 4.0;
        let side = w.cell / PARTS as f32;
        let [columns, rows] = w.size.map(|n| (n + 2 * AROUND as usize) * PARTS);
        let corner = Vec2::splat(-AROUND * w.cell);
        let areas = (0..columns * rows).into_par_iter().map(|i| w.areas_near(corner + (Vec2::new((i % columns) as f32, (i / columns) as f32) + 0.5) * side)).collect();
        Self { side, corner, columns, areas }
    }

    /// Columns and rows of the squares around a shape. Those outside count as the ones at the edge.
    fn around(&self, shape: &[Vec2]) -> [std::ops::RangeInclusive<usize>; 2] {
        let last = Vec2::new(self.columns as f32, (self.areas.len() / self.columns) as f32) - 1.0;
        let at = |p: Vec2| ((p - self.corner) / self.side).floor().clamp(Vec2::ZERO, last);
        let (lo, hi) = shape.iter().fold((Vec2::MAX, Vec2::MIN), |b, p| (b.0.min(*p), b.1.max(*p)));
        let (lo, hi) = (at(lo), at(hi));
        [lo.x as usize..=hi.x as usize, lo.y as usize..=hi.y as usize]
    }

    /// Whose land is shown in each square. Within its zones an area knows best. Beyond, some
    /// have only the sea or nothing where a neighbor has land. If that leaves a gap, a second
    /// area is told whose sea lies below.
    fn choose(&self, land: &[(BTreeSet<usize>, &mut Piece)]) -> Vec<[Option<usize>; 2]> {
        /// Something that is not solid, as the bottom of the sea alone or a shadow, the sea with
        /// its surface, and solid land
        const THIN: u8 = 3;
        const SEA: u8 = 4;
        const LAND: u8 = 5;
        /// The sea fades away far from its area. In Ultra Sun and Ultra Moon its color is so
        /// strong that one sees where it begins to.
        const FAINT: u8 = 1;
        const PALE: u8 = 2;
        /// Places in a square, near its corners and in the middle
        const SPOTS: [Vec2; 5] = [Vec2::new(0.5, 0.5), Vec2::new(0.05, 0.05), Vec2::new(0.95, 0.05), Vec2::new(0.05, 0.95), Vec2::new(0.95, 0.95)];
        let parts: Vec<(&BTreeSet<usize>, Vec<[u8; 5]>)> = land.par_iter().map(|(areas, p)| {
            let mut out = vec![[0u8; 5]; self.areas.len()];
            let m = &p.model;
            for x in &m.meshes {
                let material = &m.materials[x.material];
                let what = match material.texture.map_or("", |t| m.textures[t].name.as_str()) {
                    n if n.starts_with("com_seahilight") => SEA,
                    _ if material.alpha == Alpha::Blend => THIN,
                    _ => LAND,
                };
                let strong = material.texture.is_some_and(|t| m.textures[t].name.starts_with("com_sea_"));
                for t in m.indices[x.indices.start as usize..x.indices.end as usize].as_chunks::<3>().0 {
                    let alpha = t.map(|i| m.vertices[i as usize].color[3]);
                    let t = t.map(|i| Vec2::new(m.vertices[i as usize].pos[0], m.vertices[i as usize].pos[2]));
                    let [columns, rows] = self.around(&t);
                    for y in rows {
                        for x in columns.clone() {
                            for (k, spot) in SPOTS.iter().enumerate() {
                                let p = self.corner + (Vec2::new(x as f32, y as f32) + *spot) * self.side;
                                let s = [0, 1, 2].map(|i| (t[(i + 1) % 3] - t[i]).perp_dot(p - t[i]));
                                let all: f32 = s.iter().sum();
                                let opacity = || if material.alpha == Alpha::Blend { (0..3).map(|i| s[i] * alpha[(i + 2) % 3]).sum::<f32>() / all } else { 1.0 };
                                if s.iter().any(|v| *v != 0.0) && (s.iter().all(|v| *v >= 0.0) || s.iter().all(|v| *v <= 0.0)) {
                                    let c = &mut out[y * self.columns + x][k];
                                    *c = (*c).max(match opacity() {
                                        a if a <= 0.5 => FAINT,
                                        a if a < 0.98 && strong => PALE,
                                        _ => what,
                                    });
                                }
                            }
                        }
                    }
                }
            }
            (areas, out)
        }).collect();
        // An area has several models, and cells that others have as well.
        let mut covers: HashMap<usize, Vec<[u8; 5]>> = HashMap::new();
        for (area, more) in parts.iter().flat_map(|p| p.0.iter().map(|a| (*a, &p.1))) {
            let all = covers.entry(area).or_insert_with(|| vec![[0; 5]; self.areas.len()]);
            all.iter_mut().zip(more).for_each(|(a, b)| (0..5).for_each(|k| a[k] = a[k].max(b[k])));
        }
        // The least and the most of the places in a square
        let has = |area: usize, square: usize| covers.get(&area).map_or((0, 0), |c| (c[square].into_iter().min().unwrap_or(0), c[square].into_iter().max().unwrap_or(0)));
        let first: Vec<Option<usize>> = self.areas.iter().enumerate().map(|(i, list)| {
            let own = list.first().filter(|a| a.0 == 0.0 && has(a.1, i).0 >= PALE);
            let with = |least: u8, most: u8| list.iter().find(move |a| { let h = has(a.1, i); h.0 >= least && h.1 >= most });
            // Those without a gap first
            let next = [(THIN, LAND), (SEA, SEA), (0, LAND), (THIN, THIN), (PALE, PALE), (0, SEA), (0, THIN), (0, PALE), (FAINT, FAINT), (0, FAINT)];
            own.or_else(|| next.iter().find_map(|(least, most)| with(*least, *most))).map(|a| a.1)
        }).collect();
        // Then whoever has the sea in most of the places that are left. The sea of an area often
        // ends a little before the next one begins, so all of them are left beside another one.
        first.iter().enumerate().map(|(i, area)| {
            let below = area.and_then(|f| {
                let is_border = || has(f, i).1 <= SEA && [i.wrapping_sub(1), i + 1, i.wrapping_sub(self.columns), i + self.columns].iter().any(|n| first.get(*n).is_some_and(|n| *n != Some(f)));
                let all = has(f, i).0 >= THIN;
                if all && !is_border() {
                    return None;
                }
                let left = |a: usize| (0..5).filter(|k| (all || covers[&f][i][*k] < THIN) && covers.get(&a).is_some_and(|c| matches!(c[i][*k], THIN | SEA))).count();
                self.areas[i].iter().filter(|a| a.1 != f).map(|a| (left(a.1), a.1)).filter(|a| a.0 > 0).reduce(|a, b| if b.0 > a.0 { b } else { a })
            });
            [*area, below.map(|b| b.1)]
        }).collect()
    }

    /// Cuts the land of areas along the squares that are their own, as every area has the land
    /// of its neighbors as well, more or less coarse. Two of them may differ a little in height,
    /// so that solid land goes on for a square below the one of the next area.
    fn share(&self, land: &mut [(BTreeSet<usize>, &mut Piece)]) {
        /// How much lower it is there, in centimeters
        const BELOW: f32 = 30.0;
        let owners = self.choose(land);
        let rows = self.areas.len() / self.columns;
        land.par_iter_mut().for_each(|(areas, p)| {
            let is_own = |x: usize, y: usize| owners[y * self.columns + x][0].is_some_and(|o| areas.contains(&o));
            let fills = |x: usize, y: usize| owners[y * self.columns + x][1].is_some_and(|o| areas.contains(&o));
            let around = |x: usize, y: usize, is: &dyn Fn(usize, usize) -> bool| (y.saturating_sub(1)..=(y + 1).min(rows - 1)).any(|b| (x.saturating_sub(1)..=(x + 1).min(self.columns - 1)).any(|a| is(a, b)));
            let is_next = |x: usize, y: usize| !is_own(x, y) && owners[y * self.columns + x][0].is_some() && around(x, y, &is_own);
            // One square more than the gap, also below its own, or one sees through at the step.
            let is_below = |x: usize, y: usize| around(x, y, &fills);
            let m = &mut p.model;
            let old = std::mem::take(&mut m.indices);
            for mesh in &mut m.meshes {
                let start = m.indices.len() as u32;
                let material = &m.materials[mesh.material];
                let solid = material.alpha == Alpha::Opaque;
                let sea = material.texture.is_some_and(|t| m.textures[t].name.starts_with("com_sea"));
                for t in old[mesh.indices.start as usize..mesh.indices.end as usize].as_chunks::<3>().0 {
                    let v = t.map(|i| m.vertices[i as usize]);
                    let flat = v.map(|v| Vec2::new(v.pos[0], v.pos[2]));
                    let [columns, rows] = self.around(&flat);
                    let mut own = rows.clone().flat_map(|y| columns.clone().map(move |x| (x, y))).map(|(x, y)| is_own(x, y));
                    let first = own.next().unwrap_or(false);
                    let whole = own.all(|o| o == first);
                    if whole && first {
                        m.indices.extend(t);
                        if !sea {
                            continue;
                        }
                    }
                    let mut parts: Vec<([Vec2; 2], f32)> = if whole { Vec::new() } else { self.parts(columns.clone(), rows.clone(), &is_own).into_iter().map(|p| (p, 0.0)).collect() };
                    if solid {
                        parts.extend(self.parts(columns.clone(), rows.clone(), &is_next).into_iter().map(|p| (p, BELOW)));
                    }
                    if sea {
                        parts.extend(self.parts(columns, rows, &is_below).into_iter().map(|p| (p, BELOW)));
                    }
                    for (part, below) in parts {
                        let mut shape = cut(&v, part);
                        shape.iter_mut().for_each(|v| v.pos[1] -= below);
                        let at = m.vertices.len() as u32;
                        m.indices.extend((2..shape.len() as u32).flat_map(|i| [at, at + i - 1, at + i]));
                        m.vertices.extend(shape);
                    }
                }
                mesh.indices = start..m.indices.len() as u32;
            }
        });
    }

    /// Rectangles of all squares that belong to an area. Those at the edge have no end.
    fn parts(&self, columns: std::ops::RangeInclusive<usize>, rows: std::ops::RangeInclusive<usize>, is_own: &impl Fn(usize, usize) -> bool) -> Vec<[Vec2; 2]> {
        let last = [self.columns - 1, self.areas.len() / self.columns - 1];
        let edge = |n: usize, k: usize| self.corner[k] + n as f32 * self.side;
        let line = |from: usize, to: usize, k: usize| (if from == 0 { f32::MIN } else { edge(from, k) }, if to == last[k] { f32::MAX } else { edge(to + 1, k) });
        // Runs in a row, which go on as long as the next row has the same one
        let mut open: Vec<(usize, usize, usize)> = Vec::new();
        let mut done: Vec<(usize, usize, usize, usize)> = Vec::new();
        for y in rows.clone() {
            let mut runs: Vec<(usize, usize)> = Vec::new();
            for x in columns.clone().filter(|x| is_own(*x, y)) {
                match runs.last_mut() {
                    Some(r) if r.1 + 1 == x => r.1 = x,
                    _ => runs.push((x, x)),
                }
            }
            open.retain(|o| {
                let goes_on = runs.contains(&(o.0, o.1));
                if !goes_on {
                    done.push((o.0, o.1, o.2, y - 1));
                }
                goes_on
            });
            runs.retain(|r| !open.iter().any(|o| (o.0, o.1) == *r));
            open.extend(runs.into_iter().map(|r| (r.0, r.1, y)));
        }
        done.extend(open.into_iter().map(|o| (o.0, o.1, o.2, *rows.end())));
        done.into_iter().map(|(a, b, c, d)| {
            let (x, y) = (line(a, b, 0), line(c, d, 1));
            [Vec2::new(x.0, y.0), Vec2::new(x.1, y.1)]
        }).collect()
    }
}

/// The part of a triangle within a rectangle, seen from above
fn cut(t: &[Vertex; 3], [lo, hi]: [Vec2; 2]) -> Vec<Vertex> {
    fn mix<const N: usize>(a: [f32; N], b: [f32; N], f: f32) -> [f32; N] {
        std::array::from_fn(|k| a[k] + (b[k] - a[k]) * f)
    }
    let mut shape = t.to_vec();
    for (k, limit, sign) in [(0, lo.x, -1.0), (0, hi.x, 1.0), (2, lo.y, -1.0), (2, hi.y, 1.0)] {
        let away = |v: &Vertex| (v.pos[k] - limit) * sign;
        let old = std::mem::take(&mut shape);
        for (i, a) in old.iter().enumerate() {
            let b = &old[(i + 1) % old.len()];
            let (da, db) = (away(a), away(b));
            if da <= 0.0 {
                shape.push(*a);
            }
            if (da < 0.0 && db > 0.0) || (da > 0.0 && db < 0.0) {
                let f = da / (da - db);
                shape.push(Vertex { pos: mix(a.pos, b.pos, f), normal: mix(a.normal, b.normal, f), uv: mix(a.uv, b.uv, f), color: mix(a.color, b.color, f), ..*a });
            }
        }
    }
    shape
}

/// Where a piece belongs: the cell it stands in
fn cell_of(at: Vec3, size: f32) -> (i32, i32) {
    ((at.x / size).floor() as i32, (at.z / size).floor() as i32)
}

/// Draws water after the ground below it, whose upper layers would cover it. In Ultra Sun
/// and Ultra Moon the sea comes first in the files of some areas.
fn water_last(w: &mut World) {
    let water: Vec<bool> = w.materials.iter().map(|m| m.alpha == Alpha::Blend && m.texture.is_some_and(|t| w.textures[t].name.starts_with("com_sea") && !w.textures[t].name.starts_with("com_seasand"))).collect();
    if w.textures.iter().any(|t| t.name.starts_with("com_sea_")) {
        w.cells.iter_mut().for_each(|c| c.batches.sort_by_key(|b| (b.layer, water[b.material])));
    }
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
    let users = |cell: usize| -> BTreeSet<usize> { list.iter().filter(|a| a.cells.iter().any(|c| c[0] == Some(cell))).map(|a| a.number).collect() };
    let grounds: Vec<(usize, usize)> = list.iter().enumerate().flat_map(|(n, a)| a.cells.iter().filter_map(move |c| Some((n, c[0]?)))).filter(|c| seen.insert(c.1)).collect();
    let mut pieces: Vec<(BTreeSet<usize>, Vec3, Piece)> = grounds.par_iter().flat_map(|&(n, cell)| {
        let d = files.get(cell);
        let mut own = collect(&d);
        let models = std::mem::take(&mut own.models);
        let area = &list[n];
        let mut shared = collect(&area.ground);
        shared.models.clear();
        let build = |m: &gf::GfModel| {
            let model = stock.build(rom, m, &shared, (islands.at.areas, file(area.number, islands::GROUND))).ok()?;
            piece(model, &shared, to_meters, Layer::Ground).map(|p| (users(cell), p.0, p.1))
        };
        models.iter().filter_map(build).collect::<Vec<_>>()
    }).collect();

    // What an area adds to its cells, the land it is on, and the objects. Each area has the
    // land of its neighbors as well, so only what belongs to it counts.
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
            // Even if the cells name it, the land overlaps the one of other areas.
            let is_near = near.contains(&i) && i + 1 < shared.models.len();
            let (at, p) = piece(model, &shared, to_meters, if is_near { Layer::Objects } else { Layer::Ground })?;
            Some(((!is_near).then_some(a.number), at, p))
        }).collect();
        out.extend(objects(rom, stock, a, (islands.at.areas, file(a.number, islands::OBJECTS)), to_meters).into_iter().map(|o| (None, o.0, o.1)));
        out
    }).collect();
    if w.areas.len() > 1 {
        // The game shows a cell only together with the areas that have it.
        let own = others.iter_mut().filter_map(|(area, _, p)| Some((BTreeSet::from([(*area)?]), p)));
        let mut land: Vec<(BTreeSet<usize>, &mut Piece)> = own.chain(pieces.iter_mut().map(|(areas, _, p)| (areas.clone(), p))).collect();
        Owners::new(w).share(&mut land);
    }

    let mut sorted: BTreeMap<(i32, i32), Vec<Piece>> = BTreeMap::new();
    for (at, p) in pieces.into_iter().map(|p| (p.1, p.2)).chain(others.into_iter().map(|o| (o.1, o.2))) {
        sorted.entry(cell_of(at, w.cell * METER)).or_default().push(p);
    }
    let mut b = Builder::default();
    sorted.into_values().for_each(|c| b.cell(c));
    let mut out = b.finish();
    water_last(&mut out);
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
fn piece(mut model: Model, parts: &Parts, transform: Mat4, layer: Layer) -> Option<(Vec3, Piece)> {
    // The sea of some areas has normals to the side and would be dark.
    for x in &model.meshes {
        if model.materials[x.material].texture.is_some_and(|t| model.textures[t].name.starts_with("com_sea")) {
            for i in &model.indices[x.indices.start as usize..x.indices.end as usize] {
                model.vertices[*i as usize].normal = [0.0, 1.0, 0.0];
            }
        }
    }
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

/// What one stands on and what stops one, of all cells of a world. The areas have triangles
/// of the same kind, but those only say where something applies, high above the ground.
pub fn collision(rom: &Rom, islands: &Islands, world: usize) -> Result<Collision> {
    let mut out = Collision::default();
    let (floor, walls) = (ground(rom, islands, world)?, walls(rom, islands, world)?);
    low_walls(walls, &floor).into_iter().chain(floor).for_each(|t| out.add(t));
    Ok(out)
}

/// The triangles one stands on in meters
pub fn ground(rom: &Rom, islands: &Islands, world: usize) -> Result<Vec<[Vec3; 3]>> {
    shapes(rom, islands, world, |d| package(d).map(|p| p.1.into_iter().flat_map(triangles).collect()).unwrap_or_default())
}

/// The same for what one bumps into. Behind it in the package are walls for a few things only.
pub fn walls(rom: &Rom, islands: &Islands, world: usize) -> Result<Vec<[Vec3; 3]>> {
    const WALLS: usize = 7;
    shapes(rom, islands, world, |d| package(d).and_then(|p| package(p.1.get(WALLS)?)?.1.first().map(|w| triangles(w))).unwrap_or_default())
}

fn shapes(rom: &Rom, islands: &Islands, world: usize, read: impl Fn(&[u8]) -> Vec<[Vec3; 3]> + Sync) -> Result<Vec<[Vec3; 3]>> {
    let w = islands.worlds.get(world).context("no such world")?;
    let (areas, files) = (Garc::parse(rom.data(islands.at.areas))?, Garc::parse(rom.data(islands.at.cells))?);
    let used: BTreeSet<usize> = w.areas.iter().flat_map(|a| cells(&areas.get(a * islands::PER_AREA + islands::CELLS))).filter_map(|c| c[0]).collect();
    let list: Vec<[Vec3; 3]> = used.into_par_iter().flat_map(|c| read(&files.get(c))).collect();
    Ok(list.into_iter().map(|t| t.map(|c| c * METER)).collect())
}

/// Walls are far higher than anything. They end above the ground next to them.
fn low_walls(walls: Vec<[Vec3; 3]>, floor: &[[Vec3; 3]]) -> Vec<[Vec3; 3]> {
    const HIGH: f32 = 2.5;
    const SIDE: f32 = 8.0;
    /// How far the ground may be from a wall
    const REACH: f32 = 0.5;
    let square = |v: f32| (v / SIDE).floor() as i32;
    let mut near: HashMap<(i32, i32), Vec<[Vec3; 3]>> = HashMap::new();
    for t in floor {
        let (lo, hi) = (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]));
        for x in square(lo.x)..=square(hi.x) {
            (square(lo.z)..=square(hi.z)).for_each(|z| near.entry((x, z)).or_default().push(*t));
        }
    }
    let height = |p: Vec3| -> Option<f32> {
        near.get(&(square(p.x), square(p.z)))?.iter().filter_map(|t| {
            let f = t.map(|c| Vec2::new(c.x, c.z));
            let area = (f[1] - f[0]).perp_dot(f[2] - f[0]);
            let s = [1, 2, 0].map(|i| (f[(i + 1) % 3] - f[i]).perp_dot(Vec2::new(p.x, p.z) - f[i]) / area);
            (area.abs() > 1e-6 && s.iter().all(|v| *v >= -0.01)).then(|| s[0] * t[0].y + s[1] * t[1].y + s[2] * t[2].y)
        }).max_by(f32::total_cmp)
    };
    walls.into_par_iter().flat_map_iter(|t| {
        let middle = (t[0] + t[1] + t[2]) / 3.0;
        let out = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero() * REACH;
        let ground: Vec<f32> = t.iter().map(|c| c.lerp(middle, 0.1)).chain([middle]).flat_map(|p| [p + out, p - out]).filter_map(height).collect();
        let (lo, hi) = ground.iter().fold((f32::MAX, f32::MIN), |b, h| (b.0.min(*h), b.1.max(*h)));
        // What stops nobody is left out.
        let list = if ground.is_empty() { Vec::new() } else { below(&below(&t, hi + HIGH, 1.0), -lo, -1.0) };
        let corners: Vec<[Vec3; 3]> = (2..list.len()).map(|i| [list[0], list[i - 1], list[i]]).collect();
        corners
    }).collect()
}

/// The part of a shape whose height times `sign` is not above a limit
fn below(shape: &[Vec3], limit: f32, sign: f32) -> Vec<Vec3> {
    let mut out = Vec::new();
    for (i, a) in shape.iter().enumerate() {
        let b = shape[(i + 1) % shape.len()];
        let (da, db) = (a.y * sign - limit, b.y * sign - limit);
        if da <= 0.0 {
            out.push(*a);
        }
        if (da < 0.0 && db > 0.0) || (da > 0.0 && db < 0.0) {
            out.push(a.lerp(b, da / (da - db)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{Batch, Cell};

    #[test]
    fn walls_end_above_the_ground() {
        let c = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
        let floor = [[c(0.0, 1.0, 0.0), c(10.0, 1.0, 0.0), c(0.0, 1.0, 10.0)]];
        let wall = |x: f32| [c(x, -4.0, 1.0), c(x, 12.0, 1.0), c(x, -4.0, 3.0)];
        let l = low_walls(vec![wall(2.0), wall(50.0)], &floor);
        let (lo, hi) = l.iter().flatten().fold((f32::MAX, f32::MIN), |b, p| (b.0.min(p.y), b.1.max(p.y)));
        assert!(!l.is_empty() && l.iter().flatten().all(|p| p.x == 2.0));
        assert!((lo - 1.0).abs() < 1e-4 && (hi - 3.5).abs() < 1e-4, "{lo} {hi}");
    }

    #[test]
    fn land_is_cut_where_the_next_area_begins() {
        // Three squares in a row: one of area 1, one between, one of area 2
        let owners = Owners { side: 10.0, corner: Vec2::ZERO, columns: 3, areas: vec![vec![(0.0, 1), (9.0, 2)], vec![(2.0, 1), (5.0, 2)], vec![(0.0, 2), (8.0, 1)]] };
        let own = |x: usize, _: usize| x != 1;
        assert_eq!(owners.parts(0..=2, 0..=0, &own), [[Vec2::MIN, Vec2::new(10.0, f32::MAX)], [Vec2::new(20.0, f32::MIN), Vec2::MAX]]);
        let land = |from: f32, to: f32, height: f32| {
            let v = |x: f32, z: f32| Vertex { pos: [x, height, z], uv: [x, 0.0], ..Default::default() };
            let vertices = vec![v(from, 0.0), v(to, 0.0), v(to, 10.0), v(from, 10.0)];
            let meshes = vec![crate::scene::Mesh { name: String::new(), material: 0, indices: 0..6 }];
            Piece { backdrop: Vec::new(), model: Model { name: String::new(), vertices, indices: vec![0, 1, 2, 0, 2, 3], meshes, materials: vec![Default::default()], textures: Vec::new(), joint_names: Vec::new(), rest: Vec::new(), rig: crate::scene::Rig::Tree(Default::default()) }, motions: Vec::new(), transform: Mat4::IDENTITY, layer: Layer::Ground }
        };
        // Area 1 has everything, area 2 only the end. The middle is nearer to area 1.
        let (mut a, mut b) = (land(0.0, 30.0, 1.0), land(15.0, 30.0, 2.0));
        owners.share(&mut [([1].into(), &mut a), ([2].into(), &mut b)]);
        let sizes = |p: &Piece| {
            let m = &p.model;
            let corner = |i: &u32| Vec3::from(m.vertices[*i as usize].pos);
            let area: f32 = m.indices.as_chunks::<3>().0.iter().map(|t| { let t = [0, 1, 2].map(|k| corner(&t[k])); (t[1] - t[0]).cross(t[2] - t[0]).length() / 2.0 }).sum();
            let ends = m.indices.iter().map(corner).fold((f32::MAX, f32::MIN), |b, p| (b.0.min(p.x), b.1.max(p.x)));
            (area.round(), ends)
        };
        // Each goes on for a square, lower than the other one.
        assert_eq!((sizes(&a), sizes(&b)), ((300.0, (0.0, 30.0)), (150.0, (15.0, 30.0))));
        let height = |p: &Piece, x: std::ops::Range<f32>| p.model.indices.iter().map(|i| p.model.vertices[*i as usize].pos).filter(|p| x.contains(&p[0])).map(|p| p[1] as i32).collect::<BTreeSet<i32>>();
        assert_eq!((height(&a, 0.0..19.0), height(&a, 21.0..31.0), height(&b, 0.0..19.0), height(&b, 21.0..31.0)), ([1].into(), [-29].into(), [-28].into(), [2].into()));
        assert!(a.model.indices.iter().all(|i| { let v = &a.model.vertices[*i as usize]; (v.uv[0] - v.pos[0]).abs() < 1e-3 }));
    }

    #[test]
    fn water_is_drawn_after_the_ground() {
        let texture = |name: &str| crate::scene::Texture { name: name.into(), ..Default::default() };
        let material = |t: usize| crate::scene::Material { texture: Some(t), alpha: Alpha::Blend, ..Default::default() };
        let batch = |material: usize| Batch { layer: Layer::Ground, material, indices: 0..0 };
        let sorted = |sea: &str| {
            let cell = Cell { batches: vec![batch(0), batch(1)], ..Default::default() };
            let mut w = World { textures: vec![texture(sea), texture("com_seasand02")], materials: vec![material(0), material(1)], cells: vec![cell], ..Default::default() };
            water_last(&mut w);
            w.cells[0].batches.iter().map(|b| b.material).collect::<Vec<_>>()
        };
        assert_eq!((sorted("com_sea_9"), sorted("com_seabase")), (vec![1, 0], vec![0, 1]));
    }

    #[test]
    fn the_sea_of_another_area_fills_gaps() {
        let owners = Owners { side: 10.0, corner: Vec2::ZERO, columns: 2, areas: vec![vec![(0.0, 1), (9.0, 2)], vec![(0.0, 1), (5.0, 2)]] };
        let sea = |from: f32, to: f32| {
            let v = |x: f32, z: f32| Vertex { pos: [x, 0.0, z], color: [1.0; 4], ..Default::default() };
            let vertices = vec![v(from, 0.0), v(to, 0.0), v(to, 10.0), v(from, 10.0)];
            let meshes = vec![crate::scene::Mesh { name: String::new(), material: 0, indices: 0..6 }];
            let material = crate::scene::Material { texture: Some(0), alpha: Alpha::Blend, ..Default::default() };
            let texture = crate::scene::Texture { name: "com_seabase".into(), ..Default::default() };
            Piece { backdrop: Vec::new(), model: Model { name: String::new(), vertices, indices: vec![0, 1, 2, 0, 2, 3], meshes, materials: vec![material], textures: vec![texture], joint_names: Vec::new(), rest: Vec::new(), rig: crate::scene::Rig::Tree(Default::default()) }, motions: Vec::new(), transform: Mat4::IDENTITY, layer: Layer::Ground }
        };
        // Neither has all of the second square, which stays with area 1.
        let (mut a, mut b) = (sea(0.0, 16.0), sea(13.0, 20.0));
        owners.share(&mut [([1].into(), &mut a), ([2].into(), &mut b)]);
        let spots = |p: &Piece| p.model.indices.iter().map(|i| p.model.vertices[*i as usize].pos).map(|p| (p[0] as i32, p[1] as i32)).collect::<BTreeSet<_>>();
        assert_eq!((spots(&a), spots(&b)), ([(0, 0), (16, 0)].into(), [(13, -30), (20, -30)].into()));
    }
}
