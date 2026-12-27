use super::rom::Rom;
use super::source::Entry;
use crate::scene::Texture;
use anyhow::Result;
#[derive(Clone, Debug)]
pub struct Screen;
impl Screen { pub fn draw(&self, _rom: &Rom) -> Result<Vec<Texture>> { Ok(Vec::new()) } }
pub fn list(_rom: &Rom) -> Vec<Entry> { Vec::new() }
