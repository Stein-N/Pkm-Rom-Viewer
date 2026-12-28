//! All texts of a game by file and label, with who says them.

use crate::cast::readable;
use crate::gamedata::languages::{self, Language};
use crate::gamedata::{Dataset, Users, used_by};
use crate::switch::trpfs::{Trpfs, hash_path};
use crate::text::{self, Line};
use rayon::prelude::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Where a game keeps its texts: one folder for each language, below it
/// folders such as "common" and "script" with a file of lines and one of labels
pub trait Shelf: Send + Sync + 'static {
    fn languages(&self) -> Vec<String>;
    /// Names like "common/monsname", the same in all languages
    fn files(&self, language: &str) -> Vec<String>;
    /// Lines and labels
    fn read(&self, language: &str, file: &str) -> Option<(Vec<u8>, Option<Vec<u8>>)>;
}

/// Texts in a TRPFS archive
pub struct Packed(pub Arc<Trpfs>);

const FOLDERS: [&str; 3] = ["common", "script", "sk"];
const FOLDER_NAMES: [&str; 11] = ["German", "English", "French", "Italian", "Spanish", "LATAM", "JPN_KANJI", "JPN", "Korean", "Simp_Chinese", "Trad_Chinese"];

impl Packed {
    /// Names of packs behind "messagedat"
    fn packs(&self) -> impl Iterator<Item = &str> {
        self.0.packs.iter().filter_map(|p| p.name.split_once("messagedat")?.1.strip_suffix(".trpak"))
    }
}

impl Shelf for Packed {
    fn languages(&self) -> Vec<String> {
        let has = |l: &str| self.packs().any(|p| p.strip_prefix(l).is_some_and(|r| FOLDERS.iter().any(|f| r.starts_with(f))));
        FOLDER_NAMES.iter().filter(|l| has(l)).map(|l| (*l).to_owned()).collect()
    }

    fn files(&self, language: &str) -> Vec<String> {
        let name = |pack: &str| {
            let rest = pack.strip_prefix(language)?;
            let folder = FOLDERS.iter().find(|f| rest.starts_with(**f))?;
            Some(format!("{folder}/{}", rest[folder.len()..].rsplit_once('.')?.0))
        };
        let found: BTreeSet<String> = self.packs().filter_map(name).filter(|f| self.0.contains(&format!("message/dat/{language}/{f}.dat"))).collect();
        found.into_iter().collect()
    }

    fn read(&self, language: &str, file: &str) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
        let get = |ext: &str| self.0.read_alone(&format!("message/dat/{language}/{file}.{ext}")).ok();
        Some((get("dat")?, get("tbl")))
    }
}

/// Texts as files on the disk, below `bin/message`
pub struct Loose(pub PathBuf);

impl Shelf for Loose {
    fn languages(&self) -> Vec<String> {
        FOLDER_NAMES.iter().filter(|l| self.0.join(l).join("common").is_dir()).map(|l| (*l).to_owned()).collect()
    }

    fn files(&self, language: &str) -> Vec<String> {
        fn walk(dir: &Path, name: &str, out: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let (path, file) = (e.path(), e.file_name().to_string_lossy().into_owned());
                if path.is_dir() {
                    walk(&path, &format!("{name}{file}/"), out);
                } else if let Some(stem) = file.strip_suffix(".dat") {
                    out.push(format!("{name}{stem}"));
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.0.join(language), "", &mut out);
        out.sort();
        out
    }

    fn read(&self, language: &str, file: &str) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
        let get = |ext: &str| std::fs::read(self.0.join(language).join(format!("{file}.{ext}"))).ok();
        Some((get("dat")?, get("tbl")))
    }
}

/// File and line
pub type Place = (usize, usize);

struct File {
    name: String,
    labels: Vec<String>,
    lines: Vec<Line>,
}

pub struct Texts {
    files: Vec<File>,
    names: HashMap<String, usize>,
    labels: HashMap<String, Place>,
    /// Some tables only have the hash of a label.
    hashes: HashMap<u64, Place>,
    users: BTreeMap<Place, Users>,
    shelf: Arc<dyn Shelf>,
    others: Vec<String>,
}

fn load(shelf: &dyn Shelf, language: &str) -> Vec<File> {
    let read = |name: &String| {
        let (lines, labels) = shelf.read(language, name)?;
        let lines = text::readable_lines(&lines).ok()?;
        let labels = labels.and_then(|d| text::labels(&d).ok()).unwrap_or_default();
        Some(File { name: name.clone(), labels, lines })
    };
    shelf.files(language).par_iter().filter_map(read).collect()
}

/// Id of a line by its label, or by its number if it has none
fn id(file: &File, line: usize) -> String {
    match file.labels.get(line).filter(|l| !l.is_empty() && !l.contains(char::is_whitespace)) {
        Some(l) => format!("text/{}/{l}", file.name),
        None => format!("text/{}/{line}", file.name),
    }
}

impl Texts {
    pub fn read(shelf: Arc<dyn Shelf>) -> Self {
        let mut languages = shelf.languages();
        languages::sort(&mut languages);
        let main = if languages.is_empty() { String::new() } else { languages.remove(0) };
        let files = load(&*shelf, &main);
        let (mut labels, mut hashes) = (HashMap::new(), HashMap::new());
        for (f, file) in files.iter().enumerate() {
            for (i, l) in file.labels.iter().enumerate().filter(|(i, _)| *i < file.lines.len()) {
                labels.entry(l.clone()).or_insert((f, i));
                hashes.entry(hash_path(l)).or_insert((f, i));
            }
        }
        let names = files.iter().enumerate().map(|(i, f)| (f.name.clone(), i)).collect();
        Self { files, names, labels, hashes, users: BTreeMap::new(), shelf, others: languages }
    }

    pub fn len(&self) -> usize {
        self.files.iter().map(|f| f.lines.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// All lines of a file
    pub fn lines(&self, file: &str) -> Vec<&str> {
        self.names.get(file).map(|f| self.files[*f].lines.iter().map(|l| l.text.as_str()).collect()).unwrap_or_default()
    }

    /// Labels and lines of a file
    pub fn entries(&self, file: &str) -> impl Iterator<Item = (&str, &str)> {
        let f = self.names.get(file).map(|f| &self.files[*f]);
        f.into_iter().flat_map(|f| f.labels.iter().zip(&f.lines).map(|(l, t)| (l.as_str(), t.text.as_str())))
    }

    pub fn place(&self, label: &str) -> Option<Place> {
        self.labels.get(label).copied()
    }

    /// The same, if the file is known. Labels may occur in several files.
    pub fn place_in(&self, file: &str, label: &str) -> Option<Place> {
        // Folders may have a file of the same name without the label.
        let files = FOLDERS.iter().filter_map(|d| self.names.get(&format!("{d}/{file}"))).chain(self.names.get(file));
        let mut found = files.filter_map(|f| Some((*f, self.files[*f].labels.iter().position(|l| l == label).filter(|i| self.files[*f].lines.get(*i).is_some_and(|t| !t.text.trim().is_empty()))?)));
        found.next().or_else(|| self.place(label))
    }

    /// All labels by their checksums
    pub fn labels(&self) -> HashMap<u64, String> {
        self.labels.keys().map(|l| (hash_path(l), l.clone())).collect()
    }

    pub fn by_hash(&self, hash: u64) -> Option<Place> {
        self.hashes.get(&hash).copied()
    }

    pub fn get(&self, (file, line): Place) -> &str {
        self.files.get(file).and_then(|f| f.lines.get(line)).map_or("", |l| l.text.as_str())
    }

    pub fn speaker(&self, (file, line): Place) -> Option<u16> {
        self.files.get(file)?.lines.get(line)?.speaker
    }

    /// Name or other short text by its label, if there is one
    pub fn name(&self, label: &str) -> Option<&str> {
        Some(self.get(self.place(label)?)).filter(|n| readable(n))
    }

    /// Id of a text, null for empty lines, which have no record
    pub fn id(&self, place: Place) -> Value {
        match self.files.get(place.0) {
            Some(f) if !self.get(place).trim().is_empty() => json!(id(f, place.1)),
            _ => Value::Null,
        }
    }

    /// Notes who uses a text and returns its id.
    pub fn used(&mut self, place: Place, map: &str, who: &str) -> Value {
        let id = self.id(place);
        if !id.is_null() && !map.is_empty() {
            let users = self.users.entry(place).or_default();
            let user = (map.to_owned(), who.to_owned());
            if !users.contains(&user) {
                users.push(user);
            }
        }
        id
    }

    /// Writes a record for every text that is not empty. `speaker` names
    /// people by the number that the texts have for them.
    pub fn finish(self, speaker: impl Fn(u16) -> Option<String>, out: &mut Dataset) {
        for (f, file) in self.files.iter().enumerate() {
            for (i, line) in file.lines.iter().enumerate().filter(|(_, l)| !l.text.trim().is_empty()) {
                let title = line.text.split('\n').find(|l| !l.trim().is_empty()).unwrap_or_default();
                let mut v = json!({"text": line.text, "used_by": self.users.get(&(f, i)).map_or(json!([]), used_by)});
                if let Some(name) = line.speaker.and_then(&speaker) {
                    v["speaker"] = json!(name);
                }
                out.add("texts", id(file, i), title, v);
            }
        }
        for folder in self.others {
            let Some(known) = languages::known(&folder) else { continue };
            let shelf = self.shelf.clone();
            out.languages.push(Language::new(known, move || {
                let ids = |f: File| -> Vec<(String, String)> {
                    let ids: Vec<String> = (0..f.lines.len()).map(|i| id(&f, i)).collect();
                    ids.into_iter().zip(f.lines.into_iter().map(|l| l.text)).filter(|(_, t)| !t.trim().is_empty()).collect()
                };
                load(&*shelf, &folder).into_iter().flat_map(ids).collect()
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines in the format of the games
    fn lines(texts: &[&str]) -> Vec<u8> {
        let mut d = vec![1, 0, texts.len() as u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 16, 0, 0, 0, 0, 0, 0, 0];
        let (mut body, mut key) = (Vec::new(), 0x7C89u16);
        for t in texts {
            let units: Vec<u16> = t.encode_utf16().chain([0]).collect();
            d.extend((4 + 8 * texts.len() as u32 + body.len() as u32).to_le_bytes());
            d.extend((units.len() as u32).to_le_bytes());
            let mut k = key;
            key = key.wrapping_add(0x2983);
            for u in units {
                body.extend((u ^ k).to_le_bytes());
                k = k.rotate_left(3);
            }
        }
        d.extend(body);
        d
    }

    fn labels(list: &[&str]) -> Vec<u8> {
        let mut d = b"AHTB".to_vec();
        d.extend((list.len() as u32).to_le_bytes());
        for l in list {
            d.extend([0; 8]);
            d.extend((l.len() as u16 + 1).to_le_bytes());
            d.extend(l.as_bytes());
            d.push(0);
        }
        d
    }

    struct Two;
    impl Shelf for Two {
        fn languages(&self) -> Vec<String> {
            vec!["French".into(), "German".into()]
        }
        fn files(&self, _: &str) -> Vec<String> {
            vec!["script/a".into()]
        }
        fn read(&self, language: &str, _: &str) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
            let t = if language == "German" { ["Hallo\ndu", " "] } else { ["Salut", " "] };
            Some((lines(&t), Some(labels(&["a_01", "a_02"]))))
        }
    }

    #[test]
    fn texts_have_labels_users_and_languages() {
        let mut t = Texts::read(Arc::new(Two));
        assert_eq!((t.place("a_01"), t.place_in("a", "a_02"), t.by_hash(hash_path("a_01"))), (Some((0, 0)), Some((0, 1)), Some((0, 0))));
        assert_eq!((t.used((0, 0), "map/1", "person/0"), t.used((0, 1), "map/1", "person/0")), (json!("text/script/a/a_01"), Value::Null));
        let mut out = Dataset::default();
        t.finish(|_| None, &mut out);
        let r = out.get("text/script/a/a_01").unwrap();
        assert_eq!((r.name.as_str(), &r.value["text"], &r.value["used_by"][0]["by"]), ("Hallo", &json!("Hallo\ndu"), &json!("person/0")));
        assert_eq!((out.table("texts").len(), out.languages.len()), (1, 1));
        assert_eq!(out.text("text/script/a/a_01", Some(0)), Some("Salut"));
    }
}
