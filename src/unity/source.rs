//! Asset catalog of Brilliant Diamond and Shining Pearl.

use super::files::{At, Files, Library};
use super::names::Names;
use super::serialized::class;
use super::{model, texture};
use crate::audio::Sound;
use crate::library::{Asset, Kind, LoadedModel, Source};
use crate::scene::Texture;
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

const POKEMON: &str = "Pokemon Database/pokemons";

enum Place {
    /// Name of a model like "pm0025_00"
    Pokemon(String),
    /// Bundle and the end of the name of a prefab in it
    Prefab(String, String),
    /// All textures of some bundles
    Set(Vec<String>),
}

pub struct UnitySource {
    title: String,
    library: Library,
    places: Vec<Place>,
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
        let library = Library::open(&romfs.join("Data/StreamingAssets/AssetAssistant"))?;
        let names = Names::read(&library);
        let title = dir.file_name().map_or("Switch-Spiel".into(), |n| n.to_string_lossy().into_owned());
        let mut out = Self { title, library, places: Vec::new(), assets: Vec::new() };
        out.list(&names);
        Ok(out)
    }

    fn list(&mut self, names: &Names) {
        let list: Vec<(String, String)> = self.library.folder("pokemons/battle").filter_map(|(n, p)| Some((n.strip_suffix("_00")?.to_owned(), p.to_owned()))).collect();
        for (model, path) in list {
            let name = names.being(&model).unwrap_or_else(|| model.clone());
            self.add(Kind::Model, "Pokémon", name, path, Place::Pokemon(model));
        }
        let mut sets: std::collections::BTreeMap<String, Vec<String>> = Default::default();
        for (n, p) in self.library.folder("pokemons/common") {
            // The pictures of a form are split into shared ones and one set per color.
            sets.entry(n.get(..9).unwrap_or(n).to_owned()).or_default().push(p.to_owned());
        }
        for (model, paths) in sets {
            let name = names.being(&model).unwrap_or_else(|| model.clone());
            self.add(Kind::Texture, "Modell · Pokémon", name, format!("{POKEMON}/common/{model}"), Place::Set(paths));
        }
        for (folder, group) in [
            ("persons/field", "Charaktere"),
            ("persons/battle", "Trainer (Kampf)"),
            ("objects", "Gegenstände"),
            ("gimmick", "Gebäude & Objekte"),
            ("prefab_map", "Karten · Innenräume"),
            ("fields", "Karten"),
            ("underground", "Karten · Untergrund"),
            ("bg/arenas/ground", "Kampfhintergründe"),
            ("bg/arenas/sky", "Kampfhintergründe"),
            ("effmodel", "Attacken & Effekte"),
            ("pokemons/statue", "Pokémon-Statuen"),
        ] {
            let list: Vec<(String, String)> = self.library.folder(folder).map(|(n, p)| (n.to_owned(), p.to_owned())).collect();
            for (model, path) in list {
                let name = names.character(&model).map_or(model.clone(), |n| format!("{n} · {model}"));
                self.add(Kind::Model, group, name, path.clone(), Place::Prefab(path, ".prefab".into()));
            }
        }
    }

    fn add(&mut self, kind: Kind, group: &str, name: String, path: String, place: Place) {
        self.assets.push(Asset { kind, group: group.into(), name, path });
        self.places.push(place);
    }

    fn place(&self, asset: usize) -> Result<&Place> {
        self.places.get(asset).context("Unbekannter Eintrag")
    }

    fn pokemon(&self, model: &str, name: &str, variant: usize) -> Result<LoadedModel> {
        let mut files = Files::new(&self.library);
        let shiny = format!("{POKEMON}/battle/{model}_01");
        let has_shiny = self.library.contains(&format!("pokemons/battle/{model}_01"));
        let path = if variant == 1 && has_shiny { shiny } else { format!("{POKEMON}/battle/{model}_00") };
        let file = files.open(&path)?;
        let root = prefab(&files, file, ".prefab")?;
        // Walking and playing belong to the version for the field.
        let field = files.open(&format!("{POKEMON}/field/{model}_00")).ok();
        let more = field.and_then(|f| prefab(&files, f, ".prefab").ok()).map(|r| model::clips(&mut files, r)).unwrap_or_default();
        let built = model::load(&mut files, root, name, 0, &more)?;
        let variants = if has_shiny { vec!["Normal".into(), "Schillernd".into()] } else { Vec::new() };
        Ok(LoadedModel { model: built.model, clips: built.clips, variants })
    }
}

/// The object a bundle offers under a name that ends like this
fn prefab(files: &Files, file: usize, end: &str) -> Result<At> {
    let list = files.contained(file)?;
    let found = list.into_iter().find(|(name, at)| name.ends_with(end) && files.class(*at) == class::GAME_OBJECT);
    Ok(found.context("Das Archiv enthält kein Modell")?.1)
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
            Place::Prefab(path, end) => {
                let mut files = Files::new(&self.library);
                let file = files.open(path)?;
                let root = prefab(&files, file, end)?;
                let built = model::load(&mut files, root, name, variant, &[])?;
                let variants = if built.colorings > 1 { (1..=built.colorings).map(|i| format!("Farbe {i}")).collect() } else { Vec::new() };
                Ok(LoadedModel { model: built.model, clips: built.clips, variants })
            }
            _ => bail!("Kein Modell"),
        }
    }

    fn load_textures(&self, asset: usize) -> Result<Vec<Texture>> {
        let Place::Set(paths) = self.place(asset)? else { bail!("Keine Textur") };
        let mut files = Files::new(&self.library);
        let mut out = Vec::new();
        for p in paths {
            let file = files.open(p)?;
            let list: Vec<At> = files.content(file)?.of_class(class::TEXTURE).map(|o| At { file, id: o.id }).collect();
            out.extend(list.into_iter().filter_map(|at| texture::load(&files, at).ok()));
        }
        Ok(out)
    }

    fn load_sound(&self, _asset: usize) -> Result<Sound> {
        bail!("not implemented")
    }
}
