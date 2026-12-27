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
