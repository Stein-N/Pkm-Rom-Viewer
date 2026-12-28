//! All data of a Game Boy game, put together from its tables and maps.

use super::maps::Maps;
use super::rom::Rom;
use super::{events, tables};
use crate::gamedata::Dataset;
use serde_json::json;

pub fn read(rom: &Rom, maps: &Maps) -> Dataset {
    let mut out = Dataset::default();
    let index = tables::read(rom, &mut out);
    events::read(rom, maps, &index, &mut out);
    if rom.second {
        more_places(rom, &mut out);
    }
    // Wild Pokémon only know the number of their map.
    let names: Vec<(String, String)> = out.table("encounters").iter().map(|e| (e.id.clone(), e.id.replace("encounters", "map"))).collect();
    for (id, map) in names {
        let name = out.get(&map).map(|m| m.name.clone());
        if let (Some(name), Some(e)) = (name, out.get_mut(&id)) {
            e.value["name"] = json!(name);
            e.name = name;
        }
        if let Some(m) = out.get_mut(&map) {
            m.value["encounters"] = json!(id);
        }
    }
    out
}

/// Fishing, trees and rocks of the second generation, which other tables than
/// that of the grass describe
fn more_places(rom: &Rom, out: &mut Dataset) {
    let groups = tables::fishing_groups(rom);
    if groups.is_empty() {
        out.notes.push("Die Pokémon beim Angeln wurden nicht gefunden.".into());
    }
    let mut found = Vec::new();
    for m in out.table("maps") {
        let water = m.value["fields"]["legend"]["w"].is_string();
        let group = m.value["fishing_group"].as_u64().and_then(|g| groups.get((g as usize).checked_sub(1)?));
        if let Some(g) = group.filter(|_| water) {
            found.push((m.id.replace("map/", ""), tables::fishing(g)));
        }
    }
    found.extend(tables::trees(rom));
    for (map, areas) in found {
        let id = format!("encounters/{map}");
        if out.get(&id).is_none() {
            // Many names of maps do not exist, such as those of unused trees.
            if out.get(&format!("map/{map}")).is_none() {
                continue;
            }
            out.add("encounters", id.clone(), map.clone(), json!({"map": format!("map/{map}"), "areas": []}));
        }
        if let Some(list) = out.get_mut(&id).and_then(|e| e.value["areas"].as_array_mut()) {
            list.extend(areas);
        }
    }
}
