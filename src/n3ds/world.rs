//! Maps of Pokémon Omega Ruby and Alpha Sapphire.
//!
//! The region is split into grids of map pieces: twelve large ones plus one
//! for each bigger town. The games never state where the grids are relative to
//! each other, but every transition between two of them names both sides, so
//! the layout follows from those.

use super::bch::{Bch, BchClip};
use super::rom::{Garc, Rom, leaves, package};
use crate::bytes::Bytes;
use crate::cast::readable;
use crate::scene::{Clip, Model, Texture};
use crate::text;
use crate::world::{Builder, Footprint, Layer, Motion, Piece, Place, World};
use anyhow::{Context, Result};
use glam::{EulerRot, Mat4, Quat, Vec3};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap, HashSet};

const PIECES: &str = "a/0/3/9";
const GRIDS: &str = "a/0/4/0";
const ZONES: &str = "a/0/1/3";
const AREAS: &str = "a/0/1/4";
const OBJECTS: &str = "a/0/2/3";
/// Parts of the swinging bridges in Fortree City
const BRIDGES: &str = "a/2/9/2";
/// Edge length of a map piece: 40 tiles of 18 units.
const PIECE: f32 = 720.0;
const TILE: f32 = 18.0;
const EMPTY: u16 = u16::MAX;
/// Entry that stands for all outdoor grids together.
pub const REGION: usize = usize::MAX;

struct Zone {
    area: usize,
    grid: usize,
    name: usize,
    /// Where the town map or a flight puts the player
    spot: Vec3,
    exits: Vec<Exit>,
}

/// A way to another zone.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Exit {
    zone: usize,
    index: usize,
    /// Walking on without a door
    open: bool,
    /// Direction of travel
    step: Vec3,
    at: Vec3,
}

struct Grid {
    width: usize,
    pieces: Vec<u16>,
}

pub struct Atlas {
    zones: Vec<Zone>,
    grids: Vec<Grid>,
    names: Vec<String>,
    /// Internal name of every map piece, like "world01_02_01"
    pieces: Vec<String>,
    /// Positions of the outdoor grids
    region: BTreeMap<usize, Vec3>,
}

pub struct Entry {
    pub grid: usize,
    pub group: &'static str,
    pub name: String,
}

fn archive<'a>(rom: &'a Rom, path: &str) -> Result<Garc<'a>> {
    Garc::parse(rom.data(rom.find(path).with_context(|| format!("{path} missing"))?))
}

fn signed(d: &[u8], p: usize) -> Result<f32> {
    Ok(d.u16_at(p)? as i16 as f32)
}

impl Zone {
    fn parse(d: &[u8]) -> Result<Self> {
        let (_, parts) = package(d).context("zone")?;
        let (head, things) = (*parts.first().context("zone header")?, *parts.get(1).context("zone contents")?);
        let word = |i: usize| head.u16_at(2 * i).map(usize::from);
        let (signs, people, ways) = (things.u8_at(4)?, things.u8_at(5)?, things.u8_at(6)?);
        let first = 12 + 0x14 * signs as usize + 0x30 * people as usize;
        let exits = (0..ways as usize).map(|i| Exit::parse(things.sub(first + 0x18 * i, 0x18)?));
        Ok(Self {
            area: word(1)?,
            grid: word(2)?,
            name: word(14)? & 0x1FF,
            spot: Vec3::new(signed(head, 44)?, signed(head, 46)?, signed(head, 48)?),
            exits: exits.collect::<Result<_>>()?,
        })
    }
}

impl Exit {
    fn parse(d: &[u8]) -> Result<Self> {
        let step = match d.u8_at(4)? {
            0 => Vec3::Z,
            1 => Vec3::NEG_Z,
            2 => Vec3::X,
            3 => Vec3::NEG_X,
            _ => Vec3::ZERO,
        };
        Ok(Self {
            zone: d.u16_at(0)? as usize,
            index: d.u16_at(2)? as usize,
            open: d.u8_at(5)? == 5,
            step: step * TILE,
            at: Vec3::new(signed(d, 8)?, signed(d, 10)?, signed(d, 12)?),
        })
    }
}

impl Grid {
    fn parse(d: &[u8]) -> Result<Self> {
        let (_, parts) = package(d).context("grid")?;
        let d = *parts.first().context("grid")?;
        let (width, height) = (d.u16_at(4)? as usize, d.u16_at(6)? as usize);
        let pieces = (0..width * height).map(|i| d.u16_at(8 + 2 * i)).collect::<Result<_>>()?;
        Ok(Self { width: width.max(1), pieces })
    }
}

/// Outdoor grids by the name of their pieces: regions, towns, routes and the
/// few open "dungeons" between them.
fn outdoors(piece: &str) -> bool {
    // Variants for events and single stories of Mauville
    const NOT: [&str; 7] = ["world13", "world14", "r110b", "c103_", "c103b", "c103c", "c108"];
    // Mt. Chimney is part of the region as a smaller model already.
    const ALSO: [&str; 2] = ["d106r0101", "kinomi"];
    let place = piece.split('_').next().unwrap_or_default();
    let digits = place.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    let plain = digits.bytes().take_while(u8::is_ascii_digit).count() >= 2 && !digits.contains(['r', 'g', 'p', 'f']);
    let kind = &place[..place.len() - digits.len()];
    ALSO.contains(&place) || (matches!(kind, "world" | "c" | "t" | "r") && plain && !NOT.iter().any(|n| piece.starts_with(n)))
}

impl Atlas {
    pub fn read(rom: &Rom) -> Result<Self> {
        let all = |path| -> Result<Vec<Vec<u8>>> {
            let g = archive(rom, path)?;
            Ok((0..g.members.len()).into_par_iter().map(|i| g.get(i).into_owned()).collect())
        };
        // The last file is a table, not a zone.
        let zones = all(ZONES)?;
        let zones: Vec<Zone> = zones.iter().map_while(|z| Zone::parse(z).ok()).collect();
        let grids = all(GRIDS)?.iter().map(|d| Grid::parse(d)).collect::<Result<_>>()?;
        let pieces = {
            let g = archive(rom, PIECES)?;
            let name = |i| {
                let d = g.get(i);
                let (_, parts) = package(&d)?;
                Bch::parse(parts.get(1)?).ok()?.model_names().into_iter().next()
            };
            (0..g.members.len()).into_par_iter().map(|i| name(i).unwrap_or_default()).collect()
        };
        let names = ["a/0/7/6", "a/0/7/3"].iter().find_map(|p| text::lines(&archive(rom, p).ok()?.get(90)).ok());
        let mut atlas = Self { zones, grids, names: names.unwrap_or_default(), pieces, region: BTreeMap::new() };
        atlas.region = atlas.layout();
        Ok(atlas)
    }

    fn first_piece(&self, grid: usize) -> &str {
        let id = self.grids.get(grid).and_then(|g| g.pieces.iter().find(|p| **p != EMPTY));
        id.and_then(|i| self.pieces.get(*i as usize)).map_or("", String::as_str)
    }

    /// Joins the outdoor grids along their transitions.
    fn layout(&self) -> BTreeMap<usize, Vec3> {
        let mut links = Vec::new();
        for z in &self.zones {
            for a in z.exits.iter().filter(|e| e.open) {
                let Some((to, b)) = self.zones.get(a.zone).and_then(|t| Some((t, t.exits.get(a.index)?))) else { continue };
                if to.grid == z.grid || z.grid == 0 || to.grid == 0 {
                    continue;
                }
                let outside = outdoors(self.first_piece(z.grid)) && outdoors(self.first_piece(to.grid));
                // On land the scenery has to fit. The sea is stretched where the
                // game cheats, and caves only help without any other way.
                let weight = match (outside, a.at.y < 0.0 || b.at.y < 0.0) {
                    (true, false) => 1.0,
                    (true, true) => 0.02,
                    _ => 0.002,
                };
                links.push(Link { from: z.grid, to: to.grid, offset: a.at + a.step - b.at, weight });
            }
        }
        let start = (0..self.grids.len()).find(|&g| self.first_piece(g).starts_with("world01"));
        let mut all = start.map_or_else(BTreeMap::new, |s| solve(s, &links));
        all.retain(|g, _| outdoors(self.first_piece(*g)));
        all
    }

    fn name(&self, zone: &Zone) -> Option<&str> {
        self.names.get(zone.name).map(String::as_str).filter(|n| readable(n) && *n != "???")
    }

    pub fn entries(&self) -> Vec<Entry> {
        let mut out = Vec::new();
        if self.region.len() > 1 {
            let count: usize = self.region.keys().map(|g| self.count(*g)).sum();
            out.push(Entry { grid: REGION, group: "Overworld", name: format!("Gesamte Overworld ({count} Teile)") });
        }
        for g in 1..self.grids.len() {
            let mut names: Vec<&str> = Vec::new();
            for z in self.zones.iter().filter(|z| z.grid == g) {
                names.extend(self.name(z).filter(|n| !names.contains(n)));
            }
            let count = self.count(g);
            if count == 0 || !self.zones.iter().any(|z| z.grid == g) {
                continue;
            }
            let piece = self.first_piece(g);
            let group = match piece.as_bytes().first() {
                _ if outdoors(piece) => "Außengebiete",
                _ if piece.starts_with("spbase") => "Geheimbasen",
                Some(b'd') => "Höhlen & Verstecke",
                Some(b'w') if !piece.starts_with("world") => "Unterwasser",
                _ => "Innenräume & Sonderkarten",
            };
            names.truncate(4);
            let name = if names.is_empty() { piece.to_owned() } else { names.join(", ") };
            let size = if count > 1 { format!(" ({count} Teile)") } else { String::new() };
            out.push(Entry { grid: g, group, name: format!("{g:03} {name}{size}") });
        }
        out
    }

    fn count(&self, grid: usize) -> usize {
        self.grids[grid].pieces.iter().filter(|p| **p != EMPTY).count()
    }

    pub fn load(&self, rom: &Rom, grid: usize) -> Result<World> {
        let grids: Vec<(usize, Vec3)> = if grid == REGION {
            self.region.iter().map(|(g, p)| (*g, *p)).collect()
        } else {
            vec![(grid, Vec3::ZERO)]
        };
        let (pieces, objects) = (archive(rom, PIECES)?, archive(rom, OBJECTS)?);
        let areas = archive(rom, AREAS)?;
        let mut cells: Vec<(usize, Vec<Piece>)> = grids
            .par_iter()
            .flat_map(|&(id, origin)| {
                let grid = &self.grids[id];
                let zone = self.zones.iter().find(|z| z.grid == id);
                let area = zone.and_then(|z| Area::read(&areas.get(z.area)).ok()).unwrap_or_default();
                let cells: Vec<usize> = (0..grid.pieces.len()).filter(|&i| grid.pieces[i] != EMPTY).collect();
                let load = |i: usize| {
                    let middle = Vec3::new((i % grid.width) as f32 + 0.5, 0.0, (i / grid.width) as f32 + 0.5) * PIECE;
                    let data = pieces.get(grid.pieces[i] as usize);
                    (id, area.piece(&data, &objects, origin, middle).unwrap_or_default())
                };
                cells.into_par_iter().map(load).collect::<Vec<_>>()
            })
            .collect();
        if let Some((id, origin)) = grids.iter().find(|g| self.first_piece(g.0).starts_with("c105_")) {
            cells.push((*id, self.bridges(rom, *id, *origin).unwrap_or_default()));
        }
        if grids.len() > 1 {
            // Routes continue as plain woods where a town has its own map. Their
            // trees would stand in the houses, and the ground would flicker.
            let mut town = Footprint::new(TILE);
            let (towns, mut rest): (Vec<_>, Vec<_>) = cells.iter_mut().partition(|c| self.is_town(c.0));
            towns.iter().flat_map(|c| &c.1).for_each(|p| town.add(p));
            rest.par_iter_mut().flat_map(|c| &mut c.1).for_each(|p| {
                town.cut(p, 3.0);
                p.transform.w_axis.y -= 1.0;
            });
        }
        let mut b = Builder::default();
        cells.into_iter().for_each(|c| b.cell(c.1));
        let mut world = b.finish();
        if grids.len() > 1 {
            world.places = self.places(&grids);
        }
        Ok(world)
    }

    /// The game builds these bridges from single logs, one for each tile.
    fn bridges(&self, rom: &Rom, grid: usize, origin: Vec3) -> Result<Vec<Piece>> {
        const SIDE: usize = 40;
        let (pieces, parts) = (archive(rom, PIECES)?, archive(rom, BRIDGES)?.get(0).into_owned());
        let (_, parts) = package(&parts).context("bridge parts")?;
        let part = |i: usize, at: Vec3| {
            let model = Area::default().object(parts.get(i)?, Mat4::from_translation(origin + at))?;
            Some(Piece { layer: Layer::Ground, ..model })
        };
        let grid = &self.grids[grid];
        let mut tiles = Vec::new();
        for id in grid.pieces.iter().filter(|p| **p != EMPTY) {
            let d = pieces.get(*id as usize);
            let (_, parts) = package(&d).context("map piece")?;
            let table = parts.first().context("tiles")?;
            tiles.push((0..SIDE * SIDE).map(|i| table.u32_at(4 + 4 * i)).collect::<Result<Vec<_>>>()?);
        }
        // The rope of the longest bridge is stored at its final position.
        let mut out: Vec<Piece> = part(4, Vec3::ZERO).into_iter().collect();
        for z in 0..SIDE {
            let row: Vec<u32> = tiles.iter().flat_map(|t| &t[z * SIDE..(z + 1) * SIDE]).copied().collect();
            for run in bridge_runs(&row) {
                let spot = |x: f32| Vec3::new(x * TILE, 0.0, (z as f32 + 0.5) * TILE);
                out.extend(run.clone().filter_map(|x| part(5, spot(x as f32 + 0.5))));
                if run.len() == 7 {
                    out.extend(part(6, spot((run.start + run.end) as f32 / 2.0)));
                }
            }
        }
        Ok(out)
    }

    /// Mauville is left out: its halls stand on the lawn of the routes.
    fn is_town(&self, grid: usize) -> bool {
        let n = self.first_piece(grid);
        (n.starts_with('c') || n.starts_with('t')) && !n.starts_with("c103")
    }

    fn places(&self, grids: &[(usize, Vec3)]) -> Vec<Place> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for (g, origin) in grids {
            for z in self.zones.iter().filter(|z| z.grid == *g) {
                if let Some(n) = self.name(z).filter(|n| seen.insert(*n)) {
                    out.push(Place { name: n.to_owned(), position: *origin + z.spot, radius: PIECE * 0.7 });
                }
            }
        }
        Place::sort(&mut out);
        out
    }
}

struct Link {
    from: usize,
    to: usize,
    offset: Vec3,
    weight: f32,
}

/// Positions of everything reachable from `start` that contradict the links as
/// little as possible.
fn solve(start: usize, links: &[Link]) -> BTreeMap<usize, Vec3> {
    let mut at = BTreeMap::from([(start, Vec3::ZERO)]);
    // A first guess along the most reliable way.
    loop {
        let open = links.iter().filter(|l| at.contains_key(&l.from) && !at.contains_key(&l.to));
        let Some(l) = open.max_by(|a, b| a.weight.total_cmp(&b.weight)) else { break };
        at.insert(l.to, at[&l.from] + l.offset);
    }
    for _ in 0..4000 {
        let mut sums: BTreeMap<usize, (Vec3, f32)> = BTreeMap::new();
        for l in links.iter().filter(|l| at.contains_key(&l.from) && at.contains_key(&l.to)) {
            for (node, wanted) in [(l.to, at[&l.from] + l.offset), (l.from, at[&l.to] - l.offset)] {
                let s = sums.entry(node).or_default();
                *s = (s.0 + wanted * l.weight, s.1 + l.weight);
            }
        }
        for (node, (sum, weight)) in sums.into_iter().filter(|(n, _)| *n != start) {
            let p = at.get_mut(&node).unwrap();
            *p = p.lerp(sum / weight, 0.8);
        }
    }
    at
}

/// Stretches of a tile row between two platforms that contain bridge tiles.
/// Where a path crosses below, the table only has the path.
fn bridge_runs(row: &[u32]) -> Vec<std::ops::Range<usize>> {
    const BRIDGE: u32 = 0x7020;
    const PLATFORM: u32 = 0x6020;
    const BLOCKED: u32 = 0x0100_0021;
    let mut out = Vec::new();
    let mut start = 0;
    for x in 0..=row.len() {
        if x == row.len() || matches!(row[x], PLATFORM | BLOCKED) {
            if row[start..x].contains(&BRIDGE) {
                out.push(start..x);
            }
            start = x + 1;
        }
    }
    out
}

/// Materials showing the sky ("sora"), a distant view ("enkei"), smoke
/// ("kemuri") or fog.
fn backdrop(m: &Model) -> Vec<usize> {
    // The last one is a stray arc of horizon west of Rustboro.
    let painted = |n: &str| ["enkei", "sora", "sky", "kemuri", "fog", "chip_steps01a1"].iter().any(|w| n.contains(w));
    let texture = |i: usize| m.materials[i].texture.is_some_and(|t| painted(&m.textures[t].name));
    (0..m.materials.len()).filter(|&i| painted(&m.materials[i].name) || texture(i)).collect()
}

/// Shared parts of all pieces of a grid.
#[derive(Default)]
struct Area {
    textures: HashMap<String, Texture>,
    clips: Vec<(String, BchClip)>,
    /// Object number to file with the model
    objects: HashMap<u32, usize>,
}

impl Area {
    fn read(d: &[u8]) -> Result<Self> {
        let (_, parts) = package(d).context("area")?;
        let table = *parts.first().context("object table")?;
        let count = table.u32_at(0)?.min(512) as usize;
        let objects = (0..count).filter_map(|i| {
            let e = 4 + 80 * i;
            Some((table.u16_at(e).ok()? as u32, table.u16_at(e + 2).ok()? as usize))
        });
        let objects = objects.collect();
        let mut files = Vec::new();
        parts[1..].iter().for_each(|p| leaves(p, &mut files));
        let files: Vec<Bch> = files.into_par_iter().filter_map(|f| Bch::parse(f).ok()).collect();
        let textures = files
            .par_iter()
            .flat_map_iter(|b| b.texture_names().into_iter().enumerate().filter_map(|(i, n)| Some((n, b.texture(i).ok()?))))
            .collect();
        let clips = files.iter().flat_map(Bch::clips).collect();
        Ok(Self { textures, clips, objects })
    }

    /// A map piece with its tall grass and objects. The ground is stored around
    /// its middle, objects relative to the corner of the grid.
    fn piece(&self, d: &[u8], models: &Garc, origin: Vec3, middle: Vec3) -> Result<Vec<Piece>> {
        let (_, parts) = package(d).context("map piece")?;
        let mut out = Vec::new();
        let mut find = |n: &str| self.textures.get(n).cloned();
        for part in [1, 5] {
            let Some(b) = parts.get(part).and_then(|p| Bch::parse(p).ok()) else { continue };
            for i in 0..b.model_names().len() {
                let model = b.model(i, &mut find)?;
                let own = self.clips.iter().filter(|c| c.0.starts_with(&model.name) && c.1.matches(&model) > 0);
                let motions = own.flat_map(|c| Motion::of_clip(&model, &c.1)).collect();
                let transform = Mat4::from_translation(origin + middle);
                out.push(Piece { backdrop: backdrop(&model), model, motions, transform, layer: Layer::Ground });
            }
        }
        let list = *parts.get(3).context("object list")?;
        for e in list.get(4..).unwrap_or(&[]).chunks_exact(44).take(list.u32_at(0)? as usize) {
            let v = |i: usize| -> Result<Vec3> { Ok(Vec3::new(e.f32_at(i)?, e.f32_at(i + 4)?, e.f32_at(i + 8)?)) };
            let (scale, turn, at) = (v(4)?, v(16)?, v(28)?);
            let Some(&file) = self.objects.get(&e.u32_at(0)?) else { continue };
            let transform = Mat4::from_scale_rotation_translation(
                scale,
                Quat::from_euler(EulerRot::ZYX, turn.z.to_radians(), turn.y.to_radians(), turn.x.to_radians()),
                origin + at,
            );
            out.extend(self.object(&models.get(file), transform));
        }
        Ok(out)
    }

    fn object(&self, d: &[u8], transform: Mat4) -> Option<Piece> {
        let mut files = Vec::new();
        leaves(d, &mut files);
        let files: Vec<Bch> = files.into_iter().filter_map(|f| Bch::parse(f).ok()).collect();
        let mut find = |n: &str| {
            let own = files.iter().find_map(|b| b.texture(b.texture_names().iter().position(|t| t == n)?).ok());
            own.or_else(|| self.textures.get(n).cloned())
        };
        let model = files.iter().find(|b| !b.model_names().is_empty())?.model(0, &mut find).ok()?;
        Some(Piece { backdrop: Vec::new(), model, motions: Vec::new(), transform, layer: Layer::Objects })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outdoor_names() {
        for n in ["world04_02_00", "c102_00_00", "c103a_01_00", "t107_00_00", "r110a_00_01", "r119_02_02", "kinomi_02_02"] {
            assert!(outdoors(n), "{n}");
        }
        for n in ["world13_07_02", "c105r0101_00_00", "t102pc0101_00_00", "c108gym0101_00_00", "d101r0101_00_00", "w124_00_00", "battle01_00_00", ""] {
            assert!(!outdoors(n), "{n}");
        }
    }

    #[test]
    fn exits_know_direction_and_target() {
        let mut d = [24u16, 1, 0x0503, 0, 1449, 0xFFF7, 1809].map(u16::to_le_bytes).concat();
        d.resize(24, 0);
        let e = Exit::parse(&d).unwrap();
        assert_eq!((e.zone, e.index, e.open, e.step), (24, 1, true, Vec3::NEG_X * TILE));
        assert_eq!(e.at, Vec3::new(1449.0, -9.0, 1809.0));
    }

    #[test]
    fn bridges_cross_paths() {
        let (b, p, wall, path) = (0x7020, 0x6020, 0x0100_0021, 0x20);
        assert_eq!(bridge_runs(&[wall, path, wall, p, b, b, path, b, p, b, wall]), [4..8, 9..10]);
    }

    #[test]
    fn unreliable_links_take_the_error() {
        let link = |from, to, x, weight| Link { from, to, offset: Vec3::X * x, weight };
        // A round trip that misses its start by 30 units.
        let at = solve(1, &[link(1, 2, 100.0, 1.0), link(2, 3, 100.0, 1.0), link(3, 1, -170.0, 0.01)]);
        assert!((at[&2].x - 100.0).abs() < 0.5 && (at[&3].x - 200.0).abs() < 1.0, "{at:?}");
    }
}
