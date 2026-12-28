//! What the 2D graphics of Pokémon Black and White show: categories, names
//! and colors that only the program knows.

use super::g2d::Layout;
use super::gen4::{self, Names};
use super::roles;
use super::rom::{Rom, narc};
use crate::cast::readable;
use crate::text;
use std::collections::HashMap;

pub const SPRITES: [&str; 2] = ["a/0/0/4", "a/0/5/2"];
const ICONS: &str = "a/0/0/7";
const ITEMS: &str = "a/0/2/5";
const TRAINERS: &str = "a/0/7/2";
const BACKS: &str = "a/0/6/4";
const FOOTPRINTS: &str = "a/1/6/7";
/// Files per Pokémon in the sprite archives; palettes are at 18 and 19.
const SPRITE_STRIDE: usize = 20;
/// Files per trainer; the last one is the palette.
const TRAINER_STRIDE: usize = 8;
const FIRST_ICON: usize = 7;
const FIRST_FOOTPRINT: usize = 5;

/// Category of the graphics in an archive and what to call them.
const SHELVES: [(&str, &str, &str); 105] = [
    ("a/0/0/0", "Overlay · Fenster & Schrift", "Schrift"),
    ("a/0/0/1", "Overlay · Fenster & Schrift", "Ladezeichen"),
    ("a/0/0/4", "Pokémon-Sprites", ""),
    ("a/0/0/5", "Overlay · Fenster & Schrift", "Fenster"),
    ("a/0/0/7", "Pokémon-Icons", ""),
    ("a/0/1/1", "Overlay · Kampf", "Kampf"),
    ("a/0/1/4", "Karten-Texturen", "Karte"),
    ("a/0/2/2", "Overlay · Fenster & Schrift", "Fenster unten"),
    ("a/0/2/5", "Items", ""),
    ("a/0/2/6", "Titelbild & Intro", "Titelbild"),
    ("a/0/2/7", "Titelbild & Intro", "Startmenü"),
    ("a/0/2/8", "Overlay · C-Gear & Funk", "Funk"),
    ("a/0/2/9", "Overlay · C-Gear & Funk", "Infrarot"),
    ("a/0/3/0", "Overlay · C-Gear & Funk", "C-Gear"),
    ("a/0/3/1", "Overworld-Sprites", "Spielfigur"),
    ("a/0/3/2", "Overworld-Sprites", "Kontaktebene"),
    ("a/0/4/1", "Trainer", "Kontaktebene"),
    ("a/0/4/5", "Musical", "Requisite"),
    ("a/0/4/6", "Musical", "Musical"),
    ("a/0/4/7", "Musical", "Umkleide"),
    ("a/0/4/9", "Overworld-Sprites", ""),
    ("a/0/5/0", "Overlay · C-Gear & Funk", "C-Gear-Anzeige"),
    ("a/0/5/2", "Pokémon-Sprites (zweiter Satz)", ""),
    ("a/0/5/5", "Typen, Status & Bänder", "Typ (japanisch)"),
    ("a/0/5/6", "Effekte · Wetter", "Wetter"),
    ("a/0/6/4", "Trainer (Rückseite)", ""),
    ("a/0/7/0", "Karten-Texturen", "Bewegter Boden"),
    ("a/0/7/1", "Overlay · Menüs", "Hauptmenü"),
    ("a/0/7/2", "Trainer", ""),
    ("a/0/7/5", "Effekte · Feld", ""),
    ("a/0/7/7", "Overlay · Menüs", "Beutel"),
    ("a/0/7/8", "Typen, Status & Bänder", "Bericht"),
    ("a/0/8/3", "Typen, Status & Bänder", "Symbol"),
    ("a/0/8/5", "Overlay · Menüs", "Stadtplan"),
    ("a/0/9/4", "Effekte · Tausch & Entwicklung", "Szene"),
    ("a/0/9/5", "Effekte · Attacken", "Hintergrund"),
    ("a/1/1/6", "Overlay · PC-Boxen", "Box"),
    ("a/1/1/8", "Overlay · PC-Boxen", "PC"),
    ("a/1/2/0", "Overlay · Viso-Caster", "Viso-Caster"),
    ("a/1/3/0", "Umgebung", ""),
    ("a/1/3/1", "Overlay · Viso-Caster", "Anruf"),
    ("a/1/4/2", "Minispiele", "Minispiel"),
    ("a/1/4/3", "Overlay · Traumwelt", "Traumwelt"),
    ("a/1/5/1", "Overlay · Jahreszeiten", "Jahreszeit"),
    ("a/1/5/5", "Overlay · Briefe", "Brief"),
    ("a/1/5/9", "Overlay · Pokédex", "Pokédex"),
    ("a/1/6/7", "Pokémon-Fußabdrücke", ""),
    ("a/1/7/0", "Trainer", "Musical-Publikum"),
    ("a/1/7/3", "Overlay · Sprechblasen", "Sprechblase"),
    ("a/1/7/6", "Gebäude-Texturen (außen)", ""),
    ("a/1/7/7", "Gebäude-Texturen (innen)", ""),
    ("a/1/8/0", "Trainer-Porträts", "Porträt"),
    ("a/1/8/1", "Overlay · Kampf", "Zahlen"),
    ("a/1/8/2", "Overlay · C-Gear & Funk", "Weltkarte"),
    ("a/1/8/7", "Zwischensequenzen", "Szene"),
    ("a/1/8/8", "Zwischensequenzen", "Szene"),
    ("a/1/9/1", "Overlay · Menüs", "Menü 1/9/1"),
    ("a/2/0/0", "Overlay · Urkunden", "Schrift"),
    ("a/2/0/1", "Overlay · Urkunden", "Urkunde"),
    ("a/2/0/2", "Overlay · Urkunden", "Abzeichen"),
    ("a/2/0/5", "Zwischensequenzen", "Starter-Auswahl"),
    ("a/2/1/3", "Overlay · Menüs", "Karte 2/1/3"),
    ("a/2/2/0", "Titelbild & Intro", "Ende"),
    ("a/2/2/3", "Titelbild & Intro", "Abspann"),
    ("titledemo.narc", "Titelbild & Intro", "Diamant & Perl"),
    ("skb.narc", "Overlay · Fenster & Schrift", "Tastatur"),
    ("soundstatus.narc", "Overlay · Menüs", "Tonanzeige"),
    ("a/1/3/9", "Overlay · C-Gear & Funk", "DS-Download"),
    ("a/1/4/0", "Overlay · C-Gear & Funk", "Funk 1/4/0"),
    ("a/1/4/1", "Overlay · C-Gear & Funk", "Funk 1/4/1"),
    ("a/1/3/7", "Overlay · C-Gear & Funk", "Freunde"),
    ("a/1/4/4", "Overlay · C-Gear & Funk", "Funk 1/4/4"),
    ("a/0/4/0", "Overlay · Menüs", "Trainerpass"),
    ("a/0/3/4", "Overlay · C-Gear & Funk", "Geschenk"),
    ("a/0/8/8", "Overlay · Menüs", "Menü 0/8/8"),
    ("a/0/3/3", "Overlay · C-Gear & Funk", "Verbindung"),
    ("a/0/3/5", "Overlay · C-Gear & Funk", "Übertragung"),
    ("a/0/3/9", "Overlay · Menüs", "Menü 0/3/9"),
    ("a/0/4/3", "Overlay · C-Gear & Funk", "Begrüßung"),
    ("a/0/4/4", "Minispiele", "Countdown"),
    ("a/0/5/4", "Overlay · Menüs", "Menü 0/5/4"),
    ("a/0/5/9", "Overlay · Fenster & Schrift", "Zahleneingabe"),
    ("a/0/6/3", "Overlay · Menüs", "Menü 0/6/3"),
    ("a/0/6/8", "Entwickler-Werkzeuge", "Kameraeinstellung"),
    ("a/0/7/6", "Overlay · Menüs", "Team"),
    ("a/0/8/9", "Overlay · C-Gear & Funk", "Aktivitäten"),
    ("a/0/9/6", "Overlay · Menüs", "Menü 0/9/6"),
    ("a/0/9/9", "Overlay · Kampf", "Beutel"),
    ("a/1/0/0", "Overlay · Kampf", "Team"),
    ("a/1/0/2", "Effekte · Tausch & Entwicklung", "Tausch"),
    ("a/1/0/3", "Effekte · Tausch & Entwicklung", "Tausch-Szene"),
    ("a/1/0/4", "Effekte · Tausch & Entwicklung", "Infrarot-Szene"),
    ("a/1/0/6", "Overlay · Menüs", "Pummeluff"),
    ("a/1/3/3", "Overlay · C-Gear & Funk", "Funk 1/3/3"),
    ("a/1/6/1", "Titelbild & Intro", "Vorspann"),
    ("a/1/6/4", "Titelbild & Intro", "Copyright"),
    ("a/1/7/2", "Overlay · Viso-Caster", "Zeichnen"),
    ("a/1/8/3", "Minispiele", "Eier-Spiel"),
    ("a/1/8/4", "Minispiele", "Start"),
    ("a/1/8/9", "Effekte · Tausch & Entwicklung", "Entwicklung"),
    ("a/1/9/2", "Overlay · Menüs", "Menü 1/9/2"),
    ("a/1/9/7", "Overlay · C-Gear & Funk", "Weltkugel"),
    ("a/2/0/6", "Overlay · Menüs", "Metro-Karte"),
    ("a/2/1/6", "Overlay · Kampf", "Einleitung"),
    ("a/2/3/4", "Overlay · Fenster & Schrift", "Fehlermeldung"),
];

/// Category of all other archives
const UNKNOWN: &str = "Overlay · Weitere";

/// Colors of a graphic.
#[derive(Clone, Copy, Debug)]
pub enum Colors {
    /// Palette member, followed by one for the shiny variant
    Pair(usize),
    /// Palette member and the group of 16 colors in it
    Bank(usize, u8),
}

impl Colors {
    pub fn sets(self) -> Vec<(usize, u8, &'static str)> {
        match self {
            Self::Pair(p) => vec![(p, 0, "Normal"), (p + 1, 0, "Schillernd")],
            Self::Bank(p, b) => vec![(p, b, "Grafik")],
        }
    }
}

pub struct Entry {
    pub group: String,
    pub name: String,
    /// Colors and arrangement, if they are known
    pub look: Option<(Colors, Layout)>,
}

/// Bank of the label of each type: normal, fighting, flying, poison, ground,
/// rock, bug, ghost, steel, fire, water, grass, electric, psychic, ice,
/// dragon, dark, five contest categories, status, physical and special.
const TYPES: [(u8, &str); 25] = [
    (0, "Normal"), (0, "Kampf"), (1, "Flug"), (1, "Gift"), (0, "Boden"), (0, "Gestein"), (2, "Käfer"), (1, "Geist"),
    (0, "Stahl"), (0, "Feuer"), (1, "Wasser"), (2, "Pflanze"), (0, "Elektro"), (1, "Psycho"), (1, "Eis"),
    (2, "Drache"), (0, "Unlicht"), (0, "Coolness"), (1, "Schönheit"), (1, "Anmut"), (2, "Klugheit"), (0, "Stärke"),
    (0, "Status"), (0, "Physisch"), (1, "Speziell"),
];
/// The Japanese labels follow the alphabet: index into `TYPES`, `None` for ???.
const JAPANESE: [Option<usize>; 26] = [
    Some(18), Some(19), Some(15), Some(12), Some(13), Some(16), Some(1), Some(9), Some(2), Some(7), Some(4), Some(14),
    Some(6), Some(20), Some(11), Some(0), Some(3), None, Some(5), Some(8), Some(21), Some(17), Some(10), Some(23),
    Some(22), Some(24),
];

/// The tables for the generation of a game
pub enum Guide {
    /// Diamond to SoulSilver
    Fourth(Names),
    /// Black, White and their sequels
    Fifth(Gallery),
}

impl Guide {
    pub fn read(rom: &Rom) -> Option<Self> {
        match rom.code.get(..3)? {
            "ADA" | "APA" | "CPU" | "IPK" | "IPG" => Some(Self::Fourth(Names::read(rom))),
            "IRB" | "IRA" | "IRE" | "IRD" => Some(Self::Fifth(Gallery::read(rom))),
            _ => None,
        }
    }

    pub fn entry(&self, path: &str, role: &str, k: usize) -> Entry {
        match self {
            Self::Fourth(n) => n.entry(path, role, k),
            // Archives the earlier games lack
            Self::Fifth(_) if role.starts_with('?') => {
                let (group, label) = roles::new(role, false).unwrap_or((UNKNOWN, ""));
                let label = if label.is_empty() { format!("Grafik {} ·", path.trim_start_matches("a/")) } else { label.into() };
                Entry { group: group.into(), name: format!("{label} {k:04}"), look: None }
            }
            Self::Fifth(g) => g.entry(role, k),
        }
    }

    /// Category and name of a set of textures, given the name of its first one
    pub fn set(&self, role: &str, k: usize, first: &str, count: usize) -> (String, String) {
        let (group, label) = match self {
            Self::Fourth(_) => gen4::shelf(role).map_or((String::new(), ""), |s| (s.0.into(), s.1)),
            Self::Fifth(_) => roles::new(role, false).map_or_else(|| shelf(role), |n| (n.0.into(), n.1)),
        };
        let name = match label {
            "" => format!("{k:04} {first}"),
            label if count > 1 => format!("{label} {k:04} · {count} Texturen"),
            label => format!("{label} {k:04}"),
        };
        (group, name)
    }

    /// Names of the Pokémon and the moves
    pub fn names(self) -> (Vec<String>, Vec<String>) {
        match self {
            Self::Fourth(n) => (n.species, n.moves),
            Self::Fifth(g) => (g.species, g.moves),
        }
    }
}

#[derive(Default)]
pub struct Gallery {
    pub species: Vec<String>,
    pub moves: Vec<String>,
    /// Item graphic -> palette and name
    items: HashMap<usize, (usize, String)>,
    classes: Vec<String>,
    /// Bank per Pokémon, for females in the upper half of each byte
    icons: Vec<u8>,
    /// Number of files before the first icon
    first_icon: usize,
}

impl Gallery {
    pub fn read(rom: &Rom) -> Self {
        let archive = |p: &str| narc(rom.data(rom.find_role(p)?)).ok();
        let texts: Vec<Vec<String>> =
            archive("a/0/0/2").unwrap_or_default().iter().filter_map(|m| text::lines(m).ok()).collect();
        let find = |at: usize, words: &[&str]| -> Vec<String> {
            texts.iter().find(|l| l.get(at).is_some_and(|w| words.contains(&w.as_str()))).cloned().unwrap_or_default()
        };
        // The species list starts with an egg-like filler entry; the place of
        // all lists differs by game.
        let starters = [["Bisasam", "Bisaknosp"], ["Bulbasaur", "Ivysaur"], ["Bulbizarre", "Herbizarre"]];
        let species = texts.iter().find(|l| l.len() > 600 && starters.iter().any(|s| l[1] == s[0] && l[2] == s[1]));
        let mut out = Self {
            species: species.cloned().unwrap_or_default(),
            classes: find(2, &["Teenager", "Youngster"]),
            moves: find(1, &["Pfund", "Pound"]),
            ..Self::default()
        };
        let first = archive(ICONS).and_then(|l| l.iter().position(|m| m.starts_with(b"RGCN")));
        out.first_icon = first.unwrap_or(FIRST_ICON);
        let Ok(program) = rom.program() else { return out };
        if let Some(at) = program.windows(ICON_BANKS.len()).position(|w| w == ICON_BANKS) {
            out.icons = program[at..].to_vec();
            out.icons.truncate(FIRST_ICON + 800);
        }
        let names = texts.iter().find(|l| l.len() > 500 && ["Meisterball", "Master Ball"].contains(&l[1].as_str()));
        if let (Some(names), Some(members)) = (names, archive(ITEMS)) {
            let kind = |i: usize, magic: &[u8]| {
                members.get(i).is_some_and(|m| m.starts_with(magic) || m.get(5..9) == Some(magic))
            };
            let pairs = item_table(&program, names.len(), 4, |g, p| kind(g, b"RGCN") && kind(p, b"RLCN"));
            for (i, (graphic, palette)) in pairs.into_iter().enumerate().skip(1) {
                if names.get(i).is_some_and(|n| readable(n)) {
                    let more = &mut out.items.entry(graphic).or_insert_with(|| (palette, format!("{i:03} {}", names[i]))).1;
                    // Items with the same picture, such as machines
                    if !more.ends_with(&names[i]) && !more.ends_with('…') {
                        *more += " …";
                    }
                }
            }
        }
        out
    }

    /// Entry for member `k` of an archive.
    pub fn entry(&self, path: &str, k: usize) -> Entry {
        let (group, label) = shelf(path);
        let sprite = |stride: usize, last: usize| k / stride * stride + last;
        let (name, look) = match path {
            _ if SPRITES.contains(&path) => {
                (Some(self.sprite_name(k)), Some((Colors::Pair(sprite(SPRITE_STRIDE, 18)), Layout::Sprite)))
            }
            TRAINERS | BACKS => {
                let what = if k % TRAINER_STRIDE == 0 { "" } else { " (Teile)" };
                let id = k / TRAINER_STRIDE;
                let class = self.classes.get(trainer_class(id)).filter(|_| path == TRAINERS);
                let class = class.map(|c| c.replace("\u{2486}\u{2487}", "PKMN"));
                let name = format!("{id:03} {}{what}", class.unwrap_or_else(|| "Trainer".into()));
                (Some(name), Some((Colors::Bank(sprite(TRAINER_STRIDE, 7), 0), Layout::Sprite)))
            }
            ICONS if k >= self.first_icon => {
                let (id, female) = ((k - self.first_icon) / 2, (k - self.first_icon) % 2 == 1);
                let bank = self.icons.get(id).map_or(0, |b| if female { b >> 4 } else { b & 15 });
                let name = format!("{}{}", self.pokemon(id), if female { " ♀" } else { "" });
                (Some(name), Some((Colors::Bank(0, bank), Layout::Rows)))
            }
            ITEMS => match self.items.get(&k) {
                Some((palette, name)) => (Some(name.clone()), Some((Colors::Bank(*palette, 0), Layout::Rows))),
                None => (Some(format!("Weitere Grafik {k:04}")), None),
            },
            FOOTPRINTS if k >= FIRST_FOOTPRINT => (Some(self.pokemon(k - FIRST_FOOTPRINT)), None),
            "a/0/8/3" if (34..59).contains(&k) => {
                let (bank, name) = TYPES[k - 34];
                (Some(format!("Typ {k:04} {name}")), Some((Colors::Bank(33, bank), Layout::Label)))
            }
            "a/0/8/3" if (112..137).contains(&k) => (Some(format!("Ball {:02}", k - 111)), None),
            "a/0/5/5" if k < 29 => {
                let (bank, name) = JAPANESE[if k < 23 { k } else { k.saturating_sub(3) }].map_or((2, "???"), |i| TYPES[i]);
                (Some(format!("Typ {k:04} {name} (japanisch)")), Some((Colors::Bank(25, bank), Layout::Label)))
            }
            _ => (None, None),
        };
        let name = name.unwrap_or_else(|| match label {
            // Several archives share the category without a name.
            "" if group == UNKNOWN => format!("Grafik {} · {k:04}", path.strip_prefix("a/").unwrap_or(path)),
            "" => format!("Grafik {k:04}"),
            l => format!("{l} {k:04}"),
        });
        Entry { group, name, look }
    }

    fn pokemon(&self, id: usize) -> String {
        match self.species.get(id).filter(|n| readable(n)) {
            Some(n) => format!("{id:03} {n}"),
            None if id == 0 => "000 Unbekannt".into(),
            None => format!("{id:03} Form"),
        }
    }

    fn sprite_name(&self, k: usize) -> String {
        let (id, slot) = (k / SPRITE_STRIDE, k % SPRITE_STRIDE);
        let side = if slot < 9 { "vorne" } else { "hinten" };
        let what = match slot % 9 {
            0 => "",
            1 => " ♀",
            2 => " (Teile)",
            3 => " (Teile ♀)",
            _ => " (Extra)",
        };
        format!("{} – {side}{what}", self.pokemon(id))
    }
}

/// Category of the textures in an archive and what to call them.
pub fn shelf(path: &str) -> (String, &'static str) {
    match SHELVES.iter().find(|s| s.0 == path) {
        Some((_, group, label)) => ((*group).to_owned(), label),
        None => (UNKNOWN.into(), ""),
    }
}

/// Start of the table with the banks of the Pokémon icons.
const ICON_BANKS: [u8; 17] =
    [0, 0x11, 0x11, 0x11, 0, 0, 0, 0, 0x22, 0x22, 0x11, 0x11, 0, 0x11, 0x22, 0x22, 0];

/// The program lists graphic and palette of every item. Finds that table by
/// its content. Each entry has `stride` bytes.
pub fn item_table(program: &[u8], count: usize, stride: usize, valid: impl Fn(usize, usize) -> bool) -> Vec<(usize, usize)> {
    let pair = |d: &[u8]| (u16::from_le_bytes([d[0], d[1]]) as usize, u16::from_le_bytes([d[2], d[3]]) as usize);
    let mut best: Vec<(usize, usize)> = Vec::new();
    for shift in (0..stride).step_by(2) {
        let mut run = Vec::new();
        for d in program.get(shift..).unwrap_or(&[]).chunks_exact(stride).map(pair) {
            if valid(d.0, d.1) {
                run.push(d);
                continue;
            }
            if run.len() > best.len() {
                best = std::mem::take(&mut run);
            }
            run.clear();
        }
    }
    // Anything much shorter is a coincidence.
    if best.len() + 40 < count { Vec::new() } else { best }
}

/// Class of the trainer with a picture. Two classes have no picture, and the
/// last pictures belong to special opponents.
pub fn trainer_class(picture: usize) -> usize {
    match picture {
        0..47 => picture,
        47..91 => picture + 1,
        91 => 100,
        n => n + 10,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_table_is_the_longest_run() {
        let list: Vec<u16> = vec![9, 9, 1, 2, 9, 9, 1, 2, 3, 4, 1, 2, 9, 9];
        let program: Vec<u8> = list.iter().flat_map(|v| v.to_le_bytes()).collect();
        let valid = |g: usize, p: usize| g < 5 && p == g + 1;
        assert_eq!(item_table(&program, 3, 4, valid), [(1, 2), (3, 4), (1, 2)]);
        assert!(item_table(&program, 100, 4, valid).is_empty());
    }

    #[test]
    fn names_say_what_a_graphic_shows() {
        let g = Gallery {
            species: vec!["-".into(), "Bisasam".into()],
            moves: Vec::new(),
            items: [(4, (5, "001 Meisterball".into()))].into(),
            classes: (0..105).map(|i| format!("\u{2486}\u{2487}-Klasse {i}")).collect(),
            icons: vec![0, 0x21],
            first_icon: FIRST_ICON,
        };
        let name = |p, k| g.entry(p, k).name;
        assert_eq!(name(SPRITES[0], 20 + 11), "001 Bisasam – hinten (Teile)");
        assert_eq!(name(ICONS, 10), "001 Bisasam ♀");
        assert_eq!(name(ITEMS, 4), "001 Meisterball");
        assert_eq!(name(TRAINERS, 8 * 48), "048 PKMN-Klasse 49");
        assert_eq!(name("a/0/8/3", 43), "Typ 0043 Feuer");
        assert!(matches!(g.entry(ICONS, 10).look, Some((Colors::Bank(0, 2), _))));
        assert!(matches!(g.entry(ICONS, 9).look, Some((Colors::Bank(0, 1), _))));
        assert_eq!(g.entry("a/9/9/9", 3).group, "Overlay · Weitere");
    }
}
