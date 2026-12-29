//! Values, maps, texts and scripts of the games for the Nintendo DS.

mod code;
mod files;
pub(in crate::nds) mod layout;
mod maps;
mod ranges;
mod scripts;
mod tables;
mod texts;
mod trainers;
mod wild;

pub use maps::MOVEMENTS;

use super::gallery;
use super::nitro::TexSet;
use super::rom::{Rom, narc};
use crate::bytes::Bytes;
use crate::gamedata::Dataset;
use code::Code;
use files::Files;
pub(in crate::nds) use files::Pair;
use texts::Texts;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// Whether `read` knows the game
pub fn known(rom: &Rom) -> bool {
    Pair::of(&rom.code).is_some()
}

/// The maps of a game without what is on them, for the world view
pub(in crate::nds) struct Plan {
    pub pair: Pair,
    pub zones: Vec<layout::Zone>,
    pub matrices: Vec<layout::Matrix>,
    /// Names of the maps as in their records
    pub names: Vec<String>,
    places: Vec<String>,
}

impl Plan {
    pub fn read(rom: &Rom) -> Option<Self> {
        let pair = Pair::of(&rom.code)?;
        let files = Files::find(rom, pair);
        let code = Code::read(rom);
        let texts = Texts::read(&files, pair.fifth());
        let index = tables::Index::read(&files, &texts, &code, pair);
        let world = maps::World::read(&files, &code, &index, pair);
        Some(Self { pair, zones: world.zones, matrices: world.matrices, names: world.names, places: index.places })
    }

    /// Name of the place a zone belongs to
    pub fn place(&self, zone: usize) -> Option<&str> {
        self.places.get(self.zones.get(zone)?.name).map(|n| n.trim()).filter(|n| !n.is_empty())
    }

    /// Whether a map has ground. The first one of the fourth generation is
    /// everything around the others.
    pub fn is_place(&self, zone: usize) -> bool {
        (zone > 0 || self.pair.fifth()) && !self.cells(zone).0.is_empty()
    }

    /// Eight bytes for each area of the fourth generation: numbers of the
    /// textures for buildings and ground, then flags
    pub fn areas<'a>(&self, rom: &'a Rom) -> Vec<&'a [u8]> {
        let last = self.zones.iter().map(|z| z.area).max().unwrap_or(0);
        let fits = |m: &Vec<&[u8]>| {
            let count = m.len();
            let word = |d: &[u8], k: usize| u16::from_le_bytes([d[k], d[k + 1]]) as usize;
            count > last && count < 200 && m.iter().all(|d| d.len() == 8 && word(d, 0) < count && word(d, 2) <= count) && m.iter().any(|d| word(d, 2) > 40)
        };
        rom.files.iter().enumerate().filter_map(|(i, _)| narc(rom.data(i)).ok()).find(fits).unwrap_or_default()
    }

    /// Cells of a map in its matrix, and the corner and size of all of them in cells
    pub fn cells(&self, zone: usize) -> (Vec<usize>, [usize; 4]) {
        let f = maps::frame(&self.zones, &self.matrices, zone);
        let width = self.zones.get(zone).and_then(|z| self.matrices.get(z.matrix)).map_or(0, |m| m.width);
        (f.cells.iter().map(|c| c.1 * width + c.0).collect(), [f.x, f.y, f.width, f.height])
    }
}

/// Pictures and sounds of the viewer that records refer to
#[derive(Default)]
pub struct Assets {
    /// Paths of songs by their number in the game
    pub songs: HashMap<usize, String>,
    /// All paths
    pub paths: HashSet<String>,
    /// Pictures of people with their size, by the number that maps use
    pub people: HashMap<u16, (String, [u32; 2])>,
    /// Pictures and sounds of single things by category and number, with the
    /// name the viewer gives them
    numbered: HashMap<(&'static str, usize), (String, String)>,
}

/// Categories whose entries are named after a number, such as "025 Pikachu"
const NUMBERED: [(&str, &str, &str); 6] = [
    ("Pokémon-Rufe", "", "cry"), ("Pokémon-Icons", "", "icon"), ("Pokémon-Sprites", " – vorne", "front"), ("Pokémon-Sprites", " – hinten", "back"),
    ("Items", "", "item"), ("Trainer", "", "trainer"),
];

impl Assets {
    /// Takes over a picture or sound of the viewer.
    pub fn add(&mut self, group: &str, name: &str, path: &str) {
        self.paths.insert(path.to_owned());
        for (_, end, kind) in NUMBERED.iter().filter(|n| n.0 == group) {
            let female = !end.is_empty() && name.ends_with('♀');
            let Some((number, name)) = name.trim_end_matches(if female { " ♀" } else { "" }).strip_suffix(end).and_then(|n| n.split_once(' ')) else { continue };
            // Other entries of a category show parts or females.
            let plain = !name.contains([' ', '(', '♀']) || matches!(*kind, "item" | "trainer") && !name.contains('(') || name.starts_with("Nidoran");
            if let Some(number) = number.parse().ok().filter(|_| plain && !path.starts_with("pbr/")) {
                let entry = (name.to_owned(), path.to_owned());
                // Some Pokémon only have the picture of a female.
                if female { _ = self.numbered.entry((kind, number)).or_insert(entry) } else { _ = self.numbered.insert((kind, number), entry) }
            }
        }
    }

    fn path(&self, kind: &'static str, number: usize) -> Option<&str> {
        self.numbered.get(&(kind, number)).map(|n| n.1.as_str())
    }

    /// Fills in the pictures and cries of Pokémon, items and trainers.
    fn attach(&self, pair: Pair, out: &mut Dataset) {
        // A few cries consist of several sounds and have no name in the viewer.
        let archive = self.path("cry", 1).and_then(|p| p.strip_suffix("1.0"));
        for n in 1..=tables::last_pokemon(pair) {
            let cry = self.path("cry", n).map(str::to_owned).or_else(|| Some(format!("{}{n}.0", archive?)).filter(|p| self.paths.contains(p)));
            let Some(r) = out.get_mut(&format!("pokemon/{n}")) else { continue };
            // Species without a male picture only have the other one.
            let pictures: Vec<&str> = ["front", "back"].iter().filter_map(|k| self.path(k, n)).collect();
            r.value["pictures"] = json!(pictures);
            for (key, p) in [("cry", cry.as_deref()), ("icon", self.path("icon", n))] {
                if let Some(p) = p {
                    r.value[key] = json!(p);
                }
            }
        }
        for n in 1..1000 {
            if let (Some(p), Some(r)) = (self.path("item", n), out.get_mut(&format!("item/{n}"))) {
                r.value["picture"] = json!(p);
            }
        }
        // The pictures of trainers follow the classes, with some left out.
        let class = |picture: usize| if pair.fifth() { gallery::trainer_class(picture) } else { picture };
        let by_class: HashMap<usize, &(String, String)> = self.numbered.iter().filter(|(k, _)| k.0 == "trainer").map(|(k, v)| (class(k.1), v)).collect();
        let ids: Vec<String> = out.table("trainers").iter().map(|t| t.id.clone()).collect();
        for id in ids {
            let Some(r) = out.get_mut(&id) else { continue };
            let own = r.value["class"].as_str().unwrap_or_default().replace("PKMN", "").to_lowercase();
            let number = r.value["class_number"].as_u64().unwrap_or(0) as usize;
            if let Some((_, path)) = by_class.get(&number).filter(|(name, _)| name.replace("PKMN", "").to_lowercase() == own) {
                r.value["picture"] = json!(path);
            }
        }
    }

    fn song(&self, number: u16) -> Value {
        json!(self.songs.get(&(number as usize)))
    }

    /// Adds the picture of a person. Some are models or filled in by scripts.
    fn person(&self, v: &mut Value, number: u16) {
        if let Some((p, [w, h])) = self.people.get(&number) {
            v["sprite"] = json!(p);
            v["sprite_size"] = json!({"width": w, "height": h});
        }
    }
}

pub fn read(rom: &Rom, mut assets: Assets) -> Dataset {
    let mut out = Dataset::default();
    let Some(pair) = Pair::of(&rom.code) else { return out };
    let files = Files::find(rom, pair);
    if !files.missing.is_empty() {
        out.notes.push(format!("Nicht gefunden: {}", files.missing.join(", ")));
    }
    let code = Code::read(rom);
    let mut texts = Texts::read(&files, pair.fifth());
    let index = tables::read(rom, &files, &mut texts, &code, pair, &mut out);
    let trainers = trainers::read(&files, &mut texts, &index, pair, &mut out);
    assets.people = people(rom, &code, pair, &assets.paths);
    let world = maps::World::read(&files, &code, &index, pair);
    let mut scripts = scripts::Scripts::new(&files, &texts, &code, pair, trainers, world.zones.len());
    if !scripts.has_ranges() {
        out.notes.push("Die Nummern der gemeinsamen Skripte wurden nicht gefunden.".into());
    }
    let trees = if pair == Pair::HeartGoldSoulSilver { trees(rom) } else { Vec::new() };
    maps::write(&world, &code, &index, &mut scripts, &mut texts, &trees, &assets, &mut out);
    wild::others(rom, pair, &special_place, &mut out);
    scripts.finish(&mut texts, &mut out);
    assets.attach(pair, &mut out);
    texts.finish(&mut out);
    out
}

/// Name for wild Pokémon without a map
fn special_place(key: &str) -> String {
    let number = |k: &str| k.rsplit('.').next().and_then(|n| n.parse::<usize>().ok()).map_or(0, |n| n + 1);
    match key {
        "honey_trees" => "Honigbäume".into(),
        "trophy_garden" => "Trophäengarten".into(),
        "great_marsh" => "Großmoor".into(),
        "bug_contest" => "Käferturnier".into(),
        k if k.starts_with("safari") => format!("Safari-Zone · Gebiet {:02}", number(k)),
        k if k.starts_with("grotto") => format!("Versteckte Lichtung {:02}", number(k)),
        k => k.to_owned(),
    }
}

/// Trees that drop Pokémon, one list for each map
fn trees(rom: &Rom) -> Vec<&[u8]> {
    let fits = |m: &Vec<&[u8]>| {
        // Two counts, three lists of six Pokémon, six positions for each tree
        let tree = |d: &&[u8]| match (d.first(), d.get(2)) {
            (Some(0), Some(0)) => d.len() == 4,
            (Some(a), Some(b)) => d.len() == 4 + 72 + 24 * (*a as usize + *b as usize),
            _ => false,
        };
        m.len() > 400 && m.iter().all(tree) && m.iter().any(|d| d.len() > 4)
    };
    rom.files.iter().enumerate().filter_map(|(i, _)| narc(rom.data(i)).ok()).find(fits).unwrap_or_default()
}

/// Pictures of people by the number that maps use for them
fn people(rom: &Rom, code: &Code, pair: Pair, paths: &HashSet<String>) -> HashMap<u16, (String, [u32; 2])> {
    let role = if pair.fifth() { "a/0/4/9" } else { "data/mmodel/mmodel.narc" };
    let Some(file) = rom.find_role(role) else { return HashMap::new() };
    let members = narc(rom.data(file)).unwrap_or_default();
    let count = members.len();
    let path = |member: usize| {
        let path = Some(format!("{}#{member}.0", rom.files[file].path)).filter(|p| paths.contains(p))?;
        Some((path, TexSet::parse(members.get(member)?).ok()??.size(0)?))
    };
    let word = |e: &[u8], k: usize| u16::from_le_bytes([e[2 * k], e[2 * k + 1]]);
    let mut out = HashMap::new();
    let mut add = |number: u16, member: u16| {
        if let Some(p) = path(member as usize) {
            out.entry(number).or_insert(p);
        }
    };
    if pair.fifth() {
        // Count, then a record of 28 bytes for each kind of person
        let table = rom.files.iter().enumerate().filter_map(|(i, _)| narc(rom.data(i)).ok()).find(|m| {
            m.len() == 1 && m[0].u32_at(0).is_ok_and(|n| n > 500 && m[0].len() == 4 + 28 * n as usize)
        });
        table.iter().flat_map(|m| m[0][4..].chunks_exact(28)).for_each(|e| add(word(e, 0), word(e, 8)));
        return out;
    }
    if pair == Pair::HeartGoldSoulSilver {
        // Number, graphic and flags. Who has no graphic of its own refers to the first one.
        if let Some(d) = code.find_words(&[1, 0, 0, 2, 1, 0, 3, 2, 0, 4, 3, 0, 5, 4, 0]) {
            let list = d.chunks_exact(6).take_while(|e| word(e, 0) != 0xFFFF).take(2000);
            list.filter(|e| (word(e, 1) as usize) < count && (word(e, 1) > 0 || word(e, 2) == 0)).for_each(|e| add(word(e, 0), word(e, 1)));
        }
    } else if let Some(d) = code.find_words(&[1, 0, 0, 0, 2, 0, 1, 0, 3, 0, 2, 0, 4, 0, 3, 0, 5, 0, 4, 0]) {
        d.chunks_exact(8).take_while(|e| word(e, 1) == 0 && word(e, 0) != 0xFFFF).take(2000).filter(|e| (word(e, 2) as usize) < count).for_each(|e| add(word(e, 0), word(e, 2)));
    }
    out
}
