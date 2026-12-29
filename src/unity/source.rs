//! Asset catalog of Brilliant Diamond and Shining Pearl.

use super::bundle::Bundle;
use super::files::{At, Files, Library};
use super::gallery::{self, Picture, Sheets};
use super::names::Names;
use super::serialized::{Serialized, class};
use super::sounds::{Recording, Sounds};
use super::{data, labels, model, texture, world};
use crate::audio::Sound;
use crate::gamedata::Dataset;
use crate::library::{Asset, Kind, LoadedModel, Source};
use crate::scene::Texture;
use crate::sorting;
use crate::topview;
use crate::world::{Place as Town, World};
use crate::once::once;
use anyhow::{Context, Result, bail};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

const POKEMON: &str = "Pokemon Database/pokemons";

/// Folders with one model per bundle and their categories
const MODELS: [(&str, &str); 11] = [
    ("persons/field", "Charaktere"),
    ("persons/battle", "Trainer (Kampf)"),
    ("objects", "Gegenstände"),
    ("pokemons/statue", "Pokémon-Statuen"),
    ("gimmick", GIMMICKS),
    ("fields", "Karten"),
    ("prefab_map", "Karten · Innenräume"),
    ("underground", "Karten · Untergrund"),
    ("bg/arenas/ground", "Kampfhintergründe"),
    ("bg/arenas/sky", "Kampfhintergründe"),
    ("effmodel", "Attacken & Effekte"),
];
const GIMMICKS: &str = "Gebäude & Objekte";
/// Order of the categories of models; others follow
const ORDER: [&str; 12] = [
    "Pokémon", "Charaktere", "Trainer (Kampf)", "Karten", "Karten · Orte", "Karten · Innenräume", "Karten · Untergrund", GIMMICKS, "Gegenstände",
    "Pokémon-Statuen", "Kampfhintergründe", "Attacken & Effekte",
];

enum Place {
    /// Name of a model like "pm0025_00"
    Pokemon(String),
    /// Bundle with a prefab
    Prefab(String),
    /// Bundle and number of an object in it
    Part(String, i64),
    /// All textures of some bundles
    Set(Vec<String>),
    /// Bundle and number of a picture
    Picture(String, i64),
    Sound(usize),
    /// Number of a grid with maps
    World(usize),
    /// Number of a zone in the list, seen from above
    TopView(usize),
}

type Entry = (Asset, Place);

pub struct UnitySource {
    title: String,
    romfs: PathBuf,
    library: Arc<Library>,
    data: OnceLock<Option<Arc<Dataset>>>,
    sheets: Sheets,
    sounds: Sounds,
    places: Vec<Place>,
    spots: Vec<data::Spot>,
    assets: Vec<Asset>,
}

impl UnitySource {
    /// The `romfs` folder, if this is such a game
    pub fn find(dir: &Path) -> Option<PathBuf> {
        let romfs = dir.join("romfs");
        (romfs.join("Data/StreamingAssets/AssetAssistant").is_dir()).then_some(romfs)
    }

    pub fn open(dir: &Path) -> Result<Self> {
        let romfs = Self::find(dir).context("romfs fehlt")?;
        let data = romfs.join("Data/StreamingAssets");
        let library = Library::open(&data.join("AssetAssistant"))?;
        let title = dir.file_name().map_or("Switch-Spiel".into(), |n| n.to_string_lossy().into_owned());
        let ((names, content), ((areas, spots), sounds)) = rayon::join(
            || rayon::join(|| Names::read(&library), || Content::read(&library)),
            || rayon::join(|| rayon::join(|| areas(&library), || data::spots(&library, &romfs)), || Sounds::open(&data.join("Audio/GeneratedSoundBanks/Switch"))),
        );
        let mut list = models(&library, &names);
        list.extend(places(&areas, &names));
        list.sort_by_cached_key(|(a, _)| (ORDER.iter().position(|g| *g == a.group), a.name.to_lowercase(), a.path.clone()));
        let mut pictures = pictures(&names, &content.pictures);
        pictures.extend(sets(&library, &names, &content));
        let last = |g: &str| (g.starts_with("Weitere"), g.ends_with("Andere Sprachen"), g.starts_with("Modell · "));
        pictures.sort_by_cached_key(|(a, _)| (last(&a.group), a.group.clone(), a.name.to_lowercase(), a.path.clone()));
        list.extend(pictures);
        list.extend(recordings(&sounds.list, &names));
        list.extend(worlds(&library, &names, &spots));
        let mut out = Self { title, romfs, library: Arc::new(library), data: OnceLock::new(), sheets: Sheets::default(), sounds, places: Vec::new(), spots, assets: Vec::new() };
        (out.assets, out.places) = list.into_iter().unzip();
        Ok(out)
    }

    fn place(&self, asset: usize) -> Result<&Place> {
        self.places.get(asset).context("Unbekannter Eintrag")
    }

    fn pokemon(&self, model: &str, name: &str, variant: usize) -> Result<LoadedModel> {
        let mut files = Files::new(&self.library);
        let has_shiny = self.library.contains(&format!("pokemons/battle/{model}_01"));
        let colors = if variant == 1 && has_shiny { "01" } else { "00" };
        let file = files.open(&format!("{POKEMON}/battle/{model}_{colors}"))?;
        let root = prefab(&files, file)?;
        // Walking and playing belong to the version for the field.
        let field = files.open(&format!("{POKEMON}/field/{model}_00")).ok();
        let more = field.and_then(|f| prefab(&files, f).ok()).map(|r| model::clips(&mut files, r)).unwrap_or_default();
        let built = model::load(&mut files, root, name, 0, &more)?;
        let variants = if has_shiny { vec!["Normal".into(), "Schillernd".into()] } else { Vec::new() };
        Ok(LoadedModel { model: built.model, clips: built.clips, variants })
    }

    fn built(&self, path: &str, part: Option<i64>, name: &str, variant: usize) -> Result<LoadedModel> {
        let mut files = Files::new(&self.library);
        let file = files.open(path)?;
        let root = part.map_or_else(|| prefab(&files, file), |id| Ok(At { file, id }))?;
        // The players' outfits share the movements of the first one.
        let dress = ["fc0001_", "fc0002_", "pc0001_", "pc0002_"].iter().find_map(|d| Some(&path[..path.find(d)? + d.len()]));
        let base = dress.map(|d| format!("{d}00")).filter(|b| b != path).and_then(|b| files.open(&b).ok());
        let more = base.and_then(|f| prefab(&files, f).ok()).map(|r| model::clips(&mut files, r)).unwrap_or_default();
        let built = model::load(&mut files, root, name, variant, &more)?;
        let variants = if built.colorings > 1 { (1..=built.colorings).map(|i| format!("Farbe {i}")).collect() } else { Vec::new() };
        Ok(LoadedModel { model: built.model, clips: built.clips, variants })
    }
}

/// The object a bundle is there for
pub(super) fn prefab(files: &Files, file: usize) -> Result<At> {
    let list = files.contained(file)?;
    let found = list.into_iter().find(|(name, at)| name.ends_with(".prefab") && files.class(*at) == class::GAME_OBJECT);
    Ok(found.context("Das Archiv enthält kein Modell")?.1)
}

/// Bundles of models without anything to see, and ones without textures
const EMPTY: [&str; 7] = ["g996", "g998", "s037", "cmn_locator", "obj0014_01", "obj0026_01", "ew280_tail"];
const PLAIN: [&str; 2] = ["ob2000_00", "fc1008_01"];

/// What the bundles hold, as far as the catalog has to know. Opening all of
/// them would take long, so names tell as much as possible.
struct Content {
    /// Bundles of effects with textures, by the move they belong to
    effects: BTreeMap<String, Vec<String>>,
    pictures: Vec<Picture>,
}

/// Folders of bundles with single pictures, and ones in them without any
const GALLERY: [&str; 9] = ["UIs/", "Effects/", "Contest/", "Dpr/", "DigFossil/", "FureaiHiroba/", "GMS/", "StatuePlacementEdit/", "UnderGround/"];
const NO_GALLERY: [&str; 6] = ["Effects/effect/", "Contest/waza_sequence/", "Contest/music/", "Contest/sequence/", "Dpr/scenes/", "Dpr/shaders"];
const EFFECTS: [&str; 5] = ["battle", "field", "menu", "seal", "subcontent"];

fn has_textures(library: &Library, path: &str) -> bool {
    Bundle::open(&library.path(path)).and_then(|b| Serialized::classes(&b)).is_ok_and(|c| c.contains(&class::TEXTURE))
}

/// Effects of a move share its number, others the start of their name:
/// "ew053_hit" -> "ew053", "ef_b_ball_open" -> "ef_b_ball"
fn effect(bundle: &str) -> String {
    let words: Vec<&str> = bundle.split('_').collect();
    let first = words[0];
    let end = first.find(|c: char| c.is_ascii_digit());
    match end {
        Some(at) if first.starts_with('e') => first[..(at + 3).min(first.len())].to_owned(),
        _ => words[..words.len().min(3)].join("_"),
    }
}

impl Content {
    fn read(library: &Library) -> Self {
        let models: BTreeSet<&str> = MODELS.iter().flat_map(|(dir, _)| library.folder(dir)).map(|(_, path)| path).collect();
        let shown = |p: &&str| GALLERY.iter().any(|g| p.starts_with(g)) && !NO_GALLERY.iter().any(|g| p.starts_with(g)) && !models.contains(p);
        let galleries: Vec<&str> = library.paths().filter(shown).collect();
        let mut effects: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for dir in EFFECTS {
            for (bundle, path) in library.folder(&format!("effect/prefab/{dir}")) {
                effects.entry(effect(bundle)).or_default().push(path.to_owned());
            }
        }
        let list = || {
            // A bundle that cannot be read has no pictures to offer.
            let read = |path: &&str| single(path).map_or_else(|| gallery::list(library, path).unwrap_or_default(), |p| vec![p]);
            let mut pictures: Vec<Picture> = galleries.par_iter().flat_map_iter(read).collect();
            // The same file is packed into several bundles.
            pictures.sort_by(|a, b| (&a.path, &a.bundle, a.id).cmp(&(&b.path, &b.bundle, b.id)));
            pictures.dedup_by(|a, b| a.path == b.path);
            let mut seen = HashSet::new();
            pictures.retain(|p| !p.path.contains('#') || seen.insert((p.name.clone(), p.size)));
            pictures
        };
        let check = || {
            // Large bundles are the ones with textures, so few have to be opened.
            let size = |p: &String| std::fs::metadata(library.path(p)).map_or(0, |m| m.len());
            let filled = |(_, list): &(String, Vec<String>)| {
                let mut list = list.clone();
                list.sort_by_cached_key(|p| std::cmp::Reverse(size(p)));
                list.iter().any(|p| has_textures(library, p))
            };
            effects.into_par_iter().filter(filled).collect()
        };
        let (pictures, effects) = rayon::join(list, check);
        Self { effects, pictures }
    }
}

/// Bundles with a single picture are named after it, so they stay closed.
fn single(path: &str) -> Option<Picture> {
    let (dir, name) = path.rsplit_once('/')?;
    let end = ["pokemon_l", "pokemon_dp"].into_iter().find(|e| dir.ends_with(&format!("textures_mass/{e}")))?;
    let path_of = format!("assets/textures_mass/{end}/{name}.png");
    Some(Picture { bundle: path.to_owned(), id: 0, path: path_of, name: name.to_owned(), size: [0; 2] })
}

fn models(library: &Library, names: &Names) -> Vec<Entry> {
    let asset = |group: &str, name: String, path: String| Asset { kind: Kind::Model, group: group.into(), name, path };
    let mut out = Vec::new();
    for (bundle, path) in library.folder("pokemons/battle") {
        if let Some(model) = bundle.strip_suffix("_00") {
            let name = names.being(model).unwrap_or_else(|| model.to_owned());
            out.push((asset("Pokémon", name, path.to_owned()), Place::Pokemon(model.to_owned())));
        }
    }
    for (dir, group) in MODELS {
        for (model, path) in library.folder(dir).filter(|(n, _)| !EMPTY.contains(n)) {
            out.push((asset(group, label(names, dir, model), path.to_owned()), Place::Prefab(path.to_owned())));
        }
    }
    out
}

/// Name of a model by its folder and bundle, the technical name last
fn label(names: &Names, dir: &str, model: &str) -> String {
    let number = |start: &str| model.strip_prefix(start).and_then(|n| n.parse::<usize>().ok());
    let german = match dir {
        "persons/field" | "persons/battle" => names.character(model),
        "objects" => labels::ball(model).and_then(|i| names.item(i)?.split_once(' ').map(|n| n.1.to_owned())).or(labels::object(model).map(str::to_owned)),
        "pokemons/statue" => return number("").and_then(|n| names.statue(n)).map_or(model.to_owned(), |n| format!("{n} · Statue {model}")),
        "gimmick" => number("kino").and_then(|n| names.berry(n)?.split_once(' ').map(|n| n.1.to_owned())),
        "bg/arenas/ground" => labels::arena(model).map(str::to_owned),
        "bg/arenas/sky" => Some("Himmel".into()),
        "effmodel" => return sorting::move_label(&names.moves, model).unwrap_or_else(|| model.to_owned()),
        "fields" => None,
        _ => names.place(&format!("{dir}/{model}")).map(str::to_owned),
    };
    german.map_or(model.to_owned(), |g| format!("{g} · {model}"))
}

/// Textures of the models
fn sets(library: &Library, names: &Names, content: &Content) -> Vec<Entry> {
    let asset = |group: &str, name: String, path: String| Asset { kind: Kind::Texture, group: format!("Modell · {group}"), name, path };
    let mut beings: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (bundle, path) in library.folder("pokemons/common") {
        // Pictures of a form are split into shared ones and some per coloring.
        beings.entry(bundle.get(..9).unwrap_or(bundle)).or_default().push(path.to_owned());
    }
    let name = |model: &str| names.being(model).unwrap_or_else(|| model.to_owned());
    let mut out: Vec<Entry> =
        beings.into_iter().map(|(model, paths)| (asset("Pokémon", name(model), format!("{POKEMON}/common/{model}")), Place::Set(paths))).collect();
    for (dir, group) in MODELS {
        // Statues show the textures of the Pokémon.
        if dir == "pokemons/statue" {
            continue;
        }
        let list: Vec<(&str, &str)> = library.folder(dir).filter(|(n, _)| !EMPTY.contains(n) && !PLAIN.contains(n)).collect();
        // Few models of moves have textures.
        let list = list.into_par_iter().filter(|(_, p)| dir != "effmodel" || has_textures(library, p));
        let entry = |(model, path): (&str, &str)| (asset(group, label(names, dir, model), path.to_owned()), Place::Set(vec![path.to_owned()]));
        out.par_extend(list.map(entry));
    }
    for (effect, paths) in &content.effects {
        let name = sorting::move_label(&names.moves, effect).map_or(effect.clone(), |n| n.split(" · ").next().unwrap_or(&n).to_owned() + " · " + effect);
        let asset = Asset { kind: Kind::Texture, group: "Attacken & Effekte".into(), name, path: format!("Effects/effect/prefab#{effect}") };
        out.push((asset, Place::Set(paths.clone())));
    }
    out
}

fn pictures(names: &Names, list: &[Picture]) -> Vec<Entry> {
    let labels: Vec<(String, String)> = list.iter().map(|p| gallery::describe(names, p)).collect();
    let mut count: HashMap<&(String, String), usize> = HashMap::new();
    labels.iter().for_each(|l| *count.entry(l).or_default() += 1);
    let entry = |(p, l): (&Picture, &(String, String))| {
        // The technical name tells pictures of the same thing apart.
        let name = if count[l] > 1 && l.1 != p.name { format!("{} · {}", l.1, p.name) } else { l.1.clone() };
        (Asset { kind: Kind::Texture, group: l.0.clone(), name, path: p.path.clone() }, Place::Picture(p.bundle.clone(), p.id))
    };
    list.iter().zip(&labels).map(entry).collect()
}

/// A part of the large maps
struct Spot {
    bundle: String,
    id: i64,
    /// Name of the place, of the group in it and of the object
    names: Vec<String>,
}

/// Places of the large maps and the things standing in them
fn areas(library: &Library) -> Vec<Spot> {
    let read = |path: &str| -> Result<Vec<Spot>> {
        let mut files = Files::new(library);
        let file = files.open(path)?;
        let top = prefab(&files, file)?;
        let mut out = Vec::new();
        for (_, group) in model::children(&mut files, top)? {
            for (place, at) in model::children(&mut files, group)? {
                // "C01", "R201", but no groups like "ComGrass"
                let zone = place.bytes().next().is_some_and(|b| b.is_ascii_uppercase()) && place.bytes().nth(1).is_some_and(|b| b.is_ascii_digit());
                let inner = if zone { model::children(&mut files, at)? } else { Vec::new() };
                if inner.is_empty() {
                    continue;
                }
                out.push(Spot { bundle: path.to_owned(), id: at.id, names: vec![place.clone()] });
                for (name, at) in inner {
                    // Woods and meadows consist of thousands of equal parts.
                    let crowd = ["Grass", "Flower", "Tree", "Seam", "Collision"].iter().any(|w| name.contains(w));
                    let below = model::children(&mut files, at)?;
                    let group = !model::is_drawn(&mut files, at) && below.iter().any(|b| b.0.starts_with("P_"));
                    let things = match group {
                        true => below.into_iter().take(if crowd { 1 } else { usize::MAX }).collect(),
                        false => vec![(name.clone(), at)],
                    };
                    let spot = |(thing, at): (String, At)| Spot { bundle: path.to_owned(), id: at.id, names: vec![place.clone(), name.clone(), thing] };
                    out.extend(things.into_iter().map(spot));
                }
            }
        }
        Ok(out)
    };
    let list: Vec<&str> = library.folder("fields").map(|(_, path)| path).collect();
    list.par_iter().flat_map_iter(|path| read(path).unwrap_or_default()).collect()
}

fn places(spots: &[Spot], names: &Names) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    let mut things: BTreeMap<String, Entry> = BTreeMap::new();
    let mut zones: HashMap<&str, usize> = HashMap::new();
    for s in spots {
        let zone = s.names[0].as_str();
        let area = s.bundle.rsplit('/').next().unwrap_or(&s.bundle);
        let asset = |group: &str, name: String| Asset { kind: Kind::Model, group: group.into(), name, path: format!("{}#{}", s.bundle, s.names.join("/")) };
        let Some(thing) = s.names.get(2) else {
            let label = names.place(zone).map_or(String::new(), |p| format!("{p} · "));
            // Large maps show parts of their neighbors, too.
            let count = zones.entry(zone).or_default();
            *count += 1;
            out.push((asset("Karten · Orte", format!("{label}{zone} ({area})")), Place::Part(s.bundle.clone(), s.id)));
            continue;
        };
        let Some((plain, german)) = labels::thing(thing) else { continue };
        let entry = || {
            // Things made for one place carry its name.
            let place = names.place(zone).filter(|_| !plain.starts_with("C_"));
            let parts: Vec<&str> = german.into_iter().chain(place).chain([plain.as_str()]).collect();
            (asset(GIMMICKS, parts.join(" · ")), Place::Part(s.bundle.clone(), s.id))
        };
        things.entry(plain.clone()).or_insert_with(entry);
    }
    out.extend(things.into_values());
    out
}

/// Bundle of a place by the name in the tables: "prefab_map/t01r0101"
pub(super) fn bundle(library: &Library, name: &str) -> Option<String> {
    let (dir, model) = name.rsplit_once('/')?;
    library.folder(dir).find(|(n, _)| n.eq_ignore_ascii_case(model)).map(|(_, p)| p.to_owned())
}

/// The outside as one world, rooms, and pictures of all zones from above
fn worlds(library: &Library, names: &Names, spots: &[data::Spot]) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    let mut seen = HashSet::new();
    for s in spots {
        if bundle(library, &s.bundle).is_none() || !seen.insert(s.matrix) {
            continue;
        }
        let (dir, model) = s.bundle.rsplit_once('/').unwrap_or(("", &s.bundle));
        let (group, name) = match s.matrix {
            data::OUTSIDE => ("Overworld", "Sinnoh".to_owned()),
            data::SAFARI => ("Overworld", "Großmoor".to_owned()),
            _ if dir == "underground" => ("Untergrundhöhlen", label(names, dir, model)),
            _ => ("Innenräume", label(names, dir, model)),
        };
        let path = format!("{}#{}", if s.matrix <= data::SAFARI { "world" } else { &s.bundle }, s.matrix);
        out.push((Asset { kind: Kind::World, group: group.into(), name, path }, Place::World(s.matrix)));
    }
    let order = |g: &str| ["Overworld", "Innenräume"].iter().position(|o| *o == g).unwrap_or(9);
    out.sort_by_cached_key(|(a, p)| (order(&a.group), if let Place::World(n) = p { (*n).min(data::SAFARI + 1) } else { 0 }, a.name.to_lowercase(), a.path.clone()));
    for (i, s) in spots.iter().enumerate().filter(|(_, s)| bundle(library, &s.bundle).is_some()) {
        let place = s.labels.iter().find_map(|l| names.text(l)).map_or(s.zone.clone(), |p| format!("{p} · {}", s.zone));
        out.push((Asset { kind: Kind::Texture, group: "Karten · Draufsicht".into(), name: place, path: format!("map/{}", s.zone) }, Place::TopView(i)));
    }
    out
}

/// Category and name of a recording by the event that plays it
fn describe(names: &Names, r: &Recording) -> (&'static str, String) {
    let Some(label) = &r.label else { return ("Weitere Töne", format!("{}", r.id)) };
    let plain = label.name.strip_prefix("PLAY_").unwrap_or(&label.name);
    let being = |number: &str| {
        let n = number.parse().ok()?;
        Some(format!("{n:04} {}", names.species(n)?))
    };
    if label.music {
        let (zone, rest) = plain.split_once('_').unwrap_or((plain, ""));
        let time = match rest {
            "DAY" => " · Tag",
            "NIGHT" => " · Nacht",
            _ => "",
        };
        let place = names.place(&plain.to_lowercase()).or_else(|| names.place(zone)).or(labels::music(zone));
        let old = if label.old { " · DS" } else { "" };
        return ("Musik", place.map_or(format!("{plain}{old}"), |p| format!("{p}{time}{old} · {plain}")));
    }
    if let Some(voice) = plain.strip_prefix("PV_") {
        let voice = voice.trim_start_matches("BTL_").trim_start_matches("EV_");
        let (number, rest) = voice.split_once('_').unwrap_or((voice, ""));
        return ("Pokémon-Rufe", being(number).map_or(plain.to_owned(), |b| format!("{b} · {rest}")));
    }
    let (first, rest) = plain.split_once('_').unwrap_or((plain, ""));
    if first.bytes().all(|b| b.is_ascii_digit()) {
        return ("Pokémon-Geräusche", being(first).map_or(plain.to_owned(), |b| format!("{b} · {}", rest.to_lowercase())));
    }
    let starts = |list: &[&str]| list.iter().any(|s| plain.starts_with(s));
    let group = match () {
        _ if starts(&["EW"]) => {
            return ("Effekte · Attacken", sorting::move_label(&names.moves, &plain.to_lowercase()).unwrap_or(plain.to_owned()));
        }
        _ if starts(&["EE", "EG", "ES", "ET", "BA_SYS"]) => "Effekte · Kampf",
        _ if starts(&["UI_", "S_UI"]) => "Effekte · Menü",
        _ if starts(&["PM_"]) => "Pokémon-Geräusche",
        _ if starts(&["FOOTSTEPS", "BICYCLE", "WALK", "ENV", "AMBIENT"]) => "Effekte · Feld",
        _ if starts(&["M_", "EV_"]) => "Jingles",
        _ if starts(&["S_CON"]) => "Effekte · Wettbewerb",
        _ => "Effekte · Weitere",
    };
    (group, plain.to_owned())
}

fn recordings(list: &[Recording], names: &Names) -> Vec<Entry> {
    let labels: Vec<_> = list.iter().map(|r| describe(names, r)).collect();
    let mut count: HashMap<&(&str, String), usize> = HashMap::new();
    labels.iter().for_each(|l| *count.entry(l).or_default() += 1);
    let mut used: HashMap<&(&str, String), usize> = HashMap::new();
    let mut out: Vec<Entry> = Vec::new();
    for (i, (r, l)) in list.iter().zip(&labels).enumerate() {
        let n = used.entry(l).or_default();
        *n += 1;
        // Games choose one of several recordings by chance.
        let name = if count[l] > 1 { format!("{} ({n})", l.1) } else { l.1.clone() };
        out.push((Asset { kind: Kind::Sound, group: l.0.into(), name, path: format!("{}.wem", r.id) }, Place::Sound(i)));
    }
    let first = |g: &str| ["Musik", "Jingles", "Pokémon-Rufe", "Pokémon-Geräusche"].iter().position(|f| *f == g).unwrap_or(9);
    out.sort_by_cached_key(|(a, _)| (first(&a.group), a.group.starts_with("Weitere"), a.group.clone(), a.name.clone(), a.path.clone()));
    out
}

impl Source for UnitySource {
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
        let name = &self.assets.get(asset).context("Unbekannter Eintrag")?.name;
        match self.place(asset)? {
            Place::Pokemon(model) => self.pokemon(model, name, variant),
            Place::Prefab(path) => self.built(path, None, name, variant),
            Place::Part(path, id) => self.built(path, Some(*id), name, variant),
            _ => bail!("Kein Modell"),
        }
    }

    fn load_textures(&self, asset: usize) -> Result<Vec<Texture>> {
        let mut list = self.textures(asset)?;
        // Some keep other values in the alpha channel.
        list.iter_mut().filter(|t| t.is_invisible()).for_each(Texture::make_opaque);
        Ok(list)
    }

    fn load_world(&self, asset: usize, _variant: usize) -> Result<World> {
        let a = self.assets.get(asset).context("Unbekannter Eintrag")?;
        let Place::World(matrix) = self.place(asset)? else { bail!("Keine Karte") };
        let mut world = self.world(*matrix, None, &a.name)?;
        if *matrix == data::OUTSIDE {
            let data = self.data();
            for s in self.spots.iter().filter(|s| s.matrix == *matrix) {
                let name = data.as_ref().and_then(|d| d.get(&format!("map/{}", s.zone))?.value["place"].as_str().map(str::to_owned));
                let position = [s.corner[0] + s.size[0] / 2, s.corner[1] + s.size[1] / 2].map(|v| v as f32);
                if let Some(name) = name.filter(|n| world.places.iter().all(|p| p.name != *n)) {
                    world.places.push(Town { name, position: glam::Vec3::new(position[0], 0.0, position[1]), radius: s.size[0].max(s.size[1]) as f32 * 0.6 });
                }
            }
            Town::sort(&mut world.places);
        }
        Ok(world)
    }

    fn has_data(&self) -> bool {
        true
    }

    fn data(&self) -> Option<Arc<Dataset>> {
        let read = || {
            let event = |l: &super::sounds::Label| l.name.strip_prefix("PLAY_").unwrap_or(&l.name).to_owned();
            let states = self.sounds.states.iter().map(|(n, id)| data::Song { event: n.clone(), music: true, path: format!("{id}.wem") });
            let mut songs: Vec<data::Song> = states.collect();
            songs.extend(self.sounds.list.iter().filter_map(|r| {
                let label = r.label.as_ref().filter(|l| !l.old)?;
                Some(data::Song { event: event(label), music: label.music, path: format!("{}.wem", r.id) })
            }));
            Some(data::read(&self.library, &self.romfs, &self.assets, &songs)).filter(|d| !d.is_empty()).map(Arc::new)
        };
        once(&self.data, read).clone()
    }

    fn load_sound(&self, asset: usize) -> Result<Sound> {
        let Place::Sound(i) = self.place(asset)? else { bail!("Kein Ton") };
        self.sounds.load(*i)
    }
}

impl UnitySource {
    /// The world of a grid, or only the area of one of its zones
    fn world(&self, matrix: usize, only: Option<&str>, name: &str) -> Result<World> {
        let mut bundles: Vec<String> = Vec::new();
        for s in self.spots.iter().filter(|s| s.matrix == matrix && only.is_none_or(|o| o == s.bundle)) {
            if let Some(b) = bundle(&self.library, &s.bundle).filter(|b| !bundles.contains(b)) {
                bundles.push(b);
            }
        }
        let zones: Vec<(String, String)> = self.spots.iter().filter(|s| s.matrix <= data::SAFARI && only.is_none()).filter_map(|s| Some((s.zone.clone(), bundle(&self.library, &s.bundle)?))).collect();
        let parts = world::parts(&bundles, if matrix <= data::SAFARI { &zones } else { &[] });
        world::load(&self.library, name, &parts, matrix, matrix > data::SAFARI, &|f, file| prefab(f, file))
    }

    /// A zone from above, 16 pixels for each field
    fn top_view(&self, spot: &data::Spot) -> Result<Texture> {
        let world = self.world(spot.matrix, Some(&spot.bundle), &spot.zone)?;
        let view = topview::View { corner: spot.corner.map(|c| c as f32), size: spot.size.map(|s| s as f32), scale: 16.0, open: true };
        Ok(topview::draw(&world, view))
    }

    fn textures(&self, asset: usize) -> Result<Vec<Texture>> {
        let mut files = Files::new(&self.library);
        match self.place(asset)? {
            Place::Set(paths) => {
                let mut list = Vec::new();
                for p in paths {
                    let file = files.open(p)?;
                    list.extend(files.content(file)?.of_class(class::TEXTURE).map(|o| At { file, id: o.id }));
                }
                Ok(list.par_iter().filter_map(|at| texture::load(&files, *at).ok()).collect())
            }
            Place::TopView(i) => Ok(vec![self.top_view(self.spots.get(*i).context("Unbekannter Ort")?)?]),
            Place::Picture(bundle, 0) => {
                let file = files.open(bundle)?;
                let id = files.content(file)?.of_class(class::TEXTURE).next().context("Bild fehlt")?.id;
                Ok(vec![texture::load(&files, At { file, id })?])
            }
            Place::Picture(bundle, id) => Ok(vec![gallery::load(&self.library, &self.sheets, bundle, *id)?]),
            _ => bail!("Keine Textur"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::anim::tests::moving;
    use super::super::bundle::tests::wrap;
    use super::super::serialized::tests::{pack, thing};
    use super::super::value::Value;
    use super::*;
    use crate::scene::Alpha;
    use Value::{Int, List, Text};

    fn text(s: &str) -> Value {
        Text(s.into())
    }
    fn pointer(file: i64, id: i64) -> Value {
        thing(vec![("m_FileID", Int(file)), ("m_PathID", Int(id))])
    }
    fn vector(v: &[f32]) -> Value {
        thing(["x", "y", "z", "w"].into_iter().zip(v).map(|(k, v)| (k, Value::Float(*v))).collect())
    }
    fn pair(name: &str, v: Value) -> Value {
        thing(vec![("first", text(name)), ("second", v)])
    }

    fn listing(entries: &[(&str, i64)], others: &[&str]) -> (i64, i32, Value) {
        let entry = |e: &(&str, i64)| pair(e.0, thing(vec![("asset", pointer(0, e.1))]));
        let others = others.iter().map(|o| text(o)).collect();
        (1, class::BUNDLE, thing(vec![("m_Container", List(entries.iter().map(entry).collect())), ("m_Dependencies", List(others))]))
    }

    fn object(name: &str, parts: &[i64]) -> Value {
        let parts = parts.iter().map(|p| thing(vec![("component", pointer(0, *p))])).collect();
        thing(vec![("m_Name", text(name)), ("m_IsActive", Int(1)), ("m_Component", List(parts))])
    }

    fn transform(owner: i64, children: &[i64], at: [f32; 3]) -> Value {
        thing(vec![
            ("m_GameObject", pointer(0, owner)),
            ("m_LocalRotation", vector(&[0.0, 0.0, 0.0, 1.0])),
            ("m_LocalPosition", vector(&at)),
            ("m_LocalScale", vector(&[1.0; 3])),
            ("m_Children", List(children.iter().map(|c| pointer(0, *c)).collect())),
        ])
    }

    /// A triangle that hangs on the second object
    fn mesh() -> Value {
        let corners = [[1.0f32, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let data = corners.iter().flat_map(|c| c.iter().chain(&[0.25, 0.75]).flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>()).collect();
        let channel = |offset: i64, count: i64| thing(vec![("stream", Int(0)), ("offset", Int(offset)), ("format", Int(0)), ("dimension", Int(count))]);
        let none = || channel(0, 0);
        let part = thing(vec![("firstByte", Int(0)), ("indexCount", Int(3)), ("topology", Int(0)), ("baseVertex", Int(0))]);
        thing(vec![
            ("m_Name", text("mesh")),
            ("m_SubMeshes", List(vec![part])),
            ("m_IndexBuffer", Value::Bytes(vec![0, 0, 1, 0, 2, 0])),
            ("m_IndexFormat", Int(0)),
            ("m_VertexData", thing(vec![
                ("m_VertexCount", Int(3)),
                ("m_Channels", List(vec![channel(0, 3), none(), none(), none(), channel(12, 2)])),
                ("m_DataSize", Value::Bytes(data)),
            ])),
        ])
    }

    fn material(color: Value) -> Value {
        let slot = thing(vec![("m_Texture", color), ("m_Scale", vector(&[1.0, 1.0])), ("m_Offset", vector(&[0.0, 0.0]))]);
        let props = thing(vec![
            ("m_TexEnvs", List(vec![pair("_Col0Tex", slot)])),
            ("m_Floats", List(vec![pair("_CullMode", Value::Float(2.0))])),
            ("m_Colors", List(Vec::new())),
        ]);
        thing(vec![("m_Name", text("skin")), ("m_ShaderKeywords", text("")), ("m_SavedProperties", props)])
    }

    fn picture(name: &str, color: [u8; 4]) -> Value {
        thing(vec![
            ("m_Name", text(name)),
            ("m_Width", Int(1)),
            ("m_Height", Int(2)),
            ("m_TextureFormat", Int(4)),
            ("m_TextureSettings", thing(vec![("m_WrapU", Int(1)), ("m_WrapV", Int(0))])),
            ("image data", Value::Bytes([color, [1, 2, 3, 0]].concat())),
        ])
    }

    fn write(dir: &Path, path: &str, node: &str, objects: &[(i64, i32, Value)], others: &[&str]) {
        let path = dir.join("romfs/Data/StreamingAssets/AssetAssistant").join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, wrap(&[(node, &pack(objects, others))])).unwrap();
    }

    /// Object 10 with object 20 below it, which has the mesh
    fn being(color: i64) -> Vec<(i64, i32, Value)> {
        let clips = thing(vec![("_animationPlayer", thing(vec![("_clips", List(vec![pointer(0, 30), pointer(0, 0)]))]))]);
        vec![
            listing(&[("assets/pm.prefab", 10)], &["pokemons/common/pm0025_00"]),
            (10, class::GAME_OBJECT, object("pm0025", &[11, 12])),
            (11, class::TRANSFORM, transform(10, &[21], [5.0, 0.0, 0.0])),
            (12, class::BEHAVIOUR, clips),
            (20, class::GAME_OBJECT, object("Tail", &[21, 22, 23])),
            (21, class::TRANSFORM, transform(20, &[], [0.0, 1.0, 0.0])),
            (22, class::MESH_FILTER, thing(vec![("m_Mesh", pointer(0, 40))])),
            (23, class::MESH_RENDERER, thing(vec![("m_Enabled", Int(1)), ("m_Materials", List(vec![pointer(0, 41)]))])),
            (30, class::CLIP, moving("Tail")),
            (40, class::MESH, mesh()),
            (41, class::MATERIAL, material(pointer(1, color))),
        ]
    }

    #[test]
    fn a_small_game_is_read() {
        let dir = std::env::temp_dir().join(format!("pkm-unity-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write(&dir, "Pokemon Database/pokemons/battle/pm0025_00_00", "CAB-1", &being(50), &["CAB-2"]);
        write(&dir, "Pokemon Database/pokemons/battle/pm0025_00_01", "CAB-3", &being(51), &["CAB-2"]);
        let colors = [listing(&[], &[]), (50, class::TEXTURE, picture("col", [255, 200, 0, 0])), (51, class::TEXTURE, picture("rare", [9, 9, 9, 0]))];
        write(&dir, "Pokemon Database/pokemons/common/pm0025_00", "CAB-2", &colors, &[]);
        let icon = [listing(&[("assets/textures_mass/item/item_0001.png", 7)], &[]), (7, class::TEXTURE, picture("item_0001", [1; 4]))];
        write(&dir, "UIs/textures/common", "CAB-4", &icon, &[]);
        let entry = |label: &str, word: &str| thing(vec![("labelName", text(label)), ("wordDataArray", List(vec![thing(vec![("eventID", Int(7)), ("str", text(word))])]))]);
        let table = |list: Vec<Value>| thing(vec![("labelDataArray", List(list))]);
        let words = [
            listing(&[("assets/german_ss_monsname.asset", 2), ("assets/german_ss_itemname.asset", 3)], &[]),
            (2, class::BEHAVIOUR, table(vec![entry("MONSNAME_025", "Pikachu")])),
            (3, class::BEHAVIOUR, table(vec![entry("ITEMNAME_001", "Meisterball")])),
        ];
        write(&dir, "Message/german", "CAB-5", &words, &[]);
        let catalog = thing(vec![("MonsNo", Int(25)), ("FormNo", Int(0)), ("Sex", Int(0)), ("AssetBundleName", text("pm0025_00_00"))]);
        let info = [listing(&[("assets/pokemoninfo.asset", 2)], &[]), (2, class::BEHAVIOUR, thing(vec![("Catalog", List(vec![catalog]))]))];
        write(&dir, "Dpr/masterdatas", "CAB-6", &info, &[]);

        let s = UnitySource::open(&dir).unwrap();
        let list: Vec<_> = s.assets().iter().map(|a| (a.kind, a.group.as_str(), a.name.as_str())).collect();
        assert_eq!(list, [(Kind::Model, "Pokémon", "0025 Pikachu"), (Kind::Texture, "Items", "0001 Meisterball"), (Kind::Texture, "Modell · Pokémon", "0025 Pikachu")]);
        let l = s.load_model(0, 0).unwrap();
        assert_eq!((l.variants.len(), l.clips.len(), l.model.meshes.len(), &l.model.joint_names), (2, 1, 1, &vec!["pm0025".to_owned(), "Tail".to_owned()]));
        // The picture is turned over, solid materials ignore its alpha.
        assert_eq!((l.model.materials[0].alpha, &l.model.textures[0].rgba), (Alpha::Opaque, &vec![1, 2, 3, 255, 255, 200, 0, 255]));
        assert_eq!(l.model.vertices[0].uv, [0.25, 0.25]);
        let mut pose = l.model.rest_pose();
        let (low, high) = l.model.bounds(&pose);
        assert_eq!((low.to_array(), high.to_array()), ([-1.0, 1.0, 0.0], [0.0, 2.0, 1.0]));
        l.clips[0].clip.apply(&l.model, 5.0, &mut pose);
        assert_eq!(pose.joints[1].trans.to_array(), [-0.5, 6.0, 9.0]);
        assert_eq!(s.load_model(0, 1).unwrap().model.textures[0].rgba[4..7], [9, 9, 9]);
        assert_eq!((s.load_textures(1).unwrap().len(), s.load_textures(2).unwrap().len(), s.load_textures(0).is_err()), (1, 2, true));
        assert!(crate::export::glb(&l, "Pikachu", s.unit()).unwrap().glb.starts_with(b"glTF"));
        drop(s);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn sounds_are_sorted_by_their_event() {
        let label = |name: &str, music: bool| {
            let r = Recording::named(name, music);
            describe(&Names::default(), &r)
        };
        assert_eq!(label("PLAY_PV_025_00_00", false), ("Pokémon-Rufe", "PV_025_00_00".into()));
        assert_eq!(label("UI_COMMON_DECIDE", false), ("Effekte · Menü", "UI_COMMON_DECIDE".into()));
        assert_eq!(label("PC_DAY", true), ("Musik", "Pokémon-Center · Tag · PC_DAY".into()));
        assert_eq!(label("PLAY_025_WALK", false).0, "Pokémon-Geräusche");
        assert_eq!((effect("ew053_hit"), effect("ef_b_ball_open"), effect("es5")), ("ew053".into(), "ef_b_ball".into(), "es5".into()));
    }
}
