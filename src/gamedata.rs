//! Data of a game apart from pictures and sounds: values, maps, texts and
//! scripts, in the same form for all games.
//!
//! Every record is a JSON object with a stable id such as `pokemon/25` or
//! `map/24.4`. Records refer to each other by these ids. The README describes
//! the fields, `check` makes sure that no reference leads nowhere.

use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Order and German names of all tables
pub const TABLES: [(&str, &str); 11] = [
    ("pokemon", "Pokémon"),
    ("moves", "Attacken"),
    ("abilities", "Fähigkeiten"),
    ("items", "Items"),
    ("types", "Typen"),
    ("trainers", "Trainer"),
    ("encounters", "Wilde Pokémon"),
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

    pub const LEGEND: [(char, &str); 14] = [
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
    ];
}

/// Fields that hold text of the game, in which something like an id is no
/// reference
const TEXT_FIELDS: [&str; 7] = ["name", "german", "description", "category", "class", "by", "plain_text"];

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
        let (table, i) = self.index.get(id)?;
        self.tables.get_mut(table)?.get_mut(*i)
    }

    /// Records whose name, id or content has all words
    pub fn search(&self, table: Option<&str>, query: &str) -> Vec<&Record> {
        let words: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_owned).collect();
        let fits = |r: &&Record| {
            let mut hay = format!("{} {}", r.name, r.id).to_lowercase();
            if words.iter().all(|w| hay.contains(w)) {
                return true;
            }
            hay += &r.value.to_string().to_lowercase();
            words.iter().all(|w| hay.contains(w))
        };
        self.tables().filter(|t| table.is_none_or(|w| w == t.0)).flat_map(|t| t.2).filter(fits).collect()
    }

    /// References to something that does not exist: from, to. `known` are the
    /// paths of the pictures and sounds, to which records refer as well.
    pub fn check(&self, known: &HashSet<&str>) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for r in self.tables.values().flatten() {
            references(&r.value, &mut |to| {
                if !self.index.contains_key(to) && !known.contains(to) {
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
    match v {
        Value::String(s) if is_id(s) => f(s),
        Value::Array(list) => list.iter().for_each(|v| references(v, f)),
        Value::Object(map) => {
            map.iter().filter(|(k, _)| !TEXT_FIELDS.contains(&k.as_str())).for_each(|(_, v)| references(v, f));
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
        assert_eq!(d.tables().map(|t| t.1).collect::<Vec<_>>(), ["Pokémon", "Attacken"]);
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
