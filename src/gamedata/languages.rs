//! Texts in the other languages of a game. They take up as much room as all
//! other data together, so each language is only read when somebody wants it.

use std::collections::HashMap;
use std::sync::OnceLock;

/// Texts by the id of their record
pub type Texts = HashMap<String, String>;

pub struct Language {
    /// "fr", or "ja-Hira" for a second way to write a language
    pub code: &'static str,
    pub name: &'static str,
    load: Box<dyn Fn() -> Texts + Send + Sync>,
    texts: OnceLock<Texts>,
}

/// Code and name of each language in the order the viewer offers them, with
/// the names that games use for their folders
const KNOWN: [(&str, &str, &[&str]); 13] = [
    ("de", "Deutsch", &["German", "german", "ger", "DEU"]),
    ("en", "Englisch", &["English", "english", "eng", "USEN"]),
    ("fr", "Französisch", &["French", "french", "fre", "FRE"]),
    ("it", "Italienisch", &["Italian", "italian", "ita", "ITA"]),
    ("es", "Spanisch", &["Spanish", "spanish", "spa", "ESP"]),
    ("es-419", "Spanisch (Lateinamerika)", &["LATAM", "Spanish_LA", "LatinAmericanSpanish"]),
    ("ja", "Japanisch (Kanji)", &["JPN_KANJI", "jpn_kanji", "JPN_Kanji"]),
    ("ja-Hira", "Japanisch (Kana)", &["JPN", "jpn", "JPN_Kana"]),
    ("ko", "Koreanisch", &["Korean", "korean", "kor", "KOR"]),
    ("zh-Hans", "Chinesisch (vereinfacht)", &["Simp_Chinese", "simp_chinese", "SCH", "sch"]),
    ("zh-Hant", "Chinesisch (traditionell)", &["Trad_Chinese", "trad_chinese", "TCH", "tch"]),
    ("nl", "Niederländisch", &["Dutch"]),
    ("pt", "Portugiesisch", &["Portuguese"]),
];

/// Code and name of the language that a game stores in this folder
pub fn known(folder: &str) -> Option<(&'static str, &'static str)> {
    KNOWN.iter().find(|k| k.2.contains(&folder)).map(|k| (k.0, k.1))
}

/// Brings the folders of a game into the order of the viewer, German first.
pub fn sort(folders: &mut [String]) {
    folders.sort_by_key(|f| KNOWN.iter().position(|k| k.2.contains(&f.as_str())).unwrap_or(KNOWN.len()));
}

impl Language {
    pub fn new((code, name): (&'static str, &'static str), load: impl Fn() -> Texts + Send + Sync + 'static) -> Self {
        Self { code, name, load: Box::new(load), texts: OnceLock::new() }
    }

    /// All texts, which stay in memory from now on
    pub fn texts(&self) -> &Texts {
        crate::once::once(&self.texts, || (self.load)())
    }

    /// The texts if they were read already
    pub fn ready(&self) -> Option<&Texts> {
        self.texts.get()
    }

    /// The same for a single use
    pub fn once<T>(&self, f: impl FnOnce(&Texts) -> T) -> T {
        match self.texts.get() {
            Some(t) => f(t),
            None => f(&(self.load)()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_of_games_are_languages() {
        let mut list: Vec<String> = ["JPN", "English", "Klingon", "German"].map(str::to_owned).to_vec();
        sort(&mut list);
        assert_eq!(list, ["German", "English", "JPN", "Klingon"]);
        assert_eq!((known("German").map(|k| k.0), known("JPN").map(|k| k.0), known("Klingon")), (Some("de"), Some("ja-Hira"), None));
    }

    #[test]
    fn texts_are_read_once_they_are_needed() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let count = Arc::new(AtomicUsize::new(0));
        let c = count.clone();
        let l = Language::new(("fr", "Französisch"), move || {
            c.fetch_add(1, Ordering::Relaxed);
            Texts::from([("text/1".to_owned(), "Salut".to_owned())])
        });
        assert_eq!((l.once(|t| t.len()), l.once(|t| t.len()), count.load(Ordering::Relaxed)), (1, 1, 2));
        assert_eq!((l.texts()["text/1"].as_str(), l.once(|t| t.len()), count.load(Ordering::Relaxed)), ("Salut", 1, 3));
    }
}
