//! Asset catalog of an NDS ROM.

use super::nitro::{self, TexSet};
use super::rom::{Rom, decompress, embedded, narc};
use super::buildings::Buildings;
use super::{data, roles};
use super::gallery::{Colors, Guide};
use super::{anim, g2d::{self, Layout}, gen4, sdat::Sdat, world::{self, Atlas}, world4};
use crate::audio::Sound;
use crate::gamedata::Dataset;
use crate::library::{Asset, Kind, LoadedModel, Source};
use crate::scene::{NamedClip, Texture};
use crate::sorting;
use crate::topview;
use crate::world::World;
use crate::once::once;
use anyhow::{Context, Result, bail};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, OnceLock};

/// Where an asset's data lives.
#[derive(Clone, Debug)]
enum Loc {
    /// ROM file, archive member, embedded file, model index
    Model(usize, usize, usize, usize),
    Textures(usize, usize, usize),
    /// Tile graphics; the colors are guessed unless they are known
    Image { file: usize, member: usize, look: Option<(Colors, Layout)> },
    Sequence(usize, usize),
    Wave(usize, usize, usize),
    Stream(usize, usize),
    /// Map matrix
    World(usize),
    /// Map seen from above, by its number in the game data
    TopView(usize),
}

pub struct NdsSource {
    rom: Rom,
    assets: Vec<Asset>,
    locs: Vec<Loc>,
    sounds: Vec<Sdat>,
    /// Texture name -> texture sets containing it.
    texture_index: HashMap<String, Vec<(usize, usize, usize)>>,
    atlas: Option<Atlas>,
    /// The same for the fourth generation
    atlas4: Option<world4::Atlas>,
    /// Which map is where, for the pictures of the maps
    plan: Option<data::Plan>,
    /// Values, maps, texts and scripts, read when first needed
    data: OnceLock<Arc<Dataset>>,
}

/// What a scan of one archive found.
#[derive(Default)]
struct Found {
    assets: Vec<(Asset, Loc)>,
    textures: Vec<(String, (usize, usize, usize))>,
    sounds: Vec<Vec<u8>>,
}

/// Archives of Pokémon Black/White with models. Some models exist in several;
/// the first of these lists them.
const BW_MODELS: [(&str, &str); 48] = [
    ("a/0/0/8", "Karten"),
    ("a/0/1/1", "Kampf"),
    ("a/0/4/9", "Overworld-Sprites"),
    ("a/2/2/9", "Gebäude (außen)"),
    ("a/2/3/0", "Gebäude (innen)"),
    ("a/1/1/5", "Zwischensequenzen"),
    ("a/1/6/0", "Zwischensequenzen"),
    ("a/1/5/0", "Zwischensequenzen"),
    ("a/2/0/5", "Zwischensequenzen"),
    ("a/0/4/0", "Menü-Szenen"),
    ("a/0/4/7", "Musical"),
    ("a/0/7/4", "Feld-Effekte"),
    ("a/0/7/5", "Feld-Effekte"),
    ("a/0/8/9", "Menü-Szenen"),
    ("a/0/9/4", "Tausch & Entwicklung"),
    ("a/1/0/2", "Tausch & Entwicklung"),
    ("a/1/0/3", "Tausch & Entwicklung"),
    ("a/1/0/4", "Tausch & Entwicklung"),
    ("a/1/0/7", "Arenen & Pokémon Liga"),
    ("a/1/1/0", "Arenen & Pokémon Liga"),
    ("a/1/2/1", "Arenen & Pokémon Liga"),
    ("a/1/2/2", "Arenen & Pokémon Liga"),
    ("a/1/2/7", "Schiffe & Fahrzeuge"),
    ("a/1/2/9", "Kampfübergänge"),
    ("a/1/3/0", "Bewegte Kartenobjekte"),
    ("a/1/3/5", "Arenen & Pokémon Liga"),
    ("a/1/3/8", "Bewegte Kartenobjekte"),
    ("a/1/4/8", "Schiffe & Fahrzeuge"),
    ("a/1/5/3", "Arenen & Pokémon Liga"),
    ("a/1/5/7", "Arenen & Pokémon Liga"),
    ("a/1/6/2", "Arenen & Pokémon Liga"),
    ("a/1/7/0", "Titelbild & Abspann"),
    ("a/1/8/1", "Kampfübergänge"),
    ("a/1/8/2", "Tausch & Entwicklung"),
    ("a/1/8/3", "Minispiele"),
    ("a/1/8/9", "Tausch & Entwicklung"),
    ("a/1/9/0", "Bewegte Kartenobjekte"),
    ("a/1/9/7", "Menü-Szenen"),
    ("a/2/0/4", "Feld-Effekte"),
    ("a/2/0/7", "Bewegte Kartenobjekte"),
    ("a/2/1/0", "Bewegte Kartenobjekte"),
    ("a/2/1/7", "Schiffe & Fahrzeuge"),
    ("a/2/1/8", "Feld-Effekte"),
    ("a/2/1/9", "Feld-Effekte"),
    ("a/2/2/0", "Titelbild & Abspann"),
    ("a/2/2/2", "Schiffe & Fahrzeuge"),
    ("a/2/2/8", "Bewegte Kartenobjekte"),
    ("titledemo.narc", "Titelbild & Abspann"),
];

/// Category of a model; empty for archives without a known purpose.
fn model_group(path: &str, name: &str) -> &'static str {
    match name {
        // The trains between the effects of the field
        _ if path == "a/0/7/5" && name.starts_with("b_train") => "Schiffe & Fahrzeuge",
        _ if path == "a/1/6/0" && (name.starts_with("title_") || name.starts_with("ending_")) => "Titelbild & Abspann",
        _ => BW_MODELS.iter().find(|m| m.0 == path).map_or("", |m| m.1),
    }
}

/// Building packs and the texture packs with the same numbering.
const BW_BUILDINGS: [(&str, &str); 2] = [("a/2/2/9", "a/1/7/6"), ("a/2/3/0", "a/1/7/7")];
const BW_MAPS: &str = "a/0/0/8";

/// Category of the maps seen from above
const TOP_VIEWS: &str = "Karten (Draufsicht)";

impl NdsSource {
    pub fn open(path: &Path) -> Result<Self> {
        let rom = Rom::open(path)?;
        let gallery = Guide::read(&rom);
        let fifth = matches!(gallery, Some(Guide::Fifth(_)));
        let mut found: Vec<Found> =
            (0..rom.files.len()).into_par_iter().map(|i| scan(&rom, i, gallery.as_ref())).collect();

        let (species, moves) = gallery.map(Guide::names).unwrap_or_default();
        let (mut assets, mut locs) = (Vec::new(), Vec::new());
        let mut texture_index: HashMap<String, Vec<_>> = HashMap::new();
        let mut sounds = Vec::new();
        let mut heard = HashSet::new();
        for (i, f) in found.iter_mut().enumerate() {
            for (a, l) in f.assets.drain(..) {
                assets.push(a);
                locs.push(l);
            }
            for (name, at) in f.textures.drain(..) {
                texture_index.entry(name).or_default().push(at);
            }
            for d in f.sounds.drain(..) {
                let Ok(s) = Sdat::parse(&d) else { continue };
                let list = list_sounds(&s, sounds.len(), &rom.files[i].path, (&species, &moves), fifth);
                // Later games carry the sounds of the first one along.
                let new: Vec<_> = list.into_iter().filter(|(key, _, _)| !heard.contains(key)).collect();
                for (_, a, l) in &new {
                    assets.push(a.clone());
                    locs.push(l.clone());
                }
                heard.extend(new.into_iter().map(|n| n.0));
                sounds.push(s);
            }
        }
        let atlas = if fifth { Atlas::read(&rom).ok() } else { None };
        for e in atlas.iter().flat_map(Atlas::entries) {
            let path = format!("a/0/0/9#{}", e.matrix);
            assets.push(Asset { kind: Kind::World, group: e.group.into(), name: e.name, path });
            locs.push(Loc::World(e.matrix));
        }
        // The path names the archive with the grids and the number in it.
        let atlas4 = if fifth || !data::known(&rom) { None } else { world4::Atlas::read(&rom) };
        let grids = ["fielddata/mapmatrix/map_matrix.narc", "a/0/4/1"].iter().find_map(|p| rom.files.iter().find(|f| f.path == *p));
        for e in atlas4.iter().flat_map(world4::Atlas::entries) {
            let path = format!("{}#{}", grids.map_or("map_matrix", |f| f.path.as_str()), e.matrix);
            assets.push(Asset { kind: Kind::World, group: e.group.into(), name: e.name, path });
            locs.push(Loc::World(e.matrix));
        }
        let plan = if fifth { data::Plan::read(&rom) } else { None };
        for (z, name) in plan.as_ref().or(atlas4.as_ref().map(world4::Atlas::plan)).iter().flat_map(|p| p.names.iter().enumerate().filter(|(z, _)| p.is_place(*z))) {
            assets.push(Asset { kind: Kind::Texture, group: TOP_VIEWS.into(), name: name.clone(), path: format!("map/{z}") });
            locs.push(Loc::TopView(z));
        }
        let mut source = Self { rom, assets, locs, sounds, texture_index, atlas, atlas4, plan, data: OnceLock::new() };
        source.keep_unique_models();
        source.name_buildings();
        Ok(source)
    }

    /// The game repeats common models in the pack of every area. Lists each
    /// one once, unless copies differ in their textures.
    fn keep_unique_models(&mut self) {
        type Key = (Vec<u8>, usize);
        let mut members: HashMap<(usize, usize), Vec<(usize, usize, usize)>> = HashMap::new();
        for (i, l) in self.locs.iter().enumerate() {
            if let &Loc::Model(file, member, emb, index) = l {
                members.entry((file, member)).or_default().push((i, emb, index));
            }
        }
        let read: Vec<(Key, usize)> = members
            .par_iter()
            .flat_map_iter(|(&(file, member), list)| {
                let models = self.with_embedded(file, member, |d| {
                    Ok(list.iter().filter_map(|&(i, e, m)| Some(((d.get(e)?.to_vec(), m), i))).collect::<Vec<_>>())
                });
                models.unwrap_or_default()
            })
            .collect();
        let mut copies: HashMap<Key, Vec<usize>> = HashMap::new();
        for (key, i) in read {
            copies.entry(key).or_default().push(i);
        }
        // Many models share a texture pack, which is slow to unpack.
        let packs: HashMap<(usize, usize), OnceLock<Option<TexSet>>> =
            members.into_keys().map(|at| (at, OnceLock::new())).collect();
        let look = |i: usize, d: &[u8], index: usize| -> Option<Vec<Texture>> {
            let &Loc::Model(file, member, ..) = &self.locs[i] else { return None };
            let set = match self.texture_pack(file) {
                Some(f) => packs[&(file, member)].get_or_init(|| self.texture_set(f, member, 0)).clone(),
                None => self.textures_for(file, member, d, index),
            };
            Some(nitro::load_model(d, index, set.as_ref()).ok()?.model.textures)
        };
        let drop: HashSet<usize> = copies
            .into_par_iter()
            .filter(|(_, list)| list.len() > 1)
            .flat_map_iter(|((d, index), mut list)| {
                let rank = |i: usize| {
                    let Loc::Model(file, ..) = self.locs[i] else { return BW_MODELS.len() };
                    BW_MODELS.iter().position(|m| m.0 == self.rom.files[file].role).unwrap_or(BW_MODELS.len())
                };
                list.sort_by_key(|&i| (rank(i), i));
                let own = TexSet::parse(&d).ok().flatten().is_some();
                let mut kept: Vec<Option<Vec<Texture>>> = Vec::new();
                list.retain(|&i| {
                    let look = if own { None } else { look(i, &d, index) };
                    let known = kept.contains(&look);
                    if !known {
                        kept.push(look);
                    }
                    known
                });
                list
            })
            .collect();
        let keep = |i: usize| !drop.contains(&i);
        let mut i = 0..;
        self.assets.retain(|_| keep(i.next().unwrap()));
        let mut i = 0..;
        self.locs.retain(|_| keep(i.next().unwrap()));
        number_namesakes(&mut self.assets);
    }

    /// Says in brackets what a building is: "c2_cafe_01 (Café Lagerhaus)".
    fn name_buildings(&mut self) {
        let names = self.atlas.as_ref().and_then(|a| Buildings::read(&self.rom, a)).unwrap_or_else(Buildings::kinds);
        for (a, l) in self.assets.iter_mut().zip(&self.locs) {
            let &Loc::Model(file, ..) = l else { continue };
            let role = &self.rom.files[file].role;
            if !(BW_BUILDINGS.iter().any(|(p, _)| p == role) || role.starts_with("fielddata/build_model/")) {
                continue;
            }
            // Namesakes have a number behind the internal name.
            if let Some(label) = a.name.split(" (").next().and_then(|n| names.label(n)) {
                a.name += &format!(" ({label})");
            }
        }
    }

    /// Archive with the textures of a building archive.
    fn texture_pack(&self, file: usize) -> Option<usize> {
        self.atlas.as_ref()?;
        let (_, textures) = BW_BUILDINGS.iter().find(|(p, _)| *p == self.rom.files[file].role)?;
        self.rom.find_role(textures)
    }

    /// A map matrix or some of its cells
    fn matrix(&self, matrix: usize, season: usize, only: Option<&[usize]>) -> Result<World> {
        match (&self.atlas, &self.atlas4) {
            (Some(a), _) => a.load(&self.rom, matrix, season, only),
            (_, Some(a)) => a.load(&self.rom, matrix, only),
            _ => bail!("not a map"),
        }
    }

    /// A map from above with sixteen pixels for each field
    fn top_view(&self, zone: usize) -> Result<Texture> {
        let plan = self.plan.as_ref().or(self.atlas4.as_ref().map(world4::Atlas::plan)).context("maps")?;
        let (cells, [x, y, w, h]) = plan.cells(zone);
        let matrix = plan.zones.get(zone).context("map")?.matrix;
        let world = self.matrix(matrix, 0, Some(&cells))?;
        let size = |n: usize| n as f32 * world::PIECE;
        Ok(topview::draw(&world, topview::View { corner: [size(x), size(y)], size: [size(w), size(h)], scale: 1.0, open: false }))
    }

    /// What the records of the game data refer to
    fn data_assets(&self) -> data::Assets {
        let mut out = data::Assets::default();
        self.assets.iter().for_each(|a| out.add(&a.group, &a.name, &a.path));
        // The game counts its songs through the first of its sound archives.
        let own = |s: usize| self.sounds.get(s).is_some_and(|x| x.sequences.iter().any(|q| q.number > 1000));
        for (a, l) in self.assets.iter().zip(&self.locs) {
            if let &Loc::Sequence(s, i) = l && own(s) && !a.path.starts_with("pbr/") {
                out.songs.entry(self.sounds[s].sequences[i].number).or_insert_with(|| a.path.clone());
            }
        }
        out
    }

    fn texture_set(&self, file: usize, member: usize, emb: usize) -> Option<TexSet> {
        self.with_embedded(file, member, |d| TexSet::parse(d.get(emb).context("texture set")?)).ok().flatten()
    }

    /// Textures for a model that does not contain its own.
    fn textures_for(&self, file: usize, member: usize, d: &[u8], index: usize) -> Option<TexSet> {
        if let Some(f) = self.texture_pack(file) {
            return self.texture_set(f, member, 0);
        }
        if let Some(atlas) = self.atlas.as_ref().filter(|_| self.rom.files[file].role == BW_MAPS)
            && let Some(set) = atlas.ground_textures(&self.rom, member, d)
        {
            return Some(set);
        }
        self.external_textures(&nitro::texture_refs(d, index).ok()?, file, member)
    }

    fn with_embedded<T>(&self, file: usize, member: usize, f: impl FnOnce(&[&[u8]]) -> Result<T>) -> Result<T> {
        let data = self.rom.data(file);
        let raw = if data.starts_with(b"NARC") { *narc(data)?.get(member).context("archive member")? } else { data };
        f(&embedded(&decompress(raw)))
    }

    /// The texture set covering most of the names a model needs, preferably
    /// close to the model.
    fn external_textures(&self, names: &[String], file: usize, member: usize) -> Option<TexSet> {
        let mut votes: HashMap<(usize, usize, usize), usize> = HashMap::new();
        for n in names {
            for at in self.texture_index.get(n).into_iter().flatten() {
                *votes.entry(*at).or_default() += 1;
            }
        }
        let distance = |f: usize, m: usize| if f == file { m.abs_diff(member) } else { usize::MAX };
        let (&(f, m, e), _) =
            votes.iter().max_by_key(|((f, m, e), n)| (**n, std::cmp::Reverse((distance(*f, *m), *f, *m, *e))))?;
        self.texture_set(f, m, e)
    }
}

/// Tells different models with the same name in a group apart.
fn number_namesakes(assets: &mut [Asset]) {
    let mut seen: HashMap<(String, String), usize> = HashMap::new();
    for a in assets.iter_mut().filter(|a| a.kind == Kind::Model) {
        let n = seen.entry((a.group.clone(), a.name.clone())).or_default();
        *n += 1;
        if *n > 1 {
            a.name = format!("{} ({n})", a.name);
        }
    }
}

fn scan(rom: &Rom, file: usize, gallery: Option<&Guide>) -> Found {
    let mut out = Found::default();
    let (path, role, data) = (&rom.files[file].path, &rom.files[file].role, rom.data(file));
    if data.starts_with(b"SDAT") {
        out.sounds.push(data.to_vec());
        return out;
    }
    let members = match narc(data) {
        Ok(m) => m,
        Err(_) => vec![data],
    };
    let magic = |m: &[u8], raw: &[u8]| raw.starts_with(m) || (matches!(raw.first(), Some(0x10 | 0x11)) && raw.get(5..9) == Some(m));
    // Some archives exist twice.
    let copy = gallery.is_some() && data.len() > 64 && (0..file).any(|i| rom.data(i) == data);
    for (k, raw) in members.iter().enumerate() {
        if raw.starts_with(b"SDAT") {
            out.sounds.push(raw.to_vec());
            continue;
        }
        if magic(b"RGCN", raw) {
            let (group, name, look) = match gallery {
                Some(g) => {
                    let e = g.entry(path, role, k);
                    (e.group, e.name, e.look)
                }
                None => (String::new(), format!("Grafik {} · {k:04}", path.trim_end_matches(".narc")), None),
            };
            if copy {
                continue;
            }
            let asset = Asset { kind: Kind::Texture, group, name, path: format!("{path}#{k}") };
            out.assets.push((asset, Loc::Image { file, member: k, look }));
            continue;
        }
        if raw.len() < 16 || (raw.starts_with(b"R") && raw.get(4..6) == Some(&[0xFF, 0xFE])) {
            continue;
        }
        let data = decompress(raw);
        for (e, d) in embedded(&data).into_iter().enumerate() {
            let at = format!("{path}#{k}.{e}");
            if let Ok(Some(set)) = TexSet::parse(d) {
                out.textures.extend(set.textures.iter().map(|t| (t.0.clone(), (file, k, e))));
                if d.starts_with(b"BTX0") {
                    let first = set.textures.first().map_or("", |t| t.0.as_str());
                    let (group, name) = match gallery {
                        Some(g) => g.set(role, k, first, set.textures.len()),
                        None => (String::new(), format!("{k:04} {first}")),
                    };
                    let asset = Asset { kind: Kind::Texture, group, name, path: at.clone() };
                    out.assets.push((asset, Loc::Textures(file, k, e)));
                }
            }
            if d.starts_with(b"BMD0") {
                for (m, name) in nitro::model_names(d).unwrap_or_default().into_iter().enumerate() {
                    let group = match gallery {
                        Some(Guide::Fifth(_)) => roles::new(role, false).map_or_else(|| model_group(role, &name), |n| n.0),
                        Some(Guide::Fourth(_)) => gen4::model_group(role).unwrap_or(""),
                        None => "",
                    };
                    let asset = Asset { kind: Kind::Model, group: group.into(), name, path: at.clone() };
                    out.assets.push((asset, Loc::Model(file, k, e, m)));
                }
            }
        }
    }
    sorting::settle(role, contents(&members), out.assets.iter_mut().map(|a| &mut a.0));
    out
}

/// What the structure of an archive says about its contents. The layouts are
/// those of the fifth generation.
fn contents(members: &[&[u8]]) -> Option<&'static str> {
    let is = |i: usize, magic: &[u8]| {
        members.get(i).is_some_and(|m| m.starts_with(magic) || (matches!(m.first(), Some(0x10 | 0x11)) && m.get(5..9) == Some(magic)))
    };
    let all = |list: &[&[u8]]| members.len() > 20 && members.iter().all(|m| list.iter().any(|l| m.starts_with(l)));
    // Graphics at some and colors at other places of the first groups of files
    let groups = |stride: usize, graphic: usize, colors: usize| {
        members.len() >= 40 * stride && (0..4).all(|g| is(g * stride + graphic, b"RGCN") && is(g * stride + colors, b"RLCN"))
    };
    match () {
        _ if all(&[b"WB", b"GC", b"NG", b"RD"]) => Some("Karten"),
        _ if all(&[b"AB"]) => Some("Gebäude & Objekte"),
        _ if groups(20, 0, 18) => Some("Pokémon-Sprites"),
        _ if groups(8, 0, 7) => Some("Trainer"),
        _ if members.len() > 400 && groups(2, 2, 3) => Some("Items"),
        _ if members.len() > 1000 && is(0, b"RLCN") && (7..40).step_by(2).all(|i| is(i, b"RGCN")) => Some("Pokémon-Icons"),
        _ if members.len() > 300 && (members.len() / 2..members.len()).all(|i| is(i, b"BTX0")) => Some("Overworld-Sprites"),
        _ => None,
    }
}

/// Everything in a sound archive, each with its internal name. `species` and
/// `moves` are the names of those in the language of the game.
fn list_sounds(
    s: &Sdat, index: usize, path: &str, (species, moves): (&[String], &[String]), prefixed: bool,
) -> Vec<(String, Asset, Loc)> {
    let mut out = Vec::new();
    let mut add = |key: String, group: &str, name: String, place: String, loc| {
        out.push((key, Asset { kind: Kind::Sound, group: group.into(), name, path: format!("{path}#{place}") }, loc));
    };
    for (i, q) in s.sequences.iter().enumerate() {
        let name = q.name.trim_start_matches("SEQ_").to_owned();
        let group = match name.split('_').next() {
            Some("BGM") => "Musik",
            Some("ME") => "Jingles",
            Some("SE") => sorting::effect(&name),
            Some(p) if p.starts_with("PV") => "Pokémon-Rufe (Sequenz)",
            // Only later games mark music by a prefix.
            _ if !prefixed => "Musik",
            _ => "Sequenzen",
        };
        let label = sorting::move_label(moves, &name).filter(|_| name.starts_with("SE_"));
        add(q.name.clone(), group, label.unwrap_or(name), format!("seq{i}"), Loc::Sequence(index, i));
    }
    for (i, q) in s.streams.iter().enumerate() {
        add(q.name.clone(), "Streams", q.name.clone(), format!("strm{i}"), Loc::Stream(index, i));
    }
    for (a, q) in s.wave_archives.iter().enumerate() {
        let count = s.wave_count(a);
        // Archives with a single wave named after a number are cries.
        let digits: String = q.name.chars().rev().take_while(char::is_ascii_digit).collect();
        let id: Option<usize> = digits.chars().rev().collect::<String>().parse().ok();
        let cry = q.name.contains("PV") && count == 1;
        for w in 0..count {
            let (key, place) = (format!("{}#{w}", q.name), format!("wave{a}.{w}"));
            if cry {
                let name = id.and_then(|i| species.get(i)).filter(|n| !n.is_empty() && id != Some(0));
                let label = name.map_or_else(|| q.name.clone(), |n| format!("{:03} {n}", id.unwrap_or(0)));
                add(key, "Pokémon-Rufe", label, place, Loc::Wave(index, a, w));
            } else {
                add(key, "Samples", format!("{} · {w:03}", q.name), place, Loc::Wave(index, a, w));
            }
        }
    }
    out
}

impl Source for NdsSource {
    /// Maps use 16 units per walkable tile, which becomes one meter.
    fn unit(&self) -> f32 {
        1.0 / 16.0
    }
    fn title(&self) -> String {
        format!("{} [{}]", self.rom.title, self.rom.code)
    }
    fn platform(&self) -> &'static str {
        "Nintendo DS"
    }
    fn assets(&self) -> &[Asset] {
        &self.assets
    }

    fn has_data(&self) -> bool {
        data::known(&self.rom)
    }
    fn data(&self) -> Option<Arc<Dataset>> {
        self.has_data().then(|| once(&self.data, || Arc::new(data::read(&self.rom, self.data_assets()))).clone())
    }

    fn load_model(&self, asset: usize, _variant: usize) -> Result<LoadedModel> {
        let Some(&Loc::Model(file, member, emb, index)) = self.locs.get(asset) else { bail!("not a model") };
        let mut set = None;
        let mut model = self.with_embedded(file, member, |files| {
            let d = files.get(emb).context("embedded model")?;
            set = TexSet::parse(d)?;
            if set.is_none() {
                set = self.textures_for(file, member, d, index);
            }
            Ok(nitro::load_model(d, index, set.as_ref())?.model)
        })?;

        // Prefer animations packed with the model over the whole archive.
        let mut clips: Vec<(usize, NamedClip)> = Vec::new();
        let mut textures = std::mem::take(&mut model.textures);
        let mut collect = |files: &[&[u8]], member: usize| {
            for d in files.iter().filter(|d| !d.starts_with(b"BMD0") && !d.starts_with(b"BTX0")) {
                let keep = textures.len();
                let found: Vec<_> = anim::load(d, set.as_ref(), &mut textures)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|c| c.clip.matches(&model) > 0)
                    .collect();
                if found.is_empty() {
                    textures.truncate(keep);
                }
                clips.extend(found.into_iter().map(|c| (member, c)));
            }
        };
        let building = self.texture_pack(file).is_some();
        let container = self.with_embedded(file, member, |files| {
            if building {
                // A pack also holds the animations of all other buildings.
                let d = files.get(emb).context("embedded model")?;
                let pack = world::buildings(narc(self.rom.data(file))?[member]);
                let own = pack.values().find(|b| b.model.as_ptr() == d.as_ptr());
                collect(&own.map_or_else(Vec::new, |b| embedded(b.extra)), member);
            } else {
                collect(files, member);
            }
            Ok(files.len())
        })?;
        if !building && container <= 1 && self.rom.data(file).starts_with(b"NARC") {
            let count = narc(self.rom.data(file))?.len();
            // Matching is by structure, so stay close to the model in large archives.
            for m in member.saturating_sub(150)..(member + 150).min(count) {
                if m != member {
                    self.with_embedded(file, m, |files| {
                        if files.len() == 1 {
                            collect(files, m);
                        }
                        Ok(())
                    })?;
                }
            }
        }
        model.textures = textures;
        let related = |n: &str| {
            let shared = n.bytes().zip(model.name.bytes()).take_while(|(a, b)| a == b).count();
            std::cmp::Reverse(shared)
        };
        clips.sort_by_key(|(m, c)| (related(&c.name), m.abs_diff(member)));
        clips.truncate(120);
        let clips = clips
            .into_iter()
            .map(|(m, c)| NamedClip { name: if m == member { c.name } else { format!("{} ({m:04})", c.name) }, ..c })
            .collect();
        Ok(LoadedModel { model, clips, variants: Vec::new() })
    }

    fn load_textures(&self, asset: usize) -> Result<Vec<Texture>> {
        match *self.locs.get(asset).context("asset")? {
            Loc::Textures(f, m, e) => self.with_embedded(f, m, |files| {
                let set = TexSet::parse(files.get(e).context("texture set")?)?.context("no textures")?;
                (0..set.textures.len()).map(|i| Ok(set.decode(i, set.guess_palette(i))?.0)).collect()
            }),
            Loc::Image { file, member, look } => {
                let data = self.rom.data(file);
                let members = narc(data).unwrap_or_else(|_| vec![data]);
                let read = |i: usize| members.get(i).map(|m| decompress(m)).context("image");
                let known = look.map(|(colors, layout)| -> Result<Vec<Texture>> {
                    let mut picture = read(member)?.into_owned();
                    if layout == Layout::Scrambled {
                        g2d::unscramble(&mut picture)?;
                    }
                    let tiles = g2d::Tiles::parse(&picture)?;
                    let draw = |(p, bank, name)| {
                        let colors = g2d::palette(&*read(p)?)?;
                        Ok(tiles.sheet(&colors, &vec![bank; tiles.count()], layout, name))
                    };
                    colors.sets().into_iter().map(draw).collect()
                });
                if let Some(Ok(t)) = known {
                    return Ok(t);
                }
                let bundle = g2d::Bundle::read(members.iter().map(|m| decompress(m)).enumerate());
                Ok(bundle.pictures(member))
            }
            Loc::TopView(zone) => Ok(vec![self.top_view(zone)?]),
            _ => bail!("not a texture"),
        }
    }

    fn load_world(&self, asset: usize, season: usize) -> Result<World> {
        let Some(&Loc::World(matrix)) = self.locs.get(asset) else { bail!("not a map") };
        let mut world = self.matrix(matrix, season, None)?;
        world.name = self.assets[asset].name.clone();
        Ok(world)
    }

    fn load_sound(&self, asset: usize) -> Result<Sound> {
        match *self.locs.get(asset).context("asset")? {
            Loc::Sequence(s, i) => self.sounds[s].sequence(i),
            Loc::Wave(s, a, w) => self.sounds[s].wave(a, w),
            Loc::Stream(s, i) => self.sounds[s].stream(i),
            _ => bail!("not a sound"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namesakes_are_numbered_per_group() {
        let asset = |kind, group: &str| Asset { kind, group: group.into(), name: "tv01".into(), path: String::new() };
        let mut list = [
            asset(Kind::Model, "innen"),
            asset(Kind::Model, "außen"),
            asset(Kind::Model, "innen"),
            asset(Kind::Texture, "innen"),
        ];
        number_namesakes(&mut list);
        assert_eq!(list.map(|a| a.name), ["tv01", "tv01", "tv01 (2)", "tv01"]);
    }

    #[test]
    fn archives_are_recognized_by_their_structure() {
        let map: &[u8] = b"WB\x04\0";
        assert_eq!(contents(&[map; 30]), Some("Karten"));
        assert_eq!(contents(&[map; 3]), None);
        let sprites: Vec<&[u8]> = (0..2000).map(|i| match i % 20 { 0 => &b"RGCN"[..], 18 | 19 => b"RLCN", _ => b"" }).collect();
        assert_eq!(contents(&sprites), Some("Pokémon-Sprites"));
        let items: Vec<&[u8]> = (0..500).map(|i| match i { 0 => &b"RNAN"[..], 1 => b"RECN", _ if i % 2 == 0 => b"RGCN", _ => b"RLCN" }).collect();
        assert_eq!(contents(&items), Some("Items"));
    }

    #[test]
    fn models_are_sorted_by_archive_and_name() {
        assert_eq!(model_group("a/0/7/5", "b_train01"), "Schiffe & Fahrzeuge");
        assert_eq!(model_group("a/0/7/5", "kage"), "Feld-Effekte");
        assert_eq!(model_group("a/1/6/0", "ending_b_01"), "Titelbild & Abspann");
        assert_eq!(model_group("a/9/9/9", "x"), "");
    }
}
