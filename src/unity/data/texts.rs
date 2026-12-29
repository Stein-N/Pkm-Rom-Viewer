//! All texts of Brilliant Diamond and Shining Pearl by file and label, with who says them.

use super::super::files::{Files, Library};
use super::super::value::Value as Object;
use crate::gamedata::languages::{self, Language};
use crate::gamedata::{Dataset, Users, used_by};
use rayon::prelude::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// Folders of the languages; the names of Pokémon are in one for all
const FOLDERS: [&str; 10] = ["german", "english", "french", "italian", "spanish", "jpn_kanji", "jpn", "korean", "simp_chinese", "trad_chinese"];
const COMMON: &str = "Message/common_msbt";

/// What the names that the game puts in stand for, by their number
const NAMES: [&str; 86] = [
    "NAME", "POKEMON", "NICKNAME", "TYPE", "DEX_CATEGORY", "PLACE", "ABILITY", "MOVE", "NATURE", "ITEM", "ITEM", "ITEM", "NICKNAME", "STAT", "TRAINER_CLASS", "POFFIN",
    "ITEM", "GOODS", "POCKET", "ITEM_TEXT", "NAME", "POKETCH_APP", "UNDERGROUND_ITEM", "POCKET_ICON", "POCKET_ICON", "WORD", "QUESTION", "ANSWER", "ACCESSORY", "GYM",
    "TIME", "CONTEST", "CONTEST_RANK", "GENDER_SIGN", "LEVEL", "GROUP", "PLACE", "PLACE", "RIBBON", "UNDERGROUND_ITEM", "UNDERGROUND_ITEM", "TASTE", "SERIAL_NUMBER",
    "FREE_WORD", "UNDEFINED", "NAME", "NAME", "FORM", "TRAINER", "HAIR", "BANGS", "HAIR_COLOR", "TOURNAMENT", "MOVE", "BATTLE_STATE", "PLACE", "RECORD", "BATTLE_TEAM", "BOX",
    "OUTFIT", "OUTFIT_COLOR", "MUSIC", "UNIFORM_NUMBER", "BIRTH_MONTH", "BIRTH_DAY", "NAME", "NICKNAME", "DISH", "CLASS", "SECOND_NAME", "COMPANY", "PLACE", "FORM", "RULES",
    "MEMORY_PLACE", "MEMORY_FEELING", "MEMORY_RANK", "STICKER", "PARK_ITEM", "BERRY", "UNDERGROUND_ITEM", "UNDERGROUND_ITEM", "UNDERGROUND_ITEM", "POFFIN", "STYLE", "BATTLE_RULE",
];

/// A placeholder such as `{NAME:0}`, or versions of a word such as `{COUNT:1:|n}`
fn placeholder(t: &Object) -> String {
    let (group, id, index, about) = (t.get("groupID").int(), t.get("tagID").int(), t.get("tagIndex").int(), t.get("tagParameter").int());
    let versions = || t.get("tagWordArray").list().iter().map(Object::text).collect::<Vec<_>>().join("|");
    match group {
        1 => format!("{{{}:{index}}}", NAMES.get(id as usize).copied().unwrap_or("UNDEFINED")),
        2 => format!("{{NUMBER:{index}}}"),
        // Grammar of the languages: the first ones choose between words, Korean counts from one more
        19..=26 if !t.get("tagWordArray").list().is_empty() => {
            let what = match id - i64::from(group == 25) {
                0 => "GENDER",
                1 => "COUNT",
                2 => "GENDER_COUNT",
                _ => "CASE",
            };
            // 255 is the player.
            if about == 255 { format!("{{{what}:{}}}", versions()) } else { format!("{{{what}:{about}:{}}}", versions()) }
        }
        // Names with their article: "ItemAcc"
        22 if matches!(id, 15 | 16) => format!("{{ITEM:{index}}}"),
        19..=26 => format!("{{ARTICLE:{about}}}"),
        _ => format!("{{CODE:{group}:{id}:{index}}}"),
    }
}

/// The text of an entry with line breaks. A new text box begins behind an empty line.
pub fn text(entry: &Object) -> String {
    let tags = entry.get("tagDataArray").list();
    let mut out = String::new();
    for w in entry.get("wordDataArray").list() {
        if w.get("patternID").int() == 5 {
            out += &tags.get(w.get("tagIndex").size()).map(placeholder).unwrap_or_default();
        }
        out += w.get("str").text();
        match w.get("eventID").int() {
            1 | 4 => out.push('\n'),
            3 => out += "\n\n",
            2 => out += &format!("{{WAIT:{}}}", w.get("tagValue").float()),
            5 => out += &format!("{{EVENT:{}}}", w.get("tagValue").int()),
            _ => {}
        }
    }
    out
}

struct File {
    name: String,
    labels: Vec<String>,
    lines: Vec<String>,
}

/// Files of a language, without its name in theirs
fn load(library: &Library, folder: &str) -> Vec<File> {
    let start = format!("{folder}_");
    let mut out: Vec<File> = Vec::new();
    for bundle in [format!("Message/{folder}"), COMMON.to_owned()] {
        let mut files = Files::new(library);
        let Ok(list) = files.open(&bundle).and_then(|f| files.contained(f)) else { continue };
        let read = |(path, at): &(String, super::super::files::At)| {
            let name = path.rsplit('/').next()?.strip_suffix(".asset")?.strip_prefix(&start)?;
            // "jpn_" is also the start of the Japanese texts with Kanji.
            if folder == "jpn" && name.starts_with("kanji_") {
                return None;
            }
            let v = files.read(*at).ok()?;
            let entries = v.get("labelDataArray").list();
            Some(File { name: name.to_owned(), labels: entries.iter().map(|e| e.get("labelName").text().to_owned()).collect(), lines: entries.iter().map(text).collect() })
        };
        out.par_extend(list.par_iter().filter_map(read));
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// File and line
pub type Place = (usize, usize);

pub struct Texts {
    library: Arc<Library>,
    files: Vec<File>,
    names: HashMap<String, usize>,
    labels: HashMap<String, Place>,
    users: BTreeMap<Place, Users>,
}

fn id(f: &File, line: usize) -> String {
    match f.labels.get(line).filter(|l| !l.is_empty() && !l.contains(char::is_whitespace)) {
        Some(l) => format!("text/{}/{l}", f.name),
        None => format!("text/{}/{line}", f.name),
    }
}

impl Texts {
    pub fn read(library: Arc<Library>) -> Self {
        let files = load(&library, FOLDERS[0]);
        let mut labels = HashMap::new();
        for (f, file) in files.iter().enumerate() {
            file.labels.iter().enumerate().for_each(|(i, l)| _ = labels.entry(l.clone()).or_insert((f, i)));
        }
        let names = files.iter().enumerate().map(|(i, f)| (f.name.clone(), i)).collect();
        Self { library, files, names, labels, users: BTreeMap::new() }
    }

    /// A line by its label, or by "file%label"
    pub fn place(&self, label: &str) -> Option<Place> {
        let Some((file, label)) = label.split_once('%') else { return self.labels.get(label).copied() };
        self.place_in(file, label)
    }

    pub fn place_in(&self, file: &str, label: &str) -> Option<Place> {
        let f = *self.names.get(file)?;
        Some((f, self.files[f].labels.iter().position(|l| l == label)?))
    }

    pub fn get(&self, (f, i): Place) -> &str {
        self.files.get(f).and_then(|f| f.lines.get(i)).map_or("", String::as_str)
    }

    /// A line by its number. The labels of some lists leave numbers out.
    pub fn line(&self, file: &str, number: i64) -> Option<&str> {
        let f = *self.names.get(file)?;
        self.files[f].lines.get(usize::try_from(number).ok()?).map(String::as_str).filter(|t| crate::cast::readable_lines(t))
    }

    /// The text of a label, if it has any
    pub fn name(&self, label: &str) -> Option<&str> {
        self.place(label).map(|p| self.get(p)).filter(|t| crate::cast::readable_lines(t))
    }

    /// The id of a text, null for empty ones
    pub fn id_of(&self, place: Place) -> Value {
        if self.get(place).trim().is_empty() { Value::Null } else { json!(id(&self.files[place.0], place.1)) }
    }

    /// Notes who uses a text and returns its id, null for empty ones.
    pub fn used(&mut self, place: Place, map: &str, who: &str) -> Value {
        if self.get(place).trim().is_empty() {
            return Value::Null;
        }
        if !map.is_empty() {
            let users = self.users.entry(place).or_default();
            let user = (map.to_owned(), who.to_owned());
            if !users.contains(&user) {
                users.push(user);
            }
        }
        json!(id(&self.files[place.0], place.1))
    }

    pub fn finish(self, out: &mut Dataset) {
        for (f, file) in self.files.iter().enumerate() {
            for (i, line) in file.lines.iter().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
                let title = line.split('\n').find(|l| !l.trim().is_empty()).unwrap_or_default();
                let users = self.users.get(&(f, i)).map_or(json!([]), used_by);
                out.add("texts", id(file, i), title, json!({"text": line, "used_by": users}));
            }
        }
        for folder in &FOLDERS[1..] {
            let Some(known) = languages::known(folder).filter(|_| self.library.path(&format!("Message/{folder}")).is_file()) else { continue };
            let library = self.library.clone();
            out.languages.push(Language::new(known, move || {
                let ids = |f: File| -> Vec<(String, String)> {
                    let ids: Vec<String> = (0..f.lines.len()).map(|i| id(&f, i)).collect();
                    ids.into_iter().zip(f.lines).filter(|(_, t)| !t.trim().is_empty()).collect()
                };
                load(&library, folder).into_iter().flat_map(ids).collect()
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::serialized::tests::thing;
    use super::*;
    use Object::{Float, Int, List, Text};

    fn word(s: &str, event: i64, pattern: i64, tag: i64) -> Object {
        thing(vec![("str", Text(s.into())), ("eventID", Int(event)), ("patternID", Int(pattern)), ("tagIndex", Int(tag)), ("tagValue", Float(0.5))])
    }

    fn tag(group: i64, id: i64, index: i64, about: i64, words: &[&str]) -> Object {
        let words = List(words.iter().map(|w| Text((*w).into())).collect());
        thing(vec![("groupID", Int(group)), ("tagID", Int(id)), ("tagIndex", Int(index)), ("tagParameter", Int(about)), ("tagWordArray", words)])
    }

    #[test]
    fn words_become_lines() {
        let words = vec![word("", 0, 5, 0), word(" hat", 1, 7, -1), word("", 0, 5, 1), word(" Item", 0, 0, -1), word("", 3, 5, 2), word("", 0, 5, 3), word("!", 2, 7, -1), word("", 7, 7, -1)];
        let tags = vec![tag(1, 0, 2, 0, &[]), tag(2, 1, 1, 205, &[]), tag(22, 1, -1, 1, &["", "s"]), tag(22, 0, -1, 255, &["er", "sie"])];
        let entry = thing(vec![("wordDataArray", List(words)), ("tagDataArray", List(tags))]);
        assert_eq!(text(&entry), "{NAME:2} hat\n{NUMBER:1} Item{COUNT:1:|s}\n\n{GENDER:er|sie}!{WAIT:0.5}");
        assert_eq!((placeholder(&tag(22, 16, 1, 0, &[])), placeholder(&tag(50, 3, 0, 0, &[]))), ("{ITEM:1}".to_owned(), "{CODE:50:3:0}".to_owned()));
    }
}
