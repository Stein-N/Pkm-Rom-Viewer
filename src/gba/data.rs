//! Everything apart from pictures and sounds, put together.

use super::maps::Atlas;
use super::rom::Rom;
use super::{events, tables};
use crate::gamedata::Dataset;
use std::collections::HashMap;

/// `songs` leads from every number of a song to the one the viewer lists.
pub fn read(rom: &Rom, atlas: Option<&Atlas>, songs: HashMap<String, String>) -> Dataset {
    let mut out = Dataset::default();
    let index = tables::read(rom, &mut out);
    if let Some(atlas) = atlas {
        events::read(rom, atlas, &index, songs, &mut out);
    }
    // Wild Pokémon only know the number of their map.
    let list: Vec<(String, String)> = out.table("encounters").iter().filter_map(|e| Some((e.id.clone(), e.value["map"].as_str()?.to_owned()))).collect();
    for (id, map) in list {
        let name = out.get(&map).map(|m| m.name.clone());
        if let (Some(name), Some(e)) = (name, out.get_mut(&id)) {
            e.value["name"] = name.clone().into();
            e.name = name;
        }
        if let Some(m) = out.get_mut(&map).filter(|m| m.value["encounters"].is_null()) {
            m.value["encounters"] = id.into();
        }
    }
    out
}
