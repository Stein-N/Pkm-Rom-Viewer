//! Asset catalog of a Nintendo 3DS game.

use super::bch::{Bch, Kind as Table};
use super::rom::{Garc, Rom, leaves, package};
use super::world::Atlas;
use super::names::Names;
use super::data::layout;
use super::{clim, data, gallery, motion, sound};
use crate::audio::Sound;
use crate::bytes::Bytes;
use crate::cast::{Cast, readable};
use crate::gamedata::Dataset;
use crate::library::{Asset, Kind, LoadedModel, Source};
use crate::scene::{Clip, Model, NamedClip, Pose, Texture};
use crate::{sorting, text, topview};
use crate::world::World;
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
}

pub struct N3dsSource {
    rom: Arc<Rom>,
    assets: Vec<Asset>,
    locs: Vec<Loc>,
    /// Texture name -> file, member and BCH holding it
    textures: HashMap<String, Vec<(usize, usize, usize)>>,
    atlas: Option<Atlas>,
    plan: Option<data::Plan>,
    data: OnceLock<Arc<Dataset>>,
}

/// Category of the pictures of maps
const TOP_VIEWS: &str = "Karten (Draufsicht)";
const CHARACTERS: &str = "a/0/2/1";
const POKEMON: &str = "a/0/0/8";
const CRIES: &str = "a/1/0/0";
/// Files per Pokémon after the first three shared ones.
const STRIDE: usize = 8;
const SHARED: usize = 3;

#[derive(Default)]
struct Found {
    assets: Vec<(Asset, Loc)>,
    textures: Vec<(String, (usize, usize, usize))>,
}

impl N3dsSource {
    pub fn open(path: &Path) -> Result<Self> {
        let rom = Arc::new(Rom::open(path)?);
        let oras = ["ECRA", "ECLA"].iter().any(|c| rom.code.ends_with(c));
        let mut names = if oras { Names::read(&rom) } else { Names::default() };
        let cast = if oras { trainers(&rom, &mut names) } else { Cast::default() };
        let found: Vec<Found> =
            (0..rom.files.len()).into_par_iter().map(|i| scan(&rom, i, oras, &names)).collect();
        let (mut assets, mut locs) = (Vec::new(), Vec::new());
        let mut textures: HashMap<String, Vec<_>> = HashMap::new();
        for f in found {
            for (a, l) in f.assets {
                assets.push(a);
                locs.push(l);
            }
            for (n, at) in f.textures {
                textures.entry(n).or_default().push(at);
            }
        }
        if oras {
            name_characters(&mut assets, &cast);
            name_items(&rom, &names.items, &mut assets, &mut locs);
            name_pictures(&rom, &names, &mut assets);
        }
        let atlas = if oras { Atlas::read(&rom).ok() } else { None };
        for e in atlas.iter().flat_map(Atlas::entries) {
            let path = format!("a/0/4/0#{}", e.grid as isize);
            assets.push(Asset { kind: Kind::World, group: e.group.into(), name: e.name, path });
            locs.push(Loc::World(e.grid));
        }
        let plan = atlas.as_ref().and_then(|a| Some(data::Plan::read(&rom, data::Pair::of(&rom.code)?, a.place_names())));
        for (z, name) in plan.iter().flat_map(|p| p.names.iter().enumerate()).filter(|(z, _)| plan.as_ref().is_some_and(|p| p.frame(*z).width > 0)) {
            assets.push(Asset { kind: Kind::Texture, group: TOP_VIEWS.into(), name: name.clone(), path: format!("map/{z}") });
            locs.push(Loc::TopView(z));
        }
        Ok(Self { rom, assets, locs, textures, atlas, plan, data: OnceLock::new() })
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
            let index = (first - SHARED) / STRIDE;
            let species = species_of_models(&g.get(0), g.members.len().saturating_sub(SHARED) / STRIDE);
            let own = species.get(index).copied().flatten().map(|s| s.id);
            let mut others: Vec<usize> = (0..species.len()).filter(|i| *i != index && own.is_some() && species[*i].map(|s| s.id) == own).collect();
            others.sort_by_key(|i| (*i > index, i.abs_diff(index)));
            for other in others {
                let members: Vec<_> = (0..STRIDE).into_par_iter().map(|i| g.get(SHARED + STRIDE * other + i)).collect();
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
struct Species {
    /// Number in the Pokédex
    id: usize,
    /// There is a model for females.
    female: bool,
}

/// Species of every model, from the table at the start of the archive: first
/// model, number of models and flags for each species.
fn species_of_models(table: &[u8], count: usize) -> Vec<Option<Species>> {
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
fn form_label(s: Species, form: usize, names: &Names) -> String {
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
fn trainers(rom: &Rom, names: &mut Names) -> Cast {
    const CLASS_NAMES: usize = 21;
    const TRAINER_NAMES: usize = 22;
    /// These trade places with other classes and look like them.
    const BORROWED: [&str; 4] = ["Geheimbasis", "Secret Base", "Sihgers", "Pokémon-Trainer"];
    let (mut cast, mut shown) = (Cast::default(), Cast::default());
    let archive = |p: &str| Garc::parse(rom.data(rom.find(p)?)).ok();
    let (Some(trainers), Some(classes)) = (archive("a/0/3/6"), archive("a/0/3/7")) else { return cast };
    let texts = ["a/0/7/6", "a/0/7/3"].iter().find_map(|p| {
        let g = archive(p)?;
        let list = |i: usize| text::lines(&(i < g.members.len()).then(|| g.get(i))?).ok();
        let (c, n) = (list(CLASS_NAMES)?, list(TRAINER_NAMES)?);
        // Tables and texts have to describe the same entries.
        (c.len() == classes.members.len() && n.len() == trainers.members.len()).then_some((c, n))
    });
    let Some((class_names, people)) = texts else { return cast };
    for (i, name) in people.iter().enumerate() {
        let Ok(class) = trainers.get(i).u16_at(2).map(usize::from) else { continue };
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
fn name_items(rom: &Rom, names: &[String], assets: &mut Vec<Asset>, locs: &mut Vec<Loc>) {
    let Some(file) = rom.find(gallery::ITEMS) else { return };
    let count = Garc::parse(rom.data(file)).map_or(0, |g| g.members.len());
    let Ok(program) = rom.program() else { return };
    let Some(items) = gallery::items(&program, names, count).filter(|_| !names.is_empty()) else { return };
    let old = |l: &Loc| matches!(l, Loc::Picture(f, _) if *f == file);
    let mut keep = locs.iter().map(|l| !old(l)).collect::<Vec<_>>().into_iter();
    assets.retain(|_| keep.next().unwrap_or(true));
    locs.retain(|l| !old(l));
    for (group, name, p) in items {
        assets.push(Asset { kind: Kind::Texture, group: group.into(), name, path: format!("{}#{p}", gallery::ITEMS) });
        locs.push(Loc::Picture(file, p));
    }
}

/// Names the large pictures of Pokémon. They are in the order of the models,
/// first in normal, then in shiny colors.
fn name_pictures(rom: &Rom, names: &Names, assets: &mut [Asset]) {
    const XERNEAS: usize = 716;
    let Some(g) = rom.find(POKEMON).and_then(|f| Garc::parse(rom.data(f)).ok()) else { return };
    let numbers = species_of_models(&g.get(0), g.members.len().saturating_sub(SHARED) / STRIDE);
    let member = |a: &Asset, archive: &str| -> Option<usize> { a.path.strip_prefix(archive)?.strip_prefix('#')?.parse().ok() };
    let models: HashMap<usize, String> =
        assets.iter().filter_map(|a| Some(((member(a, POKEMON)? - SHARED) / STRIDE, a.name.clone()))).collect();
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

fn scan(rom: &Rom, file: usize, oras: bool, names: &Names) -> Found {
    let mut out = Found::default();
    let species = &names.species;
    let (path, data) = (&rom.files[file].path, rom.data(file));
    let mut add = |kind, group: &str, name: String, path: String, loc| {
        out.assets.push((Asset { kind, group: group.into(), name, path }, loc));
    };
    if data.magic(b"CSTM") {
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
    if oras && path == POKEMON {
        let count = g.members.len().saturating_sub(SHARED) / STRIDE;
        let models: Vec<_> = (0..count)
            .into_par_iter()
            .map(|i| {
                let d = g.get(SHARED + STRIDE * i);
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
            let name = match known {
                Some((s, n)) => format!("{:04} {n}{}", s.id, form_label(s, form, names)),
                None if internal.starts_with("pm0000") && !species.is_empty() => format!("0000 {}", species[0]),
                None => format!("{i:04} {internal}"),
            };
            let first = SHARED + STRIDE * i;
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
            let (group, name) = if oras { gallery::picture(path, m, names) } else { ("Bilder".into(), format!("{path} · {m:04}")) };
            add(Kind::Texture, &group, name, format!("{path}#{m}"), Loc::Picture(file, m));
        }
        for (i, (title, count)) in sets.into_iter().enumerate() {
            let group = gallery::menu(if oras { path } else { "" }, &title);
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
                let group = if oras { gallery::model(path, n) } else { "" };
                let known = gallery::model_name(path, n, names).filter(|_| oras);
                add(Kind::Model, group, known.unwrap_or_else(|| format!("{m:04} {n}")), at.clone(), Loc::Model(file, m, e, i));
            }
            if models.is_empty() && !textures.is_empty() {
                let group = gallery::textures(path).filter(|_| oras).unwrap_or("");
                add(Kind::Texture, group, format!("{m:04} {}", textures[0]), at.clone(), Loc::Textures(file, m, e));
            }
            out.textures.extend(textures.into_iter().map(|n| (n, (file, m, e))));
            if !waves.is_empty() {
                cries += 1;
            }
            let count = waves.len();
            for (i, (a, n)) in waves.into_iter().enumerate() {
                let name = species.get(cries).filter(|n| oras && path == CRIES && readable(n));
                let mut label = name.map_or_else(|| format!("Ruf {cries:04}"), |n| format!("{cries:04} {n}"));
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
        let plan = self.plan.as_ref().filter(|_| self.has_data())?;
        Some(self.data.get_or_init(|| Arc::new(data::read(&self.rom, &self.assets, plan))).clone())
    }

    fn load_model(&self, asset: usize, variant: usize) -> Result<LoadedModel> {
        match *self.locs.get(asset).context("asset")? {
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
                let clips = collect_clips(parts, &model, "Bewegung ");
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
            Loc::TopView(zone) => Ok(vec![self.top_view(zone)?]),
            Loc::Picture(file, member) => Ok(vec![clim::image(&unpacked(file, member)?, &self.assets[asset].name)?]),
            Loc::Pictures(file, member, set) => {
                let d = unpacked(file, member)?;
                let menus = clim::menus(&d);
                menus.get(set).context("menu archive")?.images.iter().map(|(name, d)| clim::image(d, name)).collect()
            }
            _ => bail!("not a texture"),
        }
    }

    fn load_world(&self, asset: usize, _variant: usize) -> Result<World> {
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
