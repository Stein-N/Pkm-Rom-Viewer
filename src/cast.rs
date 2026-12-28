//! Who a character model shows, according to the trainer tables of a game.
//!
//! Only links stored in the game data are used. A model that belongs to one
//! named person gets that name and class, one shared by many only the class.

use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Names many trainers share, so they say nothing about the person.
const GENERIC: [&str; 5] = ["Rüpel", "Grunt", "Teammitglied", "Team Member", "?"];

#[derive(Default)]
struct Role {
    people: BTreeSet<String>,
    classes: BTreeMap<String, usize>,
}

#[derive(Default)]
pub struct Cast(HashMap<String, Role>);

/// Text without placeholders of the message format (U+BDFF marks unused lines).
pub fn readable(s: &str) -> bool {
    s.chars().any(char::is_alphanumeric) && !s.chars().any(|c| c.is_control() || matches!(c, '\u{BDFF}' | '\u{FFFD}'))
}

/// The same for a text with several lines
pub fn readable_lines(s: &str) -> bool {
    readable(&s.replace('\n', " "))
}

impl Cast {
    /// One trainer appearing as `model`. Unused entries are skipped.
    pub fn add(&mut self, model: &str, person: &str, class: &str) {
        let generic = GENERIC.contains(&person);
        if !generic && !readable(person) {
            return;
        }
        let role = self.0.entry(model.to_owned()).or_default();
        if !generic {
            role.people.insert(person.to_owned());
        }
        if readable(class) {
            *role.classes.entry(class.to_owned()).or_default() += 1;
        }
    }

    pub fn label(&self, model: &str) -> Option<String> {
        let role = self.0.get(model)?;
        // The class of most trainers; entries for special battles reuse models.
        let class = role.classes.iter().max_by_key(|(name, n)| (**n, std::cmp::Reverse(*name))).map(|(name, _)| name);
        let person = role.people.first().filter(|_| role.people.len() == 1);
        match (person, class) {
            (Some(p), Some(c)) if p != c => Some(format!("{p}, {c}")),
            (p, c) => p.or(c).cloned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_have_lines() {
        assert_eq!(["One\ntwo", "\n", "\u{BDFF}\n"].map(readable_lines), [true, false, false]);
    }

    #[test]
    fn one_person_or_the_class() {
        let mut c = Cast::default();
        c.add("a", "Troy", "Champ");
        c.add("a", "Troy", "Champ");
        c.add("a", "Troy", "Trainer");
        c.add("a", "\u{10}\u{2}\u{BDFF}K", "Champ");
        c.add("b", "Rüpel", "Team Aqua");
        c.add("c", "Rieke", "Expertin");
        c.add("c", "Waltraud", "Expertin");
        c.add("c", "Drea", "Fräulein");
        c.add("d", "\u{10}\u{2}\u{BDFF}K", "Champ");
        c.add("d", "-", "Champ");
        assert_eq!(c.label("a"), Some("Troy, Champ".into()));
        assert_eq!(c.label("b"), Some("Team Aqua".into()));
        assert_eq!(c.label("c"), Some("Expertin".into()));
        assert_eq!(c.label("d"), None);
    }
}
