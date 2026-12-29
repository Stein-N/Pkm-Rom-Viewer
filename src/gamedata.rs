//! Data of a game apart from pictures and sounds: values, maps, texts and
//! scripts, in the same form for all games.
//!
//! Every record is a JSON object with a stable id such as `pokemon/25` or
//! `map/24.4`. Records refer to each other by these ids. docs/Datenformat.md describes
//! the fields, `check` makes sure that no reference leads nowhere.

pub mod effects;
pub mod ids;
pub mod export;
pub mod languages;
pub mod table;
pub mod words;

use rayon::prelude::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;

/// Order and German names of all tables
pub const TABLES: [(&str, &str); 20] = [
    ("pokemon", "Pokémon"),
    ("characters", "Bewohner"),
    ("moves", "Attacken"),
    ("abilities", "Fähigkeiten"),
    ("natures", "Wesen"),
    ("items", "Items"),
    ("types", "Typen"),
    ("goods", "Weitere Gegenstände"),
    ("recipes", "Rezepte"),
    ("trainers", "Trainer"),
    ("encounters", "Wilde Pokémon"),
    ("habitats", "Habitate"),
    ("shops", "Händler"),
    ("gifts", "Geschenke und Tausche"),
    ("rewards", "Belohnungen"),
    ("quests", "Aufgaben"),
    ("maps", "Karten"),
    ("tilesets", "Tilesets"),
    ("texts", "Texte"),
    ("scripts", "Skripte"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub id: String,
    pub name: String,
    /// An object; `id` and `name` are in it as well.
    pub value: Value,
}

#[derive(Default)]
pub struct Dataset {
    tables: BTreeMap<&'static str, Vec<Record>>,
    index: HashMap<String, (&'static str, usize)>,
    /// What could not be read, for the user
    pub notes: Vec<String>,
    /// Languages other than the one of the records
    pub languages: Vec<languages::Language>,
    /// Name and content of every record in lower case, as soon as somebody
    /// searches
    words: OnceLock<HashMap<&'static str, Vec<(String, String)>>>,
}

/// Signs in the grid of a map, one for each field a person can stand on
pub mod field {
    pub const FREE: char = '.';
    pub const BLOCKED: char = '#';
    pub const WATER: char = 'w';
    pub const GRASS: char = 'g';
    /// One can only jump over it in this direction.
    pub const LEDGE_DOWN: char = 'v';
    pub const LEDGE_UP: char = '^';
    pub const LEDGE_LEFT: char = '<';
    pub const LEDGE_RIGHT: char = '>';
    pub const DOOR: char = 'd';
    pub const ICE: char = 'i';
    pub const COUNTER: char = 'c';
    pub const CUT_TREE: char = 't';
    pub const WATERFALL: char = 'f';
    pub const WHIRLPOOL: char = 'o';
    pub const ROCK_CLIMB: char = 'r';
    pub const MARSH: char = 'm';
    pub const DEEP_SNOW: char = 's';
    pub const DEEP_SAND: char = 'a';
    /// Two wild Pokémon at once are possible here.
    pub const DARK_GRASS: char = 'G';
    /// Part of the rectangle around the map that belongs to another one
    pub const OUTSIDE: char = ' ';

    /// Sides one cannot cross, by the number for the kind of ground that the third and
    /// fourth generation share
    pub fn sides(kind: i64) -> &'static [&'static str] {
        match kind {
            0x30 => &["right"],
            0x31 => &["left"],
            0x32 => &["up"],
            0x33 => &["down"],
            0x34 => &["up", "right"],
            0x35 => &["up", "left"],
            0x36 => &["down", "right"],
            0x37 => &["down", "left"],
            0x49 => &["up", "down"],
            0x4A => &["left", "right"],
            _ => &[],
        }
    }

    pub const LEGEND: [(char, &str); 20] = [
        (FREE, "free"),
        (BLOCKED, "blocked"),
        (WATER, "water"),
        (GRASS, "tall_grass"),
        (LEDGE_DOWN, "ledge_down"),
        (LEDGE_UP, "ledge_up"),
        (LEDGE_LEFT, "ledge_left"),
        (LEDGE_RIGHT, "ledge_right"),
        (DOOR, "door"),
        (ICE, "ice"),
        (COUNTER, "counter"),
        (CUT_TREE, "cut_tree"),
        (WATERFALL, "waterfall"),
        (WHIRLPOOL, "whirlpool"),
        (ROCK_CLIMB, "rock_climb"),
        (MARSH, "marsh"),
        (DEEP_SNOW, "deep_snow"),
        (DEEP_SAND, "deep_sand"),
        (DARK_GRASS, "dark_grass"),
        (OUTSIDE, "outside"),
    ];
}

/// Fields that hold text of the game, in which something like an id is no
/// reference
const TEXT_FIELDS: [&str; 9] = ["name", "german", "description", "category", "class", "by", "plain_text", "arguments", "values"];

/// Fields that name a picture or sound of the viewer, never a record
pub const ASSETS: [&str; 6] = ["picture", "pictures", "sprite", "icon", "cry", "music"];

impl Dataset {
    /// Adds a record. `value` is an object without `id` and `name`. A second
    /// one with the same id is ignored.
    pub fn add(&mut self, table: &'static str, id: impl Into<String>, name: impl Into<String>, mut value: Value) {
        debug_assert!(TABLES.iter().any(|t| t.0 == table) && value.is_object());
        let (id, name) = (id.into(), name.into());
        if self.index.contains_key(&id) {
            return;
        }
        (value["id"], value["name"]) = (json!(id), json!(name));
        let list = self.tables.entry(table).or_default();
        self.index.insert(id.clone(), (table, list.len()));
        list.push(Record { id, name, value });
        self.words = OnceLock::new();
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    /// The tables with something in them: id, German name and records
    pub fn tables(&self) -> impl Iterator<Item = (&'static str, &'static str, &[Record])> {
        TABLES.iter().filter_map(|(id, title)| Some((*id, *title, self.tables.get(id)?.as_slice())))
    }

    pub fn table(&self, id: &str) -> &[Record] {
        self.tables.get(id).map_or(&[], Vec::as_slice)
    }

    pub fn get(&self, id: &str) -> Option<&Record> {
        let (table, i) = self.index.get(id)?;
        self.tables.get(table)?.get(*i)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Record> {
        self.words = OnceLock::new();
        let (table, i) = self.index.get(id)?;
        self.tables.get_mut(table)?.get_mut(*i)
    }

    /// A text in another language, or as it is in the records
    pub fn text(&self, id: &str, language: Option<usize>) -> Option<&str> {
        let own = self.get(id)?.value["text"].as_str();
        language.and_then(|l| self.languages.get(l)?.texts().get(id)).map(String::as_str).or(own)
    }

    /// Records with all words in name, id, texts and the names of what they
    /// refer to. Matches in the name come first.
    pub fn search(&self, table: Option<&str>, query: &str) -> Vec<&Record> {
        let tables = self.tables().filter(|t| table.is_none_or(|w| w == t.0));
        let mut found: Vec<(bool, &Record)> =
            tables.flat_map(|t| self.find(t.0, query).into_iter().map(|(i, name)| (!name, &t.2[i]))).collect();
        found.sort_by_key(|f| f.0);
        found.into_iter().map(|f| f.1).collect()
    }

    /// Positions of the matches in a table, and whether the name matches
    pub fn find(&self, table: &str, query: &str) -> Vec<(usize, bool)> {
        let query = query.to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        let list = crate::once::once(&self.words, || self.collect_words()).get(table);
        let fits = |(i, (name, all)): (usize, &(String, String))| {
            let in_name = words.iter().all(|w| name.contains(w));
            (in_name || words.iter().all(|w| name.contains(w) || all.contains(w))).then_some((i, in_name))
        };
        list.into_iter().flatten().enumerate().filter_map(fits).collect()
    }

    fn collect_words(&self) -> HashMap<&'static str, Vec<(String, String)>> {
        let words = |r: &Record| {
            let mut all = String::new();
            self.gather("", &r.value, &mut all);
            (format!("{} {} {}", r.name, r.id, r.value["german"].as_str().unwrap_or_default()).to_lowercase(), all.to_lowercase())
        };
        self.tables.iter().map(|(t, list)| (*t, list.par_iter().map(words).collect())).collect()
    }

    fn gather(&self, key: &str, v: &Value, out: &mut String) {
        match v {
            Value::String(s) => {
                // Lines end anywhere in the middle of a sentence.
                *out += &s.replace('\n', " ");
                if let Some(r) = self.get(s).filter(|_| is_id(s)) {
                    *out += &format!(" {} {}", r.name, r.value["german"].as_str().unwrap_or_default());
                }
                out.push(' ');
            }
            // Other numbers would match nearly every search.
            Value::Number(n) if key.contains("event") || key == "flag" => *out += &format!("{key}={n} "),
            Value::Array(l) => l.iter().for_each(|v| self.gather(key, v, out)),
            Value::Object(m) => m.iter().filter(|(k, _)| *k != "fields").for_each(|(k, v)| self.gather(k, v, out)),
            _ => {}
        }
    }

    /// References to something that does not exist: from, to. `known` are the
    /// paths of the pictures and sounds, to which records refer as well.
    pub fn check(&self, known: &HashSet<&str>) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for r in self.tables.values().flatten() {
            walk("", &r.value, &mut |key, to| {
                // The text itself, such as "n/a"
                if key == "text" && r.id.starts_with("text/") {
                    return;
                }
                let picture = ASSETS.contains(&key);
                if !known.contains(to) && (picture || !self.index.contains_key(to)) {
                    out.push((r.id.clone(), to.to_owned()));
                }
            });
        }
        out.sort();
        out.dedup();
        out
    }
}

/// Calls `f` for every string that looks like an id, except in texts.
pub fn references(v: &Value, f: &mut impl FnMut(&str)) {
    walk("", v, &mut |_, s| f(s));
}

/// The same with the name of the field
fn walk(key: &str, v: &Value, f: &mut impl FnMut(&str, &str)) {
    match v {
        Value::String(s) if is_id(s) => f(key, s),
        Value::Array(list) => list.iter().for_each(|v| walk(key, v, f)),
        Value::Object(map) => {
            map.iter().filter(|(k, _)| !TEXT_FIELDS.contains(&k.as_str())).for_each(|(k, v)| walk(k, v, f));
        }
        _ => {}
    }
}

/// "pokemon/25", "map/24.4"
fn is_id(s: &str) -> bool {
    s.split_once('/').is_some_and(|(kind, rest)| {
        !kind.is_empty() && kind.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') && !rest.is_empty() && !rest.contains(char::is_whitespace)
    })
}

/// Maps with the people, signs and so on that use a text or script
pub type Users = Vec<(String, String)>;

/// Notes somebody once.
pub fn note(users: &mut Users, map: &str, who: &str) {
    if !users.iter().any(|(m, w)| m == map && w == who) {
        users.push((map.to_owned(), who.to_owned()));
    }
}

pub fn used_by(users: &Users) -> Value {
    users.iter().filter(|u| !u.0.is_empty()).map(|(map, who)| json!({"map": map, "by": who})).collect()
}

/// "Alabastia · person/2", or the address for what nobody uses directly
pub fn title(users: &Users, address: String, out: &Dataset) -> String {
    let Some((map, who)) = users.first().filter(|u| !u.0.is_empty()) else { return address };
    format!("{} · {who}", out.get(map).map_or(map.as_str(), |m| m.name.as_str()))
}

/// The grid of a map with its legend, reduced to the signs in use
pub fn grid(rows: Vec<String>) -> Value {
    let used: HashSet<char> = rows.iter().flat_map(|r| r.chars()).collect();
    let legend: serde_json::Map<String, Value> =
        field::LEGEND.iter().filter(|l| used.contains(&l.0)).map(|l| (l.0.to_string(), json!(l.1))).collect();
    json!({"legend": legend, "rows": rows})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> Dataset {
        let mut d = Dataset::default();
        d.add("pokemon", "pokemon/1", "BULBASAUR", json!({"german": "Bisasam", "evolutions": [{"to": "pokemon/2"}]}));
        d.add("moves", "move/1", "POUND", json!({"by": "move/99", "text": "Two words/with a slash", "power": 40}));
        d
    }

    #[test]
    fn records_are_found_by_id_and_content() {
        let mut d = data();
        d.add("moves", "move/1", "AGAIN", json!({}));
        assert_eq!(d.table("moves").len(), 1);
        assert_eq!(d.get("move/1").map(|r| r.value["name"].clone()), Some(json!("POUND")));
        let ids = |table, q: &str| d.search(table, q).iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        assert_eq!((ids(None, "bisasam"), ids(Some("moves"), "bisasam")), (vec!["pokemon/1".to_owned()], vec![]));
        // Whoever refers to it is found as well, but after it.
        d.add("trainers", "trainer/1/1", "FALKNER", json!({"party": [{"pokemon": "pokemon/1"}]}));
        let ids = |table, q: &str| d.search(table, q).iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(None, "bisasam"), ["pokemon/1", "trainer/1/1"]);
        assert_eq!(d.tables().map(|t| t.1).collect::<Vec<_>>(), ["Pokémon", "Attacken", "Trainer"]);
    }

    #[test]
    fn references_that_lead_nowhere_are_reported() {
        let mut d = data();
        assert_eq!(d.check(&HashSet::new()), [("pokemon/1".to_owned(), "pokemon/2".to_owned())]);
        d.add("pokemon", "pokemon/2", "IVYSAUR", json!({}));
        assert!(d.check(&HashSet::new()).is_empty());
        d.add("moves", "move/2", "KARATE CHOP", json!({"picture": "effect/2"}));
        assert!(d.check(&HashSet::from(["effect/2"])).is_empty() && d.check(&HashSet::new()).len() == 1);
    }

    #[test]
    fn a_grid_explains_its_signs() {
        let g = grid(vec!["#.".into(), "g.".into()]);
        assert_eq!(g["legend"], json!({"#": "blocked", ".": "free", "g": "tall_grass"}));
    }
}
