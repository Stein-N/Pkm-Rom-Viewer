//! Asset catalog of a Game Boy game.

use crate::audio::Sound;
use crate::library::{Asset, LoadedModel, Source};
use crate::scene::Texture;
use anyhow::{Result, bail};
use std::path::Path;

pub struct GbSource {
    title: String,
    assets: Vec<Asset>,
}

impl GbSource {
    pub fn open(_path: &Path) -> Result<Self> {
        bail!("Dieses Spiel wird noch nicht gelesen.")
    }
}

impl Source for GbSource {
    fn unit(&self) -> f32 {
        1.0
    }
    fn title(&self) -> String {
        self.title.clone()
    }
    fn platform(&self) -> &'static str {
        "Game Boy"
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
