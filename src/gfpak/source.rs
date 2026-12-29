//! Asset catalog of Let's Go, Pikachu!/Eevee! and Sword/Shield.

use super::events;
use super::files::{Files, Pak};
use super::gfbanm::{self, GfClip};
use super::names::{self, Names};
use super::{gfbmdl, sarc, wave, world};
use crate::audio::Sound;
use crate::library::{Asset, Kind, LoadedModel, Source};
use crate::scene::{Clip, Model, NamedClip, Texture};
use crate::switch::model::{dir_of, join_parts};
use crate::switch::trpfs::hash_path;
use crate::switch::{bntx, wwise};
use anyhow::{Context, Result, ensure};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use crate::gamedata::Dataset;
use crate::topview;
use crate::world::{Collision, World};
use crate::once::once;

/// Archives without models or pictures: effects, shaders and animations. The
/// second set of people is the same with fewer details.
const SKIPPED: [&str; 9] =
    ["/battle/effect/", "/gpokemon/", "/area/shader/", "/area/other/", "/anm/", "/tr_m/", "/share/anime/", "/pokemon_data/", "/graphics/"];
/// Pictures the renderer writes to or that are the same everywhere
const DUMMIES: [&str; 5] = ["DepthBuffer", "GfLibScene", "FrameBuffer", "dummy_", "viewport_mask"];
/// Both parts of the player, dressed as on the cover
const PLAYERS: [(&str, &str, [&str; 10]); 2] = [
    ("p1", "Spielfigur (Junge)", [
        "face01", "eyb0000_00_eyebrowM", "lns0000_00_contactLens", "hrs0000_00_default", "inn0006_00_7polo", "btm0004_00_designDenim",
        "ftw0003_00_lowTechSneaker", "glv0000_00_skin", "hdw0002_00_woolKnit", "bag0005_00_leatherbostonbag",
    ]),
    ("p2", "Spielfigur (Mädchen)", [
        "face01", "eyb0000_00_eyebrowM", "lns0000_00_contactLens", "hrs0004_00_defaultBobH", "drs0000_00_miniDress",
        "lgw0002_00_highSocks", "ftw0002_00_laceUpBoots", "glv0000_00_skin", "hdw0003_00_woolBeret", "bag0005_00_leatherruck",
    ]),
];

/// Where the animations of a model are
#[derive(Clone, Debug, Default)]
struct Motions {
    paks: Vec<String>,
    /// Only animations in these folders
    folders: Vec<String>,
    loose: Vec<String>,
    /// Many models share these places, so the first bone has to be the same.
    shared: bool,
}

#[derive(Clone, Debug, Default)]
struct Item {
    /// Another model for the shiny look
    shiny: Option<String>,
    /// Numbers and names of textures for other clothes
    outfits: Vec<(usize, String)>,
    motions: Motions,
}

/// A file found in an archive
struct Found {
    path: String,
    /// What to call a file whose name is unknown
    label: Option<String>,
    size: usize,
    model: bool,
}

pub struct GfpakSource {
    title: String,
    files: Files,
    assets: Vec<Asset>,
    /// Details of the models, by path
    items: HashMap<String, Item>,
    audio: wwise::Banks,
    /// The first folder `romfs`, without extensions
    root: PathBuf,
    data: OnceLock<Arc<Dataset>>,
    areas: Vec<world::Area>,
}

fn file_stem(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or_default();
    name.rsplit_once('.').map_or(name, |n| n.0)
}

impl GfpakSource {
    /// The `romfs` folder, if this is such a game
    pub fn find(dir: &Path) -> Option<PathBuf> {
        let romfs = dir.join("romfs");
        (romfs.join("bin/archive").is_dir() && !romfs.join("bin/haxe").is_dir()).then_some(romfs)
    }

    pub fn open(dir: &Path) -> Result<Self> {
        let romfs = Self::find(dir).context("romfs fehlt")?;
        let extensions = std::fs::read_dir(dir.join("dlc")).into_iter().flatten().flatten().map(|e| e.path().join("romfs"));
        let mut extensions: Vec<PathBuf> = extensions.filter(|p| p.is_dir()).collect();
        extensions.sort();
        let roots: Vec<PathBuf> = std::iter::once(romfs.clone()).chain(extensions).collect();
        let title = std::fs::read_to_string(dir.join("info.txt"))
            .ok()
            .and_then(|t| t.lines().find_map(|l| l.strip_prefix("Name:").map(|n| n.trim().to_owned())))
            .unwrap_or_else(|| dir.file_name().map_or("Switch-Spiel".into(), |n| n.to_string_lossy().into_owned()));

        let files = Files::open(&roots)?;
        let galar = files.contains("bin/pml/personal/personal_total.bin") || files.contains("bin/archive/archive_contents.bin");
        let mut names = Names::read(&files, galar);
        let pokemon: Vec<_> = ["poke_resource_table", "gpoke_resource_table"]
            .iter()
            .filter_map(|t| files.read(&format!("bin/pokemon/table/{t}.gfbpmcatalog")).ok())
            .flat_map(|d| names::catalog(&d))
            .collect();
        for (model, _, species) in &pokemon {
            names.add_model(file_stem(model).trim_end_matches("_rare"), *species);
        }

        let (found, audio) = rayon::join(|| scan(&files), || {
            let audio = wwise::Banks::open(&romfs.join("bin/sound/NX64/wwise/bank"));
            let events = events(&files, dir, &audio, names.species_count());
            (audio, events)
        });
        let (audio, events) = audio;
        let mut out = Self { title, files, assets: Vec::new(), items: HashMap::new(), audio, root: romfs, data: OnceLock::new(), areas: Vec::new() };
        out.add_models(&names, &pokemon, &found);
        out.add_textures(&names, &found);
        out.add_sounds(&names, &events);
        out.add_worlds(&romfs_names(&out.root));
        Ok(out)
    }

    /// Areas, called like the zones on them
    fn add_worlds(&mut self, texts: &HashMap<String, String>) {
        let labels: HashMap<u64, &String> = texts.iter().map(|(l, n)| (hash_path(l), n)).collect();
        self.areas = world::areas(&self.files);
        let zones: HashMap<&str, &world::Zone> = self.areas.iter().flat_map(|a| &a.zones).map(|z| (z.name.as_str(), z)).collect();
        for area in &self.areas {
            let mut names: Vec<&str> = Vec::new();
            let label = |z: &world::Zone| labels.get(&z.label).copied();
            // Rooms may only have the name of their town.
            for n in area.zones.iter().filter_map(|z| label(z).or_else(|| label(zones.get(z.parent.as_deref()?)?))) {
                if !names.contains(&n.as_str()) {
                    names.push(n);
                }
            }
            let more = if names.len() > 3 { " …" } else { "" };
            let name = if names.is_empty() { area.name.clone() } else { format!("{}{more} · {}", names[..names.len().min(3)].join(", "), area.name) };
            let group = if area.is_room() { "Innenräume" } else if area.is_battle() { "Kampfhintergründe" } else { "Overworld" };
            self.assets.push(Asset { kind: Kind::World, group: group.into(), name: name.clone(), path: format!("area/{}", area.name) });
            // The same seen from above
            if let Some(path) = area.map() {
                self.assets.push(Asset { kind: Kind::Texture, group: "Karten · Draufsicht".into(), name, path });
            }
        }
    }

    fn area(&self, asset: usize) -> Result<(&Asset, &world::Area)> {
        let a = self.assets.get(asset).context("asset")?;
        let name = a.path.strip_prefix("area/").context("not a world")?;
        Ok((a, self.areas.iter().find(|x| x.name == name).context("no such area")?))
    }

    /// An area as large as the bounds of its record, seen from above
    fn picture(&self, path: &str) -> Result<Texture> {
        let data = self.data().context("no data")?;
        let bounds = &data.get(path).context("no such map")?.value["bounds"];
        let area = self.areas.iter().find(|a| a.map().as_deref() == Some(path)).context("no such area")?;
        let world = world::load(&self.files, area, &|_| None, &|p| self.model(p, None))?;
        let mut picture = topview::of_world(&world, bounds)?;
        picture.name = path.trim_start_matches("map/").to_owned();
        Ok(picture)
    }

    fn add_models(&mut self, names: &Names, pokemon: &[(String, String, names::Species)], found: &[Found]) {
        let mut list: Vec<String> = Vec::new();
        for (path, pak, _) in pokemon {
            let normal = path.replace("_rare.gfbmdl", ".gfbmdl");
            let folder = path.split("/mdl/").next().unwrap_or_default();
            let item = self.items.entry(normal.clone()).or_insert_with(|| {
                list.push(normal.clone());
                let motions = Motions { paks: vec![pak.clone()], folders: vec![format!("{folder}/anm/")], ..Default::default() };
                Item { motions, ..Default::default() }
            });
            if *path != normal && self.files.contains(path) {
                item.shiny = Some(path.clone());
            }
        }
        list.retain(|p| self.files.contains(p));
        let mut others: Vec<String> = self.files.loose().filter(|p| p.ends_with(".gfbmdl") && !p.starts_with("bin/graphics/")).map(str::to_owned).collect();
        others.extend(found.iter().filter(|f| f.model && !f.path.starts_with("bin/pokemon/")).map(|f| f.path.clone()));
        others.sort();
        others.dedup();
        // Scenes and shared archives bring copies of models that also exist elsewhere.
        let copy = |p: &str| p.contains("/demo/") || p.contains("/resident_") || p.contains("/pokecamp/object/");
        let mut known: HashSet<String> = others.iter().filter(|p| !copy(p)).map(|p| file_stem(p).to_owned()).collect();
        others.retain(|p| !copy(p) || known.insert(file_stem(p).to_owned()));

        let mut animations: Vec<&str> = self.files.loose().filter(|p| p.ends_with(".gfbanm")).collect();
        animations.sort_unstable();
        let paks: Vec<&str> = self.files.paks().iter().map(|p| p.path.as_str()).collect();
        let motions: Vec<Motions> = others.par_iter().map(|p| motions(p, &paks, &animations)).collect();
        for (path, motions) in others.iter().zip(motions) {
            let clothes = |n: &usize| self.files.contains(&format!("{}_tops_col_{n:02}.bntx", path.trim_end_matches(".gfbmdl")));
            let outfits = if path.contains("/tr/") { (1..30).filter(clothes).map(|n| (n, names.outfit(n))).collect() } else { Vec::new() };
            self.items.insert(path.clone(), Item { shiny: None, outfits, motions });
        }
        list.extend(others);

        let labels: HashMap<&str, &String> = found.iter().filter_map(|f| Some((f.path.as_str(), f.label.as_ref()?))).collect();
        let mut assets: Vec<Asset> = list
            .into_iter()
            .map(|path| {
                let (group, name) = names.model(&path);
                let name = labels.get(path.as_str()).map_or(name, |l| (*l).clone());
                Asset { kind: Kind::Model, group: group.into(), name, path }
            })
            .collect();
        for (id, name, parts) in PLAYERS {
            let known = parts.iter().filter(|p| self.files.contains(&part_path(id, p))).count();
            if known == parts.len() {
                assets.push(Asset { kind: Kind::Model, group: "Spielfigur & Kleidung".into(), name: name.into(), path: format!("player#{id}") });
            }
        }
        assets.sort_by(|a, b| {
            let key = |a: &Asset| (names::rank(&a.group).0, !a.path.starts_with("player#"));
            key(a).cmp(&key(b)).then_with(|| (&a.name, &a.path).cmp(&(&b.name, &b.path)))
        });
        self.assets.extend(assets);
    }

    fn add_textures(&mut self, names: &Names, found: &[Found]) {
        let mut assets: Vec<Asset> = Vec::new();
        let mut add = |path: String, group: String, name: String| assets.push(Asset { kind: Kind::Texture, group, name, path });
        // Many folders have copies of the same picture.
        let mut known: HashSet<(String, usize)> = HashSet::new();
        let mut plain: Vec<(&str, usize)> = found.iter().filter(|f| !f.model).map(|f| (f.path.as_str(), f.size)).collect();
        plain.extend(self.files.loose().filter(|p| p.ends_with(".bntx")).map(|p| (p, self.files.on_disk(p).map_or(0, file_size))));
        plain.sort_unstable();
        for (path, size) in plain {
            let stem = file_stem(path);
            if !DUMMIES.iter().any(|d| stem.starts_with(d)) && known.insert((stem.to_owned(), size)) {
                let (group, name) = names.texture(path);
                add(path.to_owned(), group, name);
            }
        }
        let mut layouts: Vec<&str> = self.files.loose().filter(|p| p.ends_with(".arc")).collect();
        layouts.sort_unstable();
        for path in layouts {
            let folder = path.split('/').nth(2).unwrap_or_default();
            let stem = file_stem(path);
            if folder == "icon_item" || folder == "icon_pokemon" {
                // One layout holds the pictures of all of them.
                let list = self.files.read(path).and_then(|d| sarc::texture_names(&d)).unwrap_or_default();
                for n in list {
                    let (group, name) = names.texture(&format!("bin/app/{folder}/{n}.bntx"));
                    add(format!("{path}#{n}"), group, name);
                }
                continue;
            }
            let language = ["_eng", "_fre", "_ita", "_jpn", "_kor", "_sch", "_spa", "_tch"].iter().any(|l| stem.ends_with(l));
            let group = if language { "Overlay · Andere Sprachen" } else { names::overlay(folder) };
            add(path.to_owned(), group.into(), stem.to_owned());
        }
        if let Some(bag) = self.files.pak("bin/archive/bag.gfpak").and_then(Pak::get) {
            let layouts = bag.entries.iter().enumerate().filter(|(i, _)| bag.head(*i, 4).is_ok_and(|h| h == b"SARC"));
            for (k, (_, e)) in layouts.enumerate() {
                let path = format!("bin/archive/bag.gfpak#{:016x}/#{:016x}", e.folder, e.name);
                add(path, "Overlay · Beutel & Laden".into(), format!("bag {}", k + 1));
            }
        }
        assets.sort_by(|a, b| names::rank(&a.group).cmp(&names::rank(&b.group)).then_with(|| (&a.name, &a.path).cmp(&(&b.name, &b.path))));
        self.assets.extend(assets);
    }

    fn add_sounds(&mut self, names: &Names, events: &HashMap<u32, String>) {
        let mut list: Vec<(&'static str, String, String)> = Vec::new();
        let mut known = HashSet::new();
        for e in self.audio.entries.iter().filter(|e| !e.is_empty()) {
            // Several banks contain the same sound.
            if !known.insert(e.id) {
                continue;
            }
            let (group, name) = names.sound(events.get(&e.id).map(String::as_str), e.file_name());
            let id = e.id.to_string();
            let from = name.unwrap_or_else(|| e.file_name().to_owned());
            list.push((group, if from == id { id.clone() } else { format!("{from} · {id}") }, format!("wwise#{id}")));
        }
        let mut waves: Vec<&str> = self.files.loose().filter(|p| p.ends_with(".wav")).collect();
        waves.sort_unstable();
        for path in waves {
            let (_, name) = names.sound(Some(file_stem(path)), "");
            list.push(("Pokéball Plus", name.unwrap_or_else(|| file_stem(path).to_owned()), path.to_owned()));
        }
        list.sort_by(|a, b| names::sound_rank(a.0).cmp(&names::sound_rank(b.0)).then_with(|| (&a.1, &a.2).cmp(&(&b.1, &b.2))));
        self.assets.extend(list.into_iter().map(|(group, name, path)| Asset { kind: Kind::Sound, group: group.into(), name, path }));
    }

    /// `outfit` replaces the number of textures that depend on the clothes.
    fn texture(&self, dir: &str, name: &str, outfit: Option<usize>) -> Option<Texture> {
        let own = outfit.and_then(|n| Some(format!("{dir}{}_{n:02}.bntx", name.strip_suffix("_99")?))).filter(|p| self.files.contains(p));
        let data = self.files.read(&own.unwrap_or_else(|| format!("{dir}{name}.bntx"))).ok()?;
        bntx::load(&data).ok()?.into_iter().next()
    }

    fn model(&self, path: &str, outfit: Option<usize>) -> Result<Model> {
        let dir = dir_of(path);
        gfbmdl::load(file_stem(path), &self.files.read(path)?, &|n| self.texture(dir, n, outfit))
    }

    /// Animations in archives and beside them, by name
    fn clips(&self, m: &Motions) -> BTreeMap<String, GfClip> {
        let folders: HashSet<u64> = m.folders.iter().map(|f| hash_path(f)).collect();
        let picked: Vec<(&Pak, usize)> = m
            .paks
            .iter()
            .filter_map(|p| self.files.pak(p))
            .flat_map(|p| p.get().into_iter().flat_map(move |g| g.entries.iter().enumerate().map(move |(i, e)| (p, i, e.folder))))
            .filter(|(_, _, f)| folders.is_empty() || folders.contains(f))
            .map(|(p, i, _)| (p, i))
            .collect();
        let mut raw: Vec<(u64, Vec<u8>)> = picked
            .into_par_iter()
            .filter_map(|(p, i)| {
                let g = p.get()?;
                let head = g.head(i, 256).ok()?;
                let other = head.get(..4).is_some_and(|m| m.iter().all(u8::is_ascii_uppercase)) || gfbmdl::is_model(&head);
                if other { None } else { Some((g.entries.get(i)?.name, g.read(i).ok()?)) }
            })
            .collect();
        raw.extend(m.loose.iter().filter_map(|p| Some((hash_path(p.rsplit('/').next()?), self.files.read(p).ok()?))));

        let mut names: HashMap<u64, String> =
            m.loose.iter().map(|p| (hash_path(p.rsplit('/').next().unwrap_or_default()), file_stem(p).to_owned())).collect();
        for (_, d) in &raw {
            for (name, file) in gfbanm::listed(d).unwrap_or_default() {
                // Some lists give a path instead of a name.
                let file = file.rsplit('/').next().unwrap_or_default().to_owned();
                names.insert(hash_path(&file), name);
            }
        }
        let clips: Vec<(String, GfClip)> = raw
            .par_iter()
            .filter_map(|(hash, d)| Some((names.get(hash).cloned().unwrap_or_else(|| format!("unbenannt_{hash:016x}")), GfClip::load(d).ok()?)))
            .collect();
        clips.into_iter().collect()
    }

    /// The player as a whole. Hair and clothes have animations of their own
    /// with the same names.
    fn player(&self, id: &str) -> Result<LoadedModel> {
        let (_, name, parts) = PLAYERS.iter().find(|p| p.0 == id).context("player")?;
        let loaded: Vec<Model> = parts.par_iter().map(|p| self.model(&part_path(id, p), None)).collect::<Result<_>>()?;
        let model = join_parts(name, loaded);
        let mut clips: BTreeMap<String, GfClip> = BTreeMap::new();
        for set in ["field01", "battle01", "app01", "license01"] {
            for part in std::iter::once(&"base").chain(parts.iter()) {
                let pak = format!("bin/archive/chara/data/pc/{id}/anm/{id}_{part}_{set}.gfpak");
                for (name, clip) in self.clips(&Motions { paks: vec![pak], ..Default::default() }) {
                    // The first part is the body. Others only add to it.
                    match clips.get_mut(&name) {
                        Some(c) => c.extend(clip),
                        None if *part == "base" => {
                            clips.insert(name, clip);
                        }
                        None => {}
                    }
                }
            }
        }
        Ok(LoadedModel { clips: usable(clips, &model, false), model, variants: Vec::new() })
    }
}

fn part_path(id: &str, part: &str) -> String {
    format!("bin/chara/data/pc/{id}/mdl/{id}_{part}/{id}_{part}.gfbmdl")
}

fn file_size(path: &Path) -> usize {
    path.metadata().map_or(0, |m| m.len() as usize)
}

fn usable(clips: BTreeMap<String, GfClip>, model: &Model, shared: bool) -> Vec<NamedClip> {
    let root = model.joint_names.first().map(String::as_str);
    let fits = |c: &GfClip| c.matches(model) > 0 && (!shared || c.root().is_some_and(|r| Some(r) == root));
    let named = |(name, c): (String, GfClip)| NamedClip { name, kind: if c.moves_bones() { "Skelett" } else { "Material" }, clip: Arc::new(c) };
    clips.into_iter().filter(|(_, c)| fits(c)).map(named).collect()
}

/// Folders an archive may contain, judged by its own path
fn folders(pak: &str) -> Vec<String> {
    let rest = pak.strip_prefix("bin/archive/").unwrap_or(pak);
    let stem = file_stem(pak);
    let parts: Vec<&str> = rest.split('/').collect();
    match parts[..] {
        ["pokemon", _] => vec![format!("bin/pokemon/{stem}/mdl/"), format!("bin/pokemon/{stem}/anm/"), format!("bin/pokemon/{stem}/")],
        ["chara", "data", "pc", id, _, _] => vec![format!("bin/chara/data/pc/{id}/mdl/{stem}/")],
        ["chara", "data", kind, ..] => vec![format!("bin/chara/data/{kind}/{stem}/mdl/"), format!("bin/chara/data/{kind}/{stem}/anm/")],
        ["background", _] => vec![format!("bin/battle/background/{stem}/")],
        ["field", "area", ..] => vec![format!("bin/field/model/{stem}/")],
        ["field", "model", _] => vec![format!("bin/field/model/unit_obj/{stem}/"), format!("bin/field/model/battlebg_obj/{stem}/")],
        ["field", "resident", _] => vec!["bin/field/model/skybox/".into(), format!("bin/field/model/{stem}/")],
        ["field", _] => vec![format!("bin/field/model/{stem}/")],
        ["field", area, _] => vec![format!("bin/field/model/{area}/")],
        _ => Vec::new(),
    }
}

/// Models and pictures in all archives. Archives only know hashes, but both
/// kinds of files start with their own name.
fn scan(files: &Files) -> Vec<Found> {
    let wanted = |p: &&Pak| !SKIPPED.iter().any(|s| p.path.contains(s));
    let paks: Vec<&Pak> = files.paks().iter().filter(wanted).collect();
    let one = |pak: &&Pak| -> Vec<Found> {
        let Some(g) = pak.get() else { return Vec::new() };
        let known: HashMap<u64, String> = folders(&pak.path).into_iter().map(|f| (hash_path(&f), f)).collect();
        let mut out = Vec::new();
        for (i, e) in g.entries.iter().enumerate() {
            let dir = known.get(&e.folder);
            // The animations are most of the files of a Pokémon.
            if dir.is_some_and(|d| d.ends_with("/anm/")) {
                continue;
            }
            let Ok(head) = g.head(i, 640) else { continue };
            let model = gfbmdl::is_model(&head);
            let mut label = None;
            let (name, end) = if model {
                // The catalog knows the models of Pokémon.
                if dir.is_some_and(|d| d.starts_with("bin/pokemon/")) {
                    continue;
                }
                let Ok(start) = g.head(i, 0x10000) else { continue };
                // Skeletons for the parts of the player
                if gfbmdl::is_empty(&start) {
                    continue;
                }
                let root = gfbmdl::root_name(&start);
                let vague = |r: &String| ["top", "all", "root", "group"].iter().any(|w| r.to_lowercase().starts_with(w));
                label = root.clone().filter(|r| !vague(r)).or_else(|| Some(format!("{} · {:04x}", file_stem(&pak.path), e.name as u16)));
                (root, "gfbmdl")
            } else if head.starts_with(b"BNTX") {
                (bntx::file_name(&head).ok(), "bntx")
            } else {
                continue;
            };
            let fits = |n: &String| hash_path(&format!("{n}.{end}")) == e.name;
            let name = name.filter(fits).or_else(|| Some(file_stem(&pak.path).to_owned()).filter(fits));
            if name.is_some() {
                label = None;
            }
            let path = match (dir, name) {
                (Some(d), Some(n)) => format!("{d}{n}.{end}"),
                (_, Some(n)) => format!("{}#{:016x}/{n}.{end}", pak.path, e.folder),
                (_, None) => format!("{}#{:016x}/#{:016x}", pak.path, e.folder, e.name),
            };
            out.push(Found { path, label, size: g.size(i), model });
        }
        out
    };
    let mut found: Vec<Found> = paks.par_iter().flat_map_iter(one).collect();
    let mut known = HashSet::new();
    found.retain(|f| known.insert(f.path.clone()));
    found
}

/// Places with the animations of a model
fn motions(path: &str, paks: &[&str], animations: &[&str]) -> Motions {
    let dir = dir_of(path);
    let stem = file_stem(path);
    let list = |f: &dyn Fn(&str) -> bool| -> Vec<String> { animations.iter().filter(|a| f(a)).map(|a| (*a).to_owned()).collect() };
    if let Some((pak, _)) = path.split_once('#') {
        return Motions { paks: vec![pak.to_owned()], shared: true, ..Default::default() };
    }
    if path.starts_with("bin/chara/data/") {
        let base = dir.trim_end_matches('/').trim_end_matches("/mdl");
        let name = base.rsplit('/').next().unwrap_or_default();
        let fits = |p: &&&str| p.starts_with("bin/archive/chara/") && {
            let s = file_stem(p);
            s == name || p.contains("/anm/") && s.strip_prefix(name).is_some_and(|r| r.starts_with('_'))
        };
        return Motions {
            paks: paks.iter().filter(fits).map(|p| (*p).to_owned()).collect(),
            folders: vec![format!("{base}/anm/")],
            loose: list(&|a| a.starts_with(base)),
            shared: false,
        };
    }
    if path.starts_with("bin/battle/waza/") || path.starts_with("bin/app") {
        return Motions { loose: list(&|a| a.starts_with("bin/battle/waza/model/anm/") && file_stem(a).starts_with(stem)), ..Default::default() };
    }
    if path.starts_with("bin/battle/background/") {
        return Motions { paks: vec!["bin/archive/background/anm.gfpak".into()], shared: true, ..Default::default() };
    }
    if path.starts_with("bin/demo/") {
        let scene: String = path.split_inclusive('/').take(4).collect();
        let own = dir.trim_end_matches("model/");
        return Motions { loose: list(&|a| a.starts_with(own) || a.starts_with(&scene) && file_stem(a).starts_with(stem)), shared: false, ..Default::default() };
    }
    if path.starts_with("bin/field/model/") {
        let near = list(&|a| a.starts_with(dir) || a.starts_with("bin/field/model/anm/") && file_stem(a).starts_with(stem));
        let pak = paks.iter().find(|p| p.starts_with("bin/archive/field/model/") && file_stem(p) == stem);
        return Motions { paks: pak.map(|p| (*p).to_owned()).into_iter().collect(), loose: near, ..Default::default() };
    }
    Motions::default()
}

/// Names of the events behind the streams of the game
fn events(files: &Files, dir: &Path, audio: &wwise::Banks, species: usize) -> HashMap<u32, String> {
    let mut names = events::Names::default();
    let wanted = |p: &&str| {
        p.ends_with(".amx") || p.starts_with("bin/trainer/trainer_type/") || p.starts_with("bin/script_event_data/") || p.starts_with("bin/demo/sequence/")
    };
    let mut texts: Vec<Vec<u8>> = files.loose().filter(wanted).collect::<Vec<_>>().par_iter().filter_map(|p| files.read(p).ok()).collect();
    for pak in ["bin/archive/script_amx.gfpak", "bin/archive/field/resident/data_table.gfpak"] {
        if let Some(g) = files.pak(pak).and_then(Pak::get) {
            texts.par_extend((0..g.entries.len()).into_par_iter().filter_map(|i| g.read(i).ok()));
        }
    }
    if let Ok(d) = std::fs::read(dir.join("exefs/main")) {
        texts.extend(events::program(&d).unwrap_or_default());
    }
    texts.iter().for_each(|d| names.search(d));
    names.add_pokemon(species);
    events::streams(audio.files().map(|f| f.1), &names)
}

/// Names of places by their labels
fn romfs_names(root: &Path) -> HashMap<String, String> {
    let get = |ext: &str| ["script", "common"].iter().find_map(|d| std::fs::read(root.join(format!("bin/message/German/{d}/place_name.{ext}"))).ok());
    let labels = get("tbl").and_then(|d| crate::text::labels(&d).ok()).unwrap_or_default();
    let lines = get("dat").and_then(|d| crate::text::lines(&d).ok()).unwrap_or_default();
    labels.into_iter().zip(lines).filter(|(_, l)| crate::cast::readable(l)).collect()
}

impl Source for GfpakSource {
    fn unit(&self) -> f32 {
        0.01
    }
    fn world_unit(&self) -> f32 {
        // Worlds become meters when they are read.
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
        if let Some(id) = path.strip_prefix("player#") {
            return self.player(id);
        }
        let item = self.items.get(path).context("model")?;
        let look = item.shiny.as_ref().filter(|_| variant == 1).unwrap_or(path);
        let outfit = variant.checked_sub(1).and_then(|v| item.outfits.get(v)).map(|o| o.0);
        let model = self.model(look, outfit)?;
        let clips = usable(self.clips(&item.motions), &model, item.motions.shared);
        let variants = match item.outfits.is_empty() {
            false => std::iter::once("Standard".to_owned()).chain(item.outfits.iter().map(|o| o.1.clone())).collect(),
            true if item.shiny.is_some() => vec!["Normal".into(), "Schillernd".into()],
            true => Vec::new(),
        };
        Ok(LoadedModel { model, clips, variants })
    }

    fn load_world(&self, asset: usize, _: usize) -> Result<World> {
        let (a, area) = self.area(asset)?;
        let names: HashMap<u64, String> = romfs_names(&self.root).into_iter().map(|(l, n)| (hash_path(&l), n)).collect();
        let mut world = world::load(&self.files, area, &|h| names.get(&h).cloned(), &|p| self.model(p, None))?;
        world.name = a.name.clone();
        Ok(world)
    }

    fn load_collision(&self, asset: usize) -> Result<Collision> {
        Ok(self.area(asset)?.1.collision(&self.files))
    }

    fn has_data(&self) -> bool {
        ["bin/pml/personal/personal_total.bin", "bin/pokelib/personal/personal_total.bin"].iter().any(|p| self.files.contains(p))
    }

    fn data(&self) -> Option<Arc<Dataset>> {
        let read = || {
            let states = events::by_state(self.audio.files().map(|f| f.1));
            let music = |state: u32| states.get(&state).and_then(|l| l.iter().map(|s| format!("wwise#{s}")).find(|p| self.assets.iter().any(|a| a.path == *p)));
            Arc::new(crate::switch::data::read_galar(&self.files, &self.root, &self.assets, &self.areas, &music))
        };
        self.has_data().then(|| once(&self.data, read).clone())
    }

    fn load_textures(&self, asset: usize) -> Result<Vec<Texture>> {
        let path = &self.assets.get(asset).context("asset")?.path;
        if path.starts_with("map/") {
            return Ok(vec![self.picture(path)?]);
        }
        if let Some((layout, name)) = path.split_once(".arc#") {
            let mut list = sarc::textures(&self.files.read(&format!("{layout}.arc"))?)?;
            list.retain(|t| t.name == name);
            return Ok(list);
        }
        let data = self.files.read(path)?;
        let list = if data.starts_with(b"SARC") { sarc::textures(&data)? } else { bntx::load_visible(&data)? };
        ensure!(!list.is_empty(), "enthält keine Bilder");
        Ok(list)
    }

    fn load_sound(&self, asset: usize) -> Result<Sound> {
        let path = &self.assets.get(asset).context("asset")?.path;
        match path.split_once('#') {
            Some((_, id)) => {
                let id: u32 = id.parse()?;
                self.audio.load(self.audio.entries.iter().position(|e| e.id == id && !e.is_empty()).context("sound")?)
            }
            None => wave::decode(&self.files.read(path)?),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn animations_are_found_beside_the_model() {
        let paks = [
            "bin/archive/background/anm.gfpak", "bin/archive/chara/data/tr/anm/tr0002_00_friend_tr0002_00_field01.gfpak",
            "bin/archive/chara/data/tr/anm/tr0002_01_friend_tr0002_01_field01.gfpak", "bin/archive/chara/data/tr/mdl/tr0002_00_friend.gfpak",
        ];
        let loose = ["bin/battle/waza/model/anm/ew134_spoon_bend.gfbanm", "bin/field/model/t001r01/door.gfbanm"];
        let m = motions("bin/chara/data/tr/tr0002_00_friend/mdl/tr0002_00.gfbmdl", &paks, &loose);
        assert_eq!((m.paks.len(), &m.folders[0][..]), (2, "bin/chara/data/tr/tr0002_00_friend/anm/"));
        let of = |p: &str| motions(p, &paks, &loose).loose;
        assert_eq!(of("bin/battle/waza/model/ew134_spoon/ew134_spoon.gfbmdl"), ["bin/battle/waza/model/anm/ew134_spoon_bend.gfbanm"]);
        assert_eq!(of("bin/field/model/t001r01/t001r01.gfbmdl"), ["bin/field/model/t001r01/door.gfbanm"]);
        assert!(motions("bin/archive/demo/x.gfpak#0/a.gfbmdl", &paks, &loose).shared);
    }

    #[test]
    fn folders_follow_from_the_archive() {
        assert_eq!(folders("bin/archive/field/area02/town001_00.gfpak"), ["bin/field/model/area02/"]);
        assert_eq!(folders("bin/archive/field/area/texture/a_0501.gfpak"), ["bin/field/model/a_0501/"]);
        assert_eq!(folders("bin/archive/chara/data/pc/p1/mdl/p1_face01.gfpak"), ["bin/chara/data/pc/p1/mdl/p1_face01/"]);
        assert!(folders("bin/archive/demo/d010.gfpak").is_empty());
    }
}
