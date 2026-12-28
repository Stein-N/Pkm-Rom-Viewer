//! Common interface to the assets of an opened game.

use crate::audio::Sound;
use crate::gamedata::Dataset;
use crate::gb::source::GbSource;
use crate::gba::source::GbaSource;
use crate::gfpak::source::GfpakSource;
use crate::katana::archive::Archive;
use crate::katana::source::KatanaSource;
use crate::masters::source::{self as masters, PackSource};
use crate::n3ds::source::N3dsSource;
use crate::nds::source::NdsSource;
use crate::scene::{Model, NamedClip, Texture};
use crate::switch::arceus::ArceusSource;
use crate::switch::source::SwitchSource;
use crate::unity::source::UnitySource;
use crate::world::{Collision, World};
use anyhow::{Result, bail};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum Kind {
    Model,
    Texture,
    Sound,
    World,
}

#[derive(Clone, Debug)]
pub struct Asset {
    pub kind: Kind,
    /// Category shown as a collapsible group.
    pub group: String,
    pub name: String,
    /// Technical location inside the ROM.
    pub path: String,
}

pub struct LoadedModel {
    pub model: Model,
    pub clips: Vec<NamedClip>,
    /// Names of alternative looks; empty if there is only one.
    pub variants: Vec<String>,
}

pub trait Source: Send + Sync {
    /// Length of one model unit in meters.
    fn unit(&self) -> f32;
    /// The same for worlds, where the two differ
    fn world_unit(&self) -> f32 {
        self.unit()
    }
    fn title(&self) -> String;
    fn platform(&self) -> &'static str;
    fn assets(&self) -> &[Asset];
    /// Text that has to accompany exported files
    fn credits(&self) -> Option<String> {
        None
    }
    fn load_model(&self, asset: usize, variant: usize) -> Result<LoadedModel>;
    fn load_textures(&self, asset: usize) -> Result<Vec<Texture>>;
    fn load_sound(&self, asset: usize) -> Result<Sound>;
    /// Whether there is `data`, which may take a moment to read
    fn has_data(&self) -> bool {
        false
    }
    /// Values, maps, texts and scripts, for games that are read so far
    fn data(&self) -> Option<Arc<Dataset>> {
        None
    }
    /// What one cannot walk through in a world that measures in meters
    fn load_collision(&self, _asset: usize) -> Result<Collision> {
        bail!("Für diese Karte gibt es keine Kollisionsdaten.")
    }
    fn load_world(&self, _asset: usize, _variant: usize) -> Result<World> {
        bail!("Für dieses Spiel gibt es noch keine Weltansicht.")
    }
}

/// Opens an NDS or 3DS ROM, an extracted Switch game directory or a model pack.
pub fn open(path: &Path) -> Result<Box<dyn Source>> {
    if path.is_dir() {
        if masters::is_pack(path) {
            return Ok(Box::new(PackSource::open(path)?));
        }
        if Archive::find(path).is_some() {
            return Ok(Box::new(KatanaSource::open(path)?));
        }
        if UnitySource::find(path).is_some() {
            return Ok(Box::new(UnitySource::open(path)?));
        }
        if ArceusSource::find(path).is_some() {
            return Ok(Box::new(ArceusSource::open(path)?));
        }
        if GfpakSource::find(path).is_some() {
            return Ok(Box::new(GfpakSource::open(path)?));
        }
        return Ok(Box::new(SwitchSource::open(path)?));
    }
    match path.extension().and_then(|e| e.to_str()).map(str::to_lowercase).as_deref() {
        Some("gb" | "gbc" | "sgb") => Ok(Box::new(GbSource::open(path)?)),
        Some("gba") => Ok(Box::new(GbaSource::open(path)?)),
        Some("nds" | "srl") => Ok(Box::new(NdsSource::open(path)?)),
        Some("cia" | "3ds" | "cci" | "cxi" | "app") => Ok(Box::new(N3dsSource::open(path)?)),
        Some("trpfd" | "trpfs") => {
            let dir = path.parent().and_then(|p| p.parent()).unwrap_or(path);
            Ok(Box::new(SwitchSource::open(dir)?))
        }
        Some("nsp" | "xci" | "nca") => {
            bail!("Verschlüsselte Switch-Container werden nicht unterstützt. Bitte den entpackten Spielordner (mit romfs) öffnen.")
        }
        _ => bail!("Unbekanntes Dateiformat"),
    }
}

/// Extensions recognized when looking for games.
const ROMS: [&str; 9] = ["gb", "gbc", "sgb", "gba", "nds", "cia", "3ds", "cci", "cxi"];

/// Platform of a game that is not open yet, judged by its file name.
pub fn platform_of(path: &Path) -> &'static str {
    let ext = path.extension().unwrap_or_default().to_ascii_lowercase();
    match ext.to_str() {
        _ if path.is_dir() && masters::is_pack(path) => masters::PLATFORM,
        _ if path.is_dir() => "Switch",
        Some("nds" | "srl") => "Nintendo DS",
        _ => "Nintendo 3DS",
    }
}

/// Finds games and model packs below `dir`.
pub fn discover(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), 0)];
    while let Some((d, depth)) = stack.pop() {
        if SwitchSource::find_arc(&d).is_some_and(|a| a != d) && d.join("romfs").is_dir() {
            found.push(d);
            continue;
        }
        let loose = [UnitySource::find, ArceusSource::find, GfpakSource::find].iter().any(|find| find(&d).is_some());
        // One level deeper there would be a folder per model.
        if loose || masters::is_pack(&d) || Archive::find(&d).is_some() {
            found.push(d);
            continue;
        }
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                if depth < 3 {
                    stack.push((p, depth + 1));
                }
            } else if p.extension().is_some_and(|e| ROMS.iter().any(|r| e.eq_ignore_ascii_case(r))) {
                found.push(p);
            }
        }
    }
    found.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_are_found_by_system() {
        let dir = std::env::temp_dir().join(format!("pkm-discover-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let files = [
            "nds/a.nds", "3ds/sub/b.CIA", "switch/Game/romfs/arc/data.trpfd", "mobile/Pack/89 N/N.pmx",
            "mobile/Pack/89 N/tex/x.nds", "nds/notes.txt", "switch/Pokopia/base/romfs/motor_asset_re/KIDS/root.rdb",
            "switch/Schild/romfs/bin/archive/a.gfpak", "switch/Arceus/romfs/bin/archive/a.gfpak", "switch/Arceus/romfs/bin/haxe/x",
            "switch/Diamant/romfs/Data/StreamingAssets/AssetAssistant/x",
        ];
        for f in files {
            std::fs::create_dir_all(dir.join(f).parent().unwrap()).unwrap();
            std::fs::write(dir.join(f), "").unwrap();
        }
        assert_eq!(discover(&dir), ["3ds/sub/b.CIA", "mobile/Pack", "nds/a.nds", "switch/Arceus", "switch/Diamant", "switch/Game", "switch/Pokopia", "switch/Schild"].map(|p| dir.join(p)));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
