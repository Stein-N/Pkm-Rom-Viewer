//! Asset catalog of an extracted Switch game built on the Trinity engine.

use super::anim::TrinityClip;
use super::areas::{self, Area};
use super::model::{dir_of, join};
use super::trpfs::Trpfs;
use super::gallery::{self, Names};
use super::people::{self, Person};
use super::{bntx, data, events, flat, lumiose, model, sarc, world, wwise};
use crate::audio::Sound;
use crate::cast::{Cast, readable};
use crate::gamedata::Dataset;
use crate::library::{Asset, Kind, LoadedModel, Source};
use crate::scene::*;
use crate::{sorting, text, topview};
use crate::world::{Collision, World};
use crate::once::once;
use anyhow::{Context, Result};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

/// Animations of the player by name prefix, in portions that stay manageable.
const PLAYER_MOTIONS: [(&str, &str); 4] =
    [("Zu Fuß", "p0_00_"), ("Auf Koraidon", "p0_01_"), ("Auf Miraidon", "p0_02_"), ("Zwischensequenzen", "d")];

/// Default looks in school uniform.
const PLAYER_LOOKS: [(&str, [&str; 7]); 2] = [
    ("Zopf, lange Hose", [
        "p0_face0000_heroine/p0_face0000_00_face00",
        "p0_hrs0000_defaultf/p0_hrs0000_00_hrs00",
        "p1_drs0000_uniform/p1_drs0000_00_drs00",
        "p0_lgw0002_crew/p0_lgw0002_00_lgw00",
        "p0_ftw0000_schoolsneaker/p0_ftw0000_00_ftw00",
        "p0_glv0000_hand/p0_glv0000_00_glv00",
        "p0_bag0000_schoolbackpack/p0_bag0000_00_bag00",
    ]),
    ("Kurzhaar, kurze Hose", [
        "p0_face0000_heroine/p0_face0000_00_face00",
        "p0_hrs0001_defaultm/p0_hrs0001_00_hrs00",
        "p2_drs0000_uniform/p2_drs0000_00_drs02",
        "p0_lgw0002_crew/p0_lgw0002_00_lgw00",
        "p0_ftw0000_schoolsneaker/p0_ftw0000_00_ftw00",
        "p0_glv0000_hand/p0_glv0000_00_glv00",
        "p0_bag0000_schoolbackpack/p0_bag0000_00_bag00",
    ]),
];

/// The file of the school shoes holds two pairs, black and brown, of which the
/// game shows one.
const PLAYER_SPARE: &str = "ftw00_shoes00_mesh_shape";

/// Movements that no file of the game mentions, found by trying names.
const PLAYER_UNLISTED: [&str; 17] = [
    "p0_00_00010_def01_idle01",
    "p0_00_00011_def01_idle02",
    "p0_00_00500_damage01",
    "p0_00_00525_quake01",
    "p0_00_01017_battleidle01",
    "p0_00_05106_campose06_all",
    "p0_00_07320_throw01",
    "p0_00_07330_ballreturn01",
    "p0_01_00525_quake01_start",
    "p0_01_00526_quake01_loop",
    "p0_01_00527_quake01_end",
    "p0_01_07342_byebye01_start_pm",
    "p0_01_07343_byebye01_loop_pm",
    "p0_01_07344_byebye01_end_pm",
    "p0_02_02030_walk01_loop",
    "p0_02_02031_walkup01_loop",
    "p0_02_02032_walkdown01_loop",
];

fn player_part(part: &str) -> String {
    format!("chara/model_pc/{part}.trmdl")
}

pub struct SwitchSource {
    title: String,
    fs: Arc<Trpfs>,
    /// Holds `exefs` and `romfs`
    game: PathBuf,
    data: OnceLock<Arc<Dataset>>,
    assets: Vec<Asset>,
    audio: wwise::Banks,
    /// Paths of pack namesakes below `chara/motion_*` and `chara/demo_*`, by
    /// directory.
    motions: HashMap<String, Vec<String>>,
    /// People put together from parts, by the path of their asset
    people: HashMap<String, Person>,
    /// Scenes of rooms by their name
    rooms: BTreeMap<String, Vec<String>>,
    /// Areas of Legends: Z-A
    areas: Vec<Area>,
}

/// Groups of maps seen from above and of rooms
const TOP_VIEWS: &str = "Karten · Draufsicht";
const ROOMS: &str = "Innenräume";
/// Width of a picture of a map in pixels, at most
const PICTURE: f32 = 2048.0;

impl SwitchSource {
    /// Accepts the game directory, its `romfs` or the `arc` directory itself.
    pub fn find_arc(dir: &Path) -> Option<PathBuf> {
        ["romfs/arc", "arc", ""].iter().map(|s| dir.join(s)).find(|p| p.join("data.trpfd").is_file())
    }

    pub fn open(dir: &Path) -> Result<Self> {
        let arc = Self::find_arc(dir).context(
            "Kein unterstütztes Switch-Spiel gefunden (romfs/arc/data.trpfd fehlt). \
             Unterstützt werden entpackte Spiele mit Trinity-Engine.",
        )?;
        let fs = Trpfs::open(&arc)?;
        let title = std::fs::read_to_string(dir.join("info.txt"))
            .ok()
            .and_then(|t| t.lines().find_map(|l| l.strip_prefix("Name:").map(|n| n.trim().to_owned())))
            .or_else(|| fs.is_legends().then(|| "Pokémon-Legenden: Z-A".to_owned()))
            .unwrap_or_else(|| dir.file_name().map_or("Switch-Spiel".into(), |n| n.to_string_lossy().into_owned()));
        let romfs = arc.parent().unwrap_or(&arc);
        let audio = wwise::Banks::open(&romfs.join("audio/wwise/bin/Switch"));

        let solved = fs.solve_paths();
        let mut models: HashSet<String> = HashSet::new();
        let mut textures: Vec<String> = Vec::new();
        let mut motions: HashMap<String, Vec<String>> = HashMap::new();
        for (_, p) in &solved {
            if p.ends_with(".bntx") {
                textures.push(p.clone());
            }
            if p.starts_with("chara/motion_") || p.starts_with("chara/demo_") {
                motions.entry(dir_of(p).to_owned()).or_default().push(p.clone());
            }
            // Packs may be named after a skeleton or motion of the model, so
            // probe every "_"-separated prefix of the file name.
            let dir = dir_of(p);
            let stem = p[dir.len()..].rsplit_once('.').map_or("", |s| s.0);
            let ends = stem.match_indices('_').map(|(i, _)| i).chain([stem.len()]);
            models.extend(ends.map(|e| format!("{dir}{}.trmdl", &stem[..e])).filter(|m| fs.contains(m)));
        }
        if fs.is_legends() {
            models.extend(lumiose::hidden_models(&fs, &solved));
        }
        let names = species_names(&fs);
        if let Ok(d) = fs.read("pokemon/catalog/catalog/poke_resource_table.trpmcatalog") {
            for e in flat::root(&d)?.vec(1).tables() {
                models.extend(e.str(1).map(|p| format!("pokemon/data/{p}")).filter(|p| fs.contains(p)));
            }
        }

        let mut everyone = Vec::new();
        if fs.is_legends() {
            everyone = lumiose::everyone(&fs);
            let whole = lumiose::whole_models(&fs, &everyone);
            models.retain(|m| !whole.contains(m));
            if let Ok(player) = lumiose::player(&fs) {
                everyone.push(("Spielfigur".into(), player));
            }
            let used: Vec<String> = models.par_iter().flat_map_iter(|m| lumiose::textures_of(&fs, m)).collect();
            textures.extend(used.into_iter().filter(|t| fs.contains(t)));
            let menus = solved.par_iter().map(|(_, p)| p).filter(|p| p.ends_with(".arc") && !sarc::is_foreign(p));
            textures.par_extend(menus.filter(|p| fs.read_alone(p).is_ok_and(|d| sarc::has_pictures(&d))).cloned());
            // Pictures of text exist once per language.
            textures.retain(|t| !t.contains("/tga_") || t.contains("/tga_ger/"));
            textures.sort();
            textures.dedup();
        }
        let (cast, classes) = trainers(&fs).unwrap_or_default();
        let mut assets: Vec<Asset> = Vec::new();
        // The shared body skeletons have a model file but no geometry.
        let empty = |m: &str| m.contains("c_base/model/") || fs.is_legends() && lumiose::is_empty(m);
        let mut models: Vec<String> = models.into_iter().filter(|m| !empty(m)).collect();
        models.sort();
        let mut textures = gallery::with_siblings(&fs, &textures);
        let names = Names::read(&fs, names);
        let items = names.items(&fs, &mut textures);
        for (kind, list) in [(Kind::Model, models), (Kind::Texture, textures)] {
            for path in list {
                let (group, mut name) =
                    if kind == Kind::Texture { names.describe(&path) } else { describe(&path, &names) };
                if kind == Kind::Model && fs.is_legends() {
                    name = lumiose::full_name(&path, name);
                }
                if let Some(label) = character(&path).and_then(|(id, class)| cast.label(id).or_else(|| classes.get(class).cloned())) {
                    name += &format!(" ({label})");
                }
                assets.push(Asset { kind, group, name, path });
            }
        }
        for (name, person) in &everyone {
            let group = if person.path.contains("_pc/") { "Spielfigur & Kleidung" } else { "Charaktere" };
            assets.push(Asset { kind: Kind::Model, group: group.into(), name: name.clone(), path: person.path.clone() });
        }
        // Their files are not in the order of the Pokédex.
        assets.sort_by_cached_key(|a| if a.group.starts_with("Pokémon") { (a.kind, a.name.clone()) } else { (a.kind, String::new()) });
        assets.extend(items.into_iter().map(|(group, name, path)| Asset { kind: Kind::Texture, group, name, path }));
        if PLAYER_LOOKS.iter().all(|(_, parts)| parts.iter().all(|p| fs.contains(&player_part(p)))) {
            for (i, (name, _)) in PLAYER_MOTIONS.iter().enumerate() {
                let (group, name) = ("Spielfigur & Kleidung".into(), format!("Spielfigur · {name}"));
                assets.push(Asset { kind: Kind::Model, group, name, path: format!("player#{i}") });
            }
        }
        if fs.is_legends() {
            assets.extend(events::assets(&audio, lumiose::sound_words(&fs), &names));
        }
        for (i, e) in audio.entries.iter().enumerate().filter(|_| !fs.is_legends()) {
            assets.push(Asset {
                kind: Kind::Sound,
                group: e.bank_label(),
                name: format!("{}", e.id),
                path: format!("{}#{i}", e.file_name()),
            });
        }
        for (i, r) in world::REGIONS.iter().enumerate().filter(|(_, r)| r.exists(&fs)) {
            assets.push(Asset { kind: Kind::World, group: "Overworld".into(), name: r.name.into(), path: format!("region#{i}") });
        }
        let rooms = if fs.is_legends() { BTreeMap::new() } else { world::rooms(&fs) };
        for (i, r) in world::REGIONS.iter().enumerate().filter(|(_, r)| r.exists(&fs)) {
            assets.push(Asset { kind: Kind::Texture, group: TOP_VIEWS.into(), name: r.name.into(), path: format!("map/{}", data::places::WORLDS[i].0) });
        }
        let places = if rooms.is_empty() { HashMap::new() } else { data::room_names(&fs) };
        for room in rooms.keys() {
            let name = places.get(room).map_or_else(|| room.clone(), |n| format!("{n} · {room}"));
            assets.push(Asset { kind: Kind::World, group: ROOMS.into(), name: name.clone(), path: format!("room/{room}") });
            assets.push(Asset { kind: Kind::Texture, group: TOP_VIEWS.into(), name, path: format!("map/{room}") });
        }
        let areas = if fs.is_legends() { areas::list(&fs) } else { Vec::new() };
        let places = areas::names(&fs, &areas);
        for a in &areas {
            let name = places.get(&a.name).map_or_else(|| a.name.clone(), |n| if a.name == areas::CITY { n.clone() } else { format!("{n} · {}", a.name) });
            let group = if a.is_room { ROOMS } else if a.name == areas::CITY { "Overworld" } else { "Gebiete" };
            assets.push(Asset { kind: Kind::World, group: group.into(), name: name.clone(), path: format!("area/{}", a.name) });
            assets.push(Asset { kind: Kind::Texture, group: TOP_VIEWS.into(), name, path: format!("map/{}", a.name) });
        }
        let people = everyone.into_iter().map(|(_, p)| (p.path.clone(), p)).collect();
        let game = romfs.parent().unwrap_or(romfs).to_owned();
        Ok(Self { title, fs: Arc::new(fs), game, data: OnceLock::new(), assets, audio, motions, people, rooms, areas })
    }

    fn area(&self, name: &str) -> Result<&Area> {
        self.areas.iter().find(|a| a.name == name).context("no such area")
    }

    /// A map from above, as large as its record says
    fn picture(&self, map: &str) -> Result<Texture> {
        let data = self.data().context("no data")?;
        let bounds = &data.get(&format!("map/{map}")).context("no such map")?.value["bounds"];
        let side = |end: &str, k: usize| bounds[end][k].as_f64().map(|v| v as f32).context("size of the map");
        let (corner, end) = ([side("min", 0)?, side("min", 2)?], [side("max", 0)?, side("max", 2)?]);
        let size = [end[0] - corner[0], end[1] - corner[1]].map(|v| v.max(1.0));
        let scale = (PICTURE / size[0].max(size[1])).min(64.0);
        let view = topview::View { corner, size, scale, open: true };
        let mut picture = match data::places::WORLDS.iter().position(|w| w.0 == map) {
            Some(i) => topview::terrain(&world::REGIONS[i].ground(&self.fs)?, view, 0.5),
            None if !self.areas.is_empty() => topview::draw(&self.area(map)?.load(&self.fs)?, view),
            None => topview::draw(&world::load_room(&self.fs, self.rooms.get(map).context("no such room")?)?, view),
        };
        picture.name = map.to_owned();
        Ok(picture)
    }

    /// The complete player with the animations of one of `PLAYER_MOTIONS`.
    fn load_player(&self, motions: usize, look: usize) -> Result<LoadedModel> {
        let (_, prefix) = PLAYER_MOTIONS.get(motions).context("motions")?;
        let (_, parts) = PLAYER_LOOKS.get(look).unwrap_or(&PLAYER_LOOKS[0]);
        let loaded: Result<Vec<Model>> = parts.par_iter().map(|p| model::load(&*self.fs, &player_part(p), None)).collect();
        let mut model = model::join_parts("Spielfigur", loaded?);
        model.meshes.retain(|m| m.name != PLAYER_SPARE);

        // Body, face, hair and bag have a file each for the same movement.
        // Only the state machine of the body names them all.
        let area = if prefix.starts_with('d') { "chara/demo_pc" } else { "chara/motion_pc" };
        let dirs: Vec<String> = std::iter::once("base")
            .chain(parts.iter().map(|p| p.split('/').next().unwrap_or_default()))
            .map(|d| format!("{area}/{d}/"))
            .collect();
        let packs: BTreeSet<u32> =
            dirs.iter().filter_map(|d| self.motions.get(d)).flatten().filter_map(|p| self.fs.pack_of(p)).collect();
        let mut names: BTreeSet<String> = PLAYER_UNLISTED.iter().map(|n| (*n).to_owned()).collect();
        for &pack in &packs {
            for data in self.fs.unpack(pack)?.values() {
                let files = strings(data).filter_map(|s| s.rsplit_once('.')).filter(|s| matches!(s.1, "tranm" | "tracm"));
                let stems = files.map(|(stem, _)| &stem[dir_of(stem).len()..]);
                names.extend(stems.map(str::to_owned));
            }
        }
        // Files whose name stays unknown go by their hash.
        let mut nameless: Vec<NamedClip> = Vec::new();
        if motions == 0 || prefix.starts_with('d') {
            let known: HashSet<u64> = names.iter().map(|n| self.fs.hash_of(&format!("{}{n}.tranm", dirs[0]))).collect();
            let body: BTreeSet<u32> = self.motions.get(&dirs[0]).into_iter().flatten().filter_map(|p| self.fs.pack_of(p)).collect();
            for pack in body {
                for (hash, data) in self.fs.unpack(pack)?.iter().filter(|(h, _)| !known.contains(h)) {
                    let Ok(clip) = TrinityClip::load(Some(&data[..]), None) else { continue };
                    if clip.matches(&model) > 5 {
                        nameless.push(NamedClip { name: format!("unbenannt_{hash:016x}"), kind: "Skelett", clip: Arc::new(clip) });
                    }
                }
            }
            nameless.sort_by(|a, b| a.name.cmp(&b.name));
        }
        names.retain(|n| n.starts_with(prefix));
        let mut clips: Vec<NamedClip> = names
            .par_iter()
            .filter_map(|name| {
                let mut whole: Option<TrinityClip> = None;
                for dir in &dirs {
                    let get = |ext: &str| self.fs.read(&format!("{dir}{name}.{ext}")).ok();
                    let (bones, mats) = (get("tranm"), get("tracm"));
                    let Ok(clip) = TrinityClip::load(bones.as_ref().map(|d| &d[..]), mats.as_ref().map(|d| &d[..])) else { continue };
                    match &mut whole {
                        Some(w) => w.extend(clip),
                        None => whole = Some(clip),
                    }
                }
                let clip = whole.filter(|c| c.matches(&model) > 0)?;
                let name = name.strip_prefix("p0_").unwrap_or(name);
                let name = if clip.is_additive() { format!("additiv_{name}") } else { name.to_owned() };
                Some(NamedClip { name, kind: "Skelett", clip: Arc::new(clip) })
            })
            .collect();
        clips.append(&mut nameless);
        let variants = PLAYER_LOOKS.iter().map(|(n, _)| (*n).to_owned()).collect();
        Ok(LoadedModel { model, clips, variants })
    }

    /// Names of the animations in the pack of an animation table.
    fn motions_with(&self, table: &str) -> Vec<String> {
        let dir = dir_of(table);
        let Some(files) = self.fs.pack_of(table).and_then(|p| self.fs.unpack(p).ok()) else { return Vec::new() };
        let mut found = BTreeSet::new();
        for s in files.values().filter(|d| !d.starts_with(b"BNTX")).flat_map(|d| strings(d)) {
            let Some((stem, "tranm" | "tracm")) = s.rsplit_once('.') else { continue };
            if !found.contains(stem) && ["tranm", "tracm"].iter().any(|e| self.fs.contains(&format!("{dir}{stem}.{e}"))) {
                found.insert(stem.to_owned());
            }
        }
        found.into_iter().collect()
    }

    /// Animation files that belong to a model.
    fn clip_paths(&self, path: &str) -> BTreeMap<String, String> {
        let dir = dir_of(path).to_owned();
        let mut packs: Vec<(u32, String)> = self.fs.pack_of(path).map(|p| (p, dir.clone())).into_iter().collect();
        if let Some(rest) = dir.strip_prefix("chara/model_") {
            let motion = format!("chara/motion_{rest}");
            for p in self.motions.get(&motion).into_iter().flatten() {
                packs.extend(self.fs.pack_of(p).map(|k| (k, motion.clone())));
            }
        }
        packs.sort();
        packs.dedup();
        let mut found = BTreeMap::new();
        for (pack, dir) in packs {
            let Ok(files) = self.fs.unpack(pack) else { continue };
            for data in files.values().filter(|d| !d.starts_with(b"BNTX")) {
                for s in strings(data) {
                    let Some((stem, "tranm" | "tracm")) = s.rsplit_once('.') else { continue };
                    let base = join(&dir, stem);
                    let known = |ext| self.fs.contains(&format!("{base}.{ext}"));
                    if !found.contains_key(&base) && (known("tranm") || known("tracm")) {
                        found.insert(base.clone(), base[base.rfind('/').map_or(0, |i| i + 1)..].to_owned());
                    }
                }
            }
        }
        found
    }
}

/// Printable strings that look like file names.
fn strings(d: &[u8]) -> impl Iterator<Item = &str> {
    d.split(|b| !(b'!'..=b'~').contains(b))
        .filter(|s| s.len() > 6 && s.contains(&b'.'))
        .filter_map(|s| std::str::from_utf8(s).ok())
}

fn species_names(fs: &Trpfs) -> Vec<String> {
    ["German", "English"]
        .iter()
        .find_map(|l| text::lines(&fs.read(&format!("message/dat/{l}/common/monsname.dat")).ok()?).ok())
        .unwrap_or_default()
}

/// Character id and variant: "chara/model_tr/tr0340_artist/…" -> `tr0340`, `artist`
fn character(path: &str) -> Option<(&str, &str)> {
    path.strip_suffix(".trmdl")?.split('/').find_map(|p| {
        let id = p.get(..6).filter(|p| p.starts_with("tr") && p[2..].bytes().all(|b| b.is_ascii_digit()))?;
        Some((id, p[6..].trim_start_matches('_')))
    })
}

/// Texts of the file `name` by label.
pub(super) fn messages(fs: &Trpfs, name: &str) -> Result<HashMap<String, String>> {
    let path = |l: &str, ext: &str| format!("message/dat/{l}/common/{name}.{ext}");
    let language = ["German", "English"].into_iter().find(|l| fs.contains(&path(l, "dat"))).context("no such texts")?;
    let (labels, lines) = (fs.read(&path(language, "tbl"))?, fs.read(&path(language, "dat"))?);
    Ok(text::labels(&labels)?.into_iter().zip(text::lines(&lines)?).collect())
}

/// Trainers by character id, and class names by their internal name.
fn trainers(fs: &Trpfs) -> Result<(Cast, HashMap<String, String>)> {
    let (people, class_names) = (messages(fs, "trname")?, messages(fs, "trtype")?);
    let (mut models, mut classes) = (HashMap::new(), HashMap::new());
    let data = fs.read("world/data/trainer/trtype/trtype_array.bin")?;
    for t in flat::root(&data)?.vec(0).tables() {
        let Some(id) = t.str(0) else { continue };
        let class = t.str(1).and_then(|l| class_names.get(l)).filter(|c| readable(c)).cloned().unwrap_or_default();
        // One of the strings names the scene, like "ee340_ee402_tr0170_00".
        let model = (4..11).filter_map(|i| t.str(i)).find_map(|s| {
            s.split('_').find(|p| p.len() == 6 && p.starts_with("tr") && p[2..].bytes().all(|b| b.is_ascii_digit()))
        });
        if !class.is_empty() {
            classes.insert(id.to_owned(), class.clone());
        }
        models.insert(id.to_owned(), (model.map(str::to_owned), class));
    }
    let mut cast = Cast::default();
    let data = fs.read("world/data/trainer/trdata/trdata_array.bin")?;
    for t in flat::root(&data)?.vec(0).tables() {
        let (Some(name), Some(kind)) = (t.str(1).and_then(|l| people.get(l)), t.str(2)) else { continue };
        if let Some((Some(model), class)) = models.get(kind) {
            cast.add(model, name, class);
        }
    }
    Ok((cast, classes))
}

/// Group and display name for the path of a model.
fn describe(path: &str, names: &Names) -> (String, String) {
    let dir = dir_of(path);
    let stem = path[dir.len()..].rsplit_once('.').map_or(path, |s| s.0);
    if let Some(name) = names.pokemon(stem) {
        return ("Pokémon".into(), name);
    }
    let starts = |list: &[&str]| list.iter().any(|p| stem.starts_with(p));
    let parts: Vec<&str> = path.split('/').collect();
    let group = match parts[..] {
        _ if starts(&["test_"]) || parts.contains(&"test") => "Testmodelle",
        ["pokemon", ..] => "Pokémon",
        ["chara", "model_pc" | "model_pc_base", ..] => "Spielfigur & Kleidung",
        ["chara", "model_ob", ..] => "Gegenstände",
        ["chara", "model_cc_vr" | "model_cc_ir", ..] => "Charaktere · Einzelteile",
        ["chara", ..] => "Charaktere",
        ["field", "model", ..] => lumiose::place(path),
        ["effect", "battle_ew", ..] => {
            let label = sorting::move_label(&names.moves, stem);
            return ("Attacken".into(), label.unwrap_or_else(|| stem.to_owned()));
        }
        ["effect", "battle_ej", ..] => "Tera-Raids",
        ["effect", ..] => "Kampf-Effekte",
        ["demo", "appli", ..] | ["system_resource", ..] => "Menü-Szenen",
        ["demo", ..] => "Zwischensequenzen",
        ["field_graphic", "common_model", ..] if starts(&["pi_"]) => "Picknick & Zutaten",
        ["field_graphic", "common_model", ..] if starts(&["a_sch"]) => "Akademie",
        ["field_graphic", "common_model", ..] => "Gebäude & Innenräume",
        ["field_graphic", "terrain_clod", ..] => "Gelände",
        ["field_graphic", ..] if starts(&["plants_"]) => "Umgebung · Pflanzen",
        ["field_graphic", ..] if starts(&["ground_"]) => "Umgebung · Felsen & Höhlen",
        ["field_graphic", ..] if starts(&["objects_"]) => "Umgebung · Bauwerke & Objekte",
        ["field_graphic", ..] => "Umgebung · Weitere",
        _ => "Weitere Modelle",
    };
    (group.into(), stem.to_owned())
}

impl Source for SwitchSource {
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
        if let Some(motions) = path.strip_prefix("player#") {
            return self.load_player(motions.parse()?, variant);
        }
        if let Some(person) = self.people.get(path) {
            return people::load(&*self.fs, person, variant, &|table| self.motions_with(table), "");
        }
        if let Some(garment) = self.fs.is_legends().then(|| lumiose::garment(&self.fs, path)).flatten() {
            return people::load(&*self.fs, &garment, variant, &|_| Vec::new(), "");
        }
        let stem = path.trim_end_matches(".trmdl");
        let rare = format!("{stem}_rare.trmtr");
        let shiny = self.fs.contains(&rare);
        let model = model::load(&*self.fs, path, (shiny && variant == 1).then_some(rare.as_str()))?;
        let paths: Vec<(String, String)> = self.clip_paths(path).into_iter().collect();
        let prefix = format!("{}_", &stem[dir_of(stem).len()..]);
        let clips = paths
            .par_iter()
            .filter_map(|(base, name)| {
                let get = |ext: &str| self.fs.read(&format!("{base}.{ext}")).ok();
                let (bones, mats) = (get("tranm"), get("tracm"));
                let clip = TrinityClip::load(bones.as_ref().map(|d| &d[..]), mats.as_ref().map(|d| &d[..])).ok()?;
                (clip.matches(&model) > 0).then(|| NamedClip {
                    name: name.strip_prefix(&prefix).unwrap_or(name).to_owned(),
                    kind: if bones.is_some() { "Skelett" } else { "Material" },
                    clip: Arc::new(clip),
                })
            })
            .collect();
        let variants = if shiny { vec!["Normal".into(), "Schillernd".into()] } else { Vec::new() };
        Ok(LoadedModel { model, clips, variants })
    }

    fn load_textures(&self, asset: usize) -> Result<Vec<Texture>> {
        let path = &self.assets.get(asset).context("asset")?.path;
        if let Some(map) = path.strip_prefix("map/") {
            return Ok(vec![self.picture(map)?]);
        }
        let data = self.fs.read(path)?;
        if path.ends_with(".arc") { sarc::pictures(&data) } else { bntx::load_visible(&data) }
    }

    fn has_data(&self) -> bool {
        data::known(&self.fs)
    }

    fn data(&self) -> Option<Arc<Dataset>> {
        let read = || Arc::new(data::read(&self.fs, &self.game, &self.assets));
        self.has_data().then(|| once(&self.data, read).clone())
    }

    fn load_world(&self, asset: usize, _variant: usize) -> Result<World> {
        let a = self.assets.get(asset).context("asset")?;
        if let Some(room) = a.path.strip_prefix("room/") {
            let mut world = world::load_room(&self.fs, self.rooms.get(room).context("no such room")?)?;
            (world.name, world.map) = (a.name.clone(), Some(format!("map/{room}")));
            return Ok(world);
        }
        if let Some(area) = a.path.strip_prefix("area/") {
            let mut world = self.area(area)?.load(&self.fs)?;
            (world.name, world.map) = (a.name.clone(), Some(format!("map/{area}")));
            return Ok(world);
        }
        let region = a.path.strip_prefix("region#").and_then(|i| world::REGIONS.get(i.parse::<usize>().ok()?));
        let mut world = region.context("not a map")?.load(&self.fs)?;
        world.name = a.name.clone();
        let number = a.path.trim_start_matches("region#").parse::<usize>().unwrap_or(0);
        world.map = data::places::WORLDS.get(number).map(|w| format!("map/{}", w.0));
        Ok(world)
    }

    fn load_collision(&self, asset: usize) -> Result<Collision> {
        let path = &self.assets.get(asset).context("asset")?.path;
        if let Some(room) = path.strip_prefix("room/") {
            return Ok(world::collision(&self.fs, self.rooms.get(room).context("no such room")?));
        }
        if let Some(area) = path.strip_prefix("area/") {
            return Ok(world::collision(&self.fs, &self.area(area)?.scenes(&self.fs)));
        }
        let region = path.strip_prefix("region#").and_then(|i| world::REGIONS.get(i.parse::<usize>().ok()?)).context("not a map")?;
        Ok(world::collision(&self.fs, &region.scenes(&self.fs)?))
    }

    fn load_sound(&self, asset: usize) -> Result<Sound> {
        let path = &self.assets.get(asset).context("asset")?.path;
        let index = path.rsplit_once('#').context("sound path")?.1.parse()?;
        self.audio.load(index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_are_sorted_by_folder() {
        let names = Names { species: vec!["Ei".into(), "Bisasam".into()], moves: vec!["-".into(), "Pfund".into()], ..Names::default() };
        let of = |p: &str| { let (g, n) = describe(p, &names); format!("{g}: {n}") };
        assert_eq!(of("pokemon/data/pm0001/pm0001_00_00/pm0001_00_00.trmdl"), "Pokémon: 0001 Bisasam");
        assert_eq!(of("effect/battle_ew/ew0001/ew0001_hand/ew0001_hand.trmdl"), "Attacken: 0001 Pfund · ew0001_hand");
        assert_eq!(of("effect/battle_cmn/test/test_cursor/test_cursor_1.trmdl"), "Testmodelle: test_cursor_1");
        assert_eq!(of("field_graphic/common_model/pi_cup01/pi_cup01.trmdl"), "Picknick & Zutaten: pi_cup01");
        assert_eq!(of("field_graphic/terrain_model/plants_me_x/plants_me_x.trmdl"), "Umgebung · Pflanzen: plants_me_x");
        assert_eq!(of("neu/x/x.trmdl"), "Weitere Modelle: x");
    }
}
