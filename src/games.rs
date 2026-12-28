//! What is known about a game before it is opened: title, console, year, and
//! whether it can be read at all. Only looks at headers, so a whole folder of
//! games is identified at once.

use crate::bytes::Bytes;
use crate::katana::archive::Archive;
use crate::masters::source as masters;
use crate::n3ds;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum System {
    Gb,
    Gba,
    Ds,
    N3ds,
    Switch,
    Switch2,
    Mobile,
}

impl System {
    pub const ALL: [Self; 7] = [Self::Gb, Self::Gba, Self::Ds, Self::N3ds, Self::Switch, Self::Switch2, Self::Mobile];

    pub fn label(self) -> &'static str {
        match self {
            Self::Gb => "Game Boy",
            Self::Gba => "Game Boy Advance",
            Self::Ds => "Nintendo DS",
            Self::N3ds => "Nintendo 3DS",
            Self::Switch => "Nintendo Switch",
            Self::Switch2 => "Nintendo Switch 2",
            Self::Mobile => "Smartphone",
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum State {
    Ready,
    /// Needs the keys of the console, which the program does not have
    Encrypted,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Info {
    pub path: PathBuf,
    pub title: String,
    pub system: System,
    /// Product code or title id, if there is one
    pub code: String,
    /// Year of the first release, of the games in the table
    pub year: Option<u16>,
    pub state: State,
}

/// Product code without its region or title id, German title, year. DS and 3DS
/// games of one language have the same first three letters everywhere. Game Boy
/// games are known by their internal name.
const KNOWN: [(&str, &str, u16); 44] = [
    ("POKEMON RED", "Pokémon Rote Edition", 1996),
    ("POKEMON BLUE", "Pokémon Blaue Edition", 1996),
    ("POKEMON YELLOW", "Pokémon Gelbe Edition", 1998),
    ("POKEMON_GLD", "Pokémon Goldene Edition", 1999),
    ("POKEMON_SLV", "Pokémon Silberne Edition", 1999),
    ("PM_CRYSTAL", "Pokémon Kristall-Edition", 2000),
    ("AXV", "Pokémon Rubin-Edition", 2002),
    ("AXP", "Pokémon Saphir-Edition", 2002),
    ("BPR", "Pokémon Feuerrote Edition", 2004),
    ("BPG", "Pokémon Blattgrüne Edition", 2004),
    ("BPE", "Pokémon Smaragd-Edition", 2004),
    ("ADA", "Pokémon Diamant-Edition", 2006),
    ("APA", "Pokémon Perl-Edition", 2006),
    ("CPU", "Pokémon Platin-Edition", 2008),
    ("IPK", "Pokémon Goldene Edition HeartGold", 2009),
    ("IPG", "Pokémon Silberne Edition SoulSilver", 2009),
    ("IRB", "Pokémon Schwarze Edition", 2010),
    ("IRA", "Pokémon Weiße Edition", 2010),
    ("IRE", "Pokémon Schwarze Edition 2", 2012),
    ("IRD", "Pokémon Weiße Edition 2", 2012),
    ("EKJ", "Pokémon X", 2013),
    ("EK2", "Pokémon Y", 2013),
    ("ECR", "Pokémon Omega Rubin", 2014),
    ("ECL", "Pokémon Alpha Saphir", 2014),
    ("BND", "Pokémon Sonne", 2016),
    ("BNE", "Pokémon Mond", 2016),
    ("A2A", "Pokémon Ultrasonne", 2017),
    ("A2B", "Pokémon Ultramond", 2017),
    ("010003F003A34000", "Pokémon: Let’s Go, Pikachu!", 2018),
    ("0100187003A36000", "Pokémon: Let’s Go, Evoli!", 2018),
    ("0100ABF008968000", "Pokémon Schwert", 2019),
    ("01008DB008C2C000", "Pokémon Schild", 2019),
    ("0100000011D90000", "Pokémon Strahlender Diamant", 2021),
    ("010018E011D92000", "Pokémon Leuchtende Perle", 2021),
    ("01001F5010DFA000", "Pokémon-Legenden: Arceus", 2022),
    ("0100A3D008C5C000", "Pokémon Karmesin", 2022),
    ("01008F6008C5E000", "Pokémon Purpur", 2022),
    ("0100F43008C44000", "Pokémon-Legenden: Z-A", 2025),
    // Title ids of the 3DS games, readable in encrypted files as well
    ("0004000000055D00", "EKJA", 0),
    ("0004000000055E00", "EK2A", 0),
    ("0004000000164800", "BNDA", 0),
    ("0004000000175E00", "BNEA", 0),
    ("00040000001B5000", "A2AA", 0),
    ("00040000001B5100", "A2BA", 0),
];

fn known(code: &str) -> Option<(&'static str, u16)> {
    // "CTR-P-ECRA"
    let id = code.rsplit('-').next()?;
    let id = if id.len() == 4 { id.get(..3)? } else { id };
    KNOWN.iter().find(|k| k.0 == id).map(|k| (k.1, k.2))
}

/// Judges a game file, an extracted game or a model pack.
pub fn identify(path: &Path) -> Info {
    let ext = path.extension().unwrap_or_default().to_ascii_lowercase();
    let (system, code, state) = match ext.to_str() {
        _ if path.is_dir() && masters::is_pack(path) => (System::Mobile, String::new(), State::Ready),
        _ if path.is_dir() && Archive::find(path).is_some() => (System::Switch2, title_id(path).unwrap_or_default(), State::Ready),
        _ if path.is_dir() => (System::Switch, title_id(path).unwrap_or_default(), State::Ready),
        Some("gb" | "gbc" | "sgb") => (System::Gb, gb_name(path).unwrap_or_default(), State::Ready),
        Some("gba") => (System::Gba, part(path, 0xAC, 4).map(ascii).unwrap_or_default(), State::Ready),
        Some("nds" | "srl") => (System::Ds, part(path, 12, 4).map(ascii).unwrap_or_default(), State::Ready),
        _ => {
            let (code, readable) = n3ds::rom::identify(path);
            let code = known(&code).filter(|k| k.1 == 0).map_or(code, |k| k.0.to_owned());
            (System::N3ds, code, if readable { State::Ready } else { State::Encrypted })
        }
    };
    let entry = known(&code);
    let title = match (entry, system) {
        (Some(k), _) => k.0.to_owned(),
        (None, System::Switch2) => "Pokémon Pokopia".into(),
        _ => display_name(path),
    };
    Info { path: path.to_owned(), title, system, code, year: entry.map(|k| k.1), state }
}

/// Bytes at the start of a file
fn part(path: &Path, at: u64, len: usize) -> Option<Vec<u8>> {
    let mut f = File::open(path).ok()?;
    f.seek(SeekFrom::Start(at)).ok()?;
    let mut out = vec![0; len];
    f.read_exact(&mut out).ok()?;
    Some(out)
}

/// Internal name. Color games have a product code right behind it.
fn gb_name(path: &Path) -> Option<String> {
    let d = part(path, 0x134, 16)?;
    let name: String = d.iter().map_while(|&b| (b.is_ascii_graphic() || b == b' ').then_some(b as char)).collect();
    let known = KNOWN.iter().find(|k| k.0.len() > 4 && name.starts_with(k.0));
    Some(known.map_or(name, |k| k.0.to_owned()))
}

fn ascii(d: Vec<u8>) -> String {
    d.into_iter().filter(u8::is_ascii_graphic).map(char::from).collect()
}

/// From the description of the program, which every extracted game has
fn title_id(dir: &Path) -> Option<String> {
    let file = ["exefs/main.npdm", "base/exefs/main.npdm"].map(|p| dir.join(p));
    let d = file.iter().find_map(|p| std::fs::read(p).ok())?;
    let info = d.u32_at(0x70).ok()? as usize;
    Some(format!("{:016X}", d.u64_at(info + 0x10).ok()?))
}

/// Name by the file, also used for the folder with the exports of a game
pub fn display_name(p: &Path) -> String {
    let info = std::fs::read_to_string(p.join("info.txt")).unwrap_or_default();
    let name = info.lines().find_map(|l| l.strip_prefix("Name:")).map(|n| n.trim().to_owned());
    if let Some(n) = name {
        return n;
    }
    let stem = p.file_stem().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned());
    match tidy(&stem) {
        // Folders that are only called by their title id
        t if t.is_empty() && Archive::find(p).is_some() => "Pokopia".into(),
        t if t.is_empty() => stem,
        t => t,
    }
}

/// "000400000011C400 Name (CTR-P-ECRA) (W) (v3.3.0).standard" -> "Name (W) (v3.3.0)"
fn tidy(stem: &str) -> String {
    let stem = stem.trim_end_matches(".standard").trim_end_matches("-decrypted").replace('_', " ");
    let words = stem.split(' ').filter(|w| {
        let title_id = w.len() == 16 && w.bytes().all(|b| b.is_ascii_hexdigit());
        !title_id && !w.starts_with("(CTR-")
    });
    words.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_names_are_tidy() {
        assert_eq!(tidy("000400000011C400 Omega Ruby (CTR-P-ECRA) (W) (v3.3.0).standard"), "Omega Ruby (W) (v3.3.0)");
        assert_eq!(tidy("Pokemon_Black"), "Pokemon Black");
    }

    #[test]
    fn games_are_known_by_their_code() {
        assert_eq!(known("IRBD"), Some(("Pokémon Schwarze Edition", 2010)));
        assert_eq!(known("CTR-P-ECRA"), Some(("Pokémon Omega Rubin", 2014)));
        assert_eq!(known("0100A3D008C5C000"), Some(("Pokémon Karmesin", 2022)));
        assert_eq!((known("XXXX"), known("")), (None, None));
    }

    #[test]
    fn games_are_identified_by_their_headers() {
        let dir = std::env::temp_dir().join(format!("pkm-games-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Game/exefs")).unwrap();
        let mut gb = vec![0; 0x150];
        gb[0x134..0x143].copy_from_slice(b"POKEMON_GLDAAUE");
        std::fs::write(dir.join("g.gbc"), gb).unwrap();
        let i = identify(&dir.join("g.gbc"));
        assert_eq!((i.title.as_str(), i.code.as_str(), i.system), ("Pokémon Goldene Edition", "POKEMON_GLD", System::Gb));
        let mut gba = vec![0; 0xC0];
        gba[0xAC..0xB0].copy_from_slice(b"BPRE");
        std::fs::write(dir.join("f.gba"), gba).unwrap();
        assert_eq!(identify(&dir.join("f.gba")).title, "Pokémon Feuerrote Edition");
        std::fs::write(dir.join("a.nds"), b"POKEMON B\0\0\0IRBD").unwrap();
        let i = identify(&dir.join("a.nds"));
        assert_eq!((i.title.as_str(), i.system, i.year, i.state), ("Pokémon Schwarze Edition", System::Ds, Some(2010), State::Ready));
        // The program description, with the title id behind an offset
        let mut npdm = vec![0; 0xA0];
        npdm[0x70] = 0x80;
        npdm[0x90..0x98].copy_from_slice(&0x0100_ABF0_0896_8000u64.to_le_bytes());
        std::fs::write(dir.join("Game/exefs/main.npdm"), npdm).unwrap();
        let i = identify(&dir.join("Game"));
        assert_eq!((i.title.as_str(), i.system), ("Pokémon Schwert", System::Switch));
        // An encrypted CIA still says which game it is.
        let mut cia = vec![0; 0x2600];
        cia[..4].copy_from_slice(&0x2020u32.to_le_bytes());
        cia[16..20].copy_from_slice(&0x200u32.to_le_bytes());
        cia[0x2040 + 0x18C..0x2040 + 0x194].copy_from_slice(&0x0004_0000_0005_5D00u64.to_be_bytes());
        std::fs::write(dir.join("x.cia"), cia).unwrap();
        let i = identify(&dir.join("x.cia"));
        assert_eq!((i.title.as_str(), i.code.as_str(), i.state), ("Pokémon X", "EKJA", State::Encrypted));
        std::fs::write(dir.join("Foo_1.nds"), b"").unwrap();
        assert_eq!(identify(&dir.join("Foo_1.nds")).title, "Foo 1");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
