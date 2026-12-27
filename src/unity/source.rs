//! Asset catalog of Brilliant Diamond and Shining Pearl.

use crate::audio::Sound;
use crate::library::{Asset, LoadedModel, Source};
use crate::scene::Texture;
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

pub struct UnitySource {
    title: String,
    assets: Vec<Asset>,
}

impl UnitySource {
    /// The `romfs` folder, if this is such a game
    pub fn find(dir: &Path) -> Option<PathBuf> {
        let romfs = dir.join("romfs");
        (romfs.join("Data/StreamingAssets/AssetAssistant").is_dir()).then_some(romfs)
    }

    pub fn open(dir: &Path) -> Result<Self> {
        let _romfs = Self::find(dir).context("romfs fehlt")?;
        bail!("Dieses Spiel wird noch nicht gelesen.")
    }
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
    fn load_model(&self, _asset: usize, _variant: usize) -> Result<LoadedModel> {
        bail!("not implemented")
    }
    fn load_textures(&self, _asset: usize) -> Result<Vec<Texture>> {
        bail!("not implemented")
    }
    fn load_sound(&self, _asset: usize) -> Result<Sound> {
        bail!("not implemented")
    }
}
