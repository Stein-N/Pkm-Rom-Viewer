//! Areas of Legends: Z-A: the city, its rooms and the places of battles. A
//! table names a scene for each, which includes all others that belong to it.

use super::schema::Sheets;
use super::trpfs::Trpfs;
use super::{havok, model, scene, world};
use crate::world::{Builder, Layer, Place, World};
use anyhow::{Result, bail};
use glam::{Mat4, Vec3};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Main area, whose people and items belong to the city
pub const CITY: &str = "t1";

/// Label of the name of the city
pub const CITY_NAME: &str = "MAPNAME_LUMIOSE";

/// Scenes with the outlines of districts and streets, and of zones
const OUTLINES: [&str; 2] = ["world/ik_scene/field/area/t1/sub_scene/t1_field_area_/t1_field_area_0.trscn", "world/ik_scene/field/area/t1/sub_scene/t1_zone/area_collision_/area_collision_0.trscn"];

/// Shape with the outline of an area: its name and the file. The names of zones have a word in front.
pub fn outline(e: &scene::Entry) -> Option<(String, String)> {
    let shape = e.children().filter(|c| c.kind == "trinity_CollisionComponent").find_map(|c| c.data.table(1)?.table(1)?.str(0).map(str::to_owned));
    let name = e.name().trim_start_matches("farea_battle_").trim_start_matches("farea_wild_").to_owned();
    shape.filter(|s| s.ends_with(".trcol")).map(|s| (name, s))
}

/// Named districts, streets and zones of the city. A name may stand for
/// several shapes; the largest one counts.
fn places(fs: &Trpfs) -> Vec<Place> {
    let texts = super::source::messages(fs, "place_name").unwrap_or_default();
    let sheets = Sheets::find(fs, |n| n.starts_with("arc/worldik_datafieldarea"));
    let mut labels: HashMap<String, String> = HashMap::new();
    for table in ["ik.FieldMainAreaArray", "ik.FieldSubAreaArray", "ik.FieldWildZoneArray"] {
        for r in sheets.all(fs, table).iter().flat_map(|s| s.rows()) {
            let Some(i) = r.row("areaInfo") else { continue };
            let name = i.text("subAreaName").or(i.text("mainAreaName")).and_then(|l| texts.get(l)).filter(|n| crate::cast::readable(n));
            if let Some((id, name)) = r.text("zoneID").or(i.text("areaName")).zip(name) {
                labels.insert(id.to_owned(), name.clone());
            }
        }
    }
    let mut found: BTreeMap<String, Place> = BTreeMap::new();
    for data in OUTLINES.iter().filter_map(|p| fs.read(p).ok()) {
        scene::walk(scene::entries(&data), Mat4::IDENTITY, &mut Vec::new(), &mut |e, at, _| {
            let Some((id, shape)) = outline(e) else { return };
            let Some((name, (lo, hi))) = labels.get(&id).zip(fs.read(&shape).and_then(|d| havok::mesh(&d)).ok().and_then(|m| m.bounds())) else { return };
            let (a, b) = (at.transform_point3(lo), at.transform_point3(hi));
            let place = Place { name: name.clone(), position: ((a + b) * 0.5).with_y(0.0), radius: (a - b).abs().with_y(0.0).max_element() * 0.5 };
            if found.get(name).is_none_or(|p| p.radius < place.radius) {
                found.insert(name.clone(), place);
            }
        });
    }
    let mut out: Vec<Place> = found.into_values().collect();
    Place::sort(&mut out);
    out
}

pub struct Area {
    pub name: String,
    /// Label of its place name
    pub label: Option<String>,
    pub is_room: bool,
    scene: String,
}

/// All areas with a scene of their own
pub fn list(fs: &Trpfs) -> Vec<Area> {
    let sheets = Sheets::find(fs, |n| n.starts_with("arc/worldik_datafieldarea"));
    let mut out = Vec::new();
    for sheet in sheets.all(fs, "ik.FieldSceneAreaArray") {
        for i in sheet.rows().iter().filter_map(|r| r.row("areaInfo")) {
            let Some((name, scene)) = i.text("areaName").zip(i.text("scenePath")) else { continue };
            let Some(scene) = scene.strip_suffix(".trscn").map(|s| format!("{s}_0.trscn")).filter(|s| fs.contains(s)) else { continue };
            // The city itself has no name in the table.
            let label = i.text("subAreaName").or(i.text("mainAreaName")).or((name == CITY).then_some(CITY_NAME)).map(str::to_owned);
            out.push(Area { name: name.to_owned(), label, is_room: i.flag("isRoom"), scene });
        }
    }
    out
}

/// States of a place that only come up in the course of the story, effects,
/// and combined models for the far view
fn is_usual(scene: &str) -> bool {
    let name = scene.rsplit('/').next().unwrap_or(scene);
    // The first of several states: the tower in the middle, and the ground of
    // some zones, without which there would be holes.
    if name.ends_with("_replace_000_sub1_0.trscn") {
        return true;
    }
    let state = name.split_once("_replace").map(|(_, n)| n.starts_with("01"));
    state != Some(false) && !["holo", "aura", "subq", "_sub", "waza_gimmick", "collapse", "clod", "_dim_", "yukarizone", "spawner"].iter().any(|w| name.contains(w))
}

impl Area {
    /// Paths of its scenes, in the state that it usually has
    pub fn scenes(&self, fs: &Trpfs) -> Vec<String> {
        let mut seen = BTreeSet::from([self.scene.clone()]);
        let mut open = vec![self.scene.clone()];
        while !open.is_empty() {
            let found: Vec<Vec<String>> = open.par_iter().map(|s| world::included(fs, s)).collect();
            open = found.into_iter().flatten().filter(|s| is_usual(s) && seen.insert(s.clone())).collect();
        }
        seen.into_iter().collect()
    }

    pub fn load(&self, fs: &Trpfs) -> Result<World> {
        let scenes = self.scenes(fs);
        if self.is_room {
            return world::load_room(fs, &scenes);
        }
        let placed: Vec<Vec<world::Placement>> = scenes.par_iter().map(|s| world::placements(fs, s).unwrap_or_default()).collect();
        let mut spots: BTreeMap<String, Vec<Mat4>> = BTreeMap::new();
        for p in placed.into_iter().flatten().filter(|p| world::wanted(&p.model) && !p.model.contains("/sky")) {
            spots.entry(p.model).or_default().push(p.at);
        }
        let spots: Vec<(String, Vec<Mat4>)> = spots.into_iter().collect();
        let models: Vec<_> = spots.par_iter().map(|(m, _)| model::load_levels(fs, m).map_err(|e| eprintln!("{m}: {e:#}")).unwrap_or_default()).collect();
        let mut b = Builder::default();
        for ((name, spots), levels) in spots.into_iter().zip(models) {
            let ground = name.contains("_g0") || name.contains("/ground_");
            b.prop(levels, spots, if ground { Layer::Ground } else { Layer::Objects });
        }
        let mut world = b.finish();
        if world.objects == 0 {
            bail!("Zu diesem Gebiet gibt es keine Modelle.");
        }
        if self.name == CITY {
            world.places = places(fs);
            // Hills lie far around the city.
            let ends = world.places.iter().map(|p| (p.position - Vec3::new(p.radius, 0.0, p.radius), p.position + Vec3::new(p.radius, 0.0, p.radius)));
            world.focus = ends.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
        }
        Ok(world)
    }
}

/// Names of the areas in German, as far as they have one
pub fn names(fs: &Trpfs, areas: &[Area]) -> HashMap<String, String> {
    let mut texts = super::source::messages(fs, "place_name").unwrap_or_default();
    // Names as they stand in sentences
    if !areas.is_empty() {
        texts.extend(super::source::messages(fs, "place_name_per").unwrap_or_default().into_iter().filter(|(l, _)| l == CITY_NAME));
    }
    let name = |a: &Area| Some((a.name.clone(), texts.get(a.label.as_ref()?).filter(|n| crate::cast::readable(n))?.clone()));
    areas.iter().filter_map(name).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_of_the_story_are_left_out() {
        assert!(is_usual("a/t1_bk13_streaming_s_/t1_bk13_streaming_s_0.trscn"));
        assert!(is_usual("a/t1_bk13_replace01_/t1_bk13_replace01_0.trscn"));
        assert!(!is_usual("a/t1_bk13_replace02_streaming_s_/t1_bk13_replace02_streaming_s_0.trscn"));
        assert!(!is_usual("a/t1_rose_subq01_replace01_/t1_rose_subq01_replace01_0.trscn"));
        assert!(is_usual("a/t1_replace_000_sub1_/t1_replace_000_sub1_0.trscn"));
        // Only the name of the scene counts, not its folder.
        assert!(is_usual("area/t1/sub_scene/field_/field_0.trscn"));
    }
}
