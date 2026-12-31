//! Names and places of exported files. They only consist of lower case ASCII
//! letters, digits and underscores, so that engines, scripts and every file
//! system can deal with them, and each asset always has the same place. They are
//! English, see `english`.

use crate::english;
use crate::library::{Asset, Kind};
use std::collections::{HashMap, HashSet};

/// Folder of the JSON files
pub const DATA: &str = "data";
/// Folder of the pictures the user takes of models and maps
pub const SNAPSHOTS: &str = "snapshots";

const UNNAMED: &str = "unnamed";

/// Folder of everything of one kind
pub fn folder(kind: Kind) -> &'static str {
    match kind {
        Kind::Model => "models",
        Kind::Texture => "textures",
        Kind::Sound => "sounds",
        Kind::World => "maps",
    }
}

/// "029 Nidoran♀ front" -> "029_nidoran_f_front". What is not a letter or a
/// digit separates words; other scripts than the Latin one are left out.
pub fn technical(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    // Alone, as one of the forms of Unown, these two are all there is.
    let words = name.split(' ').map(|w| match w {
        "!" => " exclamation_mark",
        "?" => " question_mark",
        w => w,
    });
    for c in words.flat_map(|w| w.chars().chain([' '])).flat_map(char::to_lowercase) {
        let text = match c {
            'a'..='z' | '0'..='9' => {
                out.push(c);
                continue;
            }
            // "Farfetch'd" is one word.
            '\'' | '’' => continue,
            'ä' | 'æ' => "ae",
            'ö' | 'œ' => "oe",
            'ü' => "ue",
            'ß' => "ss",
            'à' | 'á' | 'â' | 'ã' | 'å' => "a",
            'ç' => "c",
            'è' | 'é' | 'ê' | 'ë' => "e",
            'ì' | 'í' | 'î' | 'ï' => "i",
            'ñ' => "n",
            'ò' | 'ó' | 'ô' | 'õ' | 'ø' => "o",
            'ù' | 'ú' | 'û' => "u",
            'ý' | 'ÿ' => "y",
            '♀' => "_f_",
            '♂' => "_m_",
            '&' => "_and_",
            '+' => "_plus_",
            '%' => "_percent_",
            '×' => "x",
            _ => "_",
        };
        // Never two in a row and none in front
        let text = if out.is_empty() || out.ends_with('_') { text.trim_start_matches('_') } else { text };
        out.push_str(text);
    }
    out.truncate(out.trim_end_matches('_').len());
    let numbered = out.len() == 4 && (out.starts_with("com") || out.starts_with("lpt")) && out.ends_with(|c: char| c.is_ascii_digit());
    // Windows keeps these for devices.
    if numbered || ["con", "prn", "aux", "nul"].contains(&out.as_str()) {
        out.push('_');
    }
    if out.is_empty() { UNNAMED.into() } else { out }
}

/// Where the assets of one kind are written, relative to the folder of the
/// game and without an extension, such as `models/pokemon/025_pikachu`
pub struct Places {
    paths: HashMap<usize, String>,
    used: HashSet<String>,
}

impl Places {
    /// Namesakes get a number. It counts all assets and not only the exported
    /// ones, or else it would depend on the selection.
    pub fn new(assets: &[Asset], kind: Kind) -> Self {
        let (mut paths, mut used) = (HashMap::new(), HashSet::new());
        let mut groups: HashMap<&str, String> = HashMap::new();
        for (i, a) in assets.iter().enumerate().filter(|(_, a)| a.kind == kind) {
            let group = groups.entry(&a.group).or_insert_with(|| format!("{}/{}", folder(kind), technical(&english::group(&a.group))));
            // The model pack comes with English names.
            let name = if a.path.ends_with(".pmx") { a.name.clone() } else { english::name(&a.name, &a.group) };
            paths.insert(i, unique(&mut used, format!("{group}/{}", technical(&name))));
        }
        Self { paths, used }
    }

    pub fn of(&self, asset: usize) -> &str {
        self.paths.get(&asset).map_or(UNNAMED, |p| p)
    }

    /// Looks other than the first one are part of the name.
    pub fn look(&self, asset: usize, looks: &[String], look: usize) -> String {
        if look == 0 || look >= looks.len() {
            return self.of(asset).to_owned();
        }
        let looks: Vec<String> = looks[1..].iter().map(|l| english::look(l)).collect();
        self.beside(asset, &looks).swap_remove(look - 1)
    }

    /// The pictures of a texture. Two stand beside each other, larger sets get
    /// a folder.
    pub fn pictures<S: AsRef<str>>(&self, asset: usize, names: &[S]) -> Vec<String> {
        match names.len() {
            1 => vec![self.of(asset).to_owned()],
            2 => self.beside(asset, &names.iter().map(|n| english::name(n.as_ref(), "")).collect::<Vec<_>>()),
            _ => inside(self.of(asset), names),
        }
    }

    /// Files that continue the name of an asset and are not those of another
    fn beside(&self, asset: usize, names: &[String]) -> Vec<String> {
        let base = self.of(asset);
        let mut own = HashSet::new();
        let free = |n: &String| numbered(format!("{base}_{}", technical(n))).find(|p| !self.used.contains(p) && own.insert(p.clone()));
        names.iter().filter_map(free).collect()
    }
}

/// Files in a folder of their own
pub fn inside<S: AsRef<str>>(folder: &str, names: &[S]) -> Vec<String> {
    let mut used = HashSet::new();
    names.iter().map(|n| unique(&mut used, format!("{folder}/{}", technical(&english::name(n.as_ref(), ""))))).collect()
}

fn unique(used: &mut HashSet<String>, name: String) -> String {
    numbered(name).find(|n| used.insert(n.clone())).unwrap_or_default()
}

/// "a", "a_2", "a_3", ...
pub fn numbered(name: String) -> impl Iterator<Item = String> {
    (1..).map(move |n| if n == 1 { name.clone() } else { format!("{name}_{n}") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_technical() {
        for (name, file) in [
            ("029 Nidoran♀ – vorne", "029_nidoran_f_vorne"),
            ("Karten · Städte & Routen", "karten_staedte_and_routen"),
            ("Pokémon-Fußabdrücke", "pokemon_fussabdruecke"),
            ("ÄTHER …", "aether"),
            ("201 Icognito · ? – vorne", "201_icognito_question_mark_vorne"),
            ("201 Icognito · ! – vorne", "201_icognito_exclamation_mark_vorne"),
            ("Dragon's Den!", "dragons_den"),
            ("0966 Energiebonbon+", "0966_energiebonbon_plus"),
            ("Kartenstück 10555 · 15 × 35", "kartenstueck_10555_15_x_35"),
            ("Zygarde (10%-Form)", "zygarde_10_percent_form"),
            ("map24_23", "map24_23"),
            ("053 쉓↸翍", "053"),
            ("__a__b__", "a_b"),
            ("con", "con_"),
            ("COM1", "com1_"),
            ("COM1.x", "com1_x"),
            ("..", "unnamed"),
            ("", "unnamed"),
        ] {
            assert_eq!(technical(name), file, "{name}");
        }
    }

    #[test]
    fn every_file_has_a_place_of_its_own() {
        let assets: Vec<Asset> = [("a", "tv"), ("a", "TV"), ("A", "tv 2"), ("a", "tv rot"), ("b", "tv")]
            .map(|(g, n)| Asset { kind: Kind::Model, group: g.into(), name: n.into(), path: String::new() })
            .into();
        let p = Places::new(&assets, Kind::Model);
        assert_eq!([0, 1, 2, 3, 4].map(|i| p.of(i)), ["models/a/tv", "models/a/tv_2", "models/a/tv_2_2", "models/a/tv_red", "models/b/tv"]);
        // "tv_red" belongs to another model, and two looks have the same name.
        let looks = ["Normal", "Rot", "rot", "Blau"].map(String::from);
        assert_eq!([0, 1, 2, 3, 9].map(|v| p.look(0, &looks, v)), ["models/a/tv", "models/a/tv_red_2", "models/a/tv_red_3", "models/a/tv_blue", "models/a/tv"]);
        assert_eq!(p.pictures(4, &["x"]), ["models/b/tv"]);
        assert_eq!(p.pictures(4, &["x", "X"]), ["models/b/tv_x", "models/b/tv_x_2"]);
        assert_eq!(p.pictures(4, &["x", "X", "ü"]), ["models/b/tv/x", "models/b/tv/x_2", "models/b/tv/ue"]);
    }
}
