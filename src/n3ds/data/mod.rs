//! Values, maps, texts and scripts of the games for the Nintendo 3DS.

mod alola;
mod events;
mod files;
pub(in crate::n3ds) mod islands;
pub(in crate::n3ds) mod layout;
mod maps;
mod scripts;
mod tables;
mod texts;
mod trainers;
mod wild;

use super::rom::{Garc, Rom};
use super::sound;
use crate::bytes::Bytes;
use crate::gamedata::Dataset;
use crate::library::{Asset, Kind};
use files::{Files, Members, members};
pub use files::Pair;
pub(in crate::n3ds) use maps::{Places, Plan, places, rails};
use rayon::prelude::*;
use scripts::{Scripts, Source};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use texts::{STORY, Texts};

/// Whether `read` knows the game
pub fn known(rom: &Rom) -> bool {
    Pair::of(&rom.code).is_some()
}

/// The tables of the trainers and their classes
pub(in crate::n3ds) fn trainer_tables(rom: &Rom, pair: Pair) -> Option<[Members; 2]> {
    let f = Files::find(rom, pair);
    Some([f.trainers, f.classes]).filter(|t| t.iter().all(|l| !l.is_empty()))
}

/// Classes of the trainers in each battle facility
pub(in crate::n3ds) fn guest_classes(rom: &Rom, classes: usize) -> Vec<Vec<usize>> {
    small(rom, 40, 400).iter().filter(|m| trainers::is_guest_list(m, classes)).map(|m| m.iter().map(|d| d.u16_at(0).map_or(0, usize::from)).collect()).collect()
}

/// Archives with only a few hundred small members, in which tables are looked for
fn small(rom: &Rom, least: usize, most: usize) -> Vec<Members> {
    let fits = |i: &usize| {
        let d = rom.data(*i);
        Garc::parse(d).is_ok_and(|g| (least..=most).contains(&g.members.len()) && g.members.iter().all(|m| m.1 < 0x8000))
    };
    (0..rom.files.len()).into_par_iter().filter(fits).map(|i| members(rom, i)).collect()
}

/// Paths of the songs by the numbers that maps and scripts use. The program has
/// a list of them behind the name of the sound archive.
fn songs(rom: &Rom, files: &Files, paths: &HashSet<&str>) -> Vec<Option<String>> {
    let Some(archive) = rom.files.iter().position(|f| f.path.ends_with(".bcsar")) else { return Vec::new() };
    let known = sound::songs(rom.data(archive)).unwrap_or_default();
    let folder = rom.files[archive].path.rsplit_once('/').map_or("", |f| f.0);
    let path = |n: usize| known.get(n)?.1.as_ref().map(|f| format!("{folder}/{f}")).filter(|p| paths.contains(p.as_str()));
    let code = files.part("code");
    let Some(at) = files::find_in(code, b".bcsar\0") else { return Vec::new() };
    // Numbers with the mark of the sound archive in the highest byte. There may be
    // another name in between.
    let marked = |at: usize| code.u32_at(at).is_ok_and(|n| n >> 24 == 1);
    let start = (at + 7).next_multiple_of(4);
    let first = (0..16).map(|i| start + 4 * i).find(|p| marked(*p) && marked(p + 4)).unwrap_or(start);
    (0..400).map_while(|i| code.u32_at(first + 4 * i).ok().filter(|n| n >> 24 == 1)).map(|n| path((n & 0xFFFF) as usize)).collect()
}

/// Pictures and sounds of Pokémon, items and trainers. Their names in the viewer
/// start with the number.
fn attach(assets: &[Asset], files: &Files, out: &mut Dataset) {
    let mut by_number: HashMap<(&str, usize), &str> = HashMap::new();
    for a in assets {
        let Some((number, name)) = a.name.split_once(' ').and_then(|(n, r)| Some((n.parse().ok()?, r))) else { continue };
        let key = match (a.group.as_str(), a.kind) {
            ("Pokémon-Bilder", Kind::Texture) => "picture",
            ("Pokémon-Bilder (schillernd)", _) => "shiny",
            ("Pokémon-Icons", _) => "icon",
            ("Pokémon-Rufe", _) => "cry",
            ("Items", _) => "item",
            ("Trainer", _) if name.ends_with("Porträt") => "trainer",
            _ => continue,
        };
        // Other entries show forms, and further cries have a number behind the name. Some
        // Pokémon have no usual one.
        let other = name.contains(" · ") || key == "cry" && name.ends_with(')');
        if key == "item" || key == "trainer" || !other {
            by_number.insert((key, number), &a.path);
        } else {
            by_number.entry((key, number)).or_insert(&a.path);
        }
    }
    for n in 1..=files.pair.last_pokemon() {
        let Some(r) = out.get_mut(&format!("pokemon/{n}")) else { continue };
        let pictures: Vec<&str> = ["picture", "shiny"].iter().filter_map(|k| by_number.get(&(*k, n)).copied()).collect();
        r.value["pictures"] = json!(pictures);
        for key in ["icon", "cry"] {
            if let Some(p) = by_number.get(&(key, n)) {
                r.value[key] = json!(p);
            }
        }
    }
    for n in 1..1100 {
        if let (Some(p), Some(r)) = (by_number.get(&("item", n)), out.get_mut(&format!("item/{n}"))) {
            r.value["picture"] = json!(p);
        }
    }
    let ids: Vec<(String, usize)> = out.table("trainers").iter().map(|t| (t.id.clone(), t.value["class_number"].as_u64().unwrap_or(0) as usize)).collect();
    for (id, class) in ids {
        let picture = files.classes.get(class).and_then(|d| d.u16_at(4).ok()).and_then(|p| by_number.get(&("trainer", p as usize)));
        if let (Some(p), Some(r)) = (picture, out.get_mut(&id)) {
            r.value["picture"] = json!(p);
        }
    }
}

pub fn read(rom: &Arc<Rom>, assets: &[Asset], plan: &Plan) -> Dataset {
    let mut out = Dataset::default();
    let Some(pair) = Pair::of(&rom.code) else { return out };
    let files = Files::find(rom, pair);
    if !files.missing.is_empty() {
        out.notes.push(format!("Nicht gefunden: {}", files.missing.join(", ")));
    }
    let paths: HashSet<&str> = assets.iter().map(|a| a.path.as_str()).collect();
    let mut texts = Texts::read(rom.clone());
    let pairs = small(rom, 2, 2);
    let index = tables::read(&files, &pairs, &texts, &mut out);
    let ids = trainers::read(&files, &pairs, &mut texts, &index, &mut out);
    trainers::guests(&files, &small(rom, 40, 400), &small(rom, 999, 999), &texts, &mut out);
    events::read(&files, &texts, &index, &mut out);
    let mut scripts = Scripts::new(false, sources(rom, &files, plan), scripts::ranges(&files), ids, songs(rom, &files, &paths));
    if !scripts.has_ranges() {
        out.notes.push("Die Nummern der gemeinsamen Skripte wurden nicht gefunden.".into());
    }
    maps::write(rom, &files, plan, &index, &mut scripts, &mut texts, &paths, &mut out);
    scripts.finish(&mut texts, &mut out);
    events::places(&mut out);
    attach(assets, &files, &mut out);
    texts.finish(&mut out);
    out
}

/// The same for Sun and Moon, whose maps measure in meters
pub(in crate::n3ds) fn read_alola(rom: &Arc<Rom>, assets: &[Asset], same: &HashMap<String, String>, islands: &islands::Islands) -> Dataset {
    let mut out = Dataset::default();
    let Some(pair) = Pair::of(&rom.code) else { return out };
    let files = Files::find(rom, pair);
    if !files.missing.is_empty() {
        out.notes.push(format!("Nicht gefunden: {}", files.missing.join(", ")));
    }
    let paths: HashSet<&str> = assets.iter().map(|a| a.path.as_str()).collect();
    let mut texts = Texts::read(rom.clone());
    let few = small(rom, 2, 12);
    // The lists of the Pokédexes are larger than other small tables.
    let lists: Vec<Members> = (0..rom.files.len()).filter(|i| Garc::parse(rom.data(*i)).is_ok_and(|g| g.members.len() == 2 && g.members.iter().all(|m| m.1 < 0x20000))).map(|i| members(rom, i)).collect();
    let index = tables::read(&files, &lists, &texts, &mut out);
    let lines = small(rom, files.trainers.len(), 4000);
    let ids = trainers::read(&files, &lines, &mut texts, &index, &mut out);
    trainers::guests(&files, &small(rom, 40, 400), &small(rom, 999, 999), &texts, &mut out);
    alola::gifts(&few, &texts, &index, &mut out);
    alola::shops(&files, &mut out);

    let mut all: Vec<Source> = Vec::new();
    for (z, setup, data) in alola::scripts_of(rom, islands) {
        let title = &islands.names[z];
        let (name, title) = if setup { (format!("{z}.start"), format!("{title} · Aufbau")) } else { (z.to_string(), title.clone()) };
        all.push(Source { name, title, data, texts: (STORY, islands.zones[z].texts), first: None, number: None });
    }
    all.extend(shared(rom, &files));
    let archive = rom.files.iter().position(|f| f.path.ends_with(".bcsar"));
    let known = archive.and_then(|a| sound::songs(rom.data(a)).ok()).unwrap_or_default();
    let folder = archive.map_or("", |a| rom.files[a].path.rsplit_once('/').map_or("", |f| f.0));
    let songs: Vec<Option<String>> = known.iter().map(|s| s.1.as_ref().map(|f| format!("{folder}/{f}")).filter(|p| paths.contains(p.as_str()))).collect();
    // The upper half of a number says that it is a stream.
    let song = |n: u32| json!(songs.get((n & 0xFFFF) as usize).cloned().flatten());
    let mut scripts = Scripts::new(true, all, files.ranges.clone(), ids, songs.clone());
    if !scripts.has_ranges() {
        out.notes.push("Die Nummern der gemeinsamen Skripte wurden nicht gefunden.".into());
    }
    // People are the archive with the most of them.
    let mut count: HashMap<&str, usize> = HashMap::new();
    for a in assets.iter().filter(|a| a.group == "Charaktere") {
        *count.entry(a.path.split('#').next().unwrap_or_default()).or_default() += 1;
    }
    let models = count.into_iter().max_by_key(|c| (c.1, c.0)).map(|c| c.0.to_owned());
    let context = alola::Context { rom, islands, index: &index, paths: &paths, models, same, songs: &song };
    alola::write(&context, &mut scripts, &mut texts, &mut out);
    scripts.finish(&mut texts, &mut out);
    events::places(&mut out);
    attach(assets, &files, &mut out);
    texts.finish(&mut out);
    out
}

/// All scripts: two of each map and the shared ones
fn sources(rom: &Rom, files: &Files, plan: &Plan) -> Vec<Source> {
    let mut out = Vec::new();
    for (z, zone) in plan.zones.iter().enumerate() {
        let title = &plan.names[z];
        for (name, title, data) in [(z.to_string(), title.clone(), zone.script.as_slice()), (format!("{z}.start"), format!("{title} · Aufbau"), zone.start())] {
            out.push(Source { name, title, data: data.to_vec(), texts: (STORY, zone.texts), first: None, number: None });
        }
    }
    out.extend(shared(rom, files));
    out
}

/// Scripts that no map owns
fn shared(rom: &Rom, files: &Files) -> Vec<Source> {
    let mut out: Vec<Source> = Vec::new();
    let ranges = scripts::ranges(files);
    let highest = ranges.iter().map(|r| r.file).max().unwrap_or(0);
    // An archive with nothing but scripts, as many as the ranges need
    let is_script = |d: &[u8]| d.u16_at(4).is_ok_and(|m| m == 0xF1E0);
    let shared = (0..rom.files.len()).filter_map(|i| Garc::parse(rom.data(i)).ok()).find(|g| g.members.len() == highest + 1 && is_script(&g.get(0)) && is_script(&g.get(highest)));
    for r in ranges.iter().filter(|_| shared.is_some()) {
        let data = shared.as_ref().map(|g| g.get(r.file).into_owned()).unwrap_or_default();
        // Two ranges may share a file.
        if !out.iter().any(|s| s.number == Some(r.file)) {
            let first = ranges.iter().filter(|o| o.file == r.file).map(|o| o.first).min().unwrap_or(r.first);
            out.push(Source { name: format!("common.{}", r.file), title: format!("Gemeinsames Skript {first}"), data, texts: r.texts, first: Some(first), number: Some(r.file) });
        }
    }
    out
}
