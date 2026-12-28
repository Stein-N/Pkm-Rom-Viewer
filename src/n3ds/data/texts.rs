//! All texts of a game in all its languages. Each language has two archives of
//! the same kind: one with menus and lists, one with what people say.

use super::files::{Members, members};
use crate::bytes::Bytes;
use crate::gamedata::languages::{self, Language};
use crate::gamedata::{Dataset, Users, used_by};
use crate::n3ds::chinese;
use crate::n3ds::rom::{Garc, Rom};
use crate::text;
use rayon::prelude::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Archive (0 menus, 1 story), file and line
pub type Place = (usize, usize, usize);
pub const SYSTEM: usize = 0;
pub const STORY: usize = 1;

type Lists = [Vec<Vec<String>>; 2];

pub struct Texts {
    rom: Arc<Rom>,
    lists: Lists,
    /// Folder names of the other languages with their archives
    others: Vec<(&'static str, [usize; 2])>,
    users: BTreeMap<Place, Users>,
}

/// Whether an archive holds texts, judged by the first members
fn is_text(g: &Garc) -> bool {
    // One section that starts right behind the head
    let fits = |i: usize| {
        let d = g.get(i);
        // Some have no lines at all.
        d.u16_at(0).is_ok_and(|n| n == 1) && d.u32_at(12).is_ok_and(|n| n == 16) && d.u32_at(4).is_ok_and(|n| n as usize + 16 <= d.len())
    };
    g.members.len() > 60 && (0..12).all(fits)
}

/// Folder name of the language by the first Pokémon and the first attack
fn language(lists: &[Vec<String>], kana: bool) -> Option<&'static str> {
    let first = lists.iter().filter(|l| l.len() > 700).find_map(|l| {
        Some(match l[1].as_str() {
            "Bisasam" => "German",
            "Bulbizarre" => "French",
            "이상해씨" => "Korean",
            "妙蛙种子" => "Simp_Chinese",
            "妙蛙種子" => "Trad_Chinese",
            "フシギダネ" => if kana { "JPN" } else { "JPN_KANJI" },
            "Bulbasaur" => "",
            _ => return None,
        })
    })?;
    if !first.is_empty() {
        return Some(first);
    }
    // Three languages use the same names for Pokémon.
    lists.iter().filter(|l| l.len() > 600).find_map(|l| match l[1].as_str() {
        "Pound" => Some("English"),
        "Botta" => Some("Italian"),
        "Destructor" => Some("Spanish"),
        _ => None,
    })
}

/// Codes of these games that others do not have, with what they stand for
const CODES: [(&str, &str); 25] = [
    ("10C", "NICKNAME"), ("110", "O_POWER"), ("124", "PASSERBY"), ("187", "STYLE"), ("188", "STYLE"), ("18B", "SHOUTOUT"), ("18C", "GIFT"),
    ("18D", "NAME"), ("18E", "BERRY"), ("18F", "PLACE"), ("190", "PLACE"), ("193", "EXAM"), ("195", "PLACE"), ("197", "TRAINING"),
    ("19D", "LENS_COLOR"), ("1A0", "DECORATION"), ("1A2", "CONTEST"), ("1A3", "POKEBLOCK"), ("1A6", "DECORATION"), ("1A9", "TEAM"),
    ("1AA", "SECRET_BASE"), ("1AC", "BATTLE_RULE"), ("1AD", "LEVEL_RULE"), ("1AF", "TOURNAMENT"), ("1000", "SINGULAR"),
];

/// Replaces codes that only these games have. Some only place the text or
/// choose an article.
fn tidy(mut s: String) -> String {
    if s.chars().any(|c| chinese::plain(c) != c) {
        s = s.chars().map(chinese::plain).collect();
    }
    let mut from = 0;
    while let Some(at) = s[from..].find("{CODE:").map(|a| a + from) {
        let Some(end) = s[at..].find('}').map(|e| at + e) else { break };
        let (code, given) = s[at + 6..end].split_once(':').map_or((&s[at + 6..end], ""), |(c, g)| (c, g));
        let word = match code {
            // Indents and lines up text
            "BD00" | "BD01" => String::new(),
            "1001" => "{PLURAL}".into(),
            _ => match CODES.iter().find(|c| c.0 == code) {
                Some((_, name)) if given.is_empty() => format!("{{{name}}}"),
                Some((_, name)) => format!("{{{name}:{}}}", given.split(':').next().unwrap_or("")),
                None => {
                    from = end;
                    continue;
                }
            },
        };
        from = at + word.len();
        s.replace_range(at..=end, &word);
    }
    s
}

fn read(files: &Members) -> Vec<Vec<String>> {
    files.par_iter().map(|d| text::readable_lines(d).map(|l| l.into_iter().map(|l| tidy(l.text)).collect()).unwrap_or_default()).collect()
}

fn name((archive, file, line): Place) -> String {
    format!("text/{}/{file}.{line}", ["system", "story"][archive & 1])
}

impl Texts {
    pub fn read(rom: Arc<Rom>) -> Self {
        let archives: Vec<(usize, usize)> = (0..rom.files.len())
            .into_par_iter()
            .filter_map(|i| Garc::parse(rom.data(i)).ok().filter(is_text).map(|g| (i, g.members.len())))
            .collect();
        // Both kinds have as many archives as there are languages, in the same order.
        let menus: Vec<usize> = archives.first().map(|f| archives.iter().filter(|a| a.1 == f.1).map(|a| a.0).collect()).unwrap_or_default();
        let story: Vec<usize> = archives.iter().map(|a| a.0).filter(|a| !menus.contains(a)).collect();
        let mut kana = true;
        let mut found: Vec<(&'static str, [usize; 2])> = Vec::new();
        for (m, s) in menus.iter().zip(&story) {
            // The first of the two Japanese ones has no kanji.
            let Some(l) = language(&read(&members(&rom, *m)), kana) else { continue };
            kana &= l != "JPN";
            found.push((l, [*m, *s]));
        }
        let mut order: Vec<String> = found.iter().map(|f| f.0.to_owned()).collect();
        languages::sort(&mut order);
        found.sort_by_key(|f| order.iter().position(|o| o == f.0));
        let own = if found.is_empty() { None } else { Some(found.remove(0)) };
        let lists = own.map_or_else(Lists::default, |f| f.1.map(|a| read(&members(&rom, a))));
        Self { rom, lists, others: found, users: BTreeMap::new() }
    }

    pub fn file(&self, archive: usize, file: usize) -> &[String] {
        self.lists[archive & 1].get(file).map_or(&[], Vec::as_slice)
    }

    pub fn get(&self, (archive, file, line): Place) -> Option<&str> {
        self.file(archive, file).get(line).map(String::as_str)
    }

    /// Id of a text, null for empty lines, which have no record
    pub fn id(&self, place: Place) -> Value {
        if self.get(place).is_none_or(|t| t.trim().is_empty()) { Value::Null } else { json!(name(place)) }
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

    /// Number of the first list of the menus whose lines fit
    pub fn find(&self, fits: impl Fn(&[String]) -> bool) -> Option<usize> {
        self.lists[SYSTEM].iter().position(|l| fits(l))
    }

    /// The same among what people say
    pub fn find_story(&self, fits: impl Fn(&[String]) -> bool) -> Option<usize> {
        self.lists[STORY].iter().position(|l| fits(l))
    }

    /// The list with one of these words at a place
    pub fn list(&self, at: usize, least: usize, words: &[&str]) -> Option<usize> {
        self.find(|l| l.len() >= least && l.get(at).is_some_and(|w| words.contains(&w.as_str())))
    }

    /// Writes a record for every text that is not empty.
    pub fn finish(self, out: &mut Dataset) {
        for (archive, files) in self.lists.iter().enumerate() {
            for (file, lines) in files.iter().enumerate() {
                for (line, text) in lines.iter().enumerate().filter(|(_, t)| !t.trim().is_empty()) {
                    let place = (archive, file, line);
                    let title = text.split('\n').find(|l| !l.trim().is_empty()).unwrap_or_default().to_owned();
                    out.add("texts", name(place), title, json!({"text": text, "used_by": self.users.get(&place).map_or(json!([]), used_by)}));
                }
            }
        }
        for (folder, archives) in self.others {
            let Some(known) = languages::known(folder) else { continue };
            let rom = self.rom.clone();
            out.languages.push(Language::new(known, move || {
                let lists = archives.map(|a| read(&members(&rom, a)));
                let mut all = languages::Texts::new();
                for (archive, files) in lists.into_iter().enumerate() {
                    for (file, lines) in files.into_iter().enumerate() {
                        all.extend(lines.into_iter().enumerate().filter(|(_, t)| !t.trim().is_empty()).map(|(line, t)| (name((archive, file, line)), t)));
                    }
                }
                all
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_of_these_games_have_words() {
        let t = |s: &str| tidy(s.to_owned());
        assert_eq!(t("{CODE:BD00:7:0:0}{RIBBON:1}{CODE:BD01}!"), "{RIBBON:1}!");
        assert_eq!(t("a {CODE:1001}{ITEM:0} {CODE:18E:7}beere {CODE:9999:1}"), "a {PLURAL}{ITEM:0} {BERRY:7}beere {CODE:9999:1}");
        assert_eq!(t("{CODE"), "{CODE");
    }

    #[test]
    fn languages_are_told_by_names() {
        let lists = |pokemon: &str, attack: &str| {
            let list = |w: &str| std::iter::once(String::new()).chain(std::iter::repeat_n(w.to_owned(), 800)).collect::<Vec<_>>();
            vec![list(attack), list(pokemon)]
        };
        assert_eq!(language(&lists("Bulbasaur", "Botta"), true), Some("Italian"));
        assert_eq!((language(&lists("フシギダネ", "x"), true), language(&lists("フシギダネ", "x"), false)), (Some("JPN"), Some("JPN_KANJI")));
        assert_eq!(language(&lists("x", "Pound"), true), None);
    }
}
