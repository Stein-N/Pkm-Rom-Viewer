//! Categories and German names for the files of these games.

use super::files::Files;
use crate::cast::readable;
use crate::sorting::move_label;
use crate::switch::flat::{self, Table};
use crate::text;
use std::collections::HashMap;

/// People and classes by the number of their model: `(number, name, label of
/// the class or a description)`. The names are those of the German version.
const GALAR: &[(u32, &str, &str)] = &[
    (0, "", "Mutter"), (1, "Delion", "CHAMPION1"), (2, "Hop", "FRIEND1"), (3, "Sania", "ASSISTANT1"), (4, "Betys", "RIVAL1"),
    (5, "Mary", "SISTER1"), (6, "", "Hops Mutter"), (7, "Magnolica", "Professorin"), (9, "Yarro", "GYMLEADER_KUSA"),
    (10, "Kate", "GYMLEADER_MIZU"), (11, "Kabu", "GYMLEADER_HONOO"), (12, "Saida", "GYMLEADER_KAKUTOO"),
    (13, "Nio", "GYMLEADER_GHOST"), (14, "Papella", "GYMLEADER_FAIRY"), (15, "Mac", "GYMLEADER_IWA"),
    (16, "Mel", "GYMLEADER_KOORI"), (17, "Nezz", "GYMLEADER_AKU"), (18, "Roy", "GYMLEADER_DRAGON"),
    (19, "Olivia", "ROSE_HISYO"), (20, "Rose", "ROSE_IINCHOU1"), (22, "", "YELLM"), (23, "", "YELLF"), (24, "", "STAFFM"),
    (25, "", "STAFFF"), (26, "", "GOKKOM"), (27, "", "GOKKOF"), (28, "", "TANPAN"), (29, "", "MINI"), (30, "", "SCHOOLM"),
    (31, "", "SCHOOLF"), (32, "", "BUSINESS"), (33, "", "OL"), (34, "", "CHEF"), (35, "", "WAITER"), (37, "", "MEDIC"),
    (38, "", "NURSE"), (39, "", "POLICE"), (40, "", "WORKERM"), (41, "", "WORKERF"), (42, "", "BREEDERM"), (43, "", "BREEDERF"),
    (44, "", "ARTIST"), (45, "", "BACKPACKER"), (46, "", "GENTLEMAN"), (47, "", "MADAM"), (48, "", "ANGLER"), (49, "", "MOUNT"),
    (50, "", "KARATE"), (51, "", "WOMAN"), (52, "", "MODEL"), (53, "", "KAIPAN"), (54, "", "BIKINI"), (55, "", "MUSICIAN"),
    (56, "", "DANCER"), (58, "", "POSTMAN"), (59, "", "BIRDDRIBER"), (60, "", "RAILROADMAN"), (61, "", "REPORTER"),
    (62, "", "CAMERAMAN"), (66, "", "GYMTRAINER_KUSAM"), (67, "", "GYMTRAINER_KUSAF"), (68, "", "GYMTRAINER_MIZUF"),
    (69, "", "GYMTRAINER_HONOOM"), (70, "", "GYMTRAINER_HONOOF"), (71, "", "GYMTRAINER_KAKUTOOM"),
    (72, "", "GYMTRAINER_KAKUTOOF"), (73, "", "GYMTRAINER_GHOSTM"), (74, "", "GYMTRAINER_GHOSTF"),
    (75, "", "GYMTRAINER_FAIRYF"), (76, "", "GYMTRAINER_IWAM"), (77, "", "GYMTRAINER_IWAF"), (78, "", "GYMTRAINER_KOORIM"),
    (79, "", "GYMTRAINER_KOORIF"), (80, "", "GYMTRAINER_AKUM"), (81, "", "GYMTRAINER_AKUF"), (82, "", "GYMTRAINER_DRAGONM"),
    (83, "", "GYMTRAINER_DRAGONF"), (108, "", "SEED_NORMAL1"), (109, "", "SEED_NORMAL2"), (110, "", "SEED_MUSI1"),
    (111, "", "SEED_MUSI2"), (112, "", "SEED_SKY1"), (113, "", "SEED_SKY2"), (114, "", "SEED_MIZU1"), (115, "", "SEED_MIZU2"),
    (116, "", "SEED_IWA1"), (117, "", "SEED_IWA2"), (118, "", "SEED_KAKUTOO1"), (119, "", "SEED_KAKUTOO2"),
    (120, "", "SEED_DOKU1"), (121, "", "SEED_DOKU2"), (122, "", "SEED_GHOST1"), (123, "", "SEED_GHOST2"),
    (124, "", "SEED_KOORI1"), (125, "", "SEED_KOORI2"), (126, "", "SEED_JIMEN1"), (127, "", "SEED_JIMEN2"),
    (128, "", "SEED_KUSA1"), (129, "", "SEED_KUSA2"), (130, "", "SEED_DENKI1"), (131, "", "SEED_DENKI2"),
    (132, "", "SEED_DRAGON1"), (133, "", "SEED_DRAGON2"), (134, "", "SEED_HAGANE1"), (135, "", "SEED_HAGANE2"),
    (136, "", "SEED_HONOO1"), (137, "", "SEED_HONOO2"), (138, "", "Pokémon-Center-Personal"), (139, "", "Schiedsrichter"),
    (140, "", "Fossilien-Forscherin"), (141, "", "MASCOT"), (142, "", "Verkäufer"), (143, "", "Verkäuferin"),
    (145, "", "Kleiner Junge"), (146, "", "Kleines Mädchen"), (147, "", "Junge"), (148, "", "Mädchen"), (149, "", "Junger Mann"),
    (150, "", "Junge Frau"), (151, "", "Mann"), (152, "", "Frau"), (153, "", "Älterer Herr"), (154, "", "Ältere Dame"),
    (155, "", "Muskelprotz"), (156, "", "Mann mit Glatze"), (157, "", "STAFFEVILM"), (158, "", "STAFFEVILF"),
    (160, "Mastrich", "MASTER1"), (161, "Saverio", "ESPER"), (162, "Sophora", "POISON"), (163, "", "ILANDM1"), (164, "", "ILANDF1"),
    (165, "Enia", "WIFE"), (166, "", "Kind"), (167, "Peony", "ADVENTURERM"), (168, "", "ADVENTURERF"), (169, "", "Alter Mann"),
    (170, "", "Alte Frau"), (171, "", "Bürgermeister"),
];

const KANTO: &[(u32, &str, &str)] = &[
    (1, "", "Spielfigur (Junge)"), (2, "", "Spielfigur (Mädchen)"), (3, "", "Rivale"), (4, "Professor Eich", ""), (5, "", "Mutter"),
    (6, "Bill", ""), (7, "Mr. Fuji", ""), (8, "Rocko", "GYM01"), (9, "Misty", "GYM02"), (10, "Major Bob", "GYM03"),
    (11, "Erika", "GYM04"), (12, "Koga", "GYM06"), (13, "Sabrina", "GYM05"), (14, "Pyro", "GYM07"),
    (15, "Giovanni", "ROCKETBOSS"), (16, "Jessie", "WROCKETM"), (17, "James", "WROCKETM"), (18, "Lorelei", "BIGFOUR01"),
    (19, "Bruno", "BIGFOUR02"), (20, "Agathe", "BIGFOUR03"), (21, "Siegfried", "BIGFOUR04"), (22, "Rot", "RED"),
    (23, "Grün", "GREEN"), (26, "", "INSECT"), (27, "", "TANPAN"), (28, "", "MINI"), (29, "", "ELITEM"), (30, "", "ELITEW"),
    (31, "", "KARATE"), (32, "", "MOUNT"), (33, "", "LADY"), (34, "", "BOY"), (35, "", "GIRL"), (36, "", "SWIM"),
    (37, "", "BIKINI"), (38, "", "THIEF"), (39, "", "MONSTER"), (40, "", "FISHING"), (41, "", "DENKIGROUP"), (42, "", "DENKIYA"),
    (43, "", "BIRD"), (44, "", "RESEARCHER"), (45, "", "SAILOR"), (46, "", "MOTORCYCLE"), (47, "", "SKINHEAD"), (48, "", "BEAST"),
    (49, "", "ESPER"), (50, "", "SHAMAN"), (51, "", "GAMBLER"), (52, "", "JUGGLER"), (53, "", "GENTLEMAN"), (54, "", "SCIENCE"),
    (55, "", "ROCKETM"), (56, "", "ROCKETW"), (57, "", "Junge"), (58, "", "Mädchen"), (59, "", "Junger Mann"),
    (60, "", "Junge Frau"), (61, "", "Mann"), (62, "", "Muskelprotz"), (63, "", "Frau"), (64, "", "Älterer Herr"),
    (65, "", "Ältere Dame"), (66, "", "Dicker Mann"), (67, "", "Mann mittleren Alters"), (68, "", "Frau mittleren Alters"),
    (69, "", "Pokémon-Center-Personal"), (70, "", "Arena-Berater"), (71, "", "Verkäufer"), (72, "", "Verkäuferin"),
    (74, "", "Polizistin"), (75, "", "Wächter"), (78, "", "Präsident"), (79, "", "Angestellter"), (80, "", "Angestellte"),
    (81, "", "Safari-Personal"), (82, "", "Kapitän"), (83, "", "Kleiner Junge"), (84, "", "Kleines Mädchen"),
    (85, "Apollo", "ROCKETLEADER"), (86, "", "Forscher"), (87, "", "GO-Park-Personal"), (88, "", "Koch"), (89, "Blau", "BLUE"),
    (90, "", "FAIRY"), (91, "", "Geist"), (92, "", "Kleiner Geist"),
];

/// Kinds of texture maps by the end of their name
const MAPS: &[(&str, &str)] = &[
    ("col", "Farbe"), ("alb", "Farbe"), ("lyc", "Farbe"), ("sdw", "Farbe"), ("com", "Farbe"),
    ("nor", "Normal-Maps"), ("nrm", "Normal-Maps"), ("n", "Normal-Maps"),
    ("amb", "Oberfläche"), ("spc", "Oberfläche"), ("spm", "Oberfläche"), ("rgn", "Oberfläche"), ("mtl", "Oberfläche"),
    ("ao", "Oberfläche"), ("fur", "Oberfläche"), ("flw", "Oberfläche"), ("prx", "Oberfläche"),
    ("msk", "Masken"), ("mak", "Masken"), ("mask", "Masken"), ("lym", "Masken"),
    ("emi", "Leuchten"), ("emn", "Leuchten"), ("emv", "Leuchten"), ("e", "Leuchten"),
    ("env", "Licht & Spiegelungen"), ("prb", "Licht & Spiegelungen"), ("lta", "Licht & Spiegelungen"),
];

/// Order of the groups in the lists
const ORDER: &[&str] = &[
    "Pokémon", "Charaktere", "Spielfigur & Kleidung", "Gegenstände", "Karten", "Gebäude & Innenräume", "Gebäude & Objekte",
    "Kampfhintergründe", "Attacken & Effekte", "Zwischensequenzen", "Menü-Szenen", "Weitere Modelle",
    "Pokémon-Icons", "Items", "Items · Weitere", "Trainer-Porträts",
    "Overlay · Kampf", "Overlay · Pokémon & Box", "Overlay · Pokédex", "Overlay · Beutel & Laden", "Overlay · Karte",
    "Overlay · Camp & Curry", "Overlay · Ligakarte", "Overlay · Typen & Zustände", "Overlay · Bänder & Zeichen", "Overlay · Marken",
    "Overlay · Menüs", "Titelbild & Intro",
    "Pokémon · Farbe", "Charaktere · Farbe", "Spielfigur & Kleidung · Farbe", "Gegenstände · Farbe", "Umgebung · Farbe",
    "Kampfhintergründe · Farbe", "Attacken & Effekte · Farbe", "Zwischensequenzen · Farbe",
    "Overlay · Andere Sprachen", "Weitere Texturen",
];

const SOUNDS: &[&str] = &[
    "Musik", "Jingles", "Pokémon-Rufe", "Partner-Stimmen", "Pokémon-Geräusche", "Attacken", "Kampf", "Menü", "Spieler", "Camp",
    "Umgebung", "Objekte", "Zwischensequenzen", "Allgemein", "Pokéball Plus",
];

/// Place of a group of sounds
pub fn sound_rank(group: &str) -> usize {
    SOUNDS.iter().position(|o| *o == group).unwrap_or(SOUNDS.len())
}

/// Place of a group in the lists. Maps of the same surfaces follow each other.
pub fn rank(group: &str) -> (usize, &str) {
    let at = |g: &str| ORDER.iter().position(|o| *o == g);
    if let Some(i) = at(group) {
        return (i, "");
    }
    let area = group.split(" · ").next().unwrap_or(group);
    (at(&format!("{area} · Farbe")).unwrap_or(ORDER.len()), group)
}

/// Entry of the catalog of Pokémon models
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Species {
    pub number: usize,
    pub form: usize,
    pub female: bool,
}

#[derive(Default)]
pub struct Names {
    species: Vec<String>,
    /// Name of a form by species and form
    forms: HashMap<(usize, usize), String>,
    moves: Vec<String>,
    items: Vec<String>,
    classes: HashMap<String, String>,
    places: HashMap<String, String>,
    clothes: HashMap<String, String>,
    /// Name of a model like "pm0917_11_00"
    models: HashMap<String, Species>,
    /// Number of a model -> species
    numbers: HashMap<usize, usize>,
    /// Sword and Shield instead of Let's Go
    pub galar: bool,
}

impl Names {
    pub fn read(files: &Files, galar: bool) -> Self {
        let get = |name: &str, ext: &str| {
            ["German", "English"].iter().find_map(|l| files.read(&format!("bin/message/{l}/common/{name}.{ext}")).ok())
        };
        let lines = |name: &str| get(name, "dat").and_then(|d| text::lines(&d).ok()).unwrap_or_default();
        let labeled = |name: &str| -> HashMap<String, String> {
            let labels = get(name, "tbl").and_then(|d| text::labels(&d).ok()).unwrap_or_default();
            labels.into_iter().zip(lines(name)).filter(|(l, t)| readable(t) && l != t).collect()
        };
        let form = |(label, name): (String, String)| {
            let (species, form) = label.strip_prefix("ZKN_FORM_")?.split_once('_')?;
            Some(((species.parse().ok()?, form.parse().ok()?), name))
        };
        let class = |(label, name): (String, String)| Some((label.trim_start_matches("MSG_").strip_prefix("TRTYPE_")?.to_owned(), name));
        Self {
            species: lines("monsname"),
            forms: labeled("zkn_form").into_iter().filter_map(form).collect(),
            moves: lines("wazaname"),
            items: lines("itemname"),
            classes: labeled("trtype").into_iter().filter_map(class).collect(),
            places: labeled(if galar { "place_name_indirect" } else { "place_name" }),
            clothes: labeled(if galar { "dressup_item_name" } else { "kisekae_item" }),
            models: HashMap::new(),
            numbers: HashMap::new(),
            galar,
        }
    }

    /// Remembers what the model "pm0917_11_00" shows.
    pub fn add_model(&mut self, model: &str, species: Species) {
        if let Some(n) = model.strip_prefix("pm").and_then(|m| m.get(..4)).and_then(|n| n.parse().ok()) {
            self.numbers.entry(n).or_insert(species.number);
        }
        self.models.entry(model.to_owned()).or_insert(species);
    }

    pub fn species_count(&self) -> usize {
        self.species.len()
    }

    fn species(&self, number: usize) -> Option<String> {
        self.species.get(number).filter(|n| readable(n)).map(|n| format!("{number:04} {n}"))
    }

    /// "0025 Pikachu · Rosa-Star"
    fn label(&self, s: Species, giant: bool) -> Option<String> {
        let mut label = self.species(s.number)?;
        match self.forms.get(&(s.number, s.form)) {
            Some(f) if self.species.get(s.number) != Some(f) => label += &format!(" · {f}"),
            None if s.form > 0 && !giant => label += &format!(" · Form {}", s.form),
            _ => {}
        }
        if s.female {
            label += " · Weiblich";
        }
        if giant {
            label += " · Gigadynamax";
        }
        Some(label)
    }

    /// Name for everything that starts with the name of a Pokémon model
    pub fn pokemon(&self, stem: &str) -> Option<String> {
        if !stem.starts_with("pm") {
            return None;
        }
        // The longest known name counts: "pm0052_00_31" before "pm0052_00".
        let ends = stem.match_indices('_').map(|(i, _)| i).chain([stem.len()]);
        let (end, s) = ends.filter_map(|e| Some((e, *self.models.get(&stem[..e])?))).last()?;
        self.label(s, stem[..end].contains("_81"))
    }

    /// Person or class of "tr0002_00_friend"
    fn person(&self, stem: &str) -> Option<String> {
        let number: u32 = stem.strip_prefix("tr")?.get(..4)?.parse().ok()?;
        let list = if self.galar { GALAR } else { KANTO };
        let &(_, name, class) = list.iter().find(|p| p.0 == number)?;
        let code = !class.is_empty() && class.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
        let class = if code { self.classes.get(class).map_or("", String::as_str) } else { class };
        match (name, class) {
            ("", "") => None,
            (n, "") | ("", n) => Some(n.to_owned()),
            (n, c) => Some(format!("{n}, {c}")),
        }
    }

    /// Clothes of the player in Let's Go: "Rocket-Oberteil" -> "Rocket"
    pub fn outfit(&self, number: usize) -> String {
        let name = self.clothes.get(&format!("kisekae_item_h_tops_col_{number:02}"));
        name.map_or_else(|| format!("Kleidung {number}"), |n| n.replace("-Oberteil", "").replace("es Oberteil", ""))
    }

    /// Name of a place by the code in the names of its files
    fn place(&self, code: &str) -> Option<String> {
        let text = |label: String| self.places.get(&label).map(|t| bare(t).to_owned());
        if !self.galar {
            let code = code.to_uppercase();
            let number = |from: &str| code.strip_prefix(from).map(|r| r.chars().take(3).collect::<String>());
            // "t004d01" are caves, "r002g01" houses beside a route.
            let part = code.get(4..).filter(|r| r.starts_with('D')).map(|r| r.chars().take(3).collect::<String>());
            if let Some(d) = part.and_then(|r| text(format!("PLACENAME_{}_{}", code.get(..4)?, r.replace('D', "DUN")))) {
                return Some(d);
            }
            let town = number("TOWN").or_else(|| number("T")).and_then(|n| text(format!("PLACENAME_TOWN{n}")));
            return town.or_else(|| number("ROAD").or_else(|| number("R")).and_then(|n| text(format!("PLACENAME_ROAD{n}"))));
        }
        let code = code.to_uppercase();
        let mut parts = code.split('_').filter(|p| p.chars().last().is_some_and(|c| c.is_ascii_digit()) && p.starts_with(|c: char| c.is_ascii_alphabetic()));
        let (area, room) = (parts.next()?, parts.next());
        if let Some(t) = room.and_then(|r| text(format!("PLACENAME_Z_{area}_{r}_01"))) {
            return Some(t);
        }
        let main = text(format!("PLACENAME_Z_{area}_01")).or_else(|| {
            Some(match area {
                "WR0101" => "Naturzone",
                "WR0201" => "Rüstungsinsel",
                "WR0301" => "Kronen-Schneelande",
                _ => return None,
            }.to_owned())
        })?;
        let main = match area {
            "WR0101" => "Naturzone".to_owned(),
            "WR0201" => "Rüstungsinsel".to_owned(),
            "WR0301" => "Kronen-Schneelande".to_owned(),
            _ => main,
        };
        let kind = room.map(|r| match r.trim_end_matches(|c: char| c.is_ascii_digit()) {
            "PC" => " · Pokémon-Center",
            "G" => " · Stadion",
            "S" => " · Bahnhof",
            "H" => " · Hotel",
            "B" => " · Boutique",
            "I" => " · Innenraum",
            _ => "",
        });
        Some(main + kind.unwrap_or_default())
    }

    /// Category and name of a model
    pub fn model(&self, path: &str) -> (&'static str, String) {
        let parts: Vec<&str> = path.split('/').collect();
        let stem = parts.last().map_or(path, |f| f.split('.').next().unwrap_or(f));
        let own = || stem.to_owned();
        let with = |label: Option<String>| label.map_or_else(own, |l| format!("{l} · {stem}"));
        // Files of an archive are known without their folder.
        let inside = path.split_once(".gfpak#").map(|p| p.0);
        match parts[..] {
            ["bin", "pokemon", ..] => ("Pokémon", self.pokemon(stem).unwrap_or_else(own)),
            ["bin", "chara", "data", "bd", ..] => {
                let partner = if stem.starts_with("bd0001") { 25 } else { 133 };
                ("Pokémon", self.species(partner).map_or_else(own, |n| format!("{n} · Partner · {stem}")))
            }
            ["bin", "chara", "data", "tr" | "tr_m", folder, ..] => ("Charaktere", self.person(folder).map_or_else(|| folder.to_owned(), |n| format!("{folder} ({n})"))),
            ["bin", "chara", "data", "pc", ..] => ("Spielfigur & Kleidung", self.clothes.get(stem).map_or_else(own, |n| format!("{stem} ({n})"))),
            ["bin", "chara", "data", "pd", folder, ..] => ("Spielfigur & Kleidung", folder.to_owned()),
            ["bin", "chara", "data", _, folder, ..] => ("Gegenstände", self.thing(folder)),
            ["bin", "battle", "background", ..] => ("Kampfhintergründe", own()),
            ["bin", "battle", ..] => ("Attacken & Effekte", move_label(&self.moves, stem).unwrap_or_else(own)),
            ["bin", "demo", ..] => ("Zwischensequenzen", own()),
            ["bin", "app" | "appli", ..] => ("Menü-Szenen", own()),
            ["bin", "field", "model", "buildmodel" | "com_chika" | "unit_obj", ..] => ("Gebäude & Objekte", own()),
            ["bin", "field", "model", folder, ..] => {
                let code = folder.trim_start_matches("a_");
                let group = match () {
                    _ if folder.starts_with("battlebg") || code.starts_with("btl") => "Kampfhintergründe",
                    _ if self.galar && code.contains('_') => "Gebäude & Innenräume",
                    _ if self.galar => "Karten",
                    _ if folder.starts_with("area") || folder.contains("d0") || matches!(folder, "forest" | "safari" | "gogo_park" | "gogo_play") => "Karten",
                    _ => "Gebäude & Innenräume",
                };
                let place = match folder {
                    "forest" => self.places.get("PLACENAME_R002_DUN01").cloned(),
                    "gogo_park" | "gogo_play" => self.places.get("PLACENAME_T008_DUN01").cloned(),
                    "safari" => Some("Safari-Zone".to_owned()),
                    _ if folder.starts_with("area") => self.place(stem),
                    _ if code.starts_with("btl") => code.split_once('_').and_then(|c| self.place(c.1)),
                    _ => self.place(code),
                };
                (group, with(place))
            }
            _ => match inside.unwrap_or_default() {
                a if a.contains("/demo/") => ("Zwischensequenzen", own()),
                a if a.contains("/pokecamp/") => ("Gegenstände", own()),
                a if a.contains("/field/") => ("Gebäude & Objekte", own()),
                a if ["/battle/", "/capture/", "/g_effect/"].iter().any(|w| a.contains(w)) => ("Attacken & Effekte", own()),
                a if a.contains("/background/") => ("Kampfhintergründe", own()),
                _ => ("Weitere Modelle", own()),
            },
        }
    }

    /// Balls are numbered like the items.
    fn thing(&self, folder: &str) -> String {
        let number = folder.strip_prefix("ob02").and_then(|r| r.get(..2)).and_then(|n| n.parse::<usize>().ok());
        let ball = number.filter(|n| (1..=26).contains(n)).and_then(|n| self.items.get(n)).filter(|n| readable(n));
        ball.map_or_else(|| folder.to_owned(), |n| format!("{folder} ({n})"))
    }

    /// Category and name of a single texture
    pub fn texture(&self, path: &str) -> (String, String) {
        let parts: Vec<&str> = path.split('/').collect();
        let stem = parts.last().map_or(path, |f| f.strip_suffix(".bntx").unwrap_or(f));
        let own = || stem.to_owned();
        if let ["bin", "app" | "appli", folder, ..] = parts[..] {
            let group = overlay(folder);
            let name = match folder {
                "icon_item" => self.item(stem),
                "icon_pokemon" => self.icon(stem),
                _ => None,
            };
            let group = if folder == "icon_item" && name.is_none() { "Items · Weitere" } else { group };
            return (group.to_owned(), name.unwrap_or_else(own));
        }
        let (group, _) = self.model(path);
        let area = match group {
            "Karten" | "Gebäude & Innenräume" | "Gebäude & Objekte" | "Weitere Modelle" => "Umgebung",
            "Menü-Szenen" => "Zwischensequenzen",
            g => g,
        };
        let map = |end: &str| MAPS.iter().find(|m| m.0 == end).map(|m| m.1);
        // Numbers of versions may follow: "tops_col_03"
        let kind = stem.split('_').rev().take_while(|p| p.len() < 5).find_map(map).unwrap_or("Farbe");
        let name = match area {
            "Pokémon" => self.pokemon(stem).map(|n| {
                let part = stem.split_once('_').map_or("", |p| p.1).trim_start_matches(|c: char| c.is_ascii_digit() || c == '_');
                format!("{n} · {part}")
            }),
            "Charaktere" => self.person(stem).map(|n| format!("{stem} ({n})")),
            _ => None,
        };
        (format!("{area} · {kind}"), name.unwrap_or_else(own))
    }

    /// "item_0017" -> "0017 Trank"
    fn item(&self, stem: &str) -> Option<String> {
        let id: usize = stem.strip_prefix("item_")?.parse().ok()?;
        self.items.get(id).filter(|n| readable(n) && !n.starts_with('?')).map(|n| format!("{id:04} {n}"))
    }

    /// "poke_icon_0025_01m_n_g": number of the model, form, sex and size
    fn icon(&self, stem: &str) -> Option<String> {
        let mut parts = stem.strip_prefix("poke_icon_")?.split('_');
        let own: usize = parts.next()?.parse().ok()?;
        let look = parts.next()?;
        let form = look.get(..2)?.parse().ok()?;
        // The numbers of the models stop following the species at 650.
        let label = |number| self.label(Species { number, form, female: look.ends_with('f') }, stem.ends_with("_g"));
        self.numbers.get(&own).and_then(|n| label(*n)).or_else(|| label(own))
    }

    /// Category and name of a sound by the name of its event and its bank
    pub fn sound(&self, event: Option<&str>, bank: &str) -> (&'static str, Option<String>) {
        if let Some(e) = event.map(|e| e.strip_prefix("Play_").unwrap_or(e)) {
            let lower = e.to_ascii_lowercase();
            let starts = |list: &[&str]| list.iter().any(|p| lower.starts_with(p));
            let digits = |s: &str, n: usize| s.get(..n).and_then(|d| d.parse::<usize>().ok());
            if let Some(rest) = lower.strip_prefix("pv") {
                let rest = rest.trim_start_matches('_');
                let (kind, rest) = [("btl_", " · Kampf"), ("ev_", " · Szene")].iter().find_map(|k| Some((k.1, rest.strip_prefix(k.0)?))).unwrap_or(("", rest));
                let len = rest.bytes().take_while(u8::is_ascii_digit).count();
                let label = digits(rest, len).and_then(|n| self.species(n));
                return ("Pokémon-Rufe", label.map(|l| format!("{l}{kind} · {}", rest[len..].trim_start_matches('_'))));
            }
            if starts(&["vo_bl"]) {
                let partner = if lower.contains("_pk_") { 25 } else { 133 };
                return ("Partner-Stimmen", self.species(partner).map(|n| format!("{n} · {}", e.trim_start_matches("vo_bl_"))));
            }
            if let Some(n) = digits(&lower, 3).filter(|_| lower.get(3..4) == Some("_")) {
                return ("Pokémon-Geräusche", self.species(n).map(|l| format!("{l} · {}", &e[4..])));
            }
            let of_move = |s: &str| {
                let number = s.trim_start_matches(|c: char| c.is_ascii_alphabetic());
                let len = number.bytes().take_while(u8::is_ascii_digit).count();
                let id = digits(number, len)?;
                self.moves.get(id).filter(|n| readable(n)).map(|n| format!("{id:04} {n} · {e}"))
            };
            if starts(&["ew", "se_w0"]) {
                return ("Attacken", of_move(lower.trim_start_matches("se_")).or(Some(e.to_owned())));
            }
            let group = match () {
                _ if starts(&["bgm"]) => "Musik",
                _ if starts(&["me_", "jingle"]) => "Jingles",
                _ if starts(&["ui_", "sys_", "se_system", "se_bag", "se_shop"]) => "Menü",
                _ if starts(&["pl_", "footstep", "se_boy", "se_girl", "se_ride"]) => "Spieler",
                _ if starts(&["camp", "se_refre", "se_park"]) => "Camp",
                _ if starts(&["envbase", "env", "se_field", "audience"]) => "Umgebung",
                _ if starts(&["ba_", "se_battle", "se_hokaku", "eg", "ee", "eb", "et", "es", "bk"]) => "Kampf",
                _ if starts(&["prop", "ss_"]) => "Objekte",
                _ if starts(&["sd", "ev", "sub_", "se_event", "d0", "d1", "d2", "r1d", "r2d", "r_"]) => "Zwischensequenzen",
                _ if starts(&["pm_"]) => "Pokémon-Geräusche",
                _ => "Allgemein",
            };
            return (group, Some(e.to_owned()));
        }
        let b = bank.trim_start_matches("Waza_");
        let starts = |list: &[&str]| list.iter().any(|p| b.starts_with(p));
        let group = match () {
            _ if starts(&["ew"]) => return ("Attacken", move_label(&self.moves, b)),
            _ if starts(&["BGM"]) => "Musik",
            _ if starts(&["PokemonVoice_Aibou"]) => "Partner-Stimmen",
            _ if starts(&["PokemonVoice"]) => "Pokémon-Rufe",
            _ if starts(&["Common_UI", "System"]) => "Menü",
            _ if starts(&["FieldFootsteps"]) => "Spieler",
            _ if starts(&["Battle", "ee", "eg", "bk", "es", "et", "eb"]) => "Kampf",
            _ if starts(&["a_", "Field"]) => "Umgebung",
            _ if starts(&["sd", "ev", "sub_", "d0", "d1", "d2", "r1", "r2", "r_"]) => "Zwischensequenzen",
            _ => "Weitere Klänge",
        };
        (group, None)
    }
}

/// Category of the pictures of a menu by its folder
pub fn overlay(folder: &str) -> &'static str {
    let is = |list: &[&str]| list.iter().any(|w| folder.contains(w));
    match () {
        _ if is(&["icon_item"]) => "Items",
        _ if is(&["icon_pokemon"]) => "Pokémon-Icons",
        _ if is(&["icon_player"]) => "Trainer-Porträts",
        _ if is(&["icon_company", "logo_brand"]) => "Overlay · Marken",
        _ if is(&["ribbon", "stamp"]) => "Overlay · Bänder & Zeichen",
        _ if is(&["type", "sick"]) => "Overlay · Typen & Zustände",
        _ if is(&["zukan", "pokedex"]) => "Overlay · Pokédex",
        _ if is(&["townmap", "traces"]) => "Overlay · Karte",
        _ if is(&["pokecamp", "gokigen"]) => "Overlay · Camp & Curry",
        _ if is(&["trlicen", "trlicence"]) => "Overlay · Ligakarte",
        _ if is(&["bag", "shop", "iteminfo", "item_num", "dressup", "hairsalon"]) => "Overlay · Beutel & Laden",
        _ if is(&["battle", "btl", "vs", "waza", "capture", "raid", "chika", "kumite", "tournament", "lvup"]) => "Overlay · Kampf",
        _ if is(&["box", "status", "pokelist", "poke_list", "poke_get", "report", "gogopark", "go_park", "pmgo"]) => "Overlay · Pokémon & Box",
        _ if is(&["title", "strap", "logo", "staff", "credit", "lang", "startup", "end"]) => "Titelbild & Intro",
        _ => "Overlay · Menüs",
    }
}

/// Place without the preposition: "auf dem Claw-Plateau" -> "Claw-Plateau"
fn bare(text: &str) -> &str {
    let mut words = text;
    for list in [&["in ", "im ", "auf ", "am ", "an ", "bei ", "beim ", "vor "][..], &["der ", "dem ", "den ", "einem ", "einer "]] {
        if let Some(rest) = list.iter().find_map(|w| words.strip_prefix(w)) {
            words = rest;
        }
    }
    words
}

/// Species, form and sex of a row in the catalog of models
pub fn catalog_row(t: &Table) -> Species {
    let short = |i: usize| t.field(i).and_then(|p| Some(usize::from(u16::from_le_bytes(t.buf.get(p..p + 2)?.try_into().ok()?)))).unwrap_or(0);
    Species { number: short(0), form: short(1), female: t.u8(2, 0) == 1 }
}

/// Models of Pokémon with their archive and what they show
pub fn catalog(d: &[u8]) -> Vec<(String, String, Species)> {
    let Ok(root) = flat::root(d) else { return Vec::new() };
    let row = |t: Table| {
        let mut paths = (0..t.field_count()).filter_map(|i| t.str(i));
        let (model, pak) = (paths.clone().find(|s| s.ends_with(".gfbmdl"))?, paths.find(|s| s.ends_with(".gfpak"))?);
        // One of the games keeps the numbers in a table of their own.
        let id = t.table(0).filter(|_| t.str(1).is_some()).unwrap_or(t);
        Some((model.to_owned(), pak.to_owned(), catalog_row(&id)))
    };
    let list = if root.vec(1).len > 0 { root.vec(1) } else { root.vec(0) };
    list.tables().filter_map(row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(galar: bool) -> Names {
        let species = |number, form, female| Species { number, form, female };
        Names {
            species: ["Ei", "Bisasam", "Bisaknosp"].map(str::to_owned).into(),
            forms: [((2, 1), "Galar-Form".to_owned())].into(),
            moves: ["-", "Pfund"].map(str::to_owned).into(),
            items: ["-", "Meisterball"].map(str::to_owned).into(),
            classes: [("CHAMPION1".to_owned(), "Champ".to_owned())].into(),
            places: [
                ("PLACENAME_Z_T0101_01", "in Furlongham"), ("PLACENAME_Z_D0101_01", "im Schlummerwald"),
                ("PLACENAME_TOWN004", "Azuria City"), ("PLACENAME_T004_DUN01", "Azuria-Höhle"), ("PLACENAME_ROAD023", "Route 23"),
            ].map(|(a, b)| (a.to_owned(), b.to_owned())).into(),
            clothes: HashMap::new(),
            models: [
                ("pm0001_00", species(1, 0, false)), ("pm0001_01", species(1, 0, true)), ("pm0002_00_31", species(2, 1, false)),
                ("pm0002_81_00", species(2, 0, false)),
            ].map(|(a, b)| (a.to_owned(), b)).into(),
            numbers: [(702, 1)].into(),
            galar,
        }
    }

    #[test]
    fn models_are_sorted_and_named() {
        let of = |galar: bool, p: &str| { let (g, n) = names(galar).model(p); format!("{g}: {n}") };
        assert_eq!(of(true, "bin/pokemon/pm0002_00_31/mdl/pm0002_00_31.gfbmdl"), "Pokémon: 0002 Bisaknosp · Galar-Form");
        assert_eq!(of(true, "bin/pokemon/pm0002_81_00/mdl/pm0002_81_00.gfbmdl"), "Pokémon: 0002 Bisaknosp · Gigadynamax");
        assert_eq!(of(true, "bin/pokemon/pm0001_01/mdl/pm0001_01.gfbmdl"), "Pokémon: 0001 Bisasam · Weiblich");
        assert_eq!(of(true, "bin/chara/data/tr/tr0001_00_champion/mdl/tr0001_00.gfbmdl"), "Charaktere: tr0001_00_champion (Delion, Champ)");
        assert_eq!(of(true, "bin/chara/data/ob/ob0201_00_masterball/mdl/ob0201_00.gfbmdl"), "Gegenstände: ob0201_00_masterball (Meisterball)");
        assert_eq!(of(true, "bin/field/model/a_t0101_i0201/x_00.gfbmdl"), "Gebäude & Innenräume: Furlongham · Innenraum · x_00");
        assert_eq!(of(true, "bin/field/model/a_btl01_d0101/b.gfbmdl"), "Kampfhintergründe: Schlummerwald · b");
        assert_eq!(of(false, "bin/field/model/area01/road023_00.gfbmdl"), "Karten: Route 23 · road023_00");
        assert_eq!(of(false, "bin/field/model/t004d01/t004d0101_00.gfbmdl"), "Karten: Azuria-Höhle · t004d0101_00");
        assert_eq!(of(false, "bin/field/model/t004gym/t004gym.gfbmdl"), "Gebäude & Innenräume: Azuria City · t004gym");
        assert_eq!(of(true, "bin/archive/demo/d010.gfpak#00ff/x.gfbmdl"), "Zwischensequenzen: x");
        assert_eq!(of(true, "bin/battle/waza/model/ew001_hand/ew001_hand.gfbmdl"), "Attacken & Effekte: 0001 Pfund · ew001_hand");
    }

    #[test]
    fn textures_are_sorted_by_map() {
        let of = |p: &str| { let (g, n) = names(true).texture(p); format!("{g}: {n}") };
        assert_eq!(of("bin/pokemon/pm0001_00/mdl/pm0001_00_BodyA_nor.bntx"), "Pokémon · Normal-Maps: 0001 Bisasam · BodyA_nor");
        assert_eq!(of("bin/chara/data/tr/tr0099_00_x/mdl/tr0099_00_tops_col_03.bntx"), "Charaktere · Farbe: tr0099_00_tops_col_03");
        assert_eq!(of("bin/appli/icon_item/item_0001.bntx"), "Items: 0001 Meisterball");
        assert_eq!(of("bin/appli/icon_pokemon/poke_icon_0002_01m_n.bntx"), "Pokémon-Icons: 0002 Bisaknosp · Galar-Form");
        assert_eq!(of("bin/appli/icon_pokemon/poke_icon_0702_00f_n.bntx"), "Pokémon-Icons: 0001 Bisasam · Weiblich");
        assert_eq!(of("bin/field/model/a_0101/a_0101_rock_rgn.bntx"), "Umgebung · Oberfläche: a_0101_rock_rgn");
    }

    #[test]
    fn sounds_are_named_by_their_event() {
        let n = names(true);
        assert_eq!(n.sound(Some("Play_PV_001_00_00"), "Common"), ("Pokémon-Rufe", Some("0001 Bisasam · 00_00".into())));
        assert_eq!(n.sound(Some("Play_pv0002_01"), "x"), ("Pokémon-Rufe", Some("0002 Bisaknosp · 01".into())));
        assert_eq!(n.sound(Some("Play_001_Step"), "Common"), ("Pokémon-Geräusche", Some("0001 Bisasam · Step".into())));
        assert_eq!(n.sound(Some("Play_ew001_02"), "ew001"), ("Attacken", Some("0001 Pfund · ew001_02".into())));
        assert_eq!(n.sound(None, "Waza_ew0001"), ("Attacken", Some("0001 Pfund · ew0001".into())));
        assert_eq!(n.sound(None, "BGM_Common"), ("Musik", None));
        assert_eq!(n.sound(Some("Play_é"), ""), ("Allgemein", Some("é".into())));
    }

    #[test]
    fn groups_keep_their_order() {
        let mut list = ["Weitere Texturen", "Pokémon · Masken", "Charaktere · Farbe", "Items", "Pokémon · Farbe", "Neu"];
        list.sort_by_key(|g| rank(g));
        assert_eq!(list, ["Items", "Pokémon · Farbe", "Pokémon · Masken", "Charaktere · Farbe", "Weitere Texturen", "Neu"]);
    }
}
