//! Finds and sorts the textures of a Trinity game.

use super::{bntx, flat, source::messages, trpfs::Trpfs};
use crate::bytes::Bytes;
use crate::cast::readable;
use crate::text;
use anyhow::Result;
use rayon::prelude::*;
use std::collections::{BTreeSet, HashMap};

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
            if path.starts_with("appli/tex/chara_") || path.starts_with("ui/tex/") {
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

const ITEM_PICTURES: &str = "appli/tex/icon_item/";

fn item_picture(id: usize) -> String {
    format!("{ITEM_PICTURES}item_{id:04}/item_{id:04}.bntx")
}

/// Pairs of item and number of its picture, for all items of the game.
fn item_table(fs: &Trpfs) -> Result<Vec<(usize, usize)>> {
    let data = fs.read("world/data/item/itemdata/itemdata_array.bin")?;
    let row = |t: flat::Table| Some((t.u32(0, 0) as usize, t.str(2)?.strip_prefix("item_")?.parse().ok()?));
    Ok(flat::root(&data)?.vec(0).tables().filter_map(row).collect())
}

/// Category, name and path of every item picture. Many items, such as
/// machines, use the picture of another one. Numbers of items that are not in
/// the game have a placeholder.
fn arrange_items(
    names: &[String], table: &[(usize, usize)], pictures: &BTreeSet<usize>, blank: impl Fn(usize) -> bool,
) -> Vec<(String, String, String)> {
    let label = |id: usize| match names.get(id).filter(|n| readable(n)) {
        Some(n) => format!("{id:04} {n}"),
        None => format!("item_{id:04}"),
    };
    let mut rows: Vec<(&str, usize, usize)> = Vec::new();
    let known = |id: usize| names.get(id).is_some_and(|n| readable(n));
    rows.extend(table.iter().filter(|(id, p)| known(*id) && pictures.contains(p)).map(|&(id, p)| ("Items", id, p)));
    let shown: BTreeSet<usize> = rows.iter().flat_map(|r| [r.1, r.2]).collect();
    rows.extend(pictures.difference(&shown).map(|&p| (if blank(p) { "Items · Nicht im Spiel" } else { "Items · Weitere" }, p, p)));
    rows.sort();
    rows.into_iter().map(|(group, id, p)| (group.to_owned(), label(id), item_picture(p))).collect()
}

/// Models of Pokémon carry numbers of their own, which stop following the
/// species at 650. The catalog says which species and form each one shows:
/// `(name of the model, species, form)`.
fn catalog(fs: &Trpfs) -> Result<Vec<(String, usize, usize)>> {
    let data = fs.read("pokemon/catalog/catalog/poke_resource_table.trpmcatalog")?;
    let row = |t: flat::Table| {
        let (id, path) = (t.table(0)?, t.str(1)?);
        let short = |i: usize| id.field(i).and_then(|at| id.buf.u16_at(at).ok()).unwrap_or(0) as usize;
        Some((path.split('/').nth(1)?.to_owned(), short(0), short(1)))
    };
    Ok(flat::root(&data)?.vec(1).tables().filter_map(row).collect())
}

/// Numbers in the National Pokédex by species. The game counts the ninth
/// generation in another order.
fn national_numbers(fs: &Trpfs) -> Result<HashMap<usize, usize>> {
    let data = fs.read("avalon/data/personal_array.bin")?;
    let row = |t: flat::Table| {
        let at = t.field(0)?;
        let short = |i: usize| t.buf.u16_at(at + 2 * i).ok().map(usize::from);
        Some((short(0)?, short(2)?)).filter(|n| n.1 > 0)
    };
    Ok(flat::root(&data)?.vec(0).tables().filter_map(row).collect())
}

/// Names of what the pictures and models show.
#[derive(Default)]
pub struct Names {
    pub species: Vec<String>,
    /// Name of a model like "pm0917_11_00" -> species and form
    pub(super) models: HashMap<String, (usize, usize)>,
    /// Species -> number in the National Pokédex, where it differs
    pub(super) numbers: HashMap<usize, usize>,
    /// Name of a form by species and form
    pub(super) forms: HashMap<(usize, usize), String>,
    pub(super) items: Vec<String>,
    pub moves: Vec<String>,
}

impl Names {
    pub fn read(fs: &Trpfs, species: Vec<String>) -> Self {
        let list = |name: &str| {
            let read = |l: &&str| text::lines(&fs.read(&format!("message/dat/{l}/common/{name}.dat")).ok()?).ok();
            ["German", "English"].iter().find_map(read).unwrap_or_default()
        };
        let mut models = HashMap::new();
        for (model, species, form) in catalog(fs).unwrap_or_default() {
            // Forms without a model of their own come later.
            models.entry(model).or_insert((species, form));
        }
        let form = |(label, name): (String, String)| {
            let (species, form) = label.strip_prefix("ZKN_FORM_")?.split_once('_')?;
            readable(&name).then_some(((species.parse().ok()?, form.parse().ok()?), name))
        };
        let forms = messages(fs, "zkn_form").unwrap_or_default().into_iter().filter_map(form).collect();
        let numbers = national_numbers(fs).unwrap_or_default();
        Self { species, models, numbers, forms, items: list("itemname"), moves: list("wazaname") }
    }

    /// Takes the item pictures out of `textures` and sorts them.
    pub fn items(&self, fs: &Trpfs, textures: &mut Vec<String>) -> Vec<(String, String, String)> {
        let number = |p: &str| p.strip_prefix(ITEM_PICTURES)?.split_once('/')?.0.strip_prefix("item_")?.parse().ok();
        let pictures: BTreeSet<usize> = textures.iter().filter_map(|p| number(p)).collect();
        textures.retain(|p| number(p).is_none());
        let table = item_table(fs).unwrap_or_default();
        let pixels = |id: usize| Some(bntx::raw(&fs.read(&item_picture(id)).ok()?).ok()?.data);
        // The first number stands for no item at all.
        let placeholder = pixels(0);
        arrange_items(&self.items, &table, &pictures, |p| placeholder.is_some() && pixels(p) == placeholder)
    }

    /// Category and name of a texture.
    pub fn describe(&self, path: &str) -> (String, String) {
        let (_, stem) = split(path);
        let stem = stem.strip_suffix(".arc").unwrap_or(stem);
        let parts: Vec<&str> = path.split('/').collect();
        let map = map_of(stem);
        let number = || stem.split('_').find_map(|p| p.parse::<usize>().ok());
        let of_move = || {
            let id = number()?;
            Some(format!("{id:04} {}", self.moves.get(id).filter(|n| readable(n))?))
        };
        let photo = || {
            let rest = stem.strip_prefix("pokedex_capture_thum_").and_then(|r| r.split_once('_')).map(|r| format!(" · {}", r.1));
            self.label(number()?).map(|n| n + &rest.unwrap_or_default())
        };
        let (group, name) = match parts[..] {
            ["appli", "tex", "waza_thum", ..] => ("Overlay · Attacken", of_move()),
            ["ui", "tex", "icon_item", ..] => ("Items", number().and_then(|id| Some(format!("{id:04} {}", self.items.get(id).filter(|n| readable(n))?)))),
            ["ui", "data", ..] => ("Overlay · Menüs", None),
            ["appli" | "ui", "tex", folder, ..] => {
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
                let name = if has(&["pokedex_capture"]) { photo() } else { None };
                (group, name)
            }
            ["demo", "appli", "pokedex", ..] => ("Overlay · Pokédex", photo()),
            ["demo", ..] => ("Zwischensequenzen", None),
            ["effect", ..] | ["system_resource", ..] => ("Effekte", None),
            ["env" | "light", ..] => ("Licht & Spiegelungen", None),
            ["pokemon", _, _, _, "icon", ..] => ("Pokémon-Icons", self.pokemon(stem)),
            _ => {
                let area = match parts[..] {
                    ["pokemon", ..] => "Pokémon",
                    ["chara", "model_pc" | "model_pc_base", ..] => "Spielfigur & Kleidung",
                    ["chara", "model_ob", ..] => "Gegenstände",
                    ["chara", ..] => "Trainer & Figuren",
                    ["field_graphic", "common_model", ..] => "Feldobjekte",
                    ["field_graphic", ..] | ["field", ..] => "Umgebung",
                    _ => "Weitere",
                };
                let name = self.pokemon(stem).filter(|_| area == "Pokémon");
                let part = stem.splitn(4, '_').nth(3).unwrap_or("");
                return (format!("{area} · {}", map.unwrap_or("Weitere")), name.map_or_else(|| stem.to_owned(), |n| format!("{n} · {part}")));
            }
        };
        (group.to_owned(), name.unwrap_or_else(|| stem.to_owned()))
    }

    /// Number and name of the species with a number of the National Pokédex.
    pub(super) fn by_number(&self, number: usize) -> Option<String> {
        let species = self.numbers.iter().find(|(_, n)| **n == number).map_or(number, |(s, _)| *s);
        self.label(species)
    }

    pub(super) fn of_move(&self, id: usize) -> Option<String> {
        self.moves.get(id).filter(|n| id > 0 && readable(n)).map(|n| format!("{id:04} {n}"))
    }

    /// Number and name of a species.
    fn label(&self, species: usize) -> Option<String> {
        let name = self.species.get(species).filter(|n| readable(n))?;
        Some(format!("{:04} {name}", self.numbers.get(&species).unwrap_or(&species)))
    }

    /// Name of a form. All of Unown have the same one in the texts.
    pub(super) fn form(&self, species: usize, form: usize) -> Option<String> {
        const UNOWN: usize = 201;
        match species {
            UNOWN => "ABCDEFGHIJKLMNOPQRSTUVWXYZ!?".chars().nth(form).map(|c| format!("Form {c}")),
            _ => self.forms.get(&(species, form)).cloned(),
        }
    }

    /// "pm0917_12_00…" -> "0982 Dummimisel · Dreisegmentform"
    pub fn pokemon(&self, stem: &str) -> Option<String> {
        let model = stem.get(..12).unwrap_or(stem);
        let mut parts = model.strip_prefix("pm")?.split('_').map(|p| p.parse::<usize>().unwrap_or(0));
        let (number, form, region) = (parts.next()?, parts.next().unwrap_or(0), parts.next().unwrap_or(0));
        if let Some(&(species, form)) = self.models.get(model) {
            let mut label = self.label(species)?;
            match self.form(species, form) {
                Some(f) if f != self.species[species] => label += &format!(" · {f}"),
                // Females, unless the form already says so
                _ if form == 0 && model.get(7..9) == Some("01") => label += " · Weiblich",
                None if form > 0 => label += &format!(" · Form {form}"),
                _ => {}
            }
            return Some(label);
        }
        // Another model with the same number shows the same species.
        let start = &model[..model.len().min(7)];
        let species = self.models.iter().find(|(m, _)| m.starts_with(start)).map(|(_, s)| s.0);
        let mut label = match species {
            Some(s) => self.label(s)?,
            None if self.models.is_empty() || number < 650 => self.label(number)?,
            None => return None,
        };
        if form > 0 {
            label += &format!(" · Form {form}");
        }
        if region > 0 {
            label += &format!(" · {region}");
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
    fn items_use_the_picture_from_the_table() {
        let names: Vec<String> = ["Kein Item", "Meisterball", "TM001", "Lavakeks", "TM002", "Karte"].map(str::to_owned).into();
        // Both machines share picture 4, 3 is not in the game, 5 has an unused picture.
        let list = arrange_items(&names, &[(1, 1), (2, 4), (4, 4)], &(0..6).collect(), |p| [0, 3].contains(&p));
        let list: Vec<_> = list.iter().map(|(g, n, p)| (&g[..], &n[..], &p[ITEM_PICTURES.len()..][..9])).collect();
        assert_eq!(list, [
            ("Items", "0001 Meisterball", "item_0001"),
            ("Items", "0002 TM001", "item_0004"),
            ("Items", "0004 TM002", "item_0004"),
            ("Items · Nicht im Spiel", "0000 Kein Item", "item_0000"),
            ("Items · Nicht im Spiel", "0003 Lavakeks", "item_0003"),
            ("Items · Weitere", "0005 Karte", "item_0005"),
        ]);
    }

    #[test]
    fn models_are_named_by_the_catalog() {
        let n = Names {
            species: ["Ei", "Bisasam", "Dummimisel", "Fragrunz"].map(str::to_owned).into(),
            models: [("pm0917_11_00", (2, 0)), ("pm0917_12_00", (2, 1)), ("pm1020_00_00", (3, 0)), ("pm1020_01_00", (3, 0))]
                .map(|(m, s)| (m.to_owned(), s)).into(),
            numbers: [(2, 982)].into(),
            forms: [((2, 1), "Dreisegmentform".to_owned())].into(),
            ..Names::default()
        };
        assert_eq!(n.pokemon("pm0917_11_00").as_deref(), Some("0982 Dummimisel"));
        assert_eq!(n.pokemon("pm0917_12_00_body_a_alb").as_deref(), Some("0982 Dummimisel · Dreisegmentform"));
        assert_eq!(n.pokemon("pm1020_01_00").as_deref(), Some("0003 Fragrunz · Weiblich"));
        assert_eq!(n.pokemon("pm0917_13_00").as_deref(), Some("0982 Dummimisel · Form 13"));
        assert_eq!(n.pokemon("pm0001_00_00").as_deref(), Some("0001 Bisasam"));
        // The number of a model is not that of a species.
        assert_eq!(n.pokemon("pm0720_00_00"), None);
        assert_eq!(n.form(201, 27).as_deref(), Some("Form ?"));
    }

    #[test]
    fn textures_are_sorted_by_use_and_map() {
        let n = Names {
            species: vec!["Ei".into(), "Bisasam".into()],
            ..Names::default()
        };
        let of = |p: &str| { let (g, n) = n.describe(p); format!("{g}: {n}") };
        assert_eq!(of("pokemon/data/pm0001/pm0001_00_00/icon/pm0001_00_00_00.bntx"), "Pokémon-Icons: 0001 Bisasam");
        assert_eq!(of("pokemon/data/pm0001/pm0001_00_00/pm0001_00_00_body_a_alb.bntx"), "Pokémon · Farbe: 0001 Bisasam · body_a_alb");
        assert_eq!(of("chara/share/x_nrm/x_nrm.bntx"), "Trainer & Figuren · Normal-Maps: x_nrm");
        assert_eq!(of("field_graphic/a/attr_ki.bntx"), "Umgebung · Weitere: attr_ki");
    }
}
