//! Finds and sorts the textures of a Trinity game.

use super::{bntx, trpfs::Trpfs};
use crate::cast::readable;
use crate::text;
use rayon::prelude::*;
use std::collections::BTreeSet;

/// Kinds of texture maps by the end of their name.
const MAPS: [(&str, &str); 14] = [
    ("alb", "Farbe"),
    ("nrm", "Normal-Maps"),
    ("normal", "Normal-Maps"),
    ("rgn", "Oberfläche"),
    ("mtl", "Oberfläche"),
    ("ao", "Oberfläche"),
    ("hgt", "Oberfläche"),
    ("sss", "Oberfläche"),
    ("msk", "Masken"),
    ("lym", "Masken"),
    ("mask", "Masken"),
    ("emv", "Leuchten"),
    ("lgt", "Lichtkarten"),
    ("flw", "Oberfläche"),
];

fn split(path: &str) -> (&str, &str) {
    let (dir, file) = path.rsplit_once('/').unwrap_or(("", path));
    (dir, file.strip_suffix(".bntx").unwrap_or(file))
}

fn map_of(stem: &str) -> Option<&'static str> {
    let end = stem.rsplit_once('_')?.1;
    MAPS.iter().find(|m| m.0 == end).map(|m| m.1)
}

/// A pack is named after only one of its files. The others follow the same
/// pattern: another number, or another map of the same surface.
pub fn with_siblings(fs: &Trpfs, known: &[String]) -> Vec<String> {
    let mut tries: BTreeSet<Vec<String>> = BTreeSet::new();
    let mut folders: BTreeSet<(u32, String)> = BTreeSet::new();
    let mut found: BTreeSet<String> = known.iter().cloned().collect();
    for path in known {
        let (dir, stem) = split(path);
        let Some(pack) = fs.pack_of(path).filter(|p| fs.pack_files[*p as usize].len() > 1) else { continue };
        if map_of(stem).is_some() {
            let base = &stem[..stem.rfind('_').unwrap_or(0)];
            for (end, _) in MAPS {
                // Shared textures have a folder of their own.
                let own = dir.ends_with(&format!("/{stem}"));
                let dir = if own { format!("{}/{base}_{end}", split(dir).0) } else { dir.to_owned() };
                let path = format!("{dir}/{base}_{end}.bntx");
                if fs.contains(&path) {
                    found.insert(path);
                }
            }
        } else {
            tries.insert(pattern(path));
            // Portraits have names instead of numbers.
            if path.starts_with("appli/tex/chara_") {
                folders.insert((pack, split(dir).0.to_owned()));
            }
        }
    }
    let more: Vec<String> = tries.into_par_iter().flat_map_iter(|p| numbered(&p).filter(|p| fs.contains(p)).collect::<Vec<_>>()).collect();
    found.extend(more);
    for (pack, folder) in folders {
        for data in fs.unpack(pack).iter().flat_map(|f| f.values()) {
            let Ok(name) = bntx::name(data) else { continue };
            found.extend([format!("{folder}/{name}/{name}.bntx")].into_iter().filter(|p| fs.contains(p)));
        }
    }
    found.into_iter().collect()
}

/// Splits a path at the last one or two numbers of its file name, which the
/// folder may repeat. Numbers become `#` for each digit.
fn pattern(path: &str) -> Vec<String> {
    let (dir, stem) = split(path);
    let bytes = stem.as_bytes();
    let mut numbers = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let n = bytes[i..].iter().take_while(|b| b.is_ascii_digit()).count();
        // Digits inside of a word, like in "dlc1", are part of the name.
        if n > 1 && (i == 0 || bytes[i - 1] == b'_') {
            numbers.push((i, n));
        }
        i += n.max(1);
    }
    let mut masked = stem.to_owned();
    for (i, n) in numbers.into_iter().rev().take(2) {
        masked.replace_range(i..i + n, &"#".repeat(n));
    }
    let own = dir.strip_suffix(stem).filter(|d| d.ends_with('/'));
    vec![own.map_or_else(|| format!("{dir}/"), str::to_owned), masked, if own.is_some() { "own".into() } else { String::new() }]
}

/// All paths of a pattern.
fn numbered(pattern: &[String]) -> impl Iterator<Item = String> {
    let [dir, masked, own] = pattern else { unreachable!("patterns have three parts") };
    let digits = masked.bytes().filter(|b| *b == b'#').count();
    // Longer ones would take too long and do not occur.
    let count = if digits == 0 || digits > 6 { 0 } else { 10usize.pow(digits as u32) };
    // Numbers with three digits may go on with four.
    let run = "#".repeat(digits);
    let single = digits == 3 && masked.contains(&run);
    let longer = (1000..if single { 2000 } else { 0 }).map(move |n| masked.replace(&run, &n.to_string()));
    let regular = (0..count).map(move |n| {
        let number = format!("{n:0digits$}");
        let mut next = number.chars();
        masked.chars().map(|c| if c == '#' { next.next().unwrap_or('0') } else { c }).collect::<String>()
    });
    regular.chain(longer).map(move |stem| {
        if own.is_empty() { format!("{dir}{stem}.bntx") } else { format!("{dir}{stem}/{stem}.bntx") }
    })
}

/// Names of what the pictures show.
#[derive(Default)]
pub struct Names {
    pub species: Vec<String>,
    items: Vec<String>,
    moves: Vec<String>,
}

impl Names {
    pub fn read(fs: &Trpfs, species: Vec<String>) -> Self {
        let list = |name: &str| {
            let read = |l: &&str| text::lines(&fs.read(&format!("message/dat/{l}/common/{name}.dat")).ok()?).ok();
            ["German", "English"].iter().find_map(read).unwrap_or_default()
        };
        Self { species, items: list("itemname"), moves: list("wazaname") }
    }

    /// Category and name of a texture.
    pub fn describe(&self, path: &str) -> (String, String) {
        let (_, stem) = split(path);
        let parts: Vec<&str> = path.split('/').collect();
        let map = map_of(stem);
        let numbered = |list: &[String]| {
            let id = stem.split('_').find_map(|p| p.parse::<usize>().ok())?;
            let name = list.get(id).filter(|n| readable(n))?;
            Some(format!("{id:04} {name}"))
        };
        let with_rest = |prefix: &str, list: &[String]| {
            let rest = stem.strip_prefix(prefix).and_then(|r| r.split_once('_')).map(|r| format!(" · {}", r.1));
            numbered(list).map(|n| n + &rest.unwrap_or_default())
        };
        let (group, name) = match parts[..] {
            ["appli", "tex", "icon_item", ..] => ("Items", numbered(&self.items)),
            ["appli", "tex", "waza_thum", ..] => ("Overlay · Attacken", numbered(&self.moves)),
            ["appli", "tex", folder, ..] => {
                let has = |words: &[&str]| words.iter().any(|w| folder.contains(w));
                let group = match () {
                    _ if has(&["chara"]) => "Trainer-Porträts",
                    _ if has(&["pokedex"]) => "Overlay · Pokédex",
                    _ if has(&["ymap"]) => "Overlay · Karte",
                    _ if has(&["ribbon"]) => "Overlay · Bänder & Zeichen",
                    _ if has(&["picnic", "restaurant"]) => "Overlay · Picknick & Essen",
                    _ if has(&["emote", "photo"]) => "Overlay · Emotes & Fotos",
                    _ if has(&["logo"]) => "Overlay · Marken",
                    _ if has(&["icon"]) => "Overlay · Symbole",
                    _ => "Overlay · Menüs",
                };
                let name = if has(&["pokedex_capture"]) { with_rest("pokedex_capture_thum_", &self.species) } else { None };
                (group, name)
            }
            ["demo", "appli", "pokedex", ..] => ("Overlay · Pokédex", with_rest("pokedex_capture_thum_", &self.species)),
            ["demo", ..] => ("Zwischensequenzen", None),
            ["effect", ..] | ["system_resource", ..] => ("Effekte", None),
            ["env", ..] => ("Licht & Spiegelungen", None),
            ["pokemon", _, _, _, "icon", ..] => ("Pokémon-Icons", self.pokemon(stem)),
            _ => {
                let area = match parts[..] {
                    ["pokemon", ..] => "Pokémon",
                    ["chara", "model_pc" | "model_pc_base", ..] => "Spielfigur & Kleidung",
                    ["chara", "model_ob", ..] => "Gegenstände",
                    ["chara", ..] => "Trainer & Figuren",
                    ["field_graphic", "common_model", ..] => "Feldobjekte",
                    ["field_graphic", ..] => "Umgebung",
                    [first, ..] if parts.len() > 1 => first,
                    _ => "Sonstiges",
                };
                let name = self.pokemon(stem).filter(|_| area == "Pokémon");
                let part = stem.splitn(4, '_').nth(3).unwrap_or("");
                return (format!("{area} · {}", map.unwrap_or("Weitere")), name.map_or_else(|| stem.to_owned(), |n| format!("{n} · {part}")));
            }
        };
        (group.to_owned(), name.unwrap_or_else(|| stem.to_owned()))
    }

    /// "pm0025_11_00…" -> "0025 Pikachu · Form 11"
    fn pokemon(&self, stem: &str) -> Option<String> {
        let mut parts = stem.strip_prefix("pm")?.split('_').map(|p| p.parse::<usize>().unwrap_or(0));
        let (id, form, gender) = (parts.next()?, parts.next().unwrap_or(0), parts.next().unwrap_or(0));
        let mut label = format!("{id:04} {}", self.species.get(id).filter(|n| !n.is_empty())?);
        if form > 0 {
            label += &format!(" · Form {form}");
        }
        if gender > 0 {
            label += &format!(" · {gender}");
        }
        Some(label)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_become_patterns() {
        let paths = |p: &str| numbered(&pattern(p)).collect::<Vec<_>>();
        let list = paths("appli/tex/tips_pic/tips_pic_39/tips_pic_39.bntx");
        assert_eq!((list.len(), &list[7][..]), (100, "appli/tex/tips_pic/tips_pic_07/tips_pic_07.bntx"));
        let list = paths("a/ymap_ter_dlc1_large_02_00.bntx");
        assert_eq!((list.len(), &list[512][..]), (10_000, "a/ymap_ter_dlc1_large_05_12.bntx"));
        let list = paths("a/thum_061.bntx");
        assert_eq!((list.len(), &list[1016][..]), (2000, "a/thum_1016.bntx"));
        assert!(paths("a/plain.bntx").is_empty());
    }

    #[test]
    fn textures_are_sorted_by_use_and_map() {
        let n = Names {
            species: vec!["Ei".into(), "Bisasam".into()],
            items: vec!["-".into(), "Meisterball".into()],
            moves: Vec::new(),
        };
        let of = |p: &str| { let (g, n) = n.describe(p); format!("{g}: {n}") };
        assert_eq!(of("appli/tex/icon_item/item_0001/item_0001.bntx"), "Items: 0001 Meisterball");
        assert_eq!(of("pokemon/data/pm0001/pm0001_00_00/icon/pm0001_00_00_00.bntx"), "Pokémon-Icons: 0001 Bisasam");
        assert_eq!(of("pokemon/data/pm0001/pm0001_00_00/pm0001_00_00_body_a_alb.bntx"), "Pokémon · Farbe: 0001 Bisasam · body_a_alb");
        assert_eq!(of("chara/share/x_nrm/x_nrm.bntx"), "Trainer & Figuren · Normal-Maps: x_nrm");
        assert_eq!(of("field_graphic/a/attr_ki.bntx"), "Umgebung · Weitere: attr_ki");
    }
}
