//! The folder `PkmViewer` with the user's games and exports, and where it is.

use crate::batch::write as write_file;
use crate::english;
use crate::naming::{numbered, technical};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

pub const NAME: &str = "PkmViewer";
pub const SYSTEMS: [&str; 6] = ["gb", "gba", "nds", "3ds", "switch", "mobile"];

#[derive(Clone, Debug, PartialEq)]
pub struct Folders {
    pub root: PathBuf,
}

/// What the settings say
#[derive(Debug, PartialEq)]
pub enum Stored {
    /// First start
    Nothing,
    Found(Folders),
    /// Deleted, or on a drive that is not connected
    Missing(PathBuf),
}

impl Folders {
    /// Where the folder would be if the user chose `place`, which can also be
    /// an existing one itself
    pub fn at(place: &Path) -> Self {
        let own = place.file_name().is_some_and(|n| n.eq_ignore_ascii_case(NAME));
        Self { root: if own { place.to_owned() } else { place.join(NAME) } }
    }

    /// Creates what is missing and leaves everything else alone.
    pub fn create(&self) -> Result<()> {
        let systems = SYSTEMS.map(|s| self.games().join(s));
        for dir in systems.iter().chain([&self.exports()]) {
            fs::create_dir_all(dir).with_context(|| format!("{} lässt sich nicht anlegen", dir.display()))?;
        }
        Ok(())
    }

    pub fn games(&self) -> PathBuf {
        self.root.join("Games")
    }

    pub fn mobile(&self) -> PathBuf {
        self.games().join("mobile")
    }

    pub fn exports(&self) -> PathBuf {
        self.root.join("Export")
    }

    /// Downloaded pictures for the list of games
    pub fn keyarts(&self) -> PathBuf {
        self.root.join("Keyart")
    }

    /// Folder for everything exported from the game with this title, see
    /// `games::identify`. All versions of a game share it. The title of an
    /// unknown game is the name of its file, whose notes in parentheses, such
    /// as the version, are left out.
    pub fn export(&self, game: &str) -> PathBuf {
        let mut depth = 0;
        let plain: String = game
            .chars()
            .filter(|c| {
                depth += (*c == '(') as i32;
                let keep = depth == 0;
                depth = (depth - (*c == ')') as i32).max(0);
                keep
            })
            .collect();
        let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
        self.exports().join(technical(english::game(if plain.is_empty() { game } else { &plain })))
    }

    pub fn load(settings: &Path) -> Stored {
        match read(settings, "folder").as_str().map(PathBuf::from) {
            None => Stored::Nothing,
            Some(root) if root.is_dir() => Stored::Found(Self { root }),
            Some(root) => Stored::Missing(root),
        }
    }

    pub fn remember(&self, settings: &Path) -> Result<()> {
        write(settings, "folder", self.root.to_string_lossy().into())
    }
}

/// One of the settings, `Null` if it was never changed
pub fn read(settings: &Path, name: &str) -> Value {
    let all = fs::read(settings).ok().and_then(|d| serde_json::from_slice::<Value>(&d).ok());
    all.and_then(|v| v.get(name).cloned()).unwrap_or_default()
}

/// Changes one of the settings and leaves the others alone.
pub fn write(settings: &Path, name: &str, value: Value) -> Result<()> {
    let old = fs::read(settings).ok().and_then(|d| serde_json::from_slice::<Value>(&d).ok());
    let mut all = old.filter(Value::is_object).unwrap_or_else(|| json!({}));
    all[name] = value;
    write_file(settings, all.to_string().as_bytes())
}

/// File in the user's profile that remembers the choice
pub fn settings() -> PathBuf {
    let home = std::env::home_dir().unwrap_or_default();
    let dir = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or(home)
    } else if cfg!(target_os = "macos") {
        home.join("Library/Application Support")
    } else {
        std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from)
    };
    dir.join(NAME).join("settings.json")
}

/// Folder for what the viewer found out about games and can find out again
pub fn cache() -> Option<PathBuf> {
    let base = if cfg!(windows) { std::env::var_os("LOCALAPPDATA").map(PathBuf::from) } else { std::env::home_dir().map(|h| h.join(".cache")) };
    base.map(|b| b.join(NAME).join("Cache"))
}

/// The place offered first
pub fn suggestion() -> PathBuf {
    let home = std::env::home_dir().unwrap_or_default();
    Some(home.join("Documents")).filter(|d| d.is_dir()).unwrap_or(home)
}

/// Writes an exported file to its place below `dir`, such as
/// `sounds/music/title.wav`, and replaces an earlier one.
pub fn save(dir: &Path, file: &str, data: &[u8]) -> Result<PathBuf> {
    let path = dir.join(file);
    write_file(&path, data).map(|()| path)
}

/// Like `save`, but earlier files are kept and the new one gets a number.
pub fn save_new(dir: &Path, name: &str, extension: &str, data: &[u8]) -> Result<PathBuf> {
    for name in numbered(name.to_owned()) {
        let path = dir.join(format!("{name}.{extension}"));
        let folder = path.parent().unwrap_or(dir);
        fs::create_dir_all(folder).with_context(|| format!("{} lässt sich nicht anlegen", folder.display()))?;
        let mut file = match fs::File::create_new(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e).with_context(|| format!("{} lässt sich nicht speichern", path.display())),
        };
        if let Err(e) = file.write_all(data) {
            drop(file);
            let _ = fs::remove_file(&path);
            return Err(e).with_context(|| format!("{} lässt sich nicht speichern", path.display()));
        }
        return Ok(path);
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pkm-folders-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn creates_the_structure_and_finds_it_again() {
        let dir = temp("create");
        let settings = dir.join("profile/settings.json");
        assert_eq!(Folders::load(&settings), Stored::Nothing);
        let f = Folders::at(&dir);
        f.create().unwrap();
        fs::write(f.games().join("nds/a.nds"), "rom").unwrap();
        for d in ["Games/gb", "Games/gba", "Games/nds", "Games/3ds", "Games/switch", "Games/mobile", "Export"] {
            assert!(dir.join("PkmViewer").join(d).is_dir(), "{d}");
        }
        f.remember(&settings).unwrap();
        assert_eq!(Folders::load(&settings), Stored::Found(f.clone()));
        // Other settings do not get in the way.
        write(&settings, "text", json!(1.15)).unwrap();
        f.remember(&settings).unwrap();
        assert_eq!((read(&settings, "text"), read(&settings, "x")), (json!(1.15), Value::Null));
        assert_eq!(Folders::load(&settings), Stored::Found(f.clone()));
        // Choosing the folder itself does not nest another one, and nothing is lost.
        assert_eq!(Folders::at(&f.root), f);
        f.create().unwrap();
        assert_eq!(fs::read(f.games().join("nds/a.nds")).unwrap(), b"rom");
        fs::remove_dir_all(&f.root).unwrap();
        assert_eq!(Folders::load(&settings), Stored::Missing(f.root));
        fs::write(&settings, "{broken").unwrap();
        assert_eq!(Folders::load(&settings), Stored::Nothing);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn exports_are_sorted_by_game() {
        let f = Folders::at(Path::new("x"));
        let name = |game| f.export(game).file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(f.export("Pokémon Karmesin"), Path::new("x/PkmViewer/Export/pokemon_scarlet"));
        assert_eq!(name("Pokémon: Let’s Go, Evoli!"), "pokemon_lets_go_eevee");
        assert_eq!(name("Pokémon Omega Ruby (W) (v3.3.0)"), "pokemon_omega_ruby");
        assert_eq!(name("(Demo)"), "demo");
        assert_eq!(name("a: b)"), "a_b");
        assert_eq!(name(".."), "unnamed");
    }

    #[test]
    fn only_snapshots_are_kept() {
        let dir = temp("save");
        let names: Vec<_> = (0..3).map(|i| save_new(&dir, "snapshots/n", "png", &[i]).unwrap()).collect();
        assert_eq!(names, ["snapshots/n.png", "snapshots/n_2.png", "snapshots/n_3.png"].map(|n| dir.join(n)));
        assert_eq!(fs::read(&names[0]).unwrap(), [0]);
        for i in 0..2 {
            assert_eq!(save(&dir, "sounds/a/n.wav", &[i]).unwrap(), dir.join("sounds/a/n.wav"));
        }
        assert_eq!(fs::read(dir.join("sounds/a/n.wav")).unwrap(), [1]);
        assert_eq!(fs::read_dir(dir.join("sounds/a")).unwrap().count(), 1);
        fs::remove_dir_all(dir).unwrap();
    }
}
