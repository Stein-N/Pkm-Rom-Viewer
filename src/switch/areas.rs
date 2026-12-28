//! Areas of Legends: Z-A: the city, its rooms and the places of battles. A
//! table names a scene for each, which includes all others that belong to it.

use super::schema::Sheets;
use super::trpfs::Trpfs;
use super::{model, world};
use crate::world::{Builder, Layer, World};
use anyhow::{Result, bail};
use glam::Mat4;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Main area, whose people and items belong to the city
pub const CITY: &str = "t1";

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
            let label = i.text("subAreaName").or(i.text("mainAreaName")).map(str::to_owned);
            out.push(Area { name: name.to_owned(), label, is_room: i.flag("isRoom"), scene });
        }
    }
    out
}

/// States of a place that only come up in the course of the story, effects,
/// and combined models for the far view
fn is_usual(scene: &str) -> bool {
    let name = scene.rsplit('/').next().unwrap_or(scene);
    // The first of several states, which holds the tower in the middle
    if name.ends_with("_replace_000_sub1_0.trscn") {
        return true;
    }
    !["replace", "holo", "aura", "subq", "_sub", "waza_gimmick", "collapse", "clod", "_dim_", "yukarizone", "spawner"].iter().any(|w| name.contains(w))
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
        for p in placed.into_iter().flatten().filter(|p| world::wanted(&p.model)) {
            spots.entry(p.model).or_default().push(p.at);
        }
        let spots: Vec<(String, Vec<Mat4>)> = spots.into_iter().collect();
        let models: Vec<_> = spots.par_iter().map(|(m, _)| model::load_levels(fs, m).map_err(|e| eprintln!("{m}: {e:#}")).unwrap_or_default()).collect();
        let mut b = Builder::default();
        for ((name, spots), levels) in spots.into_iter().zip(models) {
            let ground = name.contains("_g0") || name.contains("/ground_");
            b.prop(levels, spots, if ground { Layer::Ground } else { Layer::Objects });
        }
        let world = b.finish();
        if world.objects == 0 {
            bail!("Zu diesem Gebiet gibt es keine Modelle.");
        }
        Ok(world)
    }
}

/// Names of the areas in German, as far as they have one
pub fn names(fs: &Trpfs, areas: &[Area]) -> HashMap<String, String> {
    let texts = super::source::messages(fs, "place_name").unwrap_or_default();
    let name = |a: &Area| Some((a.name.clone(), texts.get(a.label.as_ref()?).filter(|n| crate::cast::readable(n))?.clone()));
    areas.iter().filter_map(name).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_of_the_story_are_left_out() {
        assert!(is_usual("a/t1_bk13_streaming_s_/t1_bk13_streaming_s_0.trscn"));
        assert!(!is_usual("a/t1_bk13_replace01_/t1_bk13_replace01_0.trscn"));
        assert!(is_usual("a/t1_replace_000_sub1_/t1_replace_000_sub1_0.trscn"));
        // Only the name of the scene counts, not its folder.
        assert!(is_usual("area/t1/sub_scene/field_/field_0.trscn"));
    }
}
