//! Rows and columns of the tables, and scripts line by line, as the viewer
//! and the tools for agents show them.

use super::{Dataset, is_id, words};
use serde_json::Value;

pub struct Column {
    pub title: String,
    /// In points at normal size
    pub width: f32,
}

pub struct Table {
    pub columns: Vec<Column>,
    /// One row for each record, in the order of the table
    pub rows: Vec<Vec<String>>,
}

type Columns = &'static [(&'static str, &'static str, f32)];

/// Title, field and width. What starts with @ is put together from several
/// fields.
const COLUMNS: [(&str, Columns); 19] = [
    ("pokemon", &[
        ("Nr.", "number", 48.0), ("Name", "name", 130.0), ("Deutsch", "german", 130.0), ("Typen", "types", 150.0), ("Fähigkeiten", "abilities", 190.0),
        ("KP", "stats.hp", 46.0), ("Angriff", "stats.attack", 58.0), ("Vert.", "stats.defense", 52.0), ("Spezial", "stats.special", 60.0),
        ("Sp.-Ang.", "stats.special_attack", 66.0), ("Sp.-Vert.", "stats.special_defense", 68.0), ("Init.", "stats.speed", 48.0),
        ("Fangrate", "catch_rate", 68.0),
    ]),
    ("moves", &[
        ("Nr.", "number", 48.0), ("Name", "name", 150.0), ("Typ", "type", 100.0), ("Kategorie", "category", 90.0), ("Stärke", "power", 58.0),
        ("Genauigkeit", "accuracy", 86.0), ("AP", "pp", 44.0), ("Priorität", "priority", 66.0), ("Effekt", "effect", 56.0),
        ("Chance", "effect_chance", 60.0), ("Beschreibung", "description", 420.0),
    ]),
    ("abilities", &[("Nr.", "number", 48.0), ("Name", "name", 170.0), ("Beschreibung", "description", 520.0)]),
    ("items", &[
        ("Nr.", "number", 48.0), ("Name", "name", 160.0), ("Preis", "price", 64.0), ("Tasche", "pocket", 100.0), ("Lehrt", "teaches", 150.0),
        ("Effekt", "held_effect", 60.0), ("Parameter", "parameter", 74.0), ("Beschreibung", "description", 420.0),
    ]),
    ("natures", &[
        ("Nr.", "number", 48.0), ("Name", "name", 150.0), ("Erhöht", "raises", 110.0), ("Senkt", "lowers", 110.0), ("Beschreibung", "description", 420.0),
    ]),
    ("recipes", &[
        ("Name", "name", 230.0), ("Ergibt", "result", 170.0), ("Anzahl", "quantity", 58.0), ("Zutaten", "ingredients", 420.0), ("Kosten", "cost", 70.0),
        ("Bedingung", "condition", 200.0),
    ]),
    ("shops", &[("Name", "name", 230.0), ("Ort", "place", 170.0), ("Währung", "currency", 90.0), ("Angebot", "@offers", 560.0)]),
    ("gifts", &[
        ("Name", "name", 190.0), ("Art", "kind", 100.0), ("Pokémon", "pokemon", 150.0), ("Level", "level", 54.0), ("Item", "item", 150.0),
        ("Verlangt", "wants", 150.0),
    ]),
    ("rewards", &[("Name", "name", 230.0), ("Art", "kind", 130.0), ("Items", "@prizes", 560.0)]),
    ("quests", &[
        ("Nr.", "number", 48.0), ("Name", "name", 230.0), ("Art", "kind", 100.0), ("Auftraggeber", "client", 170.0), ("Belohnung", "prizes", 420.0),
        ("Beschreibung", "description", 420.0),
    ]),
    ("types", &[("Nr.", "number", 48.0), ("Angriff mit", "name", 110.0), ("Schaden", "damage", 78.0), ("", "@factors", 72.0)]),
    ("trainers", &[
        ("Klasse", "class", 150.0), ("Name", "name", 130.0), ("Nr.", "number", 44.0), ("Kampf", "battle", 80.0), ("Team", "@party", 430.0),
        ("Items", "items", 170.0), ("Preisgeld", "reward", 74.0),
    ]),
    ("encounters", &[("Karte", "name", 170.0), ("Methoden", "@methods", 140.0), ("Level", "@levels", 60.0), ("Pokémon", "@wild", 520.0)]),
    ("characters", &[("Nr.", "number", 48.0), ("Name", "name", 200.0), ("Pokémon", "pokemon", 200.0)]),
    ("habitats", &[
        ("Nr.", "number", 48.0), ("Name", "name", 230.0), ("Bestandteile", "@parts", 360.0), ("Pokémon", "@guests", 320.0), ("Beschreibung", "description", 420.0),
    ]),
    ("maps", &[
        ("ID", "@id", 64.0), ("Name", "name", 200.0), ("Umgebung", "environment", 90.0), ("Breite", "width", 56.0), ("Höhe", "height", 52.0),
        ("Tileset", "tileset", 90.0), ("Musik", "music", 190.0), ("Personen", "@people", 68.0), ("Warps", "@warps", 54.0),
        ("Schilder", "@signs", 64.0), ("Items", "@hidden_items", 50.0), ("Nachbarn", "@connections", 72.0),
    ]),
    ("tilesets", &[("ID", "@id", 64.0), ("Name", "name", 160.0), ("Gras", "grass_tile", 52.0), ("Begehbar", "@passable_tiles", 72.0)]),
    ("texts", &[("ID", "@id", 80.0), ("Text", "text", 560.0), ("Verwendet von", "@users", 260.0)]),
    ("scripts", &[
        ("ID", "@id", 80.0), ("Name", "name", 300.0), ("Sprache", "language", 100.0), ("Übersetzt", "translated", 76.0), ("Befehle", "@commands", 62.0),
        ("Verwendet von", "@users", 260.0),
    ]),
];

impl Dataset {
    /// What a person calls the thing an id stands for
    pub fn label(&self, id: &str) -> String {
        let Some(r) = self.get(id) else { return id.to_owned() };
        match self.index[id].0 {
            "pokemon" => match r.value["german"].as_str() {
                Some(g) if g.to_lowercase() != r.name.to_lowercase() => format!("{} ({g})", r.name),
                _ => r.name.clone(),
            },
            "trainers" => match r.value["class"].as_str() {
                Some(c) if c != r.name => format!("{c} {}", r.name),
                _ => r.name.clone(),
            },
            "texts" => format!("„{}“", r.name),
            _ if r.name.trim().is_empty() => id.to_owned(),
            _ => r.name.clone(),
        }
    }

    /// A value in one line, with names in place of ids
    pub fn plain(&self, v: &Value) -> String {
        match v {
            Value::Null => String::new(),
            Value::Bool(b) => if *b { "ja" } else { "nein" }.into(),
            Value::Number(n) => match n.as_f64() {
                Some(f) if f.fract() == 0.0 => format!("{f:.0}"),
                _ => n.to_string(),
            },
            Value::String(s) if is_id(s) => self.label(s),
            Value::String(s) => s.split_whitespace().collect::<Vec<_>>().join(" "),
            Value::Array(l) => l.iter().map(|v| self.plain(v)).collect::<Vec<_>>().join(", "),
            Value::Object(m) => m.iter().map(|(k, v)| format!("{} {}", words::field(k), self.plain(v))).collect::<Vec<_>>().join(" "),
        }
    }

    pub fn rows(&self, table: &str) -> Table {
        let list = self.table(table);
        let mut columns = Vec::new();
        for (title, field, width) in COLUMNS.iter().find(|c| c.0 == table).map_or(&[][..], |c| c.1) {
            if *field == "@factors" {
                columns.extend(list.iter().map(|t| (t.name.clone(), Some(t.id.as_str()), *field, *width)));
            } else if *field == "german" && list.iter().all(|r| r.value["german"].as_str().is_none_or(|g| g == r.name)) {
                // German games would show every name twice.
            } else if field.starts_with('@') || list.iter().any(|r| !at(&r.value, field).is_null()) {
                // Games do not have all of the fields.
                columns.push(((*title).to_owned(), None, *field, *width));
            }
        }
        let cell = |r: &super::Record, target: Option<&str>, field: &str| match target {
            Some(t) => self.plain(&r.value["attack_factors"][t]),
            None => self.cell(&r.value, field),
        };
        let rows = list.iter().map(|r| columns.iter().map(|c| cell(r, c.1, c.2)).collect()).collect();
        Table { columns: columns.into_iter().map(|c| Column { title: c.0, width: c.3 }).collect(), rows }
    }

    fn cell(&self, r: &Value, field: &str) -> String {
        let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
        let unique = |all: Vec<String>| {
            let mut out: Vec<String> = Vec::new();
            all.into_iter().filter(|v| !v.is_empty()).for_each(|v| if !out.contains(&v) { out.push(v) });
            out.join(", ")
        };
        let slots = || list(&r["areas"]).iter().flat_map(|a| list(&a["slots"])).collect::<Vec<_>>();
        match field {
            "@id" => r["id"].as_str().and_then(|i| i.split_once('/')).map_or(String::new(), |i| i.1.to_owned()),
            "@party" => list(&r["party"]).iter().map(|p| format!("{} {}", self.plain(&p["pokemon"]), self.plain(&p["level"]))).collect::<Vec<_>>().join(", "),
            "@offers" => unique(list(&r["offers"]).iter().map(|o| self.plain(&o["item"])).collect()),
            "@prizes" => unique(list(&r["items"]).iter().map(|o| self.plain(&o["item"])).collect()),
            "@wild" => unique(slots().iter().map(|s| self.plain(&s["pokemon"])).collect()),
            "@guests" => unique(list(&r["slots"]).iter().map(|s| self.plain(&s["pokemon"])).collect()),
            // "4 Grünes Grasbüschel"
            "@parts" => list(&r["parts"]).iter().map(|p| {
                let what = ["item", "group"].iter().map(|k| self.plain(&p[*k])).find(|t| !t.is_empty());
                format!("{} {}", self.plain(&p["quantity"]), what.unwrap_or_else(|| words::value("unknown")))
            }).collect::<Vec<_>>().join(", "),
            "@methods" => unique(list(&r["areas"]).iter().map(|a| words::value(a["method"].as_str().unwrap_or_default())).collect()),
            "@levels" => {
                let level = |k: &str| slots().iter().filter_map(|s| s[k].as_u64()).collect::<Vec<_>>();
                match (level("min_level").iter().min(), level("max_level").iter().max()) {
                    (Some(a), Some(b)) if a != b => format!("{a}–{b}"),
                    (Some(a), _) => a.to_string(),
                    _ => String::new(),
                }
            }
            "@users" => unique(list(&r["used_by"]).iter().map(|u| format!("{} · {}", self.plain(&u["map"]), u["by"].as_str().unwrap_or_default())).collect()),
            f if f.starts_with('@') => list(&r[&f[1..]]).len().to_string(),
            f => match at(r, f) {
                // Words of the format, as opposed to texts of the game
                Value::String(s) if ["pocket", "damage", "environment", "language", "battle", "kind", "currency", "raises", "lowers"].contains(&f) || f == "category" => words::value(s),
                v => self.plain(v),
            },
        }
    }

    /// Records that refer to this one
    pub fn users(&self, id: &str) -> Vec<&super::Record> {
        let refers = |r: &&super::Record| {
            let mut found = false;
            super::references(&r.value, &mut |to| found |= to == id);
            found && r.id != id
        };
        self.tables().flat_map(|t| t.2).filter(refers).collect()
    }
}

fn at<'a>(v: &'a Value, path: &str) -> &'a Value {
    path.split('.').fold(v, |v, k| &v[k])
}

/// One command of a script
#[derive(Debug, PartialEq)]
pub struct Line {
    /// Others jump here by this name.
    pub label: Option<String>,
    pub command: String,
    pub args: Vec<Arg>,
}

#[derive(Debug, PartialEq)]
pub struct Arg {
    pub name: String,
    pub text: String,
    /// The record it stands for
    pub id: Option<String>,
}

/// The commands of a script
pub fn script(d: &Dataset, v: &Value) -> Vec<Line> {
    let arg = |(name, v): (&String, &Value)| {
        let id = v.as_str().filter(|s| is_id(s)).map(str::to_owned);
        Arg { name: name.clone(), text: d.plain(v), id }
    };
    let line = |c: &Value| {
        let m = c.as_object()?;
        Some(Line {
            label: c["label"].as_str().map(str::to_owned),
            command: c["command"].as_str().unwrap_or_default().to_owned(),
            args: m.iter().filter(|(k, v)| !v.is_null() && !["label", "command"].contains(&k.as_str())).map(arg).collect(),
        })
    };
    v["commands"].as_array().into_iter().flatten().filter_map(line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn data() -> Dataset {
        let mut d = Dataset::default();
        d.add("pokemon", "pokemon/16", "PIDGEY", json!({"number": 16, "german": "Taubsi", "stats": {"hp": 40}}));
        d.add("trainers", "trainer/1/1", "FALKNER", json!({"class": "LEADER", "party": [{"pokemon": "pokemon/16", "level": 7}]}));
        d.add("types", "type/0", "NORMAL", json!({"attack_factors": {"type/0": 1.0, "type/8": 0.5}}));
        d.add("types", "type/8", "GHOST", json!({"attack_factors": {"type/0": 0.0, "type/8": 2.0}}));
        d.add("texts", "text/1", "Hi", json!({"text": "Hi\nthere", "used_by": []}));
        d
    }

    #[test]
    fn tables_show_names_and_only_columns_in_use() {
        let d = data();
        let t = d.rows("pokemon");
        assert_eq!(t.columns.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), ["Nr.", "Name", "Deutsch", "KP"]);
        assert_eq!(t.rows, [["16", "PIDGEY", "Taubsi", "40"]]);
        let team = d.rows("trainers");
        assert_eq!(team.rows[0][2], "PIDGEY (Taubsi) 7");
        let mut homes = data();
        homes.add("habitats", "habitat/1", "Grass", json!({"parts": [{"group": "Tisch", "quantity": 2}, {"group": null, "missing_group": 41, "quantity": 1}], "slots": [{"pokemon": "pokemon/16"}, {"pokemon": "pokemon/16"}]}));
        assert_eq!(homes.rows("habitats").rows, [["Grass", "2 Tisch, 1 unbekannt", "PIDGEY (Taubsi)"]]);
        let types = d.rows("types");
        assert_eq!(types.columns.last().map(|c| c.title.as_str()), Some("GHOST"));
        assert_eq!(types.rows, [["NORMAL", "1", "0.5"], ["GHOST", "0", "2"]]);
        assert_eq!(d.users("pokemon/16").iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["trainer/1/1"]);
    }

    #[test]
    fn scripts_become_lines() {
        let v = json!({"commands": [{"command": "writetext", "text": "text/1", "label": "01.4000"}, {"command": "end"}]});
        let lines = script(&data(), &v);
        assert_eq!((lines.len(), lines[0].label.as_deref(), lines[1].args.len()), (2, Some("01.4000"), 0));
        assert_eq!(lines[0].args, [Arg { name: "text".into(), text: "„Hi“".into(), id: Some("text/1".into()) }]);
    }
}
