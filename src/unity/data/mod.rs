//! Data of Brilliant Diamond and Shining Pearl: tables, maps, texts and scripts.
//! All of them are objects with named fields; the names of numbers are in the
//! metadata of the program.

mod lists;
mod maps;
mod scripts;
mod tables;
mod texts;

pub use maps::{OUTSIDE, SAFARI, Spot};

use super::files::{At, Files, Library};
use super::metadata::{self, Enums};
use super::value::Value as Object;
use crate::gamedata::Dataset;
use crate::library::Asset;
use crate::switch::program;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

/// Bundles with tables, below the folder of all bundles
const BUNDLES: [&str; 7] = [
    "Pml/personal_masterdatas", "Dpr/masterdatas", "UIs/masterdatas/uimasterdatas", "UnderGround/data/ugdata", "UgFather/ugfdata", "Dpr/statueeffectdata", "LightStone/uglightstonedata",
];
const SETTINGS: &str = "Dpr/scriptableobjects/gamesettings";
const METADATA: &str = "Data/Managed/Metadata/global-metadata.dat";

static NOTHING: Object = Object::List(Vec::new());

/// "pokemon/25"
fn id_of(kind: &str, number: i64) -> String {
    format!("{kind}/{number}")
}

/// Event and file of a recording
pub struct Song {
    /// "R201_DAY", "PV_025_00_00"
    pub event: String,
    pub music: bool,
    pub path: String,
}

/// Tables and names that all parts need
pub struct Game<'a> {
    files: Files<'a>,
    tables: HashMap<String, Object>,
    settings: Object,
    /// File of the settings, whose tables point to each other
    file: usize,
    enums: Enums,
    assets: HashSet<&'a str>,
    songs: HashMap<String, String>,
    cries: HashMap<String, String>,
}

impl<'a> Game<'a> {
    /// Only what the zones need
    fn small(library: &'a Library, romfs: &Path) -> Self {
        let mut files = Files::new(library);
        let settings = files.open(SETTINGS).and_then(|f| Ok(files.contained(f)?.first().map(|l| l.1))).ok().flatten();
        let (file, settings) = settings.and_then(|at| Some((at.file, files.read(at).ok()?))).unwrap_or((0, Object::List(Vec::new())));
        let enums = std::fs::read(romfs.join(METADATA)).ok().and_then(|d| Enums::read(&d).map_err(|e| eprintln!("{METADATA}: {e:#}")).ok()).unwrap_or_default();
        Self { files, tables: HashMap::new(), settings, file, enums, assets: HashSet::new(), songs: HashMap::new(), cries: HashMap::new() }
    }

    fn read(library: &'a Library, romfs: &Path, assets: &'a [Asset], songs: &[Song]) -> Self {
        let mut out = Self::small(library, romfs);
        let files = &mut out.files;
        let mut list: Vec<(String, At)> = Vec::new();
        for b in BUNDLES {
            let all = match files.open(b).and_then(|f| files.contained(f)) {
                Ok(l) => l,
                Err(e) => {
                    eprintln!("{b}: {e:#}");
                    continue;
                }
            };
            list.extend(all.into_iter().map(|(p, at)| (p.rsplit('/').next().unwrap_or(&p).trim_end_matches(".asset").to_lowercase(), at)));
        }
        let read = |(n, at): &(String, At)| Some((n.clone(), files.read(*at).ok()?));
        let tables = rayon::iter::ParallelIterator::collect(rayon::iter::ParallelIterator::filter_map(rayon::iter::IntoParallelRefIterator::par_iter(&list), read));
        let by = |music: bool| songs.iter().filter(|s| s.music == music).rev().map(|s| (s.event.to_uppercase(), s.path.clone())).collect();
        out.tables = tables;
        (out.assets, out.songs, out.cries) = (assets.iter().map(|a| a.path.as_str()).collect(), by(true), by(false));
        out
    }

    /// A table by its name in the listing of its bundle
    fn table(&self, name: &str) -> &Object {
        self.tables.get(&name.to_lowercase()).unwrap_or(&NOTHING)
    }

    /// An object that another one of the settings points to
    fn follow(&self, pointer: &Object) -> Option<Object> {
        let id = pointer.get("m_PathID").int();
        (id != 0 && pointer.get("m_FileID").int() == 0).then(|| self.files.read(At { file: self.file, id }).ok()).flatten()
    }

    fn setting(&self, name: &str) -> Object {
        self.follow(self.settings.get(name)).unwrap_or(Object::List(Vec::new()))
    }

    fn names(&self, list: &str) -> HashMap<i64, &str> {
        self.enums.names(list)
    }

    fn has_asset(&self, path: &str) -> bool {
        self.assets.contains(path)
    }

    fn cry(&self, species: i64, form: i64) -> Option<&String> {
        self.cries.get(&format!("PV_{species:03}_{form:02}_00")).or_else(|| self.cries.get(&format!("PV_{species:03}_00_00")).filter(|_| form == 0))
    }

    fn song(&self, event: &str) -> Option<&String> {
        self.songs.get(&event.to_uppercase())
    }
}

/// Where all zones are
pub fn spots(library: &Library, romfs: &Path) -> Vec<Spot> {
    maps::Zones::read(&Game::small(library, romfs)).spots()
}

/// Reads everything. Tables that are missing only cost what they contain.
pub fn read(library: &Arc<Library>, romfs: &Path, assets: &[Asset], songs: &[Song]) -> Dataset {
    let mut out = Dataset::default();
    let (game, mut texts) = rayon::join(|| Game::read(library, romfs, assets, songs), || texts::Texts::read(library.clone()));
    // Numbers that the program starts with are in the same file as its names.
    // The type chart has a block for each type.
    let chart = std::fs::read(romfs.join(METADATA)).ok().and_then(|d| metadata::blocks(&d, 18, 18, &|b| b.iter().all(|v| matches!(v, 0 | 2 | 4 | 8))).ok()).and_then(|l| program::type_chart(&l));
    let machines = tables::machines(&game);
    tables::pokemon(&game, &texts, &machines, &mut out);
    tables::moves(&game, &texts, &mut out);
    tables::abilities(&texts, &mut out);
    tables::natures(&texts, &mut out);
    tables::items(&game, &texts, &machines, &mut out);
    tables::types(&texts, chart.as_ref(), &mut out);
    let trainers = tables::trainers(&game, &mut texts, &mut out);
    tables::tower(&game, &mut texts, &mut out);
    let mut scripts = scripts::Scripts::read(library);
    scripts.learn(&game);
    let zones = maps::Zones::read(&game);
    let doors = maps::doors(library, &zones);
    lists::trades(&game, &mut texts, &mut out);
    lists::underground(&game, &texts, &mut out);
    lists::shops(&game, &mut out);
    lists::rewards(&game, &mut out);
    lists::encounters(&game, &zones, &texts, &mut out);
    maps::write(&game, &zones, &doors, &trainers, &mut scripts, &mut texts, &mut out);
    scripts.finish(&game, &zones, &mut texts, &mut out);
    lists::from_scripts(&mut out);
    texts.finish(&mut out);
    out
}
