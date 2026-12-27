//! Asset catalog of Ruby, Sapphire, Emerald, FireRed and LeafGreen.

use super::gallery::{self, Order, Picture};
use super::maps::Atlas;
use super::rom::Rom;
use super::{backdrops, figures, objects, names, sappy, screens};
use crate::audio::Sound;
use crate::library::{Asset, Kind, LoadedModel, Source};
use crate::scene::Texture;
use crate::species;
use crate::bytes::Bytes;
use anyhow::{Context, Result, bail};
use std::collections::HashSet;
use std::path::Path;

/// An asset and how to draw it
pub struct Entry {
    pub asset: Asset,
    pub picture: Picture,
}

pub fn texture(group: &str, path: String, name: String, picture: Picture) -> Entry {
    Entry { asset: Asset { kind: Kind::Texture, group: group.into(), name, path }, picture }
}

enum Loc {
    Picture(Picture),
    /// Header of a song
    Song(usize),
    /// Instrument with the cry
    Cry(usize),
}

pub struct GbaSource {
    rom: Rom,
    atlas: Option<Atlas>,
    assets: Vec<Asset>,
    locs: Vec<Loc>,
}

impl GbaSource {
    pub fn open(path: &Path) -> Result<Self> {
        let rom = Rom::open(path)?;
        let t = std::time::Instant::now();
        let (assets, locs) = (Vec::new(), Vec::new());
        let atlas = Atlas::read(&rom).ok();
        eprintln!("atlas {:?}", t.elapsed());
        let mut list = Vec::new();
        let order = Order::read(&rom);
        if let Ok(order) = &order {
            list.extend(gallery::pokemon(&rom, order));
            list.extend(gallery::small(&rom, order));
        }
        eprintln!("mon {:?}", t.elapsed());
        list.extend(gallery::trainer_pictures(&rom));
        eprintln!("tr {:?}", t.elapsed());
        list.extend(gallery::item_icons(&rom, &gallery::items(&rom)));
        list.extend(figures::list(&rom));
        eprintln!("fig {:?}", t.elapsed());
        list.extend(atlas.iter().flat_map(Atlas::list));
        list.extend(backdrops::list(&rom));
        let known: HashSet<usize> = list.iter().flat_map(|e| e.picture.data()).collect();
        list.extend(objects::list(&rom, &known));
        let known: HashSet<usize> = list.iter().flat_map(|e| e.picture.data()).collect();
        list.extend(screens::list(&rom, &known));
        eprintln!("scr {:?}", t.elapsed());
        let mut source = Self { rom, atlas, assets, locs };
        for e in list {
            source.assets.push(e.asset);
            source.locs.push(Loc::Picture(e.picture));
        }
        source.list_songs();
        if let Ok(order) = &order {
            source.list_cries(order);
        }
        if source.assets.is_empty() {
            bail!("In diesem Modul wurden keine bekannten Daten gefunden. Unterstützt werden Rubin, Saphir, Smaragd, Feuerrot und Blattgrün.");
        }
        Ok(source)
    }

    fn add_sound(&mut self, group: &str, path: String, name: String, loc: Loc) {
        self.assets.push(Asset { kind: Kind::Sound, group: group.into(), name, path });
        self.locs.push(loc);
    }

    fn list_songs(&mut self) {
        let Some((table, count)) = sappy::songs(&self.rom) else { return };
        let edition = names::edition(&self.rom);
        let mut seen = HashSet::new();
        for k in 0..count {
            let (Ok(at), Ok(player)) = (self.rom.follow(table + 8 * k), self.rom.data.u16_at(table + 8 * k + 4)) else { continue };
            // Unused numbers share an empty song.
            if sappy::tracks(&self.rom, at).is_none_or(|n| n == 0) || !seen.insert(at) {
                continue;
            }
            let (group, name) = names::song(edition, k, player as u32);
            self.add_sound(group, format!("song/{k}"), name, Loc::Song(at));
        }
    }

    fn list_cries(&mut self, order: &Order) {
        let Some((table, count)) = sappy::cries(&self.rom) else { return };
        let places = order.cries(&self.rom);
        for (place, cry) in places.into_iter().filter(|p| p.1 < count) {
            let Some(n) = order.number(place) else { continue };
            self.add_sound("Pokémon-Rufe", format!("cry/{n}"), species::label(n), Loc::Cry(table + 12 * cry));
        }
    }
}

impl Source for GbaSource {
    fn unit(&self) -> f32 {
        1.0
    }
    fn title(&self) -> String {
        format!("{} [{}]", self.rom.title, self.rom.code)
    }
    fn platform(&self) -> &'static str {
        "Game Boy Advance"
    }
    fn assets(&self) -> &[Asset] {
        &self.assets
    }
    fn load_model(&self, _asset: usize, _variant: usize) -> Result<LoadedModel> {
        bail!("not a model")
    }
    fn load_textures(&self, asset: usize) -> Result<Vec<Texture>> {
        let Some(Loc::Picture(p)) = self.locs.get(asset) else { bail!("not a texture") };
        let atlas = || self.atlas.as_ref().context("Karten fehlen");
        match p {
            Picture::Sheet(s) => s.draw(&self.rom),
            Picture::Footprint(at) => Ok(vec![gallery::footprint(&self.rom, *at)?]),
            Picture::Figure(f) => f.draw(&self.rom),
            Picture::Map(i) => atlas()?.draw(&self.rom, *i),
            Picture::Tileset(i) => atlas()?.draw_set(&self.rom, *i),
            Picture::Screen(s) => s.draw(&self.rom),
            Picture::Frame(s) => s.draw_frame(&self.rom),
        }
    }
    fn load_sound(&self, asset: usize) -> Result<Sound> {
        match self.locs.get(asset) {
            Some(Loc::Song(at)) => sappy::song(&self.rom, *at),
            Some(Loc::Cry(at)) => sappy::cry(&self.rom, *at),
            _ => bail!("not a sound"),
        }
    }
}
