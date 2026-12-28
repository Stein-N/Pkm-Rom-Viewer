//! Maps of Pokémon Black and White, put together from their pieces.
//!
//! A matrix is a grid of map pieces. Zones cover parts of it and name the
//! place and its area; the area selects textures, buildings and animations.

use super::nitro::{self, TexSet};
use super::rom::{Rom, decompress, embedded, narc};
use super::anim;
use crate::bytes::Bytes;
use crate::scene::Model;
use crate::text;
use crate::world::{Builder, Layer, Motion, Piece, Place, World};
use anyhow::{Context, Result};
use glam::{Mat4, Vec3};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::OnceLock;

/// Member of the text archive with the names of all places
pub fn places(rom: &Rom) -> usize {
    if rom.code.starts_with("IRE") || rom.code.starts_with("IRD") { 109 } else { 89 }
}

/// Edge length of a map piece: 32 tiles of 16 units.
pub const PIECE: f32 = 512.0;
const EMPTY: u32 = u32::MAX;
const SEASONS: [&str; 4] = ["Frühling", "Sommer", "Herbst", "Winter"];

#[derive(Clone, Copy, Debug)]
struct Zone {
    area: usize,
    matrix: usize,
    name: usize,
}

#[derive(Clone, Copy, Debug)]
struct Area {
    buildings: usize,
    textures: usize,
    scroll: usize,
    pattern: usize,
    outside: bool,
    look: u8,
}

struct Matrix {
    width: usize,
    pieces: Vec<u32>,
    zones: Vec<u32>,
}

/// Tables that connect the pieces of all maps.
pub struct Atlas {
    zones: Vec<Zone>,
    areas: Vec<Area>,
    matrices: Vec<Matrix>,
    names: Vec<String>,
}

/// A map that can be opened.
pub struct Entry {
    pub matrix: usize,
    pub group: &'static str,
    pub name: String,
}

fn archive<'a>(rom: &'a Rom, path: &str) -> Result<Vec<&'a [u8]>> {
    narc(file(rom, path)?)
}
fn file<'a>(rom: &'a Rom, path: &str) -> Result<&'a [u8]> {
    let i = rom.find_role(path).with_context(|| format!("{path} missing"))?;
    Ok(rom.data(i))
}

impl Matrix {
    fn parse(d: &[u8]) -> Result<Self> {
        let (zoned, width, height) = (d.u32_at(0)? != 0, d.u16_at(4)? as usize, d.u16_at(6)? as usize);
        let grid = |at: usize| (0..width * height).map(|i| d.u32_at(at + 4 * i)).collect::<Result<Vec<_>>>();
        let zones = if zoned { grid(8 + 4 * width * height)? } else { Vec::new() };
        Ok(Self { width: width.max(1), pieces: grid(8)?, zones })
    }
}

impl Area {
    fn parse(i: usize, d: &[u8]) -> Self {
        // Outside areas come first, four seasons each, and share a pack.
        const FIRST: usize = 2;
        const INSIDE: usize = 210;
        let buildings = if d[6] == 1 { i.saturating_sub(FIRST) / 4 } else { i.saturating_sub(INSIDE) };
        Self {
            buildings,
            textures: u16::from_le_bytes([d[2], d[3]]) as usize,
            scroll: d[4] as usize,
            pattern: d[5] as usize,
            outside: d[6] == 1,
            look: d[7],
        }
    }
}

impl Atlas {
    pub fn read(rom: &Rom) -> Result<Self> {
        let headers = *archive(rom, "a/0/1/2")?.first().context("zone headers")?;
        let zones = headers.chunks_exact(48).map(|h| {
            let word = |i: usize| u16::from_le_bytes([h[2 * i], h[2 * i + 1]]) as usize;
            Zone { area: word(1), matrix: word(2), name: word(13) & 0xFF }
        });
        let areas = file(rom, "a/0/1/3")?.chunks_exact(10).enumerate().map(|(i, d)| Area::parse(i, d)).collect();
        let matrices = archive(rom, "a/0/0/9")?.into_iter().map(Matrix::parse).collect::<Result<_>>()?;
        let names = archive(rom, "a/0/0/2")?.get(places(rom)).and_then(|d| text::lines(d).ok()).unwrap_or_default();
        Ok(Self { zones: zones.collect(), areas, matrices, names })
    }

    fn name(&self, zone: usize) -> Option<&str> {
        let n = self.names.get(self.zones.get(zone)?.name)?;
        crate::cast::readable(n).then_some(n.as_str())
    }

    /// The zone of a map without its own zone grid.
    fn owner(&self, matrix: usize) -> Option<usize> {
        self.zones.iter().position(|z| z.matrix == matrix)
    }

    pub fn entries(&self) -> Vec<Entry> {
        let mut out = Vec::new();
        for (i, m) in self.matrices.iter().enumerate() {
            let count = m.pieces.iter().filter(|p| **p != EMPTY).count();
            let Some(owner) = self.owner(i).filter(|_| count > 0) else { continue };
            if !m.zones.is_empty() {
                // Special zones use a copy of the big map.
                if !self.matrices[..i].iter().any(|o| o.pieces == m.pieces) {
                    out.push(Entry { matrix: i, group: "Overworld", name: format!("Gesamte Overworld ({count} Teile)") });
                }
                continue;
            }
            let outside = self.zones.get(owner).and_then(|z| self.areas.get(z.area)).is_some_and(|a| a.outside);
            let group = if outside { "Höhlen & Außenbereiche" } else { "Innenräume" };
            let name = self.name(owner).unwrap_or("Unbenannt");
            let size = if count > 1 { format!(" ({count} Teile)") } else { String::new() };
            out.push(Entry { matrix: i, group, name: format!("{i:03} {name}{size}") });
        }
        out
    }

    /// Records of an area for spring to winter follow each other.
    fn seasonal(&self, area: usize, season: usize) -> usize {
        let look = |i: usize| self.areas.get(i).map(|a| (a.look, a.outside));
        let base = look(area);
        let varies = base.is_some_and(|(l, o)| l % 4 == 0 && (1..4).all(|s| look(area + s as usize) == Some((l + s, o))));
        if varies { area + season.min(3) } else { area }
    }

    /// Areas to try for a cell, the most likely one first.
    fn areas_near(&self, m: &Matrix, matrix: usize, cell: usize) -> Vec<usize> {
        let at = |i: usize| ((i % m.width) as i64, (i / m.width) as i64);
        let (x, y) = at(cell);
        let mut near: Vec<_> = m
            .zones
            .iter()
            .enumerate()
            .filter_map(|(i, z)| {
                let (a, b) = at(i);
                Some(((a - x).pow(2) + (b - y).pow(2), self.zones.get(*z as usize)?.area))
            })
            .collect();
        near.sort();
        let mut out: Vec<usize> = Vec::new();
        // Some pieces belong to another zone of the same map, or to none.
        let same = self.zones.iter().filter(|z| z.matrix == matrix).map(|z| z.area);
        for a in near.into_iter().map(|n| n.1).chain(same).chain(0..self.areas.len()) {
            if !out.contains(&a) {
                out.push(a);
            }
        }
        out
    }

    /// Ground textures of a map piece, unless no map uses the piece.
    pub fn ground_textures(&self, rom: &Rom, piece: usize, ground: &[u8]) -> Option<TexSet> {
        let (matrix, m, cell) = self.matrices.iter().enumerate().find_map(|(i, m)| {
            let cell = m.pieces.iter().position(|p| *p as usize == piece)?;
            Some((i, m, cell))
        })?;
        let areas = self.areas_near(m, matrix, cell);
        let areas: Vec<Area> = areas.into_iter().filter_map(|a| self.areas.get(a).copied()).collect();
        let sets = GroundSets::open(rom).ok()?;
        let area = sets.fitting(&nitro::texture_refs(ground, 0).ok()?, &areas)?;
        sets.get(area.textures).cloned()
    }

    /// The whole matrix, or only some of its cells
    pub fn load(&self, rom: &Rom, matrix: usize, season: usize, only: Option<&[usize]>) -> Result<World> {
        let m = self.matrices.get(matrix).context("no such map")?;
        let assets = Assets::open(rom)?;
        let cells: Vec<usize> = (0..m.pieces.len()).filter(|&i| m.pieces[i] != EMPTY && only.is_none_or(|o| o.contains(&i))).collect();
        let pieces: Vec<Vec<Piece>> = cells
            .par_iter()
            .map(|&i| {
                let origin = Vec3::new((i % m.width) as f32 + 0.5, 0.0, (i / m.width) as f32 + 0.5) * PIECE;
                let areas = self.areas_near(m, matrix, i);
                let areas: Vec<Area> =
                    areas.into_iter().filter_map(|a| self.areas.get(self.seasonal(a, season)).copied()).collect();
                assets.piece(m.pieces[i] as usize, &areas, origin).unwrap_or_default()
            })
            .collect();
        let mut b = Builder::default();
        pieces.into_iter().for_each(|p| b.cell(p));
        let mut world = b.finish();
        world.matrix = Some(matrix);
        world.places = self.places(m);
        let used = m.zones.iter().map(|z| *z as usize).chain(self.owner(matrix));
        let varies = used.filter_map(|z| self.zones.get(z)).any(|z| self.seasonal(z.area, 1) != z.area);
        if varies {
            world.variants = SEASONS.map(String::from).to_vec();
        }
        Ok(world)
    }

    /// Names of all places where a building stands, by the name of its model.
    /// Some appear only in events or in the other edition; for those it is the
    /// places whose pack contains them.
    pub fn sites(&self, rom: &Rom) -> Result<HashMap<String, BTreeSet<String>>> {
        let packs = |path| -> Result<Vec<Buildings>> { Ok(archive(rom, path)?.into_iter().map(buildings).collect()) };
        let sides = [packs("a/2/3/0")?, packs("a/2/2/9")?];
        let pieces = archive(rom, "a/0/0/8")?;
        let names = |b: &Building| nitro::model_names(b.model).unwrap_or_default();
        let mut out: HashMap<String, BTreeSet<String>> = HashMap::new();
        for (i, m) in self.matrices.iter().enumerate() {
            let owner = self.owner(i);
            for (cell, piece) in m.pieces.iter().enumerate().filter(|(_, p)| **p != EMPTY) {
                let zone = m.zones.get(cell).map(|z| *z as usize).filter(|z| *z < self.zones.len()).or(owner);
                let Some((zone, place)) = zone.and_then(|z| Some((z, self.name(z)?))) else { continue };
                let Some(area) = self.areas.get(self.zones[zone].area) else { continue };
                let Some(known) = sides[usize::from(area.outside)].get(area.buildings) else { continue };
                let list = pieces.get(*piece as usize).and_then(|d| placements(d).ok()).unwrap_or_default();
                for b in list.iter().filter_map(|(id, _)| known.get(id)) {
                    let door = b.door.and_then(|(id, _)| known.get(&id));
                    for name in [Some(b), door].into_iter().flatten().flat_map(names) {
                        out.entry(name).or_default().insert(place.to_owned());
                    }
                }
            }
        }
        let mut packed: HashMap<String, BTreeSet<String>> = HashMap::new();
        for (i, z) in self.zones.iter().enumerate() {
            let (Some(area), Some(place)) = (self.areas.get(z.area), self.name(i)) else { continue };
            let pack = sides[usize::from(area.outside)].get(area.buildings);
            for name in pack.into_iter().flat_map(HashMap::values).flat_map(names) {
                packed.entry(name).or_default().insert(place.to_owned());
            }
        }
        for (name, places) in packed {
            out.entry(name).or_insert(places);
        }
        Ok(out)
    }

    fn places(&self, m: &Matrix) -> Vec<Place> {
        named_places(m.width, m.zones.iter().enumerate().filter(|(i, _)| m.pieces[*i] != EMPTY).filter_map(|(i, z)| Some((i, self.name(*z as usize)?))))
    }
}

/// Places from the names of the cells in a grid with this width
pub fn named_places<'a>(width: usize, names: impl Iterator<Item = (usize, &'a str)>) -> Vec<Place> {
    let mut cells: BTreeMap<&str, Vec<Vec3>> = BTreeMap::new();
    for (i, n) in names {
        let at = Vec3::new((i % width) as f32 + 0.5, 0.0, (i / width) as f32 + 0.5) * PIECE;
        cells.entry(n).or_default().push(at);
    }
    let mut out: Vec<Place> = cells
        .into_iter()
        .filter_map(|(name, list)| {
            // The middle of a bent route may lie outside of it.
            let middle = list.iter().sum::<Vec3>() / list.len() as f32;
            let position = *list.iter().min_by(|a, b| a.distance(middle).total_cmp(&b.distance(middle)))?;
            let radius = list.iter().map(|c| c.distance(position)).fold(0.0, f32::max) + PIECE * 0.5;
            Some(Place { name: name.to_owned(), position, radius })
        })
        .collect();
    Place::sort(&mut out);
    out
}

/// Building models of one area, by id.
pub type Buildings<'a> = HashMap<u16, Building<'a>>;

#[derive(Clone, Copy)]
pub struct Building<'a> {
    pub model: &'a [u8],
    /// Animations that belong to the building
    pub extra: &'a [u8],
    door: Option<(u16, Vec3)>,
}

/// Ground textures of all areas, read when first needed.
struct GroundSets<'a>(Vec<(&'a [u8], OnceLock<Option<TexSet>>)>);

impl<'a> GroundSets<'a> {
    fn open(rom: &'a Rom) -> Result<Self> {
        Ok(Self(archive(rom, "a/0/1/4")?.into_iter().map(|d| (d, OnceLock::new())).collect()))
    }

    fn get(&self, i: usize) -> Option<&TexSet> {
        let (raw, set) = self.0.get(i)?;
        set.get_or_init(|| TexSet::parse(&decompress(raw)).ok().flatten()).as_ref()
    }

    /// The first area with all of the textures, or else the one with most.
    fn fitting(&self, names: &[String], areas: &[Area]) -> Option<Area> {
        let mut best: Option<(usize, Area)> = None;
        for area in areas {
            let Some(set) = self.get(area.textures) else { continue };
            let missing = names.iter().filter(|n| !set.has(n)).count();
            if best.is_none_or(|b| missing < b.0) {
                best = Some((missing, *area));
            }
            if missing == 0 {
                break;
            }
        }
        best.map(|b| b.1)
    }
}

struct Assets<'a> {
    pieces: Vec<&'a [u8]>,
    textures: GroundSets<'a>,
    scrolls: Vec<&'a [u8]>,
    patterns: Vec<&'a [u8]>,
    /// Inside and outside
    buildings: [Vec<Buildings<'a>>; 2],
    building_textures: [Vec<&'a [u8]>; 2],
}

impl<'a> Assets<'a> {
    fn open(rom: &'a Rom) -> Result<Self> {
        let packs = |path| -> Result<Vec<Buildings>> { Ok(archive(rom, path)?.into_iter().map(buildings).collect()) };
        Ok(Self {
            pieces: archive(rom, "a/0/0/8")?,
            textures: GroundSets::open(rom)?,
            scrolls: archive(rom, "a/0/6/9").unwrap_or_default(),
            patterns: archive(rom, "a/0/7/0").unwrap_or_default(),
            buildings: [packs("a/2/3/0")?, packs("a/2/2/9")?],
            building_textures: [archive(rom, "a/1/7/7")?, archive(rom, "a/1/7/6")?],
        })
    }

    /// The ground of a map piece and everything standing on it.
    fn piece(&self, id: usize, areas: &[Area], origin: Vec3) -> Result<Vec<Piece>> {
        let data = *self.pieces.get(id).context("map piece")?;
        let ground = section(data, 0)?;
        // Pieces between zones do not say which textures they use.
        let names = nitro::texture_refs(ground, 0)?;
        let area = self.textures.fitting(&names, areas).context("no textures")?;
        let set = self.textures.get(area.textures).context("no textures")?;
        let mut model = nitro::load_model(ground, 0, Some(set))?.model;
        let mut motions = Vec::new();
        for list in [self.scrolls.get(area.scroll), self.patterns.get(area.pattern)] {
            motions.extend(list.into_iter().flat_map(|d| animate(d, set, &mut model)));
        }
        let place = Mat4::from_translation(origin);
        let mut out = vec![Piece { backdrop: Vec::new(), model, motions, transform: place, layer: Layer::Ground }];

        let side = usize::from(area.outside);
        let (Some(known), Some(raw)) =
            (self.buildings[side].get(area.buildings), self.building_textures[side].get(area.buildings))
        else {
            return Ok(out);
        };
        let set = TexSet::parse(&decompress(raw))?;
        for (id, spot) in placements(data)? {
            let transform = place * spot;
            let Some(b) = known.get(&id) else { continue };
            out.extend(object(b, set.as_ref(), transform));
            if let Some((d, offset)) = b.door.and_then(|(id, at)| Some((known.get(&id)?, at))) {
                out.extend(object(d, set.as_ref(), transform * Mat4::from_translation(offset)));
            }
        }
        Ok(out)
    }
}

fn section(piece: &[u8], i: usize) -> Result<&[u8]> {
    let (a, b) = (piece.u32_at(4 + 4 * i)? as usize, piece.u32_at(8 + 4 * i)? as usize);
    piece.get(a..b).context("map section")
}

/// Everything standing on a map piece; the last section lists it.
fn placements(piece: &[u8]) -> Result<Vec<(u16, Mat4)>> {
    let list = section(piece, (piece.u16_at(2)? as usize).saturating_sub(1))?;
    list.get(4..).unwrap_or(&[]).chunks_exact(16).take(list.u32_at(0)? as usize).map(placement).collect()
}

/// Building and position relative to the middle of the map piece.
fn placement(e: &[u8]) -> Result<(u16, Mat4)> {
    // Unlike in the models, the third axis points north here.
    let at = Vec3::new(nitro::fx32(e, 0)?, nitro::fx32(e, 4)?, -nitro::fx32(e, 8)?);
    let turn = e.u16_at(12)? as f32 / 65536.0 * std::f32::consts::TAU;
    let id = u16::from_be_bytes([e.u8_at(14)?, e.u8_at(15)?]);
    Ok((id, Mat4::from_translation(at) * Mat4::from_rotation_y(turn)))
}

fn object(b: &Building, set: Option<&TexSet>, transform: Mat4) -> Option<Piece> {
    let own = TexSet::parse(b.model).ok().flatten();
    let set = own.as_ref().or(set);
    let mut model = nitro::load_model(b.model, 0, set).ok()?.model;
    let motions = set.map_or_else(Vec::new, |s| {
        embedded(b.extra).into_iter().flat_map(|d| animate(d, s, &mut model)).collect()
    });
    Some(Piece { backdrop: Vec::new(), model, motions, transform, layer: Layer::Objects })
}

/// Texture animations; everything else would need a skeleton.
fn animate(d: &[u8], set: &TexSet, model: &mut Model) -> Vec<Motion> {
    if !d.starts_with(b"BTA0") && !d.starts_with(b"BTP0") {
        return Vec::new();
    }
    let mut textures = std::mem::take(&mut model.textures);
    let clips = anim::load(d, Some(set), &mut textures).unwrap_or_default();
    model.textures = textures;
    let model = &*model;
    clips.iter().filter(|c| c.clip.matches(model) > 0).flat_map(|c| Motion::of_clip(model, &*c.clip)).collect()
}

/// A building pack: descriptions, then as many models.
pub fn buildings(d: &[u8]) -> Buildings<'_> {
    let mut out = Buildings::new();
    let count = d.u16_at(2).unwrap_or(0) as usize;
    let entry = |i: usize| {
        let (a, b) = (d.u32_at(4 + 4 * i).ok()? as usize, d.u32_at(8 + 4 * i).ok()? as usize);
        d.get(a..b)
    };
    for i in 0..count / 2 {
        let (Some(e), Some(model)) = (entry(i), entry(count / 2 + i)) else { continue };
        let word = |k: usize| e.u16_at(2 * k).unwrap_or(0);
        let near = Vec3::from_array([3, 4, 5].map(|k| word(k) as i16 as f32));
        let door = (word(2) != 0xFFFF).then_some((word(2), near));
        out.insert(word(0), Building { model, extra: e, door });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrix_with_zones() {
        let words = [1u32, 2 | 1 << 16, 7, EMPTY, 3, EMPTY];
        let m = Matrix::parse(&words.map(u32::to_le_bytes).concat()).unwrap();
        assert_eq!((m.width, m.pieces, m.zones), (2, vec![7, EMPTY], vec![3, EMPTY]));
    }

    #[test]
    fn seasons_need_four_records() {
        let area = |look| Area { buildings: 0, textures: 0, scroll: 0, pattern: 0, outside: true, look };
        let atlas = Atlas {
            zones: Vec::new(),
            areas: [0x1C, 0x20, 0x21, 0x22, 0x23, 0x20].map(area).to_vec(),
            matrices: Vec::new(),
            names: Vec::new(),
        };
        assert_eq!([0, 1, 5].map(|a| atlas.seasonal(a, 3)), [0, 4, 5]);
        assert_eq!(atlas.seasonal(1, 0), 1);
    }

    #[test]
    fn building_pack_follows_from_the_area() {
        let pack = |i, outside| Area::parse(i, &[0, 0, i as u8, 0, 0, 0, outside, 0x20, 0, 1]).buildings;
        assert_eq!([pack(2, 1), pack(5, 1), pack(26, 1), pack(209, 1), pack(210, 0), pack(273, 0)], [0, 0, 6, 51, 0, 63]);
    }

    #[test]
    fn placements_point_north() {
        let mut e = [-24i32, 8, 104].map(|v| (v * 4096).to_le_bytes()).concat();
        e.extend([0x00, 0x40, 0x01, 0x05]);
        let (id, m) = placement(&e).unwrap();
        assert_eq!(id, 0x105);
        assert_eq!(m.transform_point3(Vec3::ZERO), Vec3::new(-24.0, 8.0, -104.0));
        // A quarter turn makes a door in the south face east.
        assert!(m.transform_vector3(Vec3::Z).abs_diff_eq(Vec3::X, 1e-5));
    }

    #[test]
    fn building_pack_entries() {
        // One description with a door, one model.
        let mut d = vec![b'A', b'B', 2, 0];
        d.extend([16u32, 28, 32].map(u32::to_le_bytes).concat());
        d.extend([5u16, 0, 9, 24, 0xFFFE, 3].map(u16::to_le_bytes).concat());
        d.extend(b"BMD0");
        let b = buildings(&d);
        assert_eq!(b[&5].door, Some((9, Vec3::new(24.0, -2.0, 3.0))));
        assert_eq!(b[&5].model, b"BMD0");
    }
}
