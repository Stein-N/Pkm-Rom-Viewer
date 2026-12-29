//! Maps of Pokémon Omega Ruby and Alpha Sapphire.
//!
//! The region is split into grids of map pieces: twelve large ones plus one
//! for each bigger town. The games never state where the grids are relative to
//! each other, but every transition between two of them names both sides, so
//! the layout follows from those. It has contradictions, which [`crate::seam`]
//! hides.

use super::bch::{Bch, BchClip};
use super::data::layout::{self, OnRail};
use super::data::{Pair, Places, places, rails};
use super::names::text_archives;
use super::rom::{Garc, Rom, leaves, package};
use crate::bytes::Bytes;
use crate::cast::readable;
use crate::scene::{Clip, Model, Texture};
use crate::text;
use crate::seam::{Claim, Ground, Owners, Sheet};
use crate::world::{Builder, FieldGrid, Layer, Motion, Piece, Place, World};
use crate::once::once;
use anyhow::{Context, Result};
use glam::{EulerRot, Mat4, Quat, Vec3};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, OnceLock};

/// Mauville's roof garden
const ROOF: &str = "c103c";
/// Parts of the swinging bridges in Fortree City
const BRIDGES: &str = "a/2/9/2";
/// Edge length of a map piece: 40 tiles of 18 units.
const PIECE: f32 = 720.0;
const TILE: f32 = 18.0;
/// Tiles along the edge of a piece
const SIDE: usize = 40;
const EMPTY: u16 = u16::MAX;
/// Entry that stands for all outdoor grids together.
pub const REGION: usize = usize::MAX;

struct Zone {
    area: usize,
    grid: usize,
    name: usize,
    /// Where the town map or a flight puts the player
    spot: Vec3,
    /// The same on a curve
    rail: Option<OnRail>,
    exits: Vec<Exit>,
}

/// A way to another zone.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Exit {
    zone: usize,
    index: usize,
    /// Walking on without a door
    open: bool,
    /// Walking on where only maps under the open sky meet
    near: bool,
    /// Where it is on a curve
    rail: Option<OnRail>,
    /// Direction of travel
    step: Vec3,
    at: Vec3,
}

#[derive(Clone)]
struct Grid {
    width: usize,
    pieces: Vec<u16>,
}

pub struct Atlas {
    files: Places,
    zones: Vec<Zone>,
    grids: Vec<Grid>,
    /// X and Y use the same few rooms for the gates between their maps.
    gates: bool,
    /// Ground of the grids with curved ways, whose own fields are all empty
    curved: HashMap<usize, Vec<Option<bool>>>,
    names: Vec<String>,
    /// Internal name of every map piece, like "world01_02_01"
    pieces: Vec<String>,
    /// Tile attributes of outdoor pieces
    tiles: HashMap<u16, Vec<u32>>,
    region: OnceLock<Region>,
}

/// All outdoor grids in one landscape.
struct Region {
    grids: BTreeMap<usize, Sheet>,
    grounds: BTreeMap<usize, Ground>,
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
    fn parse(d: &[u8], pair: Pair) -> Result<Self> {
        let (_, parts) = package(d).context("zone")?;
        let (head, things) = (*parts.first().context("zone header")?, *parts.get(1).context("zone contents")?);
        let word = |i: usize| head.u16_at(2 * i).map(usize::from);
        let (signs, people, ways) = (things.u8_at(4)?, things.u8_at(5)?, things.u8_at(6)?);
        let first = 12 + 0x14 * signs as usize + 0x30 * people as usize;
        let exits = (0..ways as usize).map(|i| Exit::parse(things.sub(first + 0x18 * i, 0x18)?));
        // X and Y have long numbers there. Bit 4 before them says that it is a line.
        let xy = pair == Pair::XY;
        let spot = if xy { [44, 48, 52] } else { [44, 46, 48] }.map(|p| signed(head, p));
        let on_line = |at: usize| Some((head.i32_at(at).ok()? as f32 / TILE).floor() as i16);
        let rail = (xy && head.u16_at(42)? & 0x10 != 0).then(|| Some(OnRail { line: head.u32_at(44).ok()?, x: on_line(48)?, y: on_line(52)? })).flatten();
        let [x, y, z] = spot;
        Ok(Self {
            area: word(1)?,
            grid: word(2)?,
            name: word(14)? & 0x1FF,
            spot: Vec3::new(x?, y?, z?),
            rail,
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
            near: matches!(d.u8_at(5)?, 3 | 7),
            rail: OnRail::parse(d, 6, 8, false),
            step: step * TILE,
            at: Vec3::new(signed(d, 8)?, signed(d, 10)?, signed(d, 12)?),
        })
    }
}

/// Finds the places of exits that are given along a curve, and what one can
/// walk on in the grids that have nothing else.
fn place_on_curves(rom: &Rom, files: Places, zones: &Vec<Vec<u8>>, grids: &[Vec<u8>], out: &mut [Zone]) -> HashMap<usize, Vec<Option<bool>>> {
    let zones = layout::Zone::all(zones);
    let grids: Vec<layout::Grid> = grids.iter().map(|d| layout::Grid::parse(d).unwrap_or_default()).collect();
    let rails = rails(rom, &zones, &grids, files.pieces);
    for z in out {
        let Some(r) = rails.get(&z.grid) else { continue };
        if let Some(s) = z.rail.and_then(|on| r.spot(on)) {
            z.spot = s.at.into();
        }
        z.exits.iter_mut().for_each(|e| {
            let Some(s) = e.rail.and_then(|on| r.spot(on)) else { return };
            let step = Vec3::new(s.right[0], 0.0, s.right[1]) * e.step.x + Vec3::new(s.down[0], 0.0, s.down[1]) * e.step.z;
            (e.at, e.step) = (s.at.into(), step);
        });
    }
    rails.iter().filter(|(g, r)| r.covers(&grids[**g])).map(|(g, r)| (*g, r.fields(&grids[*g]))).collect()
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
    // Variants for events and single stories of Mauville, and of Geosenge Town and
    // Anistar City in X and Y
    const NOT: [&str; 10] = ["world13", "world14", "r110b", "c103_", "c103b", "c103c", "c108", "t04a", "t04b", "t05a"];
    // Mt. Chimney is part of the region as a smaller model already.
    const ALSO: [&str; 2] = ["d106r0101", "kinomi"];
    let place = piece.split('_').next().unwrap_or_default();
    let digits = place.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    let plain = digits.bytes().take_while(u8::is_ascii_digit).count() >= 2 && !digits.contains(['r', 'g', 'p', 'f']);
    let kind = &place[..place.len() - digits.len()];
    ALSO.contains(&place) || (matches!(kind, "world" | "map" | "c" | "t" | "r") && plain && !NOT.iter().any(|n| piece.starts_with(n)))
}

impl Atlas {
    pub fn read(rom: &Rom, pair: Pair) -> Result<Self> {
        let files = places(pair);
        let all = |path| -> Result<Vec<Vec<u8>>> {
            let g = archive(rom, path)?;
            Ok((0..g.members.len()).into_par_iter().map(|i| g.get(i).into_owned()).collect())
        };
        // The last file is a table, not a zone.
        let files_of_zones = all(files.zones)?;
        let mut zones: Vec<Zone> = files_of_zones.iter().map_while(|z| Zone::parse(z, pair).ok()).collect();
        let files_of_grids = all(files.grids)?;
        let grids = files_of_grids.iter().map(|d| Grid::parse(d)).collect::<Result<_>>()?;
        let gates = pair == Pair::XY;
        let curved = if gates { place_on_curves(rom, files, &files_of_zones, &files_of_grids, &mut zones) } else { HashMap::new() };
        let g = archive(rom, files.pieces)?;
        let read = |i: usize| {
            let d = g.get(i);
            let (_, parts) = package(&d)?;
            let name = Bch::parse(parts.get(1)?).ok()?.model_names().into_iter().next()?;
            let used = outdoors(&name) || name.starts_with(ROOF);
            let tiles = used.then(|| parts[0].get(4..4 + 4 * SIDE * SIDE)).flatten();
            Some((name, tiles.map(|t| t.as_chunks::<4>().0.iter().map(|w| u32::from_le_bytes(*w)).collect())))
        };
        let found: Vec<(String, Option<Vec<u32>>)> =
            (0..g.members.len()).into_par_iter().map(|i| read(i).unwrap_or_default()).collect();
        let (mut pieces, mut tiles) = (Vec::new(), HashMap::new());
        for (i, (name, t)) in found.into_iter().enumerate() {
            pieces.push(name);
            tiles.extend(t.map(|t| (i as u16, t)));
        }
        // The list of places is the one with the routes.
        let is_places = |l: &Vec<String>| l.iter().filter(|n| n.starts_with("Route ")).count() > 15 && l.iter().all(|n| n.chars().count() < 40);
        let names = text_archives(pair).iter().find_map(|p| {
            let g = archive(rom, p).ok()?;
            (0..g.members.len()).filter_map(|i| text::lines(&g.get(i)).ok()).find(is_places)
        });
        Ok(Self { files, zones, grids, gates, curved, names: names.unwrap_or_default(), pieces, tiles, region: OnceLock::new() })
    }

    /// Test maps without a place of their own use the first grid, if it is a room.
    fn placeholder(&self, grid: usize) -> bool {
        grid == 0 && !outdoors(self.first_piece(0))
    }

    fn first_piece(&self, grid: usize) -> &str {
        let id = self.grids.get(grid).and_then(|g| g.pieces.iter().find(|p| **p != EMPTY));
        id.and_then(|i| self.pieces.get(*i as usize)).map_or("", String::as_str)
    }

    /// Attribute of the tile at a position of a grid.
    fn tile(&self, grid: usize, at: Vec3) -> Option<u32> {
        let g = &self.grids[grid];
        let (x, z) = ((at.x / TILE).floor() as i32, (at.z / TILE).floor() as i32);
        if x < 0 || z < 0 || x as usize >= g.width * SIDE {
            return None;
        }
        let (x, z) = (x as usize, z as usize);
        let piece = g.pieces.get(z / SIDE * g.width + x / SIDE)?;
        self.tiles.get(piece)?.get(z % SIDE * SIDE + x % SIDE).copied()
    }

    fn ground(&self, grid: usize) -> Ground {
        const BLOCKED: u32 = 1;
        let g = &self.grids[grid];
        let (width, height) = (g.width * SIDE, g.pieces.len() / g.width * SIDE);
        let middle = |i: usize| Vec3::new((i % width) as f32 + 0.5, 0.0, (i / width) as f32 + 0.5) * TILE;
        if let Some(fields) = self.curved.get(&grid) {
            // Everything near the ways belongs to them, such as the houses beside a street.
            return Ground::new(width, &fields.iter().map(|f| Some(*f == Some(true))).collect::<Vec<_>>());
        }
        let tiles = (0..width * height).map(|i| self.tile(grid, middle(i)).map(|t| t & BLOCKED == 0));
        Ground::new(width, &tiles.collect::<Vec<_>>())
    }

    /// Transitions between grids. Both sides name the first blocked tile
    /// behind the exit.
    fn links(&self) -> Vec<Link> {
        const WATER: u32 = 6;
        let mut links = Vec::new();
        // Rooms that several maps use are a place of their own for each of them.
        let room = |zone: usize, grid: usize, outside: bool| if self.gates && !outside { self.grids.len() + zone } else { grid };
        for (n, z) in self.zones.iter().enumerate() {
            for a in z.exits.iter().filter(|e| e.open || self.gates && e.near) {
                let Some((to, b)) = self.zones.get(a.zone).and_then(|t| Some((t, t.exits.get(a.index)?))) else { continue };
                if to.grid == z.grid || self.placeholder(z.grid) || self.placeholder(to.grid) {
                    continue;
                }
                let (here, there) = (outdoors(self.first_piece(z.grid)), outdoors(self.first_piece(to.grid)));
                let outside = here && there;
                if !a.open && !outside {
                    continue;
                }
                let sea = |g, p| self.tile(g, p).is_some_and(|t| t & 7 == WATER);
                // Land routes should keep their shape. The sea can be stretched
                // and caves only help without any other way.
                let weight = match (outside, sea(z.grid, a.at - a.step) && sea(to.grid, b.at + a.step)) {
                    (true, false) => 1.0,
                    (true, true) => 0.1,
                    _ => 0.01,
                };
                links.push(Link { from: room(n, z.grid, here), to: room(a.zone, to.grid, there), exit: a.at - a.step, entry: b.at, weight, outside });
            }
        }
        links
    }

    fn region(&self) -> &Region {
        once(&self.region, || self.join())
    }

    /// Puts the outdoor grids together.
    fn join(&self) -> Region {
        let links = self.links();
        let start = (0..self.grids.len()).find(|&g| self.first_piece(g).starts_with("world01") || self.first_piece(g).starts_with("map01"));
        let Some(start) = start else { return Region { grids: BTreeMap::new(), grounds: BTreeMap::new() } };
        let mut at = solve(start, &links);
        at.retain(|g, _| outdoors(self.first_piece(*g)));
        let mut grounds: BTreeMap<usize, Ground> = at.keys().map(|g| (*g, self.ground(*g))).collect();
        spread(start, &mut at, &links, &grounds);
        let mut grids: BTreeMap<usize, Sheet> =
            at.iter().map(|(g, p)| (*g, Sheet { origin: *p, pins: Vec::new() })).collect();
        // Both sides give way, the larger map more than the smaller one.
        for l in links.iter().filter(|l| l.outside) {
            let (Some(a), Some(b)) = (at.get(&l.from), at.get(&l.to)) else { continue };
            let gap = (*b + l.entry) - (*a + l.exit);
            let (na, nb) = (self.count(l.from) as f32, self.count(l.to) as f32);
            grids.get_mut(&l.from).unwrap().pins.push((l.exit, gap * na / (na + nb)));
            grids.get_mut(&l.to).unwrap().pins.push((l.entry, -gap * nb / (na + nb)));
        }
        self.roof(&mut grids, &mut grounds);
        Region { grids, grounds }
    }

    /// Mauville is one large building. Seen from outside it shows its roof
    /// garden, which is a separate map of the same width.
    fn roof(&self, grids: &mut BTreeMap<usize, Sheet>, grounds: &mut BTreeMap<usize, Ground>) {
        // The eaves are 47 units below the garden and there are no walls, so
        // they have to rest on the ground.
        const HEIGHT: f32 = 50.0;
        let find = |name: &str| (0..self.grids.len()).find(|&g| self.first_piece(g).starts_with(name));
        let (Some(hall), Some(top)) = (find("c103a"), find(ROOF)) else { return };
        let ground = self.ground(top);
        let middle = |g: &Ground| {
            let [a, b, c, d] = g.bounds()?;
            Some(Vec3::new((a + c + 1) as f32, 0.0, (b + d + 1) as f32) * TILE / 2.0)
        };
        let (Some(sheet), Some(from), Some(to)) = (grids.get(&hall), middle(&ground), grounds.get(&hall).and_then(middle)) else {
            return;
        };
        let origin = sheet.place(to) - from + Vec3::Y * HEIGHT;
        grids.insert(top, Sheet { origin, pins: Vec::new() });
        grounds.insert(top, ground);
    }

    fn name(&self, zone: &Zone) -> Option<&str> {
        self.names.get(zone.name).map(String::as_str).filter(|n| readable(n) && *n != "???")
    }

    pub fn entries(&self) -> Vec<Entry> {
        let mut out = Vec::new();
        let outside = (0..self.grids.len()).filter(|&g| outdoors(self.first_piece(g)));
        let count: usize = outside.map(|g| self.count(g)).sum();
        if count > 1 {
            out.push(Entry { grid: REGION, group: "Overworld", name: format!("Gesamte Overworld ({count} Teile)") });
        }
        for g in (0..self.grids.len()).filter(|g| !self.placeholder(*g)) {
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

    /// Text with the name of a place by its number
    pub fn place_names(&self) -> &[String] {
        &self.names
    }

    /// `only` picks pieces by column and row.
    pub fn load(&self, rom: &Rom, grid: usize, only: &(dyn Fn(usize, usize) -> bool + Sync)) -> Result<World> {
        let whole = (grid == REGION).then(|| self.region());
        let grids: Vec<usize> = whole.map_or_else(|| vec![grid], |r| r.grids.keys().copied().collect());
        let (pieces, objects) = (archive(rom, self.files.pieces)?, archive(rom, self.files.objects)?);
        let areas = archive(rom, self.files.areas)?;
        let mut cells: Vec<(usize, Vec<Piece>)> = grids
            .par_iter()
            .flat_map(|&id| {
                let grid = &self.grids[id];
                let zone = self.zones.iter().find(|z| z.grid == id);
                let area = zone.and_then(|z| Area::read(&areas.get(z.area)).ok()).unwrap_or_default();
                let cells: Vec<usize> = (0..grid.pieces.len()).filter(|&i| grid.pieces[i] != EMPTY && only(i % grid.width, i / grid.width)).collect();
                let load = |i: usize| {
                    let middle = Vec3::new((i % grid.width) as f32 + 0.5, 0.0, (i / grid.width) as f32 + 0.5) * PIECE;
                    let data = pieces.get(grid.pieces[i] as usize);
                    let mut list = area.piece(&data, &objects, middle).unwrap_or_default();
                    if self.gates {
                        list.iter_mut().for_each(|p| p.backdrop.extend(void(&p.model)));
                    }
                    (id, list)
                };
                cells.into_par_iter().map(load).collect::<Vec<_>>()
            })
            .collect();
        if let Some(id) = grids.iter().find(|g| self.first_piece(**g).starts_with("c105_")) {
            cells.push((*id, self.bridges(rom, *id).unwrap_or_default()));
        }
        let mut owners = None;
        if let Some(r) = whole {
            let claims = r.grids.iter().map(|(g, sheet)| {
                let name = self.first_piece(*g);
                // Of the roof garden only the building itself counts, and of
                // the halls below only the gates that stick out.
                let (lead, limit) = match name {
                    _ if name.starts_with(ROOF) => (100, Some(6)),
                    _ if name.starts_with("c103a") => (2, Some(2)),
                    _ if name.starts_with(['c', 't']) => (2, None),
                    _ => (0, None),
                };
                Claim { id: *g as u16, sheet, ground: &r.grounds[g], lead, limit }
            });
            let owners = Arc::clone(owners.insert(Arc::new(Owners::new(&claims.collect::<Vec<_>>(), TILE))));
            cells.par_iter_mut().flat_map(|(g, list)| list.par_iter_mut().map(|p| (*g, p))).for_each(|(g, p)| {
                p.bake();
                let sheet = &r.grids[&g];
                p.model.vertices.iter_mut().for_each(|v| v.pos = sheet.place(v.pos.into()).to_array());
                owners.trim(p, g as u16);
                if self.first_piece(g).starts_with(ROOF) {
                    // The lawn far below belongs to the view from the garden.
                    p.keep(|t| t.iter().any(|v| v.y > sheet.origin.y - 100.0));
                }
            });
        }
        let mut b = Builder::default();
        cells.into_iter().for_each(|c| b.cell(c.1));
        let mut world = b.finish();
        world.grids = match whole {
            Some(r) => {
                world.places = self.places(r);
                r.grids.iter().map(|(g, sheet)| {
                    let (sheet, owners, id) = (sheet.clone(), owners.clone(), *g as u16);
                    let shown = Arc::new(move |p| owners.as_ref().is_none_or(|o: &Arc<Owners>| o.shows(p, id)));
                    FieldGrid { matrix: *g, unit: TILE, place: Arc::new(move |p| sheet.place(p)), shown }
                }).collect()
            }
            None => vec![FieldGrid::alone(grid, TILE)],
        };
        world.matrix = Some(grid);
        Ok(world)
    }

    /// The game builds these bridges from single logs, one for each tile.
    fn bridges(&self, rom: &Rom, grid: usize) -> Result<Vec<Piece>> {
        let (pieces, parts) = (archive(rom, self.files.pieces)?, archive(rom, BRIDGES)?.get(0).into_owned());
        let (_, parts) = package(&parts).context("bridge parts")?;
        let part = |i: usize, at: Vec3| {
            let model = Area::default().object(parts.get(i)?, Mat4::from_translation(at))?;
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

    fn places(&self, region: &Region) -> Vec<Place> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for (g, sheet) in &region.grids {
            for z in self.zones.iter().filter(|z| z.grid == *g) {
                if let Some(n) = self.name(z).filter(|n| seen.insert(*n)) {
                    out.push(Place { name: n.to_owned(), position: sheet.place(z.spot), radius: PIECE * 0.7 });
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
    /// The same spot, seen from both grids
    exit: Vec3,
    entry: Vec3,
    weight: f32,
    /// Between two outdoor grids
    outside: bool,
}

impl Link {
    fn offset(&self) -> Vec3 {
        self.exit - self.entry
    }
}

/// Positions of everything reachable from `start` that contradict the links as
/// little as possible.
fn solve(start: usize, links: &[Link]) -> BTreeMap<usize, Vec3> {
    let mut at = BTreeMap::from([(start, Vec3::ZERO)]);
    // A first guess along the most reliable way.
    loop {
        let open = links.iter().filter(|l| at.contains_key(&l.from) && !at.contains_key(&l.to));
        let Some(l) = open.max_by(|a, b| a.weight.total_cmp(&b.weight)) else { break };
        at.insert(l.to, at[&l.from] + l.offset());
    }
    for _ in 0..3000 {
        let mut sums: BTreeMap<usize, (Vec3, f32)> = BTreeMap::new();
        for l in links.iter().filter(|l| at.contains_key(&l.from) && at.contains_key(&l.to)) {
            for (node, wanted) in [(l.to, at[&l.from] + l.offset()), (l.from, at[&l.to] - l.offset())] {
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

/// Moves grids in whole tiles until walkable ground no longer overlaps, as far
/// as the links allow.
fn spread(start: usize, at: &mut BTreeMap<usize, Vec3>, links: &[Link], grounds: &BTreeMap<usize, Ground>) {
    at.values_mut().for_each(|p| (p.x, p.z) = ((p.x / TILE).round() * TILE, (p.z / TILE).round() * TILE));
    let ids: Vec<usize> = at.keys().copied().collect();
    let cost = |at: &BTreeMap<usize, Vec3>, id: usize, p: Vec3| {
        let near = links.iter().filter(|l| l.outside && (l.from == id || l.to == id));
        let strain = near.filter_map(|l| {
            let (a, b) = if l.from == id { (p, *at.get(&l.to)?) } else { (*at.get(&l.from)?, p) };
            let gap = (b - a - l.offset()) / TILE;
            Some(l.weight * 0.5 * (gap.x * gap.x + gap.z * gap.z))
        });
        let clash = ids.iter().filter(|o| **o != id).map(|o| {
            let d = (at[o] - p) / TILE;
            grounds[&id].conflicts(&grounds[o], d.x.round() as i32, d.z.round() as i32) as f32
        });
        strain.sum::<f32>() + clash.sum::<f32>()
    };
    for _ in 0..40 {
        let mut moved = false;
        for step in [6.0, 2.0, 1.0] {
            for &id in ids.iter().filter(|i| **i != start) {
                let here = at[&id];
                let mut best = (cost(at, id, here), here);
                for d in [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z] {
                    let p = here + d * step * TILE;
                    let c = cost(at, id, p);
                    if c < best.0 - 1e-3 {
                        best = (c, p);
                    }
                }
                moved |= best.1 != here;
                at.insert(id, best.1);
            }
        }
        if !moved {
            break;
        }
    }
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

/// Materials without a picture that are black all over. X and Y cover what lies
/// beyond a map with them.
fn void(m: &Model) -> Vec<usize> {
    let black = |i: u32| m.vertices.get(i as usize).is_some_and(|v| v.color[..3].iter().all(|c| *c < 0.03));
    let whole = |i: usize| {
        let mut of = m.meshes.iter().filter(|s| s.material == i).peekable();
        of.peek().is_some() && of.all(|s| m.indices.get(s.indices.start as usize..s.indices.end as usize).is_some_and(|l| l.iter().all(|v| black(*v))))
    };
    (0..m.materials.len()).filter(|&i| m.materials[i].texture.is_none() && whole(i)).collect()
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
    fn piece(&self, d: &[u8], models: &Garc, middle: Vec3) -> Result<Vec<Piece>> {
        let (_, parts) = package(d).context("map piece")?;
        let mut out = Vec::new();
        let mut find = |n: &str| self.textures.get(n).cloned();
        for part in [1, 5] {
            let Some(b) = parts.get(part).and_then(|p| Bch::parse(p).ok()) else { continue };
            for i in 0..b.model_names().len() {
                let model = b.model(i, &mut find)?;
                let own = self.clips.iter().filter(|c| c.0.starts_with(&model.name) && c.1.matches(&model) > 0);
                let motions = own.flat_map(|c| Motion::of_clip(&model, &c.1)).collect();
                let transform = Mat4::from_translation(middle);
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
                at,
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
    fn crowded_grids_move_apart() {
        let open = Ground::new(4, &[Some(true); 16]);
        let links = [Link { from: 1, to: 2, exit: Vec3::X * 2.0 * TILE, entry: Vec3::ZERO, weight: 0.1, outside: true }];
        let mut at = solve(1, &links);
        assert_eq!(at[&2].x, 2.0 * TILE);
        spread(1, &mut at, &links, &BTreeMap::from([(1, open.clone()), (2, open)]));
        assert!(at[&2].x >= 4.0 * TILE, "{at:?}");
    }

    #[test]
    fn unreliable_links_take_the_error() {
        let link = |from, to, x, weight| Link { from, to, exit: Vec3::X * x, entry: Vec3::ZERO, weight, outside: true };
        // A round trip that misses its start by 30 units.
        let at = solve(1, &[link(1, 2, 100.0, 1.0), link(2, 3, 100.0, 1.0), link(3, 1, -170.0, 0.01)]);
        assert!((at[&2].x - 100.0).abs() < 0.5 && (at[&3].x - 200.0).abs() < 1.0, "{at:?}");
    }
}
