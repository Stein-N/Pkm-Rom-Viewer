//! Asset catalog of Ruby, Sapphire, Emerald, FireRed and LeafGreen.

use super::gallery::{self, Order, Picture};
use super::maps::Atlas;
use super::rom::Rom;
use super::{backdrops, data, figures, objects, names, sappy, screens};
use crate::audio::Sound;
use crate::gamedata::Dataset;
use crate::games;
use crate::library::{Asset, Kind, LoadedModel, Source};
use crate::scene::Texture;
use crate::species;
use crate::bytes::Bytes;
use crate::once::once;
use anyhow::{Context, Result, bail};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};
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
    title: String,
    rom: Rom,
    atlas: Option<Atlas>,
    assets: Vec<Asset>,
    locs: Vec<Loc>,
    data: OnceLock<Arc<Dataset>>,
}

impl GbaSource {
    pub fn open(path: &Path) -> Result<Self> {
        let rom = Rom::open(path)?;
        let r = &rom;
        // Every search goes through the whole cartridge, so they run together.
        let ((atlas, order), (people, things)) = rayon::join(
            || rayon::join(|| Atlas::read(r).ok(), || Order::read(r)),
            || {
                rayon::join(
                    || rayon::join(|| gallery::trainer_pictures(r), || gallery::item_icons(r, &gallery::items(r))),
                    || rayon::join(|| figures::list(r), || backdrops::list(r)),
                )
            },
        );
        let mut list = Vec::new();
        if let Ok(order) = &order {
            let (sprites, small) = rayon::join(|| gallery::pokemon(r, order), || gallery::small(r, order));
            list.extend(sprites.into_iter().chain(small));
        }
        let ((trainers, items), (figures, backdrops)) = (people, things);
        list.extend(trainers.into_iter().chain(items).chain(figures));
        list.extend(atlas.iter().flat_map(Atlas::list));
        list.extend(backdrops);
        let known: HashSet<usize> = list.iter().flat_map(|e| e.picture.data()).collect();
        list.extend(objects::list(&rom, &known));
        let known: HashSet<usize> = list.iter().flat_map(|e| e.picture.data()).collect();
        list.extend(screens::list(&rom, &known));
        number_namesakes(&mut list);
        let mut source = Self { title: games::identify(path).title, rom, atlas, assets: Vec::new(), locs: Vec::new(), data: OnceLock::new() };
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

    /// For the number of every song the listed one with the same notes
    fn same_songs(&self) -> HashMap<String, String> {
        let Some((table, count)) = sappy::songs(&self.rom) else { return HashMap::new() };
        let listed: HashMap<usize, &str> =
            self.locs.iter().zip(&self.assets).filter_map(|(l, a)| if let Loc::Song(at) = l { Some((*at, a.path.as_str())) } else { None }).collect();
        (0..count).filter_map(|k| Some((format!("song/{k}"), (*listed.get(&self.rom.follow(table + 8 * k).ok()?)?).to_owned()))).collect()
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

/// Tells assets with the same name in a group apart.
fn number_namesakes(list: &mut [Entry]) {
    let mut total: HashMap<(String, String), (usize, usize)> = HashMap::new();
    let key = |e: &Entry| (e.asset.group.clone(), e.asset.name.clone());
    list.iter().for_each(|e| total.entry(key(e)).or_default().0 += 1);
    for e in list {
        if let Some((count, seen)) = total.get_mut(&key(e)).filter(|t| t.0 > 1) {
            *seen += 1;
            e.asset.name += &format!(" {:0width$}", seen, width = count.to_string().len());
        }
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
    fn has_data(&self) -> bool {
        true
    }
    fn data(&self) -> Option<Arc<Dataset>> {
        Some(once(&self.data, || Arc::new(data::read(&self.rom, self.atlas.as_ref(), self.same_songs()))).clone())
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

#[cfg(test)]
mod tests {
    use super::super::rom::tests::cartridge;
    use super::*;

    #[test]
    fn other_games_are_refused() {
        let path = std::env::temp_dir().join(format!("pkm-gba-{}.gba", std::process::id()));
        std::fs::write(&path, &cartridge(&[0x0800_0100; 40]).data).unwrap();
        let e = GbaSource::open(&path).err().unwrap().to_string();
        assert!(e.contains("keine bekannten Daten"), "{e}");
        std::fs::write(&path, b"abc").unwrap();
        assert!(GbaSource::open(&path).is_err());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn namesakes_are_numbered() {
        let entry = |group: &str, name: &str| texture(group, String::new(), name.into(), Picture::Footprint(0));
        let mut list = [entry("a", "x"), entry("a", "y"), entry("a", "x"), entry("b", "x")];
        number_namesakes(&mut list);
        assert_eq!(list.map(|e| e.asset.name), ["x 1", "y", "x 2", "x"]);
    }
}
