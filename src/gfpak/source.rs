//! Asset catalog of Let's Go, Pikachu!/Eevee! and Sword/Shield.

use super::files::{Files, Pak};
use super::gfbanm::{self, GfClip};
use super::gfbmdl;
use crate::audio::Sound;
use crate::library::{Asset, Kind, LoadedModel, Source};
use crate::scene::{Clip, NamedClip, Texture};
use crate::switch::flat;
use crate::switch::model::dir_of;
use crate::switch::trpfs::hash_path;
use crate::switch::bntx;
use anyhow::{Context, Result, bail};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A model and where its looks and animations are
#[derive(Clone, Debug, Default)]
struct Item {
    /// Paths of the looks: the normal one and maybe the shiny one
    looks: Vec<String>,
    /// Archives with animations
    motions: Vec<String>,
    /// Folders of the animations
    folders: Vec<String>,
}

pub struct GfpakSource {
    title: String,
    files: Files,
    assets: Vec<Asset>,
    items: Vec<Item>,
}

impl GfpakSource {
    /// The `romfs` folder, if this is such a game
    pub fn find(dir: &Path) -> Option<PathBuf> {
        let romfs = dir.join("romfs");
        (romfs.join("bin/archive").is_dir() && !romfs.join("bin/haxe").is_dir()).then_some(romfs)
    }

    pub fn open(dir: &Path) -> Result<Self> {
        let romfs = Self::find(dir).context("romfs fehlt")?;
        let mut roots = vec![romfs];
        let mut extensions: Vec<PathBuf> = std::fs::read_dir(dir.join("dlc")).into_iter().flatten().flatten().map(|e| e.path().join("romfs")).collect();
        extensions.sort();
        roots.extend(extensions.into_iter().filter(|p| p.is_dir()));
        let title = std::fs::read_to_string(dir.join("info.txt"))
            .ok()
            .and_then(|t| t.lines().find_map(|l| l.strip_prefix("Name:").map(|n| n.trim().to_owned())))
            .unwrap_or_else(|| dir.file_name().map_or("Switch-Spiel".into(), |n| n.to_string_lossy().into_owned()));
        let files = Files::open(&roots)?;
        let mut out = Self { title, files, assets: Vec::new(), items: Vec::new() };
        out.collect();
        Ok(out)
    }

    fn collect(&mut self) {
        let mut items: Vec<Item> = Vec::new();
        for p in self.files.loose().filter(|p| p.ends_with(".gfbmdl")) {
            items.push(Item { looks: vec![p.to_owned()], ..Default::default() });
        }
        for t in ["poke_resource_table", "gpoke_resource_table"] {
            let Ok(d) = self.files.read(&format!("bin/pokemon/table/{t}.gfbpmcatalog")) else { continue };
            let Ok(root) = flat::root(&d) else { continue };
            for t in root.vec(0).tables().chain(root.vec(1).tables()) {
                let strings: Vec<&str> = (0..t.field_count()).filter_map(|i| t.str(i)).filter(|s| s.contains('/')).collect();
                let (Some(m), Some(p)) = (strings.iter().find(|s| s.ends_with(".gfbmdl")), strings.iter().find(|s| s.ends_with(".gfpak"))) else { continue };
                if m.ends_with("_rare.gfbmdl") {
                    let normal = m.replace("_rare.gfbmdl", ".gfbmdl");
                    if let Some(i) = items.iter_mut().find(|i| i.looks[0] == normal) {
                        i.looks.push((*m).to_owned());
                        continue;
                    }
                }
                let folder = m.split("/mdl/").next().unwrap_or_default();
                items.push(Item { looks: vec![(*m).to_owned()], motions: vec![(*p).to_owned()], folders: vec![format!("{folder}/anm/")] });
            }
        }
        for p in self.files.paks() {
            let stem = p.stem();
            let dir = dir_of(&p.path).to_owned();
            if let Some(rest) = dir.strip_prefix("bin/archive/chara/data/") {
                let kind = rest.split('/').next().unwrap_or_default();
                let short: String = stem.split('_').take(2).collect::<Vec<_>>().join("_");
                let model = format!("bin/chara/data/{kind}/{stem}/mdl/{short}.gfbmdl");
                let model = if kind == "pc" { format!("bin/chara/data/{rest}{stem}/{stem}.gfbmdl") } else { model };
                if self.files.contains(&model) {
                    let motions = self.files.paks().iter().filter(|q| q.path == p.path || (q.path.contains("/anm/") && q.stem().starts_with(&format!("{stem}_")))).map(|q| q.path.clone()).collect();
                    items.push(Item { looks: vec![model], motions, folders: vec![format!("bin/chara/data/{kind}/{stem}/anm/")] });
                }
            }
            for guess in [format!("bin/field/model/unit_obj/{stem}/{stem}.gfbmdl"), format!("bin/battle/background/{stem}/{stem}.gfbmdl"),
                format!("bin/field/model/{}/{stem}.gfbmdl", dir.trim_end_matches('/').rsplit('/').next().unwrap_or_default())] {
                if self.files.contains(&guess) {
                    items.push(Item { looks: vec![guess], ..Default::default() });
                }
            }
        }
        for i in items {
            let path = i.looks[0].clone();
            let name = path.rsplit('/').next().unwrap_or_default().trim_end_matches(".gfbmdl").to_owned();
            let group = path.split('/').skip(1).take(3).collect::<Vec<_>>().join("/");
            self.assets.push(Asset { kind: Kind::Model, group, name, path });
            self.items.push(i);
        }
    }

    fn texture(&self, dir: &str, name: &str) -> Option<Texture> {
        let data = self.files.read(&format!("{dir}{name}.bntx")).ok()?;
        bntx::load(&data).ok()?.into_iter().next()
    }

    fn clips(&self, item: &Item) -> Vec<(String, GfClip)> {
        let folders: HashSet<u64> = item.folders.iter().map(|f| hash_path(f)).collect();
        let paks: Vec<&Pak> = item.motions.iter().filter_map(|p| self.files.pak(p)).collect();
        let raw: Vec<(u64, Vec<u8>)> = paks
            .par_iter()
            .filter_map(|p| p.get())
            .flat_map_iter(|g| g.entries.iter().enumerate().filter(|(_, e)| folders.contains(&e.folder)).filter_map(|(i, e)| Some((e.name, g.read(i).ok()?))))
            .collect();
        let mut names: HashMap<u64, String> = HashMap::new();
        for (_, d) in &raw {
            for (name, file) in gfbanm::listed(d).unwrap_or_default() {
                names.insert(hash_path(&file), name);
            }
        }
        let mut found: BTreeMap<String, GfClip> = BTreeMap::new();
        for (hash, d) in &raw {
            if let Ok(c) = GfClip::load(d) {
                found.insert(names.get(hash).cloned().unwrap_or_else(|| format!("unbenannt_{hash:016x}")), c);
            }
        }
        found.into_iter().collect()
    }
}

impl Source for GfpakSource {
    fn unit(&self) -> f32 {
        0.01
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
        let item = self.items.get(asset).context("asset")?;
        let path = item.looks.get(variant).or(item.looks.first()).context("look")?;
        let data = self.files.read(path)?;
        let dir = dir_of(path);
        let model = gfbmdl::load(&self.assets[asset].name, &data, &|n| self.texture(dir, n))?;
        let clips = self.clips(item).into_iter().filter(|(_, c)| c.matches(&model) > 0).map(|(name, c)| NamedClip {
            name, kind: if c.moves_bones() { "Skelett" } else { "Material" }, clip: Arc::new(c),
        }).collect();
        let variants = if item.looks.len() > 1 { vec!["Normal".into(), "Schillernd".into()] } else { Vec::new() };
        Ok(LoadedModel { model, clips, variants })
    }
    fn load_textures(&self, _asset: usize) -> Result<Vec<Texture>> {
        bail!("not implemented")
    }
    fn load_sound(&self, _asset: usize) -> Result<Sound> {
        bail!("not implemented")
    }
}
