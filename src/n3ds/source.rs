//! Asset catalog of a Nintendo 3DS game.

use super::bch::{Bch, Kind as Table};
use super::rom::{Garc, Rom, leaves, package};
use super::world::Atlas;
use super::names::{Names, text_archives};
use super::data::layout;
use super::data::islands::Islands;
use super::{alola, alola_world, clim, data, gallery, motion, sound};
use crate::audio::Sound;
use crate::bytes::Bytes;
use crate::cast::{Cast, readable};
use crate::gamedata::Dataset;
use crate::library::{Asset, Kind, LoadedModel, Source};
use crate::scene::{Clip, Model, NamedClip, Pose, Texture};
use crate::{sorting, text, topview};
use crate::world::{Collision, World};
use crate::once::once;
use anyhow::{Context, Result, bail};
use rayon::prelude::*;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, OnceLock};

#[derive(Clone, Debug)]
enum Loc {
    /// First of the files describing a Pokémon
    Pokemon(usize, usize),
    /// ROM file, member, BCH inside the member, model
    Model(usize, usize, usize, usize),
    Textures(usize, usize, usize),
    /// ROM file and member with a single picture
    Picture(usize, usize),
    /// ROM file, member and menu archive inside of it
    Pictures(usize, usize, usize),
    Stream(usize),
    /// ROM file, archive member, position and size of a wave
    Wave(usize, Option<usize>, usize, usize),
    /// Map grid
    World(usize),
    /// Map seen from above
    TopView(usize),
    /// Model or textures of the seventh generation
    Alola(alola::Place),
    /// World of the seventh generation, and the same seen from above
    Island(usize),
    IslandView(usize),
}

pub struct N3dsSource {
    rom: Arc<Rom>,
    assets: Vec<Asset>,
    locs: Vec<Loc>,
    /// Texture name -> file, member and BCH holding it
    textures: HashMap<String, Vec<(usize, usize, usize)>>,
    /// The same for the seventh generation
    stock: alola::Stock,
    islands: Option<Islands>,
    atlas: Option<Atlas>,
    plan: Option<data::Plan>,
    data: OnceLock<Arc<Dataset>>,
}

/// Category of the pictures of maps
const TOP_VIEWS: &str = "Karten (Draufsicht)";
const CHARACTERS: &str = "a/0/2/1";
const POKEMON: &str = "a/0/0/8";
/// Files per Pokémon after a few shared ones.
const STRIDE: usize = 8;

/// Number of the shared files: three or four, up to the first model
fn shared(g: &Garc) -> usize {
    let is_model = |i: &usize| {
        let d = g.get(*i);
        let mut parts = Vec::new();
        leaves(&d, &mut parts);
        parts.iter().any(|p| Bch::parse(p).is_ok_and(|b| b.model_names().iter().any(|n| n.starts_with("pm"))))
    };
    (0..STRIDE).find(is_model).unwrap_or(3)
}

#[derive(Default)]
struct Found {
    assets: Vec<(Asset, Loc)>,
    textures: Vec<(String, (usize, usize, usize))>,
    /// Numbers of the developers for Pokémon and the ones of the Pokédex
    numbers: Vec<(usize, usize)>,
}

impl N3dsSource {
    pub fn open(path: &Path) -> Result<Self> {
        let rom = Arc::new(Rom::open(path)?);
        if let Some(pair) = data::Pair::of(&rom.code).filter(|p| p.seventh()) {
            return Self::alola(rom, pair);
        }
        let pair = data::Pair::of(&rom.code);
        let xy = pair == Some(data::Pair::XY);
        let mut names = pair.map(|p| Names::read(&rom, p)).unwrap_or_default();
        let cast = pair.map(|p| trainers(&rom, p, &mut names)).unwrap_or_default();
        let found: Vec<Found> =
            (0..rom.files.len()).into_par_iter().map(|i| scan(&rom, i, pair, &names)).collect();
        let (mut assets, mut locs) = (Vec::new(), Vec::new());
        let mut textures: HashMap<String, Vec<_>> = HashMap::new();
        let mut numbers: HashMap<usize, usize> = HashMap::new();
        for f in found {
            numbers.extend(f.numbers);
            for (a, l) in f.assets {
                assets.push(a);
                locs.push(l);
            }
            for (n, at) in f.textures {
                textures.entry(n).or_default().push(at);
            }
        }
        if pair.is_some() {
            alola::name_cries(&rom, &numbers, &names, &mut assets);
            name_characters(&mut assets, &cast);
            name_items(&rom, xy, &names.items, &mut assets, &mut locs);
            name_pictures(&rom, &names, &mut assets);
        }
        let atlas = pair.and_then(|p| Atlas::read(&rom, p).ok());
        for e in atlas.iter().flat_map(Atlas::entries) {
            let path = format!("{}#{}", data::places(pair.unwrap_or(data::Pair::Oras)).grids, e.grid as isize);
            assets.push(Asset { kind: Kind::World, group: e.group.into(), name: e.name, path });
            locs.push(Loc::World(e.grid));
        }
        let plan = atlas.as_ref().and_then(|a| Some(data::Plan::read(&rom, data::Pair::of(&rom.code)?, a.place_names())));
        for (z, name) in plan.iter().flat_map(|p| p.names.iter().enumerate()).filter(|(z, _)| plan.as_ref().is_some_and(|p| p.frame(*z).width > 0)) {
            assets.push(Asset { kind: Kind::Texture, group: TOP_VIEWS.into(), name: name.clone(), path: format!("map/{z}") });
            locs.push(Loc::TopView(z));
        }
        Ok(Self { rom, assets, locs, textures, stock: alola::Stock::default(), islands: None, atlas, plan, data: OnceLock::new() })
    }

    /// Sun, Moon, Ultra Sun and Ultra Moon
    fn alola(rom: Arc<Rom>, pair: data::Pair) -> Result<Self> {
        let names = Names::read(&rom, pair);
        let (sounds, models): (Vec<Found>, Vec<alola::Found>) = (0..rom.files.len()).into_par_iter().map(|i| (scan(&rom, i, Some(pair), &names), alola::scan(&rom, i, &names))).unzip();
        let islands = text_archives(pair).iter().find_map(|t| Islands::read(&rom, Some(t)).filter(|i| !i.places.is_empty()));
        let numbers: HashMap<usize, usize> = models.iter().flat_map(|f| f.numbers.iter().copied()).collect();
        // Several models have the same name in the game, the usual one comes first.
        let mut labels: HashMap<String, String> = HashMap::new();
        for (name, label) in models.iter().flat_map(|f| &f.labels) {
            labels.entry(name.clone()).or_insert_with(|| label.clone());
            labels.entry(name[..6].to_owned()).or_insert_with(|| label.split(" · ").next().unwrap_or_default().to_owned());
        }
        let (models, stock) = alola::join(models, islands.as_ref().map(|i| i.at.areas));
        let (mut assets, mut locs) = (Vec::new(), Vec::new());
        for (a, l) in models.into_iter().map(|(a, p)| (a, Loc::Alola(p))).chain(sounds.into_iter().flat_map(|f| f.assets)) {
            assets.push(a);
            locs.push(l);
        }
        alola::name_cries(&rom, &numbers, &names, &mut assets);
        let program = rom.program().unwrap_or_default();
        alola::name_pokemon(&program, &numbers, &labels, &names, &mut assets);
        alola::name_icons(&mut assets);
        if let Some(i) = &islands {
            alola::name_people(&rom, pair, i, &stock.same, &mut assets);
        }
        // The pictures of items: the archive that the table in the program fits
        let archives: Vec<(usize, usize)> = (0..rom.files.len()).filter_map(|i| Some((i, Garc::parse(rom.data(i)).ok()?.members.len()))).filter(|a| (600..1100).contains(&a.1)).collect();
        for (file, count) in archives {
            let own = |l: &Loc| matches!(l, Loc::Picture(f, _) if *f == file);
            if locs.iter().filter(|l| own(l)).count() == count && !assets.iter().zip(&locs).any(|(a, l)| own(l) && a.group == "Pokémon-Icons") {
                let path = rom.files[file].path.clone();
                name_items_in(&program, (file, &path, count), true, &names.items, &mut assets, &mut locs);
            }
        }
        for e in islands.iter().flat_map(alola_world::entries_of) {
            assets.push(Asset { kind: Kind::World, group: e.group.into(), name: e.name, path: format!("world/{}", e.world) });
            locs.push(Loc::Island(e.world));
        }
        for i in islands.iter() {
            for w in i.used() {
                assets.push(Asset { kind: Kind::Texture, group: TOP_VIEWS.into(), name: format!("{w:03} {}", i.title(w)).trim_end().to_owned(), path: i.map(w) });
                locs.push(Loc::IslandView(w));
            }
        }
        Ok(Self { rom, assets, locs, textures: HashMap::new(), stock, islands, atlas: None, plan: None, data: OnceLock::new() })
    }

    /// A map from above with sixteen pixels for each field
    fn top_view(&self, zone: usize) -> Result<Texture> {
        let (plan, atlas) = (self.plan.as_ref().context("maps")?, self.atlas.as_ref().context("maps")?);
        let f = plan.frame(zone);
        // Fields from the corner of the grid
        let [x, y, w, h] = [f.x, f.y, f.width, f.height].map(|n| n * layout::BLOCK);
        let touches = |from: usize, len: usize, piece: usize| from < (piece + 1) * layout::SIDE && piece * layout::SIDE < from + len;
        let world = atlas.load(&self.rom, plan.zones[zone].grid, &|column, row| touches(x, w, column) && touches(y, h, row))?;
        let size = |n: usize| n as f32 * layout::UNIT;
        Ok(topview::draw(&world, topview::View { corner: [size(x), size(y)], size: [size(w), size(h)], scale: 16.0 / layout::UNIT, open: false }))
    }

    fn member<T>(&self, file: usize, member: usize, f: impl FnOnce(&[&[u8]]) -> Result<T>) -> Result<T> {
        let data = self.rom.data(file);
        let unpacked = match Garc::parse(data) {
            Ok(g) => g.get(member),
            Err(_) => data.into(),
        };
        let mut parts = Vec::new();
        leaves(&unpacked, &mut parts);
        f(&parts)
    }

    /// A texture stored outside the model, preferably in the same archive.
    fn external(&self, name: &str, near: (usize, usize)) -> Option<Texture> {
        let at = self.textures.get(name)?.iter().min_by_key(|a| (a.0 != near.0, a.1.abs_diff(near.1)))?;
        self.member(at.0, at.1, |parts| {
            let b = Bch::parse(parts.get(at.2).context("texture file")?)?;
            b.texture(b.texture_names().iter().position(|n| n == name).context("texture")?)
        })
        .ok()
    }

    fn pokemon(&self, file: usize, first: usize, variant: usize) -> Result<LoadedModel> {
        let g = Garc::parse(self.rom.data(file))?;
        let members: Vec<_> = (0..STRIDE).into_par_iter().map(|i| g.get(first + i)).collect();
        let mut sets = Vec::new();
        for i in [2 + variant.min(1), 4] {
            let mut parts = Vec::new();
            leaves(&members[i], &mut parts);
            sets.extend(parts.into_iter().filter_map(|p| Bch::parse(p).ok()));
        }
        let mut find = |name: &str| {
            sets.iter().find_map(|b| b.texture(b.texture_names().iter().position(|n| n == name)?).ok())
        };
        let mut parts = Vec::new();
        leaves(&members[0], &mut parts);
        // The first model is the detailed one, the second its shadow.
        let bch = parts.iter().filter(|p| p.magic(b"BCH")).find_map(|p| Bch::parse(p).ok()).context("no model")?;
        let model = bch.model(0, &mut find)?;
        let mut clips = pokemon_clips(&members, &model);
        if clips.is_empty() {
            // Some forms and females move like another model of the same Pokémon.
            let shared = shared(&g);
            let index = (first - shared) / STRIDE;
            let species = species_of_models(&g.get(0), g.members.len().saturating_sub(shared) / STRIDE);
            let own = species.get(index).copied().flatten().map(|s| s.id);
            let mut others: Vec<usize> = (0..species.len()).filter(|i| *i != index && own.is_some() && species[*i].map(|s| s.id) == own).collect();
            others.sort_by_key(|i| (*i > index, i.abs_diff(index)));
            for other in others {
                let members: Vec<_> = (0..STRIDE).into_par_iter().map(|i| g.get(shared + STRIDE * other + i)).collect();
                let found: Vec<NamedClip> = pokemon_clips(&members, &model).into_iter().filter(|c| c.clip.matches(&model) * 10 > model.joint_names.len() * 5).collect();
                if !found.is_empty() {
                    clips = found;
                    break;
                }
            }
        }
        Ok(LoadedModel { model, clips, variants: vec!["Normal".into(), "Schillernd".into()] })
    }
}

/// Animations in the files of a Pokémon that fit a model
fn pokemon_clips(members: &[std::borrow::Cow<[u8]>], model: &Model) -> Vec<NamedClip> {
    let mut clips = Vec::new();
    for (i, member) in members.iter().enumerate().skip(1) {
        match package(member) {
            Some((_, parts)) if parts.first().is_some_and(|p| motion::is_pack(p)) => clips.extend(motion_set(&parts, model)),
            _ => {
                let mut parts = Vec::new();
                leaves(member, &mut parts);
                clips.extend(collect_clips(&parts, model, &format!("extra{i}_")));
            }
        }
    }
    clips
}

/// Motions of trainers in battle, in the files behind their model: a pack of
/// motions and two lists with what else moves, such as the mouth
fn trainer_clips(g: &Garc, member: usize, model: &Model) -> Vec<NamedClip> {
    let mut out: Vec<NamedClip> = Vec::new();
    for i in member + 1..(member + 6).min(g.members.len()) {
        let d = g.get(i);
        let parts = match package(&d) {
            Some(("BB", _)) => continue,
            Some(("BS", parts)) if parts.first().is_some_and(|p| motion::is_pack(p)) => parts,
            _ => break,
        };
        let lists: Vec<Vec<&[u8]>> = parts[1..].iter().filter_map(|p| Some(package(p)?.1)).collect();
        for (n, m) in motion::pack(parts[0]).unwrap_or_default() {
            let mut clips: Vec<Box<dyn Clip>> = vec![Box::new(m)];
            let mut name = None;
            for list in &lists {
                for (full, c) in list.get(n).and_then(|p| Bch::parse(p).ok()).map(|b| b.clips()).unwrap_or_default() {
                    name = name.or_else(|| full.splitn(3, '_').nth(2).map(str::to_owned));
                    clips.push(Box::new(c));
                }
            }
            let clip = Joined(clips);
            if clip.matches(model) > 0 {
                let name = name.unwrap_or_else(|| format!("motion_{i}_{n:02}"));
                if !out.iter().any(|c| c.name == name) {
                    out.push(NamedClip { name, kind: "Skelett", clip: Arc::new(clip) });
                }
            }
        }
    }
    out
}

/// Several clips that always play together.
struct Joined(Vec<Box<dyn Clip>>);

impl Clip for Joined {
    fn frames(&self) -> f32 {
        self.0.first().map_or(1.0, |c| c.frames())
    }
    fn fps(&self) -> f32 {
        30.0
    }
    fn apply(&self, model: &Model, frame: f32, pose: &mut Pose) {
        for c in &self.0 {
            c.apply(model, frame.min(c.frames()), pose);
        }
    }
    fn matches(&self, model: &Model) -> usize {
        self.0.iter().map(|c| c.matches(model)).sum()
    }
}

/// Animations of a Pokémon: a pack of motions, a table, then four lists with
/// one slot per motion for visibility, face, face (shiny) and sound cues.
fn motion_set(parts: &[&[u8]], model: &Model) -> Vec<NamedClip> {
    let slots = parts.len().saturating_sub(2) / 4;
    let mut out = Vec::new();
    for (i, m) in motion::pack(parts[0]).unwrap_or_default() {
        let mut clips: Vec<Box<dyn Clip>> = vec![Box::new(m)];
        let mut name = None;
        if i < slots {
            for list in 0..2 {
                let found = Bch::parse(parts[2 + list * slots + i]).map(|b| b.clips()).unwrap_or_default();
                for (n, c) in found {
                    // "pm0006_00_ba10_waitA01" without the model's name
                    name = name.or_else(|| n.splitn(3, '_').nth(2).filter(|_| list == 1).map(str::to_owned));
                    clips.push(Box::new(c));
                }
            }
        }
        let clip = Joined(clips);
        if clip.matches(model) > 0 {
            let name = name.unwrap_or_else(|| format!("motion_{i:02}"));
            out.push(NamedClip { name, kind: "Skelett", clip: Arc::new(clip) });
        }
    }
    out
}

/// Every animation in `parts` that fits the model.
fn collect_clips(parts: &[&[u8]], model: &Model, prefix: &str) -> Vec<NamedClip> {
    let mut out = Vec::new();
    for p in parts {
        if motion::is_pack(p) {
            for (i, m) in motion::pack(p).unwrap_or_default() {
                out.push(NamedClip { name: format!("{prefix}{i:02}"), kind: "Skelett", clip: Arc::new(m) });
            }
        } else if p.magic(b"BCH") {
            for (n, c) in Bch::parse(p).map(|b| b.clips()).unwrap_or_default() {
                out.push(NamedClip { name: format!("{prefix}{n}"), kind: c.kind(), clip: Arc::new(c) });
            }
        }
    }
    out.retain(|c| c.clip.matches(model) > 0);
    let mut seen: HashMap<String, usize> = HashMap::new();
    for c in &mut out {
        let n = seen.entry(format!("{}{}", c.name, c.kind)).or_insert(0);
        *n += 1;
        if *n > 1 {
            c.name = format!("{} ({n})", c.name);
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Species {
    /// Number in the Pokédex
    pub id: usize,
    /// There is a model for females.
    pub female: bool,
}

/// Species of every model, from the table at the start of the archive: first
/// model, number of models and flags for each species.
pub(super) fn species_of_models(table: &[u8], count: usize) -> Vec<Option<Species>> {
    let mut out = vec![None; count];
    for (i, row) in table.chunks_exact(4).enumerate() {
        let (first, models) = (u16::from_le_bytes([row[0], row[1]]) as usize, row[2] as usize);
        for slot in out.iter_mut().skip(first).take(models).filter(|s| s.is_none()) {
            *slot = Some(Species { id: i + 1, female: row[3] & 2 != 0 });
        }
    }
    out
}

/// Forms count from 11, mega evolutions from 51; 1 is the female model.
pub(super) fn form_label(s: Species, form: usize, names: &Names) -> String {
    // Only Charizard and Mewtwo have two mega evolutions.
    let two_megas = matches!(s.id, 6 | 150);
    match form {
        0 => String::new(),
        1 if s.female => " · Weiblich".into(),
        51 if matches!(s.id, 382 | 383) => " · Proto".into(),
        51 | 52 if two_megas => format!(" · Mega {}", if form == 51 { 'X' } else { 'Y' }),
        51 => " · Mega".into(),
        11..=50 => match names.form(s.id, form - 11) {
            Some(n) => format!(" · {n}"),
            None if form == 11 => String::new(),
            None => format!(" · Form {}", form - 10),
        },
        _ => format!(" · Form {form}"),
    }
}

/// Trainers by the archive member of their field model. Also names their
/// pictures.
fn trainers(rom: &Rom, pair: data::Pair, names: &mut Names) -> Cast {
    /// These trade places with other classes and look like them.
    const BORROWED: [&str; 4] = ["Geheimbasis", "Secret Base", "Sihgers", "Pokémon-Trainer"];
    let (mut cast, mut shown) = (Cast::default(), Cast::default());
    let archive = |p: &str| Garc::parse(rom.data(rom.find(p)?)).ok();
    let xy = pair == data::Pair::XY;
    let paths = if xy { ("a/0/3/8", "a/0/3/9") } else { ("a/0/3/6", "a/0/3/7") };
    let (Some(trainers), Some(classes)) = (archive(paths.0), archive(paths.1)) else { return cast };
    // A list with a name for each class, and the names of the trainers behind it
    let texts = text_archives(pair).iter().find_map(|p| {
        let g = archive(p)?;
        let list = |i: usize| text::lines(&(i < g.members.len()).then(|| g.get(i))?).ok();
        let short = |l: &[String]| l.iter().filter(|t| readable(t) && t.chars().count() < 30).count() * 2 > l.len();
        let at = (0..g.members.len()).find(|i| list(*i).is_some_and(|l| l.len() == classes.members.len() && short(&l)))?;
        Some((list(at)?, list(at + 1)?)).filter(|(_, n)| n.len() <= trainers.members.len())
    });
    let Some((class_names, people)) = texts else { return cast };
    for (i, name) in people.iter().enumerate() {
        let entry = trainers.get(i);
        let Ok(class) = (if xy { entry.u8_at(1).map(usize::from) } else { entry.u16_at(2).map(usize::from) }) else { continue };
        if class >= class_names.len() {
            continue;
        }
        if let Ok(model) = classes.get(class).u16_at(8) {
            cast.add(&model.to_string(), name, &class_names[class]);
        }
        if let Ok(picture) = classes.get(class).u16_at(4) {
            shown.add(&picture.to_string(), name, &class_names[class]);
        }
    }
    let mut pictures: Vec<(usize, String)> = class_names
        .into_iter()
        .enumerate()
        .filter_map(|(i, name)| Some((classes.get(i).u16_at(4).ok()? as usize, name)))
        .collect();
    pictures.sort_by_key(|(_, name)| BORROWED.contains(&name.as_str()));
    names.name_trainers(&shown, &pictures);
    cast
}

/// Adds the person to the field model and to other models of the same character.
fn name_characters(assets: &mut [Asset], cast: &Cast) {
    // "0182 rstr0012_00_fi" -> "rstr0012_00"
    let character = |a: &Asset| {
        let id = a.name.split_once(' ')?.1.rsplit_once('_')?.0;
        (a.kind == Kind::Model && id.contains("tr0")).then(|| id.to_owned())
    };
    let mut known: HashMap<String, String> = HashMap::new();
    for a in assets.iter() {
        let member = a.path.strip_prefix(CHARACTERS).and_then(|p| p.strip_prefix('#')?.split('.').next());
        if let (Some(label), Some(id)) = (member.and_then(|m| cast.label(m)), character(a)) {
            known.entry(id).or_insert(label);
        }
    }
    for a in assets.iter_mut() {
        if let Some(label) = character(a).and_then(|id| known.get(&id)) {
            a.name += &format!(" ({label})");
        }
    }
}

/// Replaces the numbered item pictures by one entry for each item. They stay
/// as they are if the names or the table are missing.
fn name_items(rom: &Rom, xy: bool, names: &[String], assets: &mut Vec<Asset>, locs: &mut Vec<Loc>) {
    let path = gallery::archive(gallery::ITEMS, xy);
    let Some(file) = rom.find(path) else { return };
    let count = Garc::parse(rom.data(file)).map_or(0, |g| g.members.len());
    let Ok(program) = rom.program() else { return };
    name_items_in(&program, (file, path, count), false, names, assets, locs);
}

/// The same for an archive with as many pictures as given
fn name_items_in(program: &[u8], (file, path, count): (usize, &str, usize), exact: bool, names: &[String], assets: &mut Vec<Asset>, locs: &mut Vec<Loc>) {
    let Some(items) = gallery::items(program, names, count).filter(|_| !names.is_empty()) else { return };
    // Another archive may be large enough by chance, but would have much that no item uses.
    if exact && 10 * items.iter().filter(|i| i.0 != "Items").count() > count {
        return;
    }
    let old = |l: &Loc| matches!(l, Loc::Picture(f, _) if *f == file);
    let mut keep = locs.iter().map(|l| !old(l)).collect::<Vec<_>>().into_iter();
    assets.retain(|_| keep.next().unwrap_or(true));
    locs.retain(|l| !old(l));
    for (group, name, p) in items {
        assets.push(Asset { kind: Kind::Texture, group: group.into(), name, path: format!("{path}#{p}") });
        locs.push(Loc::Picture(file, p));
    }
}

/// Names the large pictures of Pokémon. They are in the order of the models,
/// first in normal, then in shiny colors.
fn name_pictures(rom: &Rom, names: &Names, assets: &mut [Asset]) {
    const XERNEAS: usize = 716;
    let Some(g) = rom.find(POKEMON).and_then(|f| Garc::parse(rom.data(f)).ok()) else { return };
    let numbers = species_of_models(&g.get(0), g.members.len().saturating_sub(shared(&g)) / STRIDE);
    let member = |a: &Asset, archive: &str| -> Option<usize> { a.path.strip_prefix(archive)?.strip_prefix('#')?.parse().ok() };
    let models: HashMap<usize, String> =
        assets.iter().filter_map(|a| Some(((member(a, POKEMON)? - shared(&g)) / STRIDE, a.name.clone()))).collect();
    let mut labels: Vec<String> = vec!["0000 Unbekannt".into()];
    for (i, s) in numbers.iter().enumerate() {
        // The last model is the egg, which has no picture.
        let Some((s, name)) = s.and_then(|s| Some((s, names.species.get(s.id).filter(|n| readable(n))?))) else { continue };
        let usual = || format!("{:04} {name}", s.id);
        labels.push(models.get(&i).cloned().unwrap_or_else(usual));
        // One model shows both modes, but there are two pictures.
        if s.id == XERNEAS {
            labels.push(format!("{} · {}", usual(), names.form(s.id, 1).unwrap_or_default()));
        }
    }
    let count = labels.len() - 1;
    let pictures = assets.iter().filter_map(|a| member(a, gallery::POKEMON)).max();
    if pictures != Some(2 * count) {
        return;
    }
    for a in assets.iter_mut() {
        let Some(p) = member(a, gallery::POKEMON) else { continue };
        if p <= count {
            a.name = labels[p].clone();
        } else {
            a.name = labels[p - count].clone();
            a.group += " (schillernd)";
        }
    }
}

fn scan(rom: &Rom, file: usize, pair: Option<data::Pair>, names: &Names) -> Found {
    let mut out = Found::default();
    let species = &names.species;
    let (path, data) = (&rom.files[file].path, rom.data(file));
    let known = pair.is_some();
    // What the archive is, by its number in Omega Ruby
    let role = gallery::role(path, pair == Some(data::Pair::XY));
    let mut add = |kind, group: &str, name: String, path: String, loc| {
        out.assets.push((Asset { kind, group: group.into(), name, path }, loc));
    };
    if data.magic(b"CSTM") || sound::is_aac(data) {
        let stem = path.rsplit('/').next().unwrap_or(path).split('.').next().unwrap_or(path);
        let group = if stem.starts_with("bgm") { "Musik" } else { "Jingles" };
        add(Kind::Sound, group, stem.into(), path.clone(), Loc::Stream(file));
        return out;
    }
    if data.magic(b"CSAR") {
        let known = sound::names(data).unwrap_or_default();
        let mut seen: HashMap<&str, usize> = HashMap::new();
        for (i, (at, n)) in sound::waves(data).into_iter().enumerate() {
            let (group, name) = match known.get(&at) {
                Some(name) => {
                    let count = seen.entry(name).or_default();
                    *count += 1;
                    let label = sorting::move_label(&names.moves, name).unwrap_or_else(|| name.clone());
                    (sorting::effect(name), if *count > 1 { format!("{label} ({count})") } else { label })
                }
                None => ("Effekte · Weitere", format!("Effekt {i:04}")),
            };
            add(Kind::Sound, group, name, path.clone(), Loc::Wave(file, None, at, n));
        }
        return out;
    }
    let Ok(g) = Garc::parse(data) else { return out };
    if known && role == POKEMON {
        let shared = shared(&g);
        let count = g.members.len().saturating_sub(shared) / STRIDE;
        let models: Vec<_> = (0..count)
            .into_par_iter()
            .map(|i| {
                let d = g.get(shared + STRIDE * i);
                let mut parts = Vec::new();
                leaves(&d, &mut parts);
                parts.iter().find_map(|p| Bch::parse(p).ok()?.model_names().into_iter().next())
            })
            .collect();
        let table = g.get(0);
        let numbers = species_of_models(&table, count);
        for (i, internal) in models.iter().enumerate() {
            // A few entries are empty.
            let Some(internal) = internal else { continue };
            // Only the last part of the internal name is reliable: "pm0006_51".
            // The number before it stops following the Pokédex at 650.
            let form = internal.split('_').nth(1).and_then(|n| n.parse().ok()).unwrap_or(0);
            let known = numbers[i].and_then(|s| Some((s, species.get(s.id).filter(|n| readable(n))?)));
            let own = internal.get(2..6).and_then(|n| n.parse().ok());
            out.numbers.extend(own.zip(known.map(|(s, _)| s.id)));
            let name = match known {
                Some((s, n)) => format!("{:04} {n}{}", s.id, form_label(s, form, names)),
                None if internal.starts_with("pm0000") && !species.is_empty() => format!("0000 {}", species[0]),
                None => format!("{i:04} {internal}"),
            };
            let first = shared + STRIDE * i;
            add(Kind::Model, "Pokémon", name, format!("{path}#{first}"), Loc::Pokemon(file, first));
        }
        return out;
    }
    // Menu pictures
    let pictures: Vec<(usize, bool, Vec<(String, usize)>)> = (0..g.members.len())
        .into_par_iter()
        .filter_map(|m| {
            let d = g.get(m);
            let sets: Vec<_> = clim::menus(&d).into_iter().map(|m| (m.title, m.images.len())).collect();
            let single = sets.is_empty() && clim::is_image(&d);
            (single || !sets.is_empty()).then_some((m, single, sets))
        })
        .collect();
    for (m, single, sets) in pictures {
        if single {
            let (group, name) = if known { gallery::picture(role, m, names) } else { ("Bilder".into(), format!("{path} · {m:04}")) };
            add(Kind::Texture, &group, name, format!("{path}#{m}"), Loc::Picture(file, m));
        }
        for (i, (title, count)) in sets.into_iter().enumerate() {
            let group = gallery::menu(if known { role } else { "" }, &title);
            let name = if count > 1 { format!("{title} · {count} Bilder") } else { title };
            add(Kind::Texture, group, name, format!("{path}#{m}.{i}"), Loc::Pictures(file, m, i));
        }
    }
    let mut cries = 0;
    let members: Vec<_> = (0..g.members.len())
        .into_par_iter()
        .map(|m| {
            let d = g.get(m);
            let mut parts = Vec::new();
            leaves(&d, &mut parts);
            let mut found = Vec::new();
            for (e, p) in parts.iter().enumerate() {
                if p.magic(b"CWAR") {
                    found.push((e, Vec::new(), Vec::new(), sound::waves(p).into_iter().map(|(a, n)| {
                        // Position inside the whole member
                        (p.as_ptr() as usize - d.as_ptr() as usize + a, n)
                    }).collect()));
                } else if p.magic(b"BCH") {
                    if let Ok(b) = Bch::parse(p) {
                        if b.count(Table::Model) + b.count(Table::Texture) > 0 {
                            found.push((e, b.model_names(), b.texture_names(), Vec::new()));
                        }
                    }
                }
            }
            found
        })
        .collect();
    for (m, found) in members.into_iter().enumerate() {
        for (e, models, textures, waves) in found {
            let at = format!("{path}#{m}.{e}");
            for (i, n) in models.iter().enumerate() {
                let group = if known { gallery::model(role, n) } else { "" };
                let label = gallery::model_name(role, n, names).filter(|_| known);
                add(Kind::Model, group, label.unwrap_or_else(|| format!("{m:04} {n}")), at.clone(), Loc::Model(file, m, e, i));
            }
            if models.is_empty() && !textures.is_empty() {
                let group = gallery::textures(role).filter(|_| known).unwrap_or("");
                add(Kind::Texture, group, format!("{m:04} {}", textures[0]), at.clone(), Loc::Textures(file, m, e));
            }
            out.textures.extend(textures.into_iter().map(|n| (n, (file, m, e))));
            if !waves.is_empty() {
                cries += 1;
            }
            let count = waves.len();
            for (i, (a, n)) in waves.into_iter().enumerate() {
                let mut label = format!("Ruf {cries:04}");
                if count > 1 {
                    label += &format!(" ({})", i + 1);
                }
                add(Kind::Sound, "Pokémon-Rufe", label, at.clone(), Loc::Wave(file, Some(m), a, n));
            }
        }
    }
    sorting::settle(path, None, out.assets.iter_mut().map(|a| &mut a.0));
    out
}

impl Source for N3dsSource {
    fn unit(&self) -> f32 {
        // The games work in centimeters.
        0.01
    }
    fn world_unit(&self) -> f32 {
        // The islands are in meters already.
        if self.islands.is_some() { 1.0 } else { self.unit() }
    }
    fn title(&self) -> String {
        if self.rom.title.is_empty() { self.rom.code.clone() } else { self.rom.title.clone() }
    }
    fn platform(&self) -> &'static str {
        "Nintendo 3DS"
    }
    fn assets(&self) -> &[Asset] {
        &self.assets
    }
    fn has_data(&self) -> bool {
        data::known(&self.rom)
    }
    fn data(&self) -> Option<Arc<Dataset>> {
        if let Some(i) = self.islands.as_ref().filter(|_| self.has_data()) {
            return Some(once(&self.data, || Arc::new(data::read_alola(&self.rom, &self.assets, &self.stock.same, i))).clone());
        }
        let plan = self.plan.as_ref().filter(|_| self.has_data())?;
        Some(once(&self.data, || Arc::new(data::read(&self.rom, &self.assets, plan))).clone())
    }

    fn load_model(&self, asset: usize, variant: usize) -> Result<LoadedModel> {
        match *self.locs.get(asset).context("asset")? {
            Loc::Alola(place) => self.stock.load(&self.rom, place, variant),
            Loc::Pokemon(file, first) => self.pokemon(file, first, variant),
            Loc::Model(file, member, part, index) => self.member(file, member, |parts| {
                let own: Vec<Bch> = parts.iter().filter_map(|p| Bch::parse(p).ok()).collect();
                let mut find = |name: &str| {
                    own.iter()
                        .find_map(|b| b.texture(b.texture_names().iter().position(|n| n == name)?).ok())
                        .or_else(|| self.external(name, (file, member)))
                };
                let bch = Bch::parse(parts.get(part).context("model file")?)?;
                let model = bch.model(index, &mut find)?;
                let mut clips = collect_clips(parts, &model, "Bewegung ");
                if clips.is_empty() {
                    clips = trainer_clips(&Garc::parse(self.rom.data(file))?, member, &model);
                }
                Ok(LoadedModel { model, clips, variants: Vec::new() })
            }),
            _ => bail!("not a model"),
        }
    }

    fn load_textures(&self, asset: usize) -> Result<Vec<Texture>> {
        let unpacked = |file: usize, member: usize| Ok::<_, anyhow::Error>(Garc::parse(self.rom.data(file))?.get(member));
        match *self.locs.get(asset).context("asset")? {
            Loc::Textures(file, member, part) => self.member(file, member, |parts| {
                let b = Bch::parse(parts.get(part).context("texture file")?)?;
                (0..b.count(Table::Texture)).map(|i| b.texture(i)).collect()
            }),
            Loc::Alola(alola::Place::Textures(file, member)) => self.stock.textures(&self.rom, file, member),
            Loc::TopView(zone) => Ok(vec![self.top_view(zone)?]),
            Loc::IslandView(world) => {
                let i = self.islands.as_ref().context("maps")?;
                let (lo, hi) = alola_world::extent(&self.rom, i, world).context("size of the map")?;
                let bounds = serde_json::json!({"min": lo.to_array(), "max": hi.to_array()});
                let mut picture = topview::of_world(&alola_world::load(&self.rom, &self.stock, i, world)?, &bounds)?;
                picture.name = self.assets[asset].path.trim_start_matches("map/").to_owned();
                Ok(vec![picture])
            }
            Loc::Picture(file, member) => Ok(vec![clim::image(&unpacked(file, member)?, &self.assets[asset].name)?]),
            Loc::Pictures(file, member, set) => {
                let d = unpacked(file, member)?;
                let menus = clim::menus(&d);
                menus.get(set).context("menu archive")?.images.iter().map(|(name, d)| clim::image(d, name)).collect()
            }
            _ => bail!("not a texture"),
        }
    }

    fn load_collision(&self, asset: usize) -> Result<Collision> {
        match (self.locs.get(asset), &self.islands) {
            (Some(Loc::Island(world)), Some(i)) => alola_world::collision(&self.rom, i, *world),
            _ => bail!("Für diese Karte gibt es keine Kollisionsdaten."),
        }
    }

    fn load_world(&self, asset: usize, _variant: usize) -> Result<World> {
        if let (Some(Loc::Island(world)), Some(i)) = (self.locs.get(asset), &self.islands) {
            let mut world = alola_world::load(&self.rom, &self.stock, i, *world)?;
            world.name = self.assets[asset].name.clone();
            return Ok(world);
        }
        let (Some(&Loc::World(grid)), Some(atlas)) = (self.locs.get(asset), &self.atlas) else { bail!("not a map") };
        let mut world = atlas.load(&self.rom, grid, &|_, _| true)?;
        world.name = self.assets[asset].name.clone();
        Ok(world)
    }

    fn load_sound(&self, asset: usize) -> Result<Sound> {
        match *self.locs.get(asset).context("asset")? {
            Loc::Stream(file) => sound::decode(self.rom.data(file)),
            Loc::Wave(file, member, at, n) => {
                let data = self.rom.data(file);
                match member {
                    Some(m) => sound::decode(Garc::parse(data)?.get(m).sub(at, n)?),
                    None => sound::decode(data.sub(at, n)?),
                }
            }
            _ => bail!("not a sound"),
        }
    }
}

/// Exposed for the probe tool.
pub fn describe(d: &[u8], depth: usize) -> String {
    let pad = "  ".repeat(depth);
    if let Some((magic, parts)) = package(d) {
        let inner: String = parts.iter().map(|p| describe(p, depth + 1)).collect();
        return format!("{pad}{magic} {}\n{inner}", parts.len());
    }
    if let Ok(b) = Bch::parse(d) {
        let clips: Vec<_> = b.clips().into_iter().map(|c| format!("{} [{}]", c.0, c.1.kind())).collect();
        return format!("{pad}BCH models {:?} textures {:?} clips {clips:?}\n", b.model_names(), b.texture_names());
    }
    if motion::is_pack(d) {
        let n = motion::pack(d).map(|p| p.len().to_string()).unwrap_or_else(|e| format!("{e:#}"));
        return format!("{pad}motions {n}\n");
    }
    format!("{pad}{} bytes {:02x?}\n", d.len(), &d[..d.len().min(8)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readable_forms() {
        let label = |id, female, form| form_label(Species { id, female }, form, &Names::default());
        assert_eq!(label(6, false, 0), "");
        assert_eq!(label(6, false, 52), " · Mega Y");
        assert_eq!(label(3, true, 51), " · Mega");
        assert_eq!(label(3, true, 1), " · Weiblich");
        assert_eq!(label(383, false, 51), " · Proto");
        assert_eq!(label(386, false, 12), " · Form 2");
    }

    #[test]
    fn table_assigns_models() {
        // Two species: one with a female model, one with a single model.
        let list = species_of_models(&[0, 0, 2, 3, 2, 0, 1, 1], 4);
        assert_eq!(list[1], Some(Species { id: 1, female: true }));
        assert_eq!(list[2], Some(Species { id: 2, female: false }));
        assert_eq!(list[3], None);
    }

    #[test]
    fn same_character_gets_the_same_name() {
        let model = |name: &str, path: &str| Asset { kind: Kind::Model, group: String::new(), name: name.into(), path: path.into() };
        let mut list = [
            model("0182 rstr0012_00_fi", "a/0/2/1#182.0"),
            model("0002 rstr0012_00_fi", "a/2/5/4#2.0"),
            model("0183 rstr0013_00_fi", "a/0/2/1#183.0"),
        ];
        let mut cast = Cast::default();
        cast.add("182", "Troy", "Champ");
        name_characters(&mut list, &cast);
        assert_eq!(list[0].name, "0182 rstr0012_00_fi (Troy, Champ)");
        assert_eq!(list[1].name, "0002 rstr0012_00_fi (Troy, Champ)");
        assert_eq!(list[2].name, "0183 rstr0013_00_fi");
    }
}
