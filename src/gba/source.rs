//! Asset catalog of Ruby, Sapphire, Emerald, FireRed and LeafGreen.

use crate::audio::Sound;
use crate::library::{Asset, LoadedModel, Source};
use crate::scene::Texture;
use anyhow::{Result, bail};
use std::path::Path;

pub struct GbaSource {
    title: String,
    assets: Vec<Asset>,
}

impl GbaSource {
    pub fn open(_path: &Path) -> Result<Self> {
        bail!("Dieses Spiel wird noch nicht gelesen.")
    }
}

impl Source for GbaSource {
    fn unit(&self) -> f32 {
        1.0
    }
    fn title(&self) -> String {
        self.title.clone()
    }
    fn platform(&self) -> &'static str {
        "Game Boy Advance"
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
