//! Asset catalog of an NDS ROM.

use super::nitro::{self, TexSet};
use super::rom::{Rom, decompress, embedded, narc};
use super::{anim, g2d, sdat::Sdat, world::{self, Atlas}};
use crate::audio::Sound;
use crate::library::{Asset, Kind, LoadedModel, Source};
use crate::scene::{NamedClip, Texture};
use crate::text;
use crate::world::World;
use anyhow::{Context, Result, bail};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::OnceLock;

/// Where an asset's data lives.
#[derive(Clone, Debug)]
enum Loc {
    /// ROM file, archive member, embedded file, model index
    Model(usize, usize, usize, usize),
    Textures(usize, usize, usize),
    /// Tile graphics and the matching palette member
    Image { file: usize, member: usize, palette: Option<usize> },
    Sequence(usize, usize),
    Wave(usize, usize, usize),
    Stream(usize, usize),
    /// Map matrix
    World(usize),
}

pub struct NdsSource {
    rom: Rom,
    assets: Vec<Asset>,
    locs: Vec<Loc>,
    sounds: Vec<Sdat>,
    /// Texture name -> texture sets containing it.
    texture_index: HashMap<String, Vec<(usize, usize, usize)>>,
    atlas: Option<Atlas>,
}

/// What a scan of one archive found.
#[derive(Default)]
struct Found {
    assets: Vec<(Asset, Loc)>,
    textures: Vec<(String, (usize, usize, usize))>,
    sounds: Vec<Vec<u8>>,
}

/// Archives of Pokémon Black/White with known contents.
const BW_ARCHIVES: [(&str, &str); 11] = [
    ("a/0/0/4", "Pokémon-Sprites"),
    ("a/0/0/7", "Pokémon-Icons"),
    ("a/0/0/8", "Karten"),
    ("a/0/1/1", "Kampf"),
    ("a/0/1/4", "Karten-Texturen"),
    ("a/0/4/9", "Overworld-Sprites"),
    ("a/1/7/6", "Gebäude-Texturen (außen)"),
    ("a/1/7/7", "Gebäude-Texturen (innen)"),
    ("a/2/2/9", "Gebäude (außen)"),
    ("a/2/3/0", "Gebäude (innen)"),
    ("a/1/1/5", "Zwischensequenzen"),
];
/// Building packs and the texture packs with the same numbering.
const BW_BUILDINGS: [(&str, &str); 2] = [("a/2/2/9", "a/1/7/6"), ("a/2/3/0", "a/1/7/7")];
const BW_MAPS: &str = "a/0/0/8";
/// Group for models from archives without a known purpose.
const OTHER_MODELS: &str = "Weitere Modelle";
const BW_SPRITES: &str = "a/0/0/4";
/// Files per Pokémon in the sprite archive; palettes are at 18 and 19.
const BW_SPRITE_STRIDE: usize = 20;

impl NdsSource {
    pub fn open(path: &Path) -> Result<Self> {
        let rom = Rom::open(path)?;
        let bw = rom.code.starts_with("IRB") || rom.code.starts_with("IRA");
        let species = if bw { species_names(&rom) } else { Vec::new() };
        let mut found: Vec<Found> =
            (0..rom.files.len()).into_par_iter().map(|i| scan(&rom, i, bw, &species)).collect();

        let (mut assets, mut locs) = (Vec::new(), Vec::new());
        let mut texture_index: HashMap<String, Vec<_>> = HashMap::new();
        let mut sounds = Vec::new();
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
                list_sounds(&s, sounds.len(), &rom.files[i].path, &species, &mut assets, &mut locs);
                sounds.push(s);
            }
        }
        let atlas = if bw { Atlas::read(&rom).ok() } else { None };
        for e in atlas.iter().flat_map(Atlas::entries) {
            let path = format!("a/0/0/9#{}", e.matrix);
            assets.push(Asset { kind: Kind::World, group: e.group.into(), name: e.name, path });
            locs.push(Loc::World(e.matrix));
        }
        let mut source = Self { rom, assets, locs, sounds, texture_index, atlas };
        source.keep_unique_models();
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
                // Prefer the copy in a group that says what it is.
                list.sort_by_key(|&i| (self.assets[i].group == OTHER_MODELS, i));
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

    /// Archive with the textures of a building archive.
    fn texture_pack(&self, file: usize) -> Option<usize> {
        self.atlas.as_ref()?;
        let (_, textures) = BW_BUILDINGS.iter().find(|(p, _)| *p == self.rom.files[file].path)?;
        self.rom.files.iter().position(|f| f.path == *textures)
    }

    fn texture_set(&self, file: usize, member: usize, emb: usize) -> Option<TexSet> {
        self.with_embedded(file, member, |d| TexSet::parse(d.get(emb).context("texture set")?)).ok().flatten()
    }

    /// Textures for a model that does not contain its own.
    fn textures_for(&self, file: usize, member: usize, d: &[u8], index: usize) -> Option<TexSet> {
        if let Some(f) = self.texture_pack(file) {
            return self.texture_set(f, member, 0);
        }
        if let Some(atlas) = self.atlas.as_ref().filter(|_| self.rom.files[file].path == BW_MAPS)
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

fn species_names(rom: &Rom) -> Vec<String> {
    // The species list is the message file starting with an egg-like filler
    // entry followed by the first three Pokémon; its index differs by game.
    let Some(i) = rom.files.iter().position(|f| f.path == "a/0/0/2") else { return Vec::new() };
    let Ok(members) = narc(rom.data(i)) else { return Vec::new() };
    let starters = [["Bisasam", "Bisaknosp"], ["Bulbasaur", "Ivysaur"], ["Bulbizarre", "Herbizarre"]];
    members
        .iter()
        .filter_map(|m| text::lines(m).ok())
        .find(|l| l.len() > 600 && starters.iter().any(|s| l[1] == s[0] && l[2] == s[1]))
        .unwrap_or_default()
}

fn scan(rom: &Rom, file: usize, bw: bool, species: &[String]) -> Found {
    let mut out = Found::default();
    let (path, data) = (&rom.files[file].path, rom.data(file));
    let named = BW_ARCHIVES.iter().find(|(p, _)| bw && p == path);
    let known = named.is_some();
    let group = named
        .map_or_else(|| format!("Archiv {}", path.trim_end_matches(".narc")), |(_, n)| (*n).to_owned());
    if data.starts_with(b"SDAT") {
        out.sounds.push(data.to_vec());
        return out;
    }
    let members = match narc(data) {
        Ok(m) => m,
        Err(_) => vec![data],
    };
    let magic = |m: &[u8], raw: &[u8]| raw.starts_with(m) || (matches!(raw.first(), Some(0x10 | 0x11)) && raw.get(5..9) == Some(m));
    let palettes: Vec<usize> = (0..members.len()).filter(|&i| magic(b"RLCN", members[i])).collect();
    for (k, raw) in members.iter().enumerate() {
        if raw.starts_with(b"SDAT") {
            out.sounds.push(raw.to_vec());
            continue;
        }
        if magic(b"RGCN", raw) {
            let sprite = bw && path == BW_SPRITES;
            let palette = if sprite {
                Some(k / BW_SPRITE_STRIDE * BW_SPRITE_STRIDE + 18).filter(|p| *p < members.len())
            } else {
                palettes.iter().copied().min_by_key(|p| p.abs_diff(k))
            };
            let name = if sprite { sprite_name(k, species) } else { format!("Grafik {k:04}") };
            let asset = Asset { kind: Kind::Texture, group: group.clone(), name, path: format!("{path}#{k}") };
            out.assets.push((asset, Loc::Image { file, member: k, palette }));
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
                    let name = format!("{k:04} {first}");
                    let asset = Asset { kind: Kind::Texture, group: group.clone(), name, path: at.clone() };
                    out.assets.push((asset, Loc::Textures(file, k, e)));
                }
            }
            if d.starts_with(b"BMD0") {
                let group = if bw && !known { OTHER_MODELS } else { &group };
                for (m, name) in nitro::model_names(d).unwrap_or_default().into_iter().enumerate() {
                    let asset = Asset { kind: Kind::Model, group: group.into(), name, path: at.clone() };
                    out.assets.push((asset, Loc::Model(file, k, e, m)));
                }
            }
        }
    }
    out
}

fn sprite_name(k: usize, species: &[String]) -> String {
    let (id, slot) = (k / BW_SPRITE_STRIDE, k % BW_SPRITE_STRIDE);
    let name = species.get(id).filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| "?".into());
    let side = if slot < 9 { "vorne" } else { "hinten" };
    let what = match slot % 9 {
        0 => "",
        1 => " ♀",
        2 => " (Teile)",
        3 => " (Teile ♀)",
        _ => " (Extra)",
    };
    format!("{id:03} {name} – {side}{what}")
}

fn list_sounds(
    s: &Sdat, index: usize, path: &str, species: &[String], assets: &mut Vec<Asset>, locs: &mut Vec<Loc>,
) {
    let mut add = |group: &str, name: String, loc| {
        assets.push(Asset { kind: Kind::Sound, group: group.into(), name, path: path.into() });
        locs.push(loc);
    };
    for (i, q) in s.sequences.iter().enumerate() {
        let name = q.name.trim_start_matches("SEQ_").to_owned();
        let group = match name.split('_').next() {
            Some("BGM") => "Musik",
            Some("ME") => "Jingles",
            Some("SE") => "Effekte",
            Some("PV") => "Pokémon-Rufe (Sequenz)",
            _ => "Sequenzen",
        };
        add(group, name, Loc::Sequence(index, i));
    }
    for (i, q) in s.streams.iter().enumerate() {
        add("Streams", q.name.clone(), Loc::Stream(index, i));
    }
    for (a, q) in s.wave_archives.iter().enumerate() {
        let count = s.wave_count(a);
        // Archives with a single wave named after a number are cries.
        let digits: String = q.name.chars().rev().take_while(char::is_ascii_digit).collect();
        let id: Option<usize> = digits.chars().rev().collect::<String>().parse().ok();
        let cry = q.name.contains("PV") && count == 1;
        for w in 0..count {
            if cry {
                let name = id.and_then(|i| species.get(i)).filter(|n| !n.is_empty());
                let label = name.map_or_else(|| q.name.clone(), |n| format!("{:03} {n}", id.unwrap_or(0)));
                add("Pokémon-Rufe", label, Loc::Wave(index, a, w));
            } else {
                add("Samples", format!("{} · {w:03}", q.name), Loc::Wave(index, a, w));
            }
        }
    }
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
            Loc::Image { file, member, palette } => {
                let members = narc(self.rom.data(file))?;
                let read = |i: usize| members.get(i).map(|m| decompress(m));
                let image = read(member).context("image")?;
                let mut out = Vec::new();
                let sprite = self.assets[asset].group == "Pokémon-Sprites";
                let sets = if sprite { vec![(palette, "Normal"), (palette.map(|p| p + 1), "Schillernd")] } else { vec![(palette, "Grafik")] };
                for (p, name) in sets {
                    let pal = p.and_then(read).and_then(|d| g2d::palette(&d).ok()).unwrap_or_default();
                    out.push(g2d::image(&image, &pal, name, sprite)?);
                }
                Ok(out)
            }
            _ => bail!("not a texture"),
        }
    }

    fn load_world(&self, asset: usize, season: usize) -> Result<World> {
        let (Some(&Loc::World(matrix)), Some(atlas)) = (self.locs.get(asset), &self.atlas) else { bail!("not a map") };
        let mut world = atlas.load(&self.rom, matrix, season)?;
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
}
