//! Writes the data as JSON files, one for each table and one for each map.

use super::{Dataset, Record, references};
use crate::batch::{file_name, write};
use crate::library::{Asset, Kind};
use crate::naming::Places;
use anyhow::{Result, ensure};
use rayon::prelude::*;
use serde_json::{Map, Value, json};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

/// Changes when a program that reads the files has to be adapted.
const FORMAT: u32 = 1;

/// Writes the chosen tables, or all, into a folder and returns the paths.
/// Files of tables that were not chosen stay as they are.
pub fn export(d: &Dataset, game: &str, assets: &[Asset], only: Option<&[String]>, dir: &Path) -> Result<Vec<PathBuf>> {
    let chosen = |id: &str| only.is_none_or(|o| o.iter().any(|t| t == id));
    ensure!(d.tables().any(|t| chosen(t.0)), "Nichts ausgewählt");
    let (mut files, mut tables, mut paths) = (Vec::new(), Map::new(), BTreeSet::new());
    for (id, title, list) in d.tables() {
        let mut entry = json!({"title": title, "count": list.len()});
        if id == "maps" {
            let name = |r: &Record| format!("maps/{}.json", file_name(r.id.split_once('/').map_or(&r.id, |i| i.1)));
            entry["files"] = list.iter().map(|r| (r.id.clone(), json!({"name": r.name, "file": name(r)}))).collect::<Map<_, _>>().into();
            if chosen(id) {
                files.extend(list.iter().map(|r| (dir.join(name(r)), Body::Map(r))));
            } else if !dir.join("maps").is_dir() {
                continue;
            }
        } else {
            let file = format!("{id}.json");
            entry["file"] = json!(file);
            if chosen(id) {
                files.push((dir.join(file), Body::Table(id, list)));
            } else if !dir.join(file).is_file() {
                continue;
            }
        }
        // Other languages have the same ids and only the texts.
        if id == "texts" && !d.languages.is_empty() {
            entry["languages"] = d.languages.iter().map(|l| (l.code.to_owned(), json!({"name": l.name, "file": format!("texts/{}.json", l.code)}))).collect::<Map<_, _>>().into();
        }
        for r in list {
            references(&r.value, &mut |to| _ = paths.insert(to.to_owned()));
        }
        tables.insert(id.into(), entry);
    }
    // Pictures and sounds the records name, to find them in other exports
    let by_path: HashMap<&str, (usize, &Asset)> = assets.iter().enumerate().map(|(i, a)| (a.path.as_str(), (i, a))).collect();
    let mut places = HashMap::new();
    let used = paths.iter().filter_map(|p| Some((p, by_path.get(p.as_str())?)));
    let used: Map<String, Value> = used
        .map(|(p, &(i, a))| {
            let file = places.entry(a.kind).or_insert_with(|| Places::new(assets, a.kind)).of(i);
            (p.clone(), json!({"kind": kind(a.kind), "group": a.group, "name": a.name, "file": file}))
        })
        .collect();
    let index = json!({
        "format": FORMAT, "program": concat!("Pkm ROM Viewer ", env!("CARGO_PKG_VERSION")), "game": game,
        "tables": tables, "assets": "assets.json", "notes": d.notes,
    });
    files.push((dir.join("assets.json"), Body::Value(json!({"format": FORMAT, "assets": used}))));
    files.push((dir.join("index.json"), Body::Value(index)));
    let mut written = files.into_par_iter().map(|(path, body)| write(&path, body.text().as_bytes()).map(|()| path)).collect::<Result<Vec<_>>>()?;
    // One after the other, because each one is large
    for l in d.languages.iter().filter(|_| chosen("texts")) {
        let path = dir.join(format!("texts/{}.json", l.code));
        l.once(|texts| write(&path, translation(l.code, texts).as_bytes()))?;
        written.push(path);
    }
    Ok(written)
}

fn translation(code: &str, texts: &super::languages::Texts) -> String {
    let mut lines: Vec<String> = texts.iter().map(|(id, t)| format!("{}: {}", json!(id), json!(t))).collect();
    lines.sort_unstable();
    format!("{{\"format\": {FORMAT}, \"language\": \"{code}\", \"texts\": {{\n{}\n}}}}\n", lines.join(",\n"))
}

fn kind(k: Kind) -> &'static str {
    match k {
        Kind::Model => "model",
        Kind::Texture => "texture",
        Kind::Sound => "sound",
        Kind::World => "map",
    }
}

enum Body<'a> {
    Table(&'static str, &'a [Record]),
    Map(&'a Record),
    Value(Value),
}

impl Body<'_> {
    fn text(&self) -> String {
        match self {
            // Records by id, one in each line, so that versions can be compared
            Body::Table(id, list) => {
                let lines: Vec<String> = list.iter().map(|r| format!("{}: {}", json!(r.id), r.value)).collect();
                format!("{{\"format\": {FORMAT}, \"table\": \"{id}\", \"records\": {{\n{}\n}}}}\n", lines.join(",\n"))
            }
            Body::Map(r) => {
                let mut v = r.value.clone();
                v["format"] = json!(FORMAT);
                format!("{v:#}\n")
            }
            Body::Value(v) => format!("{v:#}\n"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_and_maps_become_files() {
        let mut d = Dataset::default();
        d.add("pokemon", "pokemon/1", "FLABÉBÉ", json!({"pictures": ["pokemon/1/front"]}));
        d.add("pokemon", "pokemon/2", "B", json!({}));
        d.add("maps", "map/24.4", "Route", json!({"warps": []}));
        let asset = Asset { kind: Kind::Texture, group: "G".into(), name: "N".into(), path: "pokemon/1/front".into() };
        let dir = std::env::temp_dir().join(format!("pkm-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let read = |f: &str| serde_json::from_slice::<Value>(&std::fs::read(dir.join(f)).unwrap()).unwrap();
        // One table alone does not promise the others.
        assert_eq!(export(&d, "Spiel", &[asset.clone()], Some(&["pokemon".into()]), &dir).unwrap().len(), 3);
        assert_eq!(read("index.json")["tables"].as_object().unwrap().keys().collect::<Vec<_>>(), ["pokemon"]);
        assert_eq!(export(&d, "Spiel", &[asset], None, &dir).unwrap().len(), 4);
        assert_eq!(read("pokemon.json")["records"]["pokemon/1"]["name"], "FLABÉBÉ");
        assert_eq!(read("index.json")["tables"]["maps"]["files"]["map/24.4"]["file"], "maps/24.4.json");
        assert_eq!(read("maps/24.4.json")["id"], "map/24.4");
        assert_eq!(read("assets.json")["assets"]["pokemon/1/front"]["group"], "G");
        assert_eq!(read("assets.json")["assets"]["pokemon/1/front"]["file"], "textures/g/n");
        assert!(export(&d, "Spiel", &[], Some(&["nothing".into()]), &dir).is_err());
        // The other languages lie next to the table.
        d.add("texts", "text/1", "Hallo", json!({"text": "Hallo"}));
        d.languages.push(super::super::languages::Language::new(("fr", "Französisch"), || [("text/1".to_owned(), "Sa\"lut".to_owned())].into()));
        assert_eq!((d.text("text/1", None), d.text("text/1", Some(0)), d.text("text/1", Some(5))), (Some("Hallo"), Some("Sa\"lut"), Some("Hallo")));
        assert_eq!(export(&d, "Spiel", &[], Some(&["texts".into()]), &dir).unwrap().len(), 4);
        assert_eq!((read("texts/fr.json")["texts"]["text/1"].clone(), read("texts.json")["records"]["text/1"]["text"].clone()), (json!("Sa\"lut"), json!("Hallo")));
        assert_eq!(read("index.json")["tables"]["texts"]["languages"]["fr"]["file"], "texts/fr.json");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
