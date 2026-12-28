//! Maps of Diamond, Pearl, Platinum, HeartGold and SoulSilver, put together
//! from their pieces.
//!
//! As in the fifth generation a matrix is a grid of map pieces, and the area
//! of a zone selects the textures. Buildings are models of their own.

use super::data::layout::{Matrix, fourth_sections};
use super::data::{Pair, Plan};
use super::nitro::{self, TexSet};
use super::rom::{Rom, narc};
use super::world::{Entry, PIECE, named_places};
use crate::bytes::Bytes;
use crate::world::{Builder, Layer, Piece, World};
use anyhow::{Context, Result};
use glam::{Mat4, Vec3};
use rayon::prelude::*;
use std::sync::OnceLock;

/// The altitude of a piece counts in half fields.
const STEP: f32 = 8.0;

#[derive(Clone, Copy, Debug)]
struct Area {
    buildings: usize,
    ground: usize,
    /// HeartGold and SoulSilver have other models inside of buildings.
    inside: bool,
}

pub struct Atlas {
    plan: Plan,
    areas: Vec<Area>,
}

fn archive<'a>(rom: &'a Rom, roles: &[&str]) -> Vec<&'a [u8]> {
    roles.iter().find_map(|r| narc(rom.data(rom.find_role(r)?)).ok()).unwrap_or_default()
}

impl Atlas {
    pub fn read(rom: &Rom) -> Option<Self> {
        let plan = Plan::read(rom).filter(|p| !p.pair.fifth() && !p.zones.is_empty())?;
        let johto = plan.pair == Pair::HeartGoldSoulSilver;
        let area = |d: &&[u8]| Area {
            buildings: u16::from_le_bytes([d[0], d[1]]) as usize,
            ground: u16::from_le_bytes([d[2], d[3]]) as usize,
            inside: johto && d[6] == 0,
        };
        let areas = plan.areas(rom).iter().map(area).collect();
        Some(Self { plan, areas })
    }

    pub(in crate::nds) fn plan(&self) -> &Plan {
        &self.plan
    }

    pub fn entries(&self) -> Vec<Entry> {
        let mut out = Vec::new();
        for (i, m) in self.plan.matrices.iter().enumerate() {
            let count = m.pieces.iter().flatten().count();
            let zones: Vec<usize> = (0..self.plan.zones.len()).filter(|z| self.plan.zones[*z].matrix == i).collect();
            let Some(first) = zones.first().filter(|_| count > 0) else { continue };
            if !m.zones.is_empty() && m.zones.iter().any(|z| *z != m.zones[0]) {
                let copy = self.plan.matrices[..i].iter().any(|o| o.pieces == m.pieces);
                if !copy {
                    let name = if out.iter().any(|e: &Entry| e.group == "Overworld") { format!("{i:03} {} ({count} Teile)", zones.iter().filter(|z| **z > 0).find_map(|z| self.plan.place(*z)).unwrap_or("Weitere Karte")) } else { format!("Gesamte Overworld ({count} Teile)") };
                    out.push(Entry { matrix: i, group: "Overworld", name });
                }
                continue;
            }
            let mut names: Vec<&str> = zones.iter().filter_map(|z| self.plan.place(*z)).collect();
            names.dedup();
            // Rooms such as the Pokémon Centers of several towns
            let more = if names.iter().any(|n| *n != names[0]) { " u. a." } else { "" };
            let outside = matches!(self.plan.zones[*first].kind, Some("cave" | "route" | "town" | "underground"));
            let group = if outside { "Höhlen & Außenbereiche" } else { "Innenräume" };
            let size = if count > 1 { format!(" ({count} Teile)") } else { String::new() };
            out.push(Entry { matrix: i, group, name: format!("{i:03} {}{more}{size}", names.first().unwrap_or(&"Unbenannt")) });
        }
        out
    }

    /// Areas to try for a cell, the most likely one first
    fn areas_near(&self, m: &Matrix, matrix: usize, cell: usize) -> Vec<Area> {
        let at = |i: usize| ((i % m.width) as i64, (i / m.width) as i64);
        let (x, y) = at(cell);
        // The first zone stands for places nobody can reach.
        let mut near: Vec<(i64, usize)> = m.zones.iter().enumerate().filter(|(_, z)| **z > 0).filter_map(|(i, z)| {
            let (a, b) = at(i);
            Some(((a - x).pow(2) + (b - y).pow(2), self.plan.zones.get(*z)?.area))
        }).collect();
        near.sort();
        let mut out: Vec<usize> = Vec::new();
        let same = self.plan.zones.iter().filter(|z| z.matrix == matrix).map(|z| z.area);
        for a in near.into_iter().map(|n| n.1).chain(same).chain(0..self.areas.len()) {
            if !out.contains(&a) {
                out.push(a);
            }
        }
        out.into_iter().filter_map(|a| self.areas.get(a).copied()).collect()
    }

    /// The whole matrix, or only some of its cells
    pub fn load(&self, rom: &Rom, matrix: usize, only: Option<&[usize]>) -> Result<World> {
        let m = self.plan.matrices.get(matrix).context("no such map")?;
        let files = Assets::open(rom, self.plan.pair);
        let cells: Vec<(usize, usize)> = m.pieces.iter().enumerate().filter_map(|(i, p)| Some((i, (*p)?))).filter(|c| only.is_none_or(|o| o.contains(&c.0))).collect();
        let pieces: Vec<Vec<Piece>> = cells
            .par_iter()
            .map(|&(i, piece)| {
                let height = m.heights.get(i).map_or(0.0, |h| *h as f32 * STEP);
                let origin = Vec3::new((i % m.width) as f32 + 0.5, 0.0, (i / m.width) as f32 + 0.5) * PIECE + Vec3::Y * height;
                files.piece(piece, &self.areas_near(m, matrix, i), origin).unwrap_or_default()
            })
            .collect();
        let mut b = Builder::default();
        pieces.into_iter().for_each(|p| b.cell(p));
        let mut world = b.finish();
        world.matrix = Some(matrix);
        let names = m.zones.iter().enumerate().filter(|(i, z)| **z > 0 && m.pieces[*i].is_some()).filter_map(|(i, z)| Some((i, self.plan.place(*z)?)));
        world.places = named_places(m.width, names);
        Ok(world)
    }
}

/// Models and textures, read when first needed
struct Assets<'a> {
    pair: Pair,
    pieces: Vec<&'a [u8]>,
    ground: Vec<(&'a [u8], OnceLock<Option<TexSet>>)>,
    buildings: Vec<&'a [u8]>,
    rooms: Vec<&'a [u8]>,
    textures: Vec<(&'a [u8], OnceLock<Option<TexSet>>)>,
}

fn set<'b>(list: &'b [(&[u8], OnceLock<Option<TexSet>>)], i: usize) -> Option<&'b TexSet> {
    let (raw, set) = list.get(i)?;
    set.get_or_init(|| TexSet::parse(raw).ok().flatten()).as_ref()
}

impl<'a> Assets<'a> {
    fn open(rom: &'a Rom, pair: Pair) -> Self {
        let sets = |role: &str| archive(rom, &[role]).into_iter().map(|d| (d, OnceLock::new())).collect();
        Self {
            pair,
            pieces: archive(rom, &["fielddata/land_data/land_data.narc", "fielddata/land_data/land_data_release.narc"]),
            ground: sets("fielddata/areadata/area_map_tex/map_tex_set.narc"),
            buildings: archive(rom, &["fielddata/build_model/build_model.narc"]),
            rooms: archive(rom, &["fielddata/build_model/build_model_room.narc"]),
            textures: sets("fielddata/areadata/area_build_model/areabm_texset.narc"),
        }
    }

    fn piece(&self, id: usize, areas: &[Area], origin: Vec3) -> Result<Vec<Piece>> {
        let data = *self.pieces.get(id).context("map piece")?;
        let [_, buildings, model, heights, _] = fourth_sections(data, self.pair).context("map piece")?;
        let ground = data.get(model..heights).context("map model")?;
        let names = nitro::texture_refs(ground, 0)?;
        // The first area with all of the textures, or else the one with most
        let missing = |a: &Area| set(&self.ground, a.ground).map_or(usize::MAX, |s| names.iter().filter(|n| !s.has(n)).count());
        let mut best = (usize::MAX, *areas.first().context("no area")?);
        for a in areas {
            let n = missing(a);
            if n < best.0 {
                best = (n, *a);
            }
            if n == 0 {
                break;
            }
        }
        let area = best.1;
        let place = Mat4::from_translation(origin);
        let piece = |model, transform, layer| Piece { backdrop: Vec::new(), model, motions: Vec::new(), transform, layer };
        let mut out = vec![piece(nitro::load_model(ground, 0, set(&self.ground, area.ground))?.model, place, Layer::Ground)];
        let models = if area.inside && !self.rooms.is_empty() { &self.rooms } else { &self.buildings };
        for e in data.get(buildings..model).unwrap_or(&[]).chunks_exact(48) {
            let Some(d) = models.get(e.u32_at(0)? as usize) else { continue };
            let own = TexSet::parse(d).ok().flatten();
            if let Ok(m) = nitro::load_model(d, 0, own.as_ref().or(set(&self.textures, area.buildings))) {
                out.push(piece(m.model, place * placement(e)?, Layer::Objects));
            }
        }
        Ok(out)
    }
}

/// Position, turns around the three axes and size of a building
fn placement(e: &[u8]) -> Result<Mat4> {
    let triple = |at: usize| -> Result<Vec3> { Ok(Vec3::new(nitro::fx32(e, at)?, nitro::fx32(e, at + 4)?, nitro::fx32(e, at + 8)?)) };
    let turn = |at: usize| -> Result<f32> { Ok(e.u16_at(at)? as f32 / 65536.0 * std::f32::consts::TAU) };
    let size = triple(28)?;
    let size = if size.min_element() > 0.0 { size } else { Vec3::ONE };
    let turned = Mat4::from_rotation_y(turn(20)?) * Mat4::from_rotation_x(turn(16)?) * Mat4::from_rotation_z(turn(24)?);
    Ok(Mat4::from_translation(triple(4)?) * turned * Mat4::from_scale(size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buildings_are_placed_in_the_piece() {
        let fixed = |v: f32| ((v * 4096.0) as i32).to_le_bytes();
        let mut e = 7u32.to_le_bytes().to_vec();
        [-24.0, 8.0, 104.0].iter().for_each(|v| e.extend(fixed(*v)));
        e.extend([0, 0, 0, 0, 0, 0x40, 0, 0, 0, 0, 0, 0]);
        [2.0, 1.0, 1.0].iter().for_each(|v| e.extend(fixed(*v)));
        e.resize(48, 0);
        let m = placement(&e).unwrap();
        assert_eq!(m.transform_point3(Vec3::ZERO), Vec3::new(-24.0, 8.0, 104.0));
        // A quarter turn, twice as long along its own first axis
        assert!(m.transform_vector3(Vec3::X).abs_diff_eq(Vec3::NEG_Z * 2.0, 1e-4));
    }
}
