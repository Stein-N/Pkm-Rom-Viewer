//! English names for exported files. The names of the viewer are German, whatever
//! language a game is in, so they are looked up in a list. What it does not have
//! stays as it is: internal names of the developers and names that are English
//! already.

use std::collections::HashMap;
use std::sync::OnceLock;

type Words = HashMap<&'static str, &'static str>;

/// The sections of the list by their name
fn list() -> &'static HashMap<&'static str, Words> {
    static LIST: OnceLock<HashMap<&str, Words>> = OnceLock::new();
    LIST.get_or_init(|| {
        let mut out: HashMap<&str, Words> = HashMap::new();
        let mut section = "";
        for l in include_str!("english.txt").lines().filter(|l| !l.starts_with('#')) {
            if let Some((german, english)) = l.split_once('\t') {
                out.entry(section).or_default().insert(german, english);
            } else if let Some(s) = l.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                section = s;
            }
        }
        out
    })
}

fn find(section: &str, german: &str) -> Option<&'static str> {
    list().get(section)?.get(german).copied()
}

/// Title of a game. The one of an unknown game is the name of its file.
pub fn game(title: &str) -> &str {
    find("games", title).unwrap_or(title)
}

/// "Overlay · Menüs" -> "Overlay · Menus"
pub fn group(name: &str) -> String {
    name.split(" · ").map(|part| find("groups", part).unwrap_or(part)).collect::<Vec<_>>().join(" · ")
}

/// Another look of a model or season of a map
pub fn look(name: &str) -> String {
    translate(name, &["looks"])
}

/// An asset, or a picture of one, in the German `group`
pub fn name(name: &str, group: &str) -> String {
    let special: Vec<&str> = list().keys().copied().filter(|s| !["games", "groups", "looks", "words", "names"].contains(s) && group.contains(s)).collect();
    translate(name, &special)
}

/// Looks for the parts of a name. The sections in `first` count before the others.
fn translate(name: &str, first: &[&str]) -> String {
    let word = |s: &str| first.iter().chain(&["words"]).find_map(|w| find(w, s));
    let whole = |s: &str| word(s).or_else(|| find("names", s));
    let mut out: Vec<String> = Vec::new();
    for part in name.split(" · ").flat_map(|p| p.split(" – ")).flat_map(|p| p.split(['(', ')', '…'])) {
        // "Troy, Champ" is a person, "Route 4, Turffield" are two places.
        let parts = if whole(part.trim()).is_some() { vec![part] } else { part.split(", ").flat_map(|p| p.split('/')).collect() };
        for part in parts {
            let words: Vec<&str> = part.split_whitespace().collect();
            let mut i = 0;
            while i < words.len() {
                // Names of things only count as a whole, with nothing but numbers around them.
                let alone = i == 0 || words[i - 1].contains(|c: char| c.is_ascii_digit());
                let numbers = words[i..].iter().rev().take_while(|w| w.bytes().all(|b| b.is_ascii_digit())).count();
                let thing = [words.len(), words.len() - numbers].into_iter().find_map(|end| Some((end, whole(&words[i..end].join(" "))?)));
                if let Some((end, e)) = thing.filter(|_| alone) {
                    out.push(e.into());
                    i = end;
                    continue;
                }
                let longest = (i + 1..=words.len()).rev().find_map(|end| Some((end, word(&words[i..end].join(" "))?)));
                match longest {
                    Some((end, e)) => {
                        out.push(e.into());
                        i = end;
                    }
                    None => {
                        out.push(single(words[i], &word));
                        i += 1;
                    }
                }
            }
        }
    }
    out.join(" ")
}

/// "Relaxo-Puppe" -> "Snorlax Doll", "VM05" -> "HM05"
fn single(text: &str, word: &dyn Fn(&str) -> Option<&'static str>) -> String {
    if let Some((front, end)) = text.rsplit_once('-')
        && let Some(end) = word(end)
    {
        return format!("{} {end}", word(front).unwrap_or(front));
    }
    match text.find(|c: char| c.is_ascii_digit()).map(|at| text.split_at(at)) {
        Some(("VM", n)) => format!("HM{n}"),
        Some(("TP", n)) => format!("TR{n}"),
        _ => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_english() {
        for (german, group, english) in [
            ("0001 Bisasam", "Pokémon", "0001 Bulbasaur"),
            ("029 Nidoran♀ – vorne", "Pokémon-Sprites", "029 Nidoran♀ front"),
            ("0025 Pikachu · Alola-Kappe", "Pokémon", "0025 Pikachu Alola Cap"),
            ("0001 Meisterball", "Items", "0001 Master Ball"),
            ("330 VM05 …", "Items", "330 HM05"),
            ("0002 Karateschlag · ew002_hand", "Attacken", "0002 Karate Chop ew002_hand"),
            ("0197 Scanner", "Effekte · Attacken", "0197 Detect"),
            ("Route 4, Turffield, Route 5 · a_0301", "Overworld", "Route 4 Turffield Route 5 a_0301"),
            ("tr0019_00_body (Olivia, Macro Cosmos)", "Charaktere", "tr0019_00_body Oleana, Macro Cosmos’s"),
            ("Kacheln wie Route 104", "Karten · Weitere", "Tiles like Route 104"),
            ("177 Große Relaxo-Puppe", "Overworld-Sprites", "177 Big Snorlax Doll"),
            ("Typ 0014 Stärke", "Typen, Status & Bänder", "Type 0014 Toughness"),
            ("0118 Donnerblitz 1", "Effekte · Attacken", "0118 Thunderbolt 1"),
            ("Typ 0005 Kampf", "Typen, Status & Bänder", "Type 0005 Fighting"),
            // Already English or a name of the developers
            ("289 Olivia (Sygna Suit)", "Kostüme · Sygna Suit", "289 Olivia Sygna Suit"),
            ("020 Max Potion", "Items", "020 Max Potion"),
            ("0000 map01_10_10", "Karten", "0000 map01_10_10"),
        ] {
            assert_eq!(name(german, group), english, "{german}");
        }
    }

    #[test]
    fn groups_looks_and_games_are_english() {
        assert_eq!(group("Overlay · Kampf"), "Overlay · Battle");
        assert_eq!(group("Gebäude (innen)"), "Buildings (Indoor)");
        assert_eq!(["Schillernd", "Farbe 2", "Blitz"].map(look), ["Shiny", "Color 2", "Zap"]);
        assert_eq!([game("Pokémon Schwert"), game("Mein Spiel")], ["Pokémon Sword", "Mein Spiel"]);
        // Every species the viewer names itself has an English name, or the same.
        let same = crate::species::GERMAN.iter().filter(|n| find("words", n).is_none()).count();
        assert!((100..200).contains(&same), "{same}");
    }
}
