//! Asset catalog of an extracted Switch game built on the Trinity engine.

use super::anim::TrinityClip;
use super::model::{dir_of, join};
use super::trpfs::{Trpfs, hash_path};
use super::{bntx, flat, model, world, wwise};
use crate::audio::Sound;
use crate::cast::{Cast, readable};
use crate::library::{Asset, Kind, LoadedModel, Source};
use crate::scene::*;
use crate::text;
use crate::world::World;
use anyhow::{Context, Result};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct SwitchSource {
    title: String,
    fs: Trpfs,
    assets: Vec<Asset>,
    audio: wwise::Banks,
    /// Paths of pack namesakes below `chara/motion_*`, by directory.
    motions: HashMap<String, Vec<String>>,
}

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
            if p.starts_with("chara/motion_") {
                motions.entry(dir_of(p).to_owned()).or_default().push(p.clone());
            }
            // Packs may be named after a skeleton or motion of the model, so
            // probe every "_"-separated prefix of the file name.
            let dir = dir_of(p);
            let stem = p[dir.len()..].rsplit_once('.').map_or("", |s| s.0);
            let ends = stem.match_indices('_').map(|(i, _)| i).chain([stem.len()]);
            models.extend(ends.map(|e| format!("{dir}{}.trmdl", &stem[..e])).filter(|m| fs.contains(m)));
        }
        let names = species_names(&fs);
        if let Ok(d) = fs.read("pokemon/catalog/catalog/poke_resource_table.trpmcatalog") {
            for e in flat::root(&d)?.vec(1).tables() {
                models.extend(e.str(1).map(|p| format!("pokemon/data/{p}")).filter(|p| fs.contains(p)));
            }
        }

        let (cast, classes) = trainers(&fs).unwrap_or_default();
        let mut assets: Vec<Asset> = Vec::new();
        // The shared body skeletons have a model file but no geometry.
        let mut models: Vec<String> = models.into_iter().filter(|m| !m.contains("c_base/model/")).collect();
        models.sort();
        textures.sort();
        for (kind, list) in [(Kind::Model, models), (Kind::Texture, textures)] {
            for path in list {
                let (group, mut name) = describe(&path, &names);
                if let Some(label) = character(&path).and_then(|(id, class)| cast.label(id).or_else(|| classes.get(class).cloned())) {
                    name += &format!(" ({label})");
                }
                assets.push(Asset { kind, group, name, path });
            }
        }
        for (i, e) in audio.entries.iter().enumerate() {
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
        Ok(Self { title, fs, assets, audio, motions })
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

/// Trainers by character id, and class names by their internal name.
fn trainers(fs: &Trpfs) -> Result<(Cast, HashMap<String, String>)> {
    let language = ["German", "English"]
        .iter()
        .find(|l| fs.contains(&format!("message/dat/{l}/common/trname.dat")))
        .context("no trainer names")?;
    // Label -> text
    let table = |name: &str| -> Result<HashMap<String, String>> {
        let file = |ext| fs.read(&format!("message/dat/{language}/common/{name}.{ext}"));
        Ok(text::labels(&file("tbl")?)?.into_iter().zip(text::lines(&file("dat")?)?).collect())
    };
    let (people, class_names) = (table("trname")?, table("trtype")?);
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

/// Group and display name for a path.
fn describe(path: &str, species: &[String]) -> (String, String) {
    let dir = dir_of(path);
    let stem = path[dir.len()..].rsplit_once('.').map_or(path, |s| s.0);
    if let Some(rest) = stem.strip_prefix("pm") {
        let mut parts = rest.split('_');
        let id: Option<usize> = parts.next().and_then(|p| p.parse().ok());
        let form: usize = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
        let gender: usize = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
        if let Some(name) = id.and_then(|i| species.get(i)).filter(|n| !n.is_empty()) {
            let mut label = name.clone();
            if form > 0 {
                label += &format!(" · Form {form}");
            }
            if gender > 0 {
                label += &format!(" · {gender}");
            }
            let group = if path.contains("/icon/") { "Pokémon-Icons" } else { "Pokémon" };
            return (group.into(), format!("{:04} {label}", id.unwrap_or(0)));
        }
    }
    let group = match path.split('/').take(2).collect::<Vec<_>>()[..] {
        ["pokemon", _] => "Pokémon".into(),
        ["chara", "model_pc" | "model_pc_base"] => "Spielfigur & Kleidung".into(),
        ["chara", "model_ob"] => "Gegenstände".into(),
        ["chara", m] if m.starts_with("model_") => "Charaktere".into(),
        ["chara", _] => "Charakter-Texturen".into(),
        ["field_graphic", "common_model"] => "Feldobjekte".into(),
        ["field_graphic", "terrain_model"] => "Umgebung".into(),
        ["field_graphic", "terrain_clod"] => "Gelände".into(),
        ["field_graphic", _] => "Umgebungs-Texturen".into(),
        [a, _] => a.to_owned(),
        _ => "Sonstiges".to_owned(),
    };
    (group, stem.to_owned())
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
        let stem = path.trim_end_matches(".trmdl");
        let rare = format!("{stem}_rare.trmtr");
        let shiny = self.fs.contains(&rare);
        let model = model::load(&self.fs, path, (shiny && variant == 1).then_some(rare.as_str()))?;
        let paths: Vec<(String, String)> = self.clip_paths(path).into_iter().collect();
        let prefix = format!("{}_", &stem[dir_of(stem).len()..]);
        let clips = paths
            .par_iter()
            .filter_map(|(base, name)| {
                let get = |ext: &str| self.fs.read_hash(hash_path(&format!("{base}.{ext}"))).ok();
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
        bntx::load(&self.fs.read(&self.assets.get(asset).context("asset")?.path)?)
    }

    fn load_world(&self, asset: usize, _variant: usize) -> Result<World> {
        let a = self.assets.get(asset).context("asset")?;
        let region = a.path.strip_prefix("region#").and_then(|i| world::REGIONS.get(i.parse::<usize>().ok()?));
        let mut world = region.context("not a map")?.load(&self.fs)?;
        world.name = a.name.clone();
        Ok(world)
    }

    fn load_sound(&self, asset: usize) -> Result<Sound> {
        let path = &self.assets.get(asset).context("asset")?.path;
        let index = path.rsplit_once('#').context("sound path")?.1.parse()?;
        self.audio.load(index)
    }
}
