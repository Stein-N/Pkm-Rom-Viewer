//! Asset catalog of Pokémon Legends: Arceus, which has Trinity files in GFPAK
//! archives and next to them.

use super::files::Files;
use super::gallery::Names;
use super::look::{Look, Tint};
use super::model::{self, dir_of, join};
use super::tree::{Tree, walk, words};
use super::data::{self, hisui::Area};
use super::{bntx, events, flat, hisui, people, sarc, trpfs::hash_path, wwise};
use crate::audio::Sound;
use crate::cast::readable;
use crate::library::{Asset, Kind, LoadedModel, Source};
use crate::scene::*;
use crate::world::{Collision, World};
use crate::{text, topview};
use anyhow::{Context, Result};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use crate::gamedata::Dataset;
use crate::once::once;

/// Folder of nearly all models of the field
const FIELD: &str = "bin/field/model/pack/";
/// Tables the game always keeps in memory
const RESIDENT: &str = "bin/archive/field/resident_release.gfpak";
/// Table of the people. Its name is not known, only the hash of its path.
const PEOPLE: u64 = 0xa9dd_65d3_b72d_71e3;
/// Movements of the Pokémon that carry the player
const RIDES: &str = "bin/archive/field/ride_pokemon.gfpak";

/// By the name of the model
type Dyes = HashMap<String, Vec<Dye>>;

/// Someone put together from models
struct Person {
    path: String,
    name: String,
    /// Name and parts of each outfit
    looks: Vec<(String, Vec<(String, Look)>)>,
    /// Animation tables. The animations lie next to them.
    motions: BTreeSet<String>,
}

/// What the player wears in the beginning and what almost everyone wears later.
/// `#` stands for the body, `?` for any number.
const OUTFITS: [(&str, [&str; 6]); 2] = [
    ("Expeditionsuniform", [
        "face/#_face0001_00_default",
        "eyebrow/#_eyb0001_00_default",
        "hair/#_hrs000?_00_default",
        "dress/#_drs0001_00_default",
        "shoes/#_ftw0002_00_default",
        "bag/#_bag0001_00_default",
    ]),
    ("Alltagskleidung", [
        "face/#_face0001_00_default",
        "eyebrow/#_eyb0001_00_default",
        "hair/#_hrs000?_00_default",
        "dress/#_drs0008_00_casual",
        "shoes/#_ftw0014_00_casual",
        "",
    ]),
];

/// Colors of hair and eyes in the beginning, by the end of their entries
const START_COLORS: [&str; 2] = ["_darknavy", "_gray"];

/// Colors of hair, for which the game has no text
const HAIR_COLORS: [(&str, &str); 14] = [
    ("darkbrown", "Dunkelbraun"), ("darknavy", "Blauschwarz"), ("platinumbrown", "Hellbraun"), ("black", "Schwarz"),
    ("white", "Weiß"), ("red", "Rot"), ("navy", "Dunkelblau"), ("turquoise", "Türkis"), ("violet", "Violett"),
    ("pink", "Rosa"), ("green", "Grün"), ("yellow", "Gelb"), ("orange", "Orange"), ("blonde", "Blond"),
];

/// Choice of the player for a part: its entry in the table, its name and look
#[derive(Clone)]
struct Dye {
    entry: String,
    name: String,
    look: Look,
}

pub struct ArceusSource {
    title: String,
    tree: Tree,
    assets: Vec<Asset>,
    people: HashMap<String, Person>,
    /// Colors of the player's clothes by the name of the model
    dyes: Dyes,
    /// Animations of cutscenes by the model they move, like "pm0483_11_00"
    scenes: HashMap<String, Vec<String>>,
    audio: wwise::Banks,
    data: OnceLock<Arc<Dataset>>,
    areas: Vec<Area>,
}

/// Lines of a text file, and the same by label.
fn texts(tree: &Tree, name: &str) -> (Vec<String>, HashMap<String, String>) {
    texts_in(tree, "common", name)
}

fn texts_in(tree: &Tree, folder: &str, name: &str) -> (Vec<String>, HashMap<String, String>) {
    let read = |language: &str| {
        let get = |ext: &str| std::fs::read(tree.root.join(format!("bin/message/{language}/{folder}/{name}.{ext}")));
        let lines = text::lines(&get("dat").ok()?).ok()?;
        let labels = get("tbl").ok().and_then(|d| text::labels(&d).ok()).unwrap_or_default();
        Some((lines.clone(), labels.into_iter().zip(lines).collect()))
    };
    ["German", "English"].into_iter().find_map(read).unwrap_or_default()
}

/// Names of species and forms. A table says which ones the models show.
fn names(tree: &Tree) -> Names {
    let mut names = Names { species: texts(tree, "monsname").0, items: texts(tree, "itemname").0, moves: texts(tree, "wazaname").0, ..Names::default() };
    for (label, name) in texts(tree, "zkn_form").1 {
        let ids = label.strip_prefix("ZKN_FORM_").and_then(|l| l.split_once('_'));
        if let Some((Ok(species), Ok(form))) = ids.map(|(s, f)| (s.parse(), f.parse())).filter(|_| readable(&name)) {
            names.forms.insert((species, form), name);
        }
    }
    let table = std::fs::read(tree.root.join("bin/pokemon/table/poke_resource_table.trpmcatalog")).unwrap_or_default();
    for t in flat::root(&table).into_iter().flat_map(|r| r.vec(1).tables()) {
        let (Some(id), Some(path)) = (t.table(0), t.str(1)) else { continue };
        let short = |i: usize| id.field(i).map_or(0, |at| u16::from_le_bytes([id.buf.get(at).copied().unwrap_or(0), id.buf.get(at + 1).copied().unwrap_or(0)])) as usize;
        if let Some(model) = path.rsplit('/').next().and_then(|f| f.strip_suffix(".trmdl")) {
            names.models.entry(model.to_owned()).or_insert((short(0), short(1)));
        }
    }
    names
}

/// Models in archives, by the names of the archives and the paths in the
/// resident tables.
fn archived_models(tree: &Tree) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for path in tree.archives.keys() {
        let Some(dir) = path.strip_prefix("bin/archive/").and_then(|p| p.strip_suffix(".gfpak")) else { continue };
        let name = &dir[dir_of(dir).len()..];
        found.insert(format!("bin/{dir}/{name}.trmdl"));
    }
    if let Some(resident) = tree.archives.get(RESIDENT) {
        let files: Vec<BTreeSet<String>> = (0..resident.entries.len())
            .into_par_iter()
            .filter_map(|i| resident.read(i).ok())
            .map(|d| words(&d).filter(|w| w.ends_with(".trmdl")).map(str::to_owned).collect())
            .collect();
        found.extend(files.into_iter().flatten());
    }
    // Others are only mentioned by their own files. The plants lie next to the
    // terrain, often the same ones in several areas.
    let mut plants: BTreeMap<String, String> = BTreeMap::new();
    for (path, archive) in &tree.archives {
        let terrain = path.strip_prefix("bin/archive/field/terrain/").map(|p| p.trim_end_matches(".gfpak"));
        let dir = match terrain {
            Some(area) => format!("bin/field/terrain/{area}/terrain/"),
            None if path.starts_with("bin/archive/field/model/") => FIELD.to_owned(),
            None => continue,
        };
        let small = (0..archive.entries.len()).into_par_iter().filter(|&i| archive.entries[i].size() < 4096);
        let more: Vec<String> = small
            .filter_map(|i| archive.read(i).ok())
            .filter_map(|d| words(&d).find_map(|w| w.strip_suffix(".trmsh")?.split("_lod").next()).map(str::to_owned))
            .filter(|mesh| tree.contains(&format!("{dir}{mesh}.trmdl")))
            .collect();
        for mesh in more {
            let path = format!("{dir}{mesh}.trmdl");
            if terrain.is_some() {
                plants.entry(mesh).or_insert(path);
            } else {
                found.insert(path);
            }
        }
    }
    found.extend(plants.into_values());
    found
}

fn strings(t: Option<flat::Table>, i: usize) -> Vec<String> {
    t.map(|t| t.vec(i).strs().map(str::to_owned).collect()).unwrap_or_default()
}

/// What the names of generic people say, in German: "dm_face0004_00_vi_middle_m_a"
fn describe_person(model: &str) -> String {
    let words: Vec<&str> = model.split('_').skip(3).collect();
    let has = |w: &str| words.contains(&w);
    let clan = match words[..] {
        ["na", .., "d"] => "Diamant-Clan",
        ["na", .., "p"] => "Perl-Clan",
        ["na", ..] => "Wildnis",
        ["vi", ..] => "Jubeldorf",
        _ => "Galaktik-Expedition",
    };
    let who = match () {
        _ if has("infant") => "Kleinkind",
        _ if has("children") => if has("f") { "Mädchen" } else { "Junge" },
        _ if has("old") => if has("f") { "ältere Frau" } else { "älterer Mann" },
        _ if has("young") => if has("f") { "junge Frau" } else { "junger Mann" },
        _ => if has("f") { "Frau" } else { "Mann" },
    };
    format!("{clan}, {who}")
}

/// Everyone in the table of people.
fn everyone(tree: &Tree) -> Vec<Person> {
    let Some(data) = tree.read_hash(PEOPLE) else { return Vec::new() };
    let list = texts(tree, "namelist").1;
    let names: HashMap<u64, &String> = list.iter().map(|(label, name)| (hash_path(label), name)).collect();
    let mut found: BTreeMap<String, Person> = BTreeMap::new();
    for t in flat::root(&data).into_iter().flat_map(|r| r.vec(0).tables()) {
        let Some(number) = t.str(1) else { continue };
        let models = strings(t.table(4), 1);
        // Red, green and blue of three colors by part, the skin comes first.
        let color = |k: usize, part: usize| -> Option<[f32; 3]> {
            let t = t.table(9)?;
            let c: [u32; 3] = std::array::from_fn(|i| t.vec(1 + 3 * k + i).u32(part));
            c.iter().any(|c| *c > 0).then(|| c.map(|c| bntx::decode_srgb(c.min(255) as u8)))
        };
        let parts: Vec<(String, Look)> = models.iter().enumerate()
            .filter(|(_, m)| m.ends_with(".trmdl") && !m.contains("/base/") && tree.contains(m))
            .map(|(i, m)| {
                let tint = Tint { skin: color(0, 0), layers: std::array::from_fn(|k| color(k, i)) };
                (m.clone(), Look { tint, ..Look::default() })
            })
            .collect();
        let Some((last, _)) = parts.last() else { continue };
        let model = last.rsplit('/').next().unwrap_or(last).trim_end_matches(".trmdl").to_owned();
        let alone = parts.len() == 1;
        let label = names.get(&t.u64(2, 0)).filter(|n| readable(n)).map(|n| (*n).clone());
        let person = found.entry(number.to_owned()).or_insert_with(|| {
            let id = if alone { model.clone() } else { format!("npc{number}") };
            let label = label.or_else(|| (!alone).then(|| describe_person(&model)));
            let path = if alone { last.clone() } else { format!("bin/chara/data/cc/npc{number}") };
            Person { path, name: label.map_or(id.clone(), |l| format!("{id} ({l})")), looks: Vec::new(), motions: BTreeSet::new() }
        });
        person.motions.extend(strings(t.table(3), 1).into_iter().filter(|m| m.contains('/')));
        if person.looks.iter().all(|l| l.1 != parts) {
            person.looks.push((format!("Variante {}", person.looks.len() + 1), parts));
        }
    }
    let mut list: Vec<Person> = found.into_values().collect();
    // The same story character may have several numbers.
    let mut seen = BTreeSet::new();
    list.retain(|p| seen.insert(p.path.clone()));
    list
}

fn short_color(t: &flat::Table, first: usize) -> Option<[f32; 3]> {
    let c: [u8; 3] = std::array::from_fn(|i| t.u8(first + i, 0));
    c.iter().any(|c| *c > 0).then(|| c.map(bntx::decode_srgb))
}

/// What the tailor and the hairdresser offer, and the names of the garments.
fn dyes(tree: &Tree) -> (Dyes, HashMap<String, String>) {
    let list = texts(tree, "dressup_item_name").1;
    let names: HashMap<u64, &String> = list.iter().map(|(label, name)| (hash_path(label), name)).collect();
    let skin = skin(tree);
    let (mut found, mut garments) = (Dyes::new(), HashMap::new());
    for body in ["p1", "p2"] {
        let table = std::fs::read(tree.root.join(format!("bin/chara/table/dressup_table_{body}.bin"))).unwrap_or_default();
        for t in flat::root(&table).into_iter().flat_map(|r| r.vec(0).tables()) {
            // Each kind of part has a column of its own for the model.
            let Some(model) = (27..45).filter_map(|i| t.str(i)).find(|m| m.starts_with(body)) else { continue };
            let entry = t.str(0).unwrap_or_default();
            let color = entry.rsplit('_').next().unwrap_or_default();
            let known = |i: usize| names.get(&t.u64(i, 0)).filter(|n| readable(n) && **n != "n/a").map(|n| (*n).clone());
            if let Some(name) = known(3) {
                garments.entry(model.to_owned()).or_insert(name);
            }
            let label = known(5).or_else(|| HAIR_COLORS.iter().find(|h| h.0 == color).map(|h| h.1.to_owned()));
            let tint = Tint { skin, layers: [11, 16, 21].map(|i| short_color(&t, i)) };
            let print = t.str(39).filter(|p| p.starts_with(body)).map(str::to_owned);
            let list = found.entry(model.to_owned()).or_default();
            let name = label.unwrap_or_else(|| format!("Variante {}", list.len() + 1));
            list.push(Dye { entry: entry.to_owned(), name, look: Look { tint, print, ..Look::default() } });
        }
    }
    (found, garments)
}

/// The lightest skin the player can choose.
fn skin(tree: &Tree) -> Option<[f32; 3]> {
    let table = std::fs::read(tree.root.join("bin/chara/table/skin_color_table.bin")).ok()?;
    short_color(&flat::root(&table).ok()?.vec(0).table(0)?, 1)
}

/// Both players in their outfits.
fn players(tree: &Tree, dyes: &Dyes) -> Vec<Person> {
    let skin = skin(tree);
    let find = |body: &str, pattern: &str| -> Option<String> {
        let path = |n: usize| {
            let part = pattern.replace('#', body).replace('?', &n.to_string());
            let name = part.rsplit('/').next().unwrap_or_default().to_owned();
            format!("bin/chara/data/pc/{body}/model/{part}/{name}.trmdl")
        };
        (0..10).map(path).find(|p| tree.contains(p))
    };
    let look = |path: &str| {
        let list = path.rsplit('/').next().and_then(|f| dyes.get(f.trim_end_matches(".trmdl")));
        let start = list.and_then(|l| l.iter().find(|d| START_COLORS.iter().any(|c| d.entry.ends_with(c))).or(l.first()));
        let mut look = start.map(|d| d.look.clone()).unwrap_or_default();
        look.tint.skin = skin;
        look
    };
    [("p1", "Rei"), ("p2", "Akari")].iter().filter_map(|(body, name)| {
        let looks: Vec<(String, Vec<(String, Look)>)> = OUTFITS.iter().map(|(label, parts)| {
            let parts = parts.iter().filter_map(|p| find(body, p));
            ((*label).to_owned(), parts.map(|p| (look(&p), p)).map(|(look, p)| (p, look)).collect())
        }).collect();
        let part = |m: &String| m.rsplit('/').nth(1).unwrap_or_default().to_owned();
        let own = looks.iter().flat_map(|l| &l.1).map(|(m, _)| format!("bin/chara/data/pc/{body}/motion/{}/x", part(m)));
        let motions = own.chain(["#226110e896c24b7b/x".to_owned()]).collect();
        (!looks.iter().all(|l| l.1.is_empty())).then(|| Person {
            path: format!("bin/chara/data/pc/{body}"),
            name: format!("Spielfigur · {name}"),
            looks,
            motions,
        })
    }).collect()
}

/// Id of the model a file of a cutscene moves: "d210_pm0483_11_00_anim_03"
fn moved_by(path: &str) -> Option<String> {
    let name = path.rsplit('/').next()?;
    let folder = path.rsplit('/').nth(2).unwrap_or_default();
    [folder, name].iter().find_map(|s| {
        let at = ["pm", "tr", "item_"].iter().find_map(|p| s.find(p))?;
        let id: String = s[at..].split('.').next()?.to_owned();
        let digits = id.trim_start_matches(|c: char| !c.is_ascii_digit()).bytes().take_while(u8::is_ascii_digit).count();
        (digits >= 3).then(|| {
            let mut words = id.split('_');
            let first = words.next().unwrap_or_default().to_owned();
            let rest = words.take_while(|w| w.bytes().all(|b| b.is_ascii_digit()) && w.len() < 4);
            rest.fold(first, |a, w| format!("{a}_{w}"))
        })
    })
}

/// Group and name of a model.
fn describe(path: &str, names: &Names) -> (&'static str, String) {
    let stem = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".trmdl");
    if let Some(name) = names.pokemon(stem) {
        return ("Pokémon", name);
    }
    let parts: Vec<&str> = path.split('/').collect();
    let group = match parts[..] {
        ["bin", "pokemon", ..] => "Pokémon",
        ["bin", "chara", "data", "pc", ..] => "Spielfigur & Kleidung",
        ["bin", "chara", "data", "item", ..] => "Gegenstände",
        ["bin", "chara", "data", "cc", ..] => "Charaktere · Einzelteile",
        ["bin", "chara", ..] => "Charaktere",
        ["bin", "demo", ..] => "Zwischensequenzen",
        ["bin", "effect", ..] => "Kampf-Effekte",
        _ => match stem.split('_').next().unwrap_or_default() {
            "room" => "Gebäude & Innenräume",
            "plants" => "Umgebung · Pflanzen",
            "ground" | "wall" => "Umgebung · Felsen & Höhlen",
            "objects" => "Umgebung · Bauwerke & Objekte",
            "item" => "Gegenstände",
            "gimmick" => "Umgebung · Weitere",
            _ => "Weitere Modelle",
        },
    };
    (group, stem.to_owned())
}

/// Group and name of a texture.
fn describe_texture(path: &str, names: &Names) -> (String, String) {
    let stem = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".bntx").trim_end_matches(".arc");
    let parts: Vec<&str> = path.split('/').collect();
    let number = |i: usize| stem.split('_').nth(i).and_then(|n| n.parse::<usize>().ok());
    match parts[..] {
        [_, "appli", "res_pokemon", folder, ..] => {
            // "pokeicon_l_0025_001_000_n_00000000_fn_r" has the numbers of the
            // model pm0025_01_00 and an r for shiny colors.
            let label = (|| names.pokemon(&format!("pm{:04}_{:02}_{:02}", number(2)?, number(3)?, number(4)?)))();
            let label = label.map(|l| if stem.ends_with("_r") { l + " · Schillernd" } else { l });
            let group = if folder.contains("_l") { "Pokémon-Icons" } else { "Pokémon-Icons · Klein" };
            (group.into(), label.unwrap_or_else(|| stem.to_owned()))
        }
        [_, "appli", "res_item", ..] => {
            let label = number(1).and_then(|id| Some(format!("{id:04} {}", names.items.get(id).filter(|n| readable(n))?)));
            ("Items".into(), label.unwrap_or_else(|| stem.to_owned()))
        }
        [_, "appli", folder, ..] => {
            let has = |words: &[&str]| words.iter().any(|w| folder.contains(w));
            let group = match () {
                _ if has(&["map"]) => "Overlay · Karte",
                _ if has(&["pokedex", "pokeget"]) => "Overlay · Pokédex",
                _ if has(&["icon", "marking"]) => "Overlay · Symbole",
                _ if has(&["battle", "blost"]) => "Overlay · Kampf",
                _ if has(&["credit", "title", "oneshot", "boot"]) => "Titelbild & Abspann",
                _ => "Overlay · Menüs",
            };
            (group.into(), stem.to_owned())
        }
        [_, "field", "env", ..] => ("Licht & Spiegelungen".into(), stem.to_owned()),
        _ => {
            // The other folders only have other names than in Scarlet.
            let path = path.trim_start_matches("bin/");
            names.describe(&path.replacen("chara/data/pc/", "chara/model_pc/", 1).replacen("chara/data/item/", "chara/model_ob/", 1))
        }
    }
}

/// Textures the materials of a model name, also those of its shiny look.
fn textures_of(tree: &Tree, path: &str) -> Vec<String> {
    let dir = dir_of(path);
    let file = tree.read(path).ok().and_then(|d| Some(flat::root(&d).ok()?.vec(3).str(0)?.to_owned()));
    let Some(file) = file else { return Vec::new() };
    let rare = file.replace(".trmtr", "_rare.trmtr");
    [file, rare].iter()
        .filter_map(|f| tree.read(&join(dir, f)).ok())
        .flat_map(|d| {
            let materials = flat::root(&d).map(|r| r.vec(1).tables().flat_map(|m| m.vec(2).tables()).filter_map(|t| t.str(1)).map(|n| join(dir, n)).collect());
            materials.unwrap_or_else(|_| Vec::new())
        })
        .filter(|t| tree.contains(t))
        .collect()
}

/// Walls that only keep the player inside have models without a mesh.
fn is_barrier(tree: &Tree, path: &str) -> bool {
    let empty = || {
        let model = tree.read(path).ok()?;
        let mesh = tree.read(&join(dir_of(path), flat::root(&model).ok()?.vec(1).table(0)?.str(0)?)).ok()?;
        Some(flat::root(&mesh).ok()?.vec(1).len == 0)
    };
    path.contains("/wall_") && empty().unwrap_or(false)
}

/// Names of sound events, from the places that mention most of them.
fn sound_words(tree: &Tree) -> Vec<String> {
    const FOLDERS: [&str; 6] = ["haxe", "sound/table", "event", "capture", "trainer", "demo/sequence"];
    let mut files = Vec::new();
    FOLDERS.iter().for_each(|f| walk(&tree.root, &format!("bin/{f}"), &mut files));
    walk(&tree.root, "bin/effect", &mut files);
    files.retain(|f| !f.starts_with("bin/effect") || f.ends_with(".wbin"));
    let mut found: Vec<String> = files.par_iter().filter_map(|f| std::fs::read(tree.root.join(f)).ok()).flat_map_iter(|d| events::words(&d).collect::<Vec<_>>()).collect();
    // All Pokémon walk and jump with the same few sounds.
    let pokemon = tree.archives.iter().filter(|a| a.0.starts_with("bin/archive/pokemon/")).step_by(3);
    let people = tree.archives.iter().filter(|a| a.0.starts_with("bin/archive/chara/data/tr/") || a.0.ends_with("/pc.gfpak"));
    let archives: Vec<_> = pokemon.chain(people).map(|a| a.1).collect();
    found.par_extend(archives.into_par_iter().flat_map_iter(|a| {
        // Textures and meshes are larger than everything with names.
        let small = (0..a.entries.len()).filter(|&i| a.entries[i].size() < 60_000);
        small.filter_map(|i| a.read(i).ok()).flat_map(|d| events::words(&d).collect::<Vec<_>>()).collect::<Vec<_>>()
    }));
    found
}

impl ArceusSource {
    /// The area of a world or of its picture
    fn area(&self, path: &str) -> Result<&Area> {
        self.areas.iter().find(|a| path.rsplit('/').next() == Some(&a.name)).context("no such area")
    }

    /// An area from above, as large as its record says
    fn picture(&self, path: &str) -> Result<Texture> {
        let data = self.data().context("no data")?;
        let bounds = &data.get(path).context("no such map")?.value["bounds"];
        let world = hisui::load(&self.tree, self.area(path)?)?;
        let mut picture = topview::of_world(&world, bounds)?;
        picture.name = path.trim_start_matches("map/").to_owned();
        Ok(picture)
    }

    /// The `romfs` folder, if this is such a game
    pub fn find(dir: &Path) -> Option<PathBuf> {
        let romfs = dir.join("romfs");
        (romfs.join("bin/archive").is_dir() && romfs.join("bin/haxe").is_dir()).then_some(romfs)
    }

    pub fn open(dir: &Path) -> Result<Self> {
        let romfs = Self::find(dir).context("romfs fehlt")?;
        let title = std::fs::read_to_string(dir.join("info.txt"))
            .ok()
            .and_then(|t| t.lines().find_map(|l| l.strip_prefix("Name:").map(|n| n.trim().to_owned())))
            .unwrap_or_else(|| "Pokémon-Legenden: Arceus".into());
        let audio = wwise::Banks::open(&romfs.join("bin/sound/NX64/wwise/bank"));
        let tree = Tree::open(romfs)?;
        let names = names(&tree);
        let mut people = everyone(&tree);
        let (dyes, garments) = dyes(&tree);
        people.extend(players(&tree, &dyes));

        let mut models: BTreeSet<String> = tree.loose.iter().filter(|p| p.ends_with(".trmdl")).cloned().collect();
        models.extend(names.models.keys().map(|m| format!("bin/pokemon/{}/{m}/mdl/{m}.trmdl", m.get(..6).unwrap_or(m))));
        models.extend(archived_models(&tree));
        // The bodies below the clothes have no geometry, marks of places are cubes.
        models.retain(|m| tree.contains(m) && !m.contains("/base/") && !m.contains("/shr_locator") && !is_barrier(&tree, m));
        let used: BTreeSet<&String> = models.iter().chain(people.iter().flat_map(|p| &p.looks).flat_map(|l| &l.1).map(|m| &m.0)).collect();
        let mut textures: BTreeSet<String> = used.into_par_iter().flat_map_iter(|m| textures_of(&tree, m)).collect();
        textures.extend(tree.loose.iter().filter(|p| p.ends_with(".bntx")).cloned());
        let menus: Vec<&String> = tree.loose.iter().filter(|p| p.ends_with(".arc") && !sarc::is_foreign(p)).collect();
        textures.extend(menus.into_par_iter().filter(|p| tree.read(p).is_ok_and(|d| sarc::has_pictures(&d))).cloned().collect::<Vec<_>>());

        let mut assets: Vec<Asset> = Vec::new();
        for path in models.iter().filter(|m| people.iter().all(|p| p.path != **m)) {
            let (group, mut name) = describe(path, &names);
            if let Some(garment) = garments.get(&name) {
                name += &format!(" ({garment})");
            }
            assets.push(Asset { kind: Kind::Model, group: group.into(), name, path: path.clone() });
        }
        for p in &people {
            let group = if p.path.contains("/pc/") { "Spielfigur & Kleidung" } else { "Charaktere" };
            assets.push(Asset { kind: Kind::Model, group: group.into(), name: p.name.clone(), path: p.path.clone() });
        }
        for path in textures {
            let (group, name) = describe_texture(&path, &names);
            assets.push(Asset { kind: Kind::Texture, group, name, path });
        }
        // The numbers of the files stop following the Pokédex.
        assets.sort_by_cached_key(|a| if a.group.starts_with("Pokémon") { (a.kind, a.name.clone()) } else { (a.kind, String::new()) });
        assets.extend(events::assets(&audio, sound_words(&tree), &names));
        let mut scenes: HashMap<String, Vec<String>> = HashMap::new();
        for path in tree.loose.iter().filter(|p| p.starts_with("bin/demo/") && p.ends_with(".tranm") && !p.contains("/pc/")) {
            if let Some(id) = moved_by(path) {
                scenes.entry(id).or_default().push(path.trim_end_matches(".tranm").to_owned());
            }
        }
        let people = people.into_iter().map(|p| (p.path.clone(), p)).collect();
        let areas = data::hisui::areas(&tree);
        let named = texts_in(&tree, "script", "place_name").1;
        for a in &areas {
            let number: String = a.name.trim_start_matches("ha_area").chars().take_while(char::is_ascii_digit).collect();
            let main = named.get(&format!("PLACENAME_AREA{number}")).filter(|n| readable(n)).unwrap_or(&a.name);
            let (group, name) = if a.name == a.part_of { ("Overworld", main.clone()) } else { ("Innenräume", format!("{main} · {}", a.name)) };
            assets.push(Asset { kind: Kind::World, group: group.into(), name: name.clone(), path: format!("area/{}", a.name) });
            assets.push(Asset { kind: Kind::Texture, group: "Karten · Draufsicht".into(), name, path: format!("map/{}", a.name) });
        }
        Ok(Self { title, tree, assets, people, dyes, scenes, audio, data: OnceLock::new(), areas })
    }

    /// Paths without extension of the animations of a model that is no person.
    fn motions(&self, path: &str) -> Vec<String> {
        let dir = dir_of(path);
        let stem = path[dir.len()..].trim_end_matches(".trmdl");
        let all = |dir: &str| self.tree.motions(dir).iter().map(|m| format!("{dir}{m}")).collect::<Vec<_>>();
        let mut found = match dir.strip_suffix("mdl/") {
            Some(parent) => all(&format!("{parent}anm/")),
            // One folder has everything of the field.
            None if dir == FIELD => all(dir).into_iter().filter(|m| m[dir.len()..].starts_with(stem)).collect(),
            None => all(dir),
        };
        if dir.starts_with("bin/chara/data/item/") {
            let shared = all("bin/chara/data/item/anm/");
            found.extend(shared.into_iter().filter(|m| m.contains(stem)));
        }
        if stem.starts_with("pm") {
            found.extend(self.ride_motions(stem));
        }
        // Some cutscenes only give the number of a Pokémon.
        let short = stem.split('_').next().unwrap_or(stem);
        for id in [stem, short] {
            found.extend(self.scenes.get(id).into_iter().flatten().cloned());
        }
        found.sort();
        found.dedup();
        found
    }

    fn ride_motions(&self, model: &str) -> Vec<String> {
        let Some(archive) = self.tree.archives.get(RIDES) else { return Vec::new() };
        let start = format!("{}_", model.split('_').next().unwrap_or(model));
        let mut found = BTreeSet::new();
        for d in (0..archive.entries.len()).filter_map(|i| archive.read(i).ok()).filter(|d| !d.starts_with(b"BNTX")) {
            for name in words(&d).filter(|w| w.starts_with(&start) && w.ends_with(".tranm")) {
                if let Some(e) = archive.find_name(name).and_then(|i| archive.entries.get(i)) {
                    found.insert(format!("#{:016x}/{}", e.folder, name.trim_end_matches(".tranm")));
                }
            }
        }
        found.into_iter().collect()
    }
}

impl Source for ArceusSource {
    fn unit(&self) -> f32 {
        1.0
    }
    fn title(&self) -> String {
        self.title.clone()
    }
    fn platform(&self) -> &'static str {
        "Switch"
    }
    fn assets(&self) -> &[Asset] {
        &self.assets
    }

    fn load_model(&self, asset: usize, variant: usize) -> Result<LoadedModel> {
        let path = &self.assets.get(asset).context("asset")?.path;
        if let Some(person) = self.people.get(path) {
            let (_, parts) = person.looks.get(variant).or(person.looks.first()).context("outfit")?;
            let loaded: Result<Vec<Model>> = parts.par_iter().map(|(p, look)| model::load_as(&self.tree, p, look)).collect();
            let model = model::join_parts(path.rsplit('/').next().unwrap_or_default().trim_end_matches(".trmdl"), loaded?);
            let clips = people::clips(&self.tree, &model, &person.motions, &|table| self.tree.motions(dir_of(table)).to_vec(), "");
            let variants = if person.looks.len() > 1 { person.looks.iter().map(|l| l.0.clone()).collect() } else { Vec::new() };
            return Ok(LoadedModel { model, clips, variants });
        }
        let stem = path.trim_end_matches(".trmdl");
        let name = &stem[dir_of(stem).len()..];
        if let Some(dyes) = self.dyes.get(name).filter(|d| d.len() > 1) {
            let model = model::load_as(&self.tree, path, &dyes.get(variant).unwrap_or(&dyes[0]).look)?;
            return Ok(LoadedModel { model, clips: Vec::new(), variants: dyes.iter().map(|d| d.name.clone()).collect() });
        }
        let rare = format!("{stem}_rare.trmtr");
        let shiny = self.tree.contains(&rare);
        let model = model::load(&self.tree, path, (shiny && variant == 1).then_some(rare.as_str()))?;
        let prefix = format!("{name}_");
        let clips = people::load_clips(&self.tree, &model, self.motions(path), &prefix);
        let variants = if shiny { vec!["Normal".into(), "Schillernd".into()] } else { Vec::new() };
        Ok(LoadedModel { model, clips, variants })
    }

    fn has_data(&self) -> bool {
        self.tree.root.join("bin/pml/personal").is_dir()
    }

    fn data(&self) -> Option<Arc<Dataset>> {
        self.has_data().then(|| once(&self.data, || Arc::new(data::read_hisui(&self.tree, &self.assets))).clone())
    }

    fn load_world(&self, asset: usize, _: usize) -> Result<World> {
        let a = self.assets.get(asset).context("asset")?;
        let area = self.area(&a.path)?;
        let mut world = hisui::load(&self.tree, area)?;
        (world.name, world.map) = (a.name.clone(), Some(format!("map/{}", area.name)));
        let named = texts_in(&self.tree, "script", "place_name").1;
        world.places = hisui::places(&self.tree, area, &named, &world.terrain);
        Ok(world)
    }

    fn load_collision(&self, asset: usize) -> Result<Collision> {
        Ok(hisui::collision(&self.tree, self.area(&self.assets.get(asset).context("asset")?.path)?))
    }

    fn load_textures(&self, asset: usize) -> Result<Vec<Texture>> {
        let path = &self.assets.get(asset).context("asset")?.path;
        if path.starts_with("map/") {
            return Ok(vec![self.picture(path)?]);
        }
        let data = self.tree.read(path)?;
        if path.ends_with(".arc") { sarc::pictures(&data) } else { bntx::load_visible(&data) }
    }

    fn load_sound(&self, asset: usize) -> Result<Sound> {
        let path = &self.assets.get(asset).context("asset")?.path;
        self.audio.load(path.rsplit_once('#').context("sound path")?.1.parse()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutscenes_name_the_model_they_move() {
        let of = |p: &str| moved_by(p).unwrap_or_default();
        assert_eq!(of("bin/demo/graphic/ev/d200/pm0483_11_00/anm/d200_pm0483_anim_08.tranm"), "pm0483_11_00");
        assert_eq!(of("bin/demo/graphic/ev/d140/motion/anm/d140_tr0034_anim_c001.tranm"), "tr0034");
        assert_eq!(of("bin/demo/graphic/ev/d170/item_255/anm/d176_item_255_c002.tranm"), "item_255");
        assert_eq!(moved_by("bin/demo/graphic/ev/d160/d160_backsnow/anm/d160_backsnow_c006.tranm"), None);
    }

    #[test]
    fn models_and_people_have_german_names() {
        let names = Names { species: vec!["Ei".into(), "Bisasam".into()], ..Names::default() };
        let of = |p: &str| { let (g, n) = describe(p, &names); format!("{g}: {n}") };
        assert_eq!(of("bin/pokemon/pm0001/pm0001_00_00/mdl/pm0001_00_00.trmdl"), "Pokémon: 0001 Bisasam");
        assert_eq!(of("bin/field/model/pack/plants_area01_tree01.trmdl"), "Umgebung · Pflanzen: plants_area01_tree01");
        assert_eq!(describe_person("cf_face0001_00_vi_old_f_a"), "Jubeldorf, ältere Frau");
        assert_eq!(describe_person("dm_face0007_00_na_young_m_p"), "Perl-Clan, junger Mann");
    }
}
