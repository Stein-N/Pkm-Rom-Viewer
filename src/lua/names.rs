//! Names of classes, functions and fields, of which the scripts of the games
//! only hold hashes, such as `F0A528C2F9F2670CD`.
//!
//! The list was found by hashing words that occur in the games. Where only the
//! name of a class is known but not its package, the line begins with the
//! state of the hash behind the package.

use crate::switch::trpfs::{extend_hash, hash_path};
use std::collections::HashMap;

const LIST: &str = include_str!("names.txt");

pub struct Names(HashMap<u64, &'static str>);

impl Default for Names {
    fn default() -> Self {
        Self::read(LIST)
    }
}

impl Names {
    fn read(list: &'static str) -> Self {
        let line = |l: &'static str| {
            let l = l.trim();
            let split = l.get(..16).zip(l.get(16..)).filter(|(_, r)| r.starts_with('.'));
            match split.and_then(|(state, rest)| Some((u64::from_str_radix(state, 16).ok()?, rest))) {
                Some((state, rest)) => (extend_hash(state, rest), &rest[1..]),
                None => (hash_path(l), l),
            }
        };
        Self(list.lines().filter(|l| !l.trim().is_empty()).map(line).collect())
    }

    /// The name for a hash, or none if it is unknown or no hash at all
    pub fn get(&self, word: &str) -> Option<&'static str> {
        self.0.get(&number(word)?).copied()
    }
}

/// "F0A528C2F9F2670CD": a letter for the kind and the hash
fn number(word: &str) -> Option<u64> {
    let digits = word.strip_prefix(['C', 'E', 'F', 'S']).filter(|d| d.len() == 16)?;
    digits.bytes().all(|b| b.is_ascii_digit() || (b'A'..=b'F').contains(&b)).then(|| u64::from_str_radix(digits, 16).ok())?
}

/// Whether a word is a hash, also one of the shorter ones that functions of
/// the program itself have: "f4BEF3427"
pub fn is_hash(word: &str) -> bool {
    number(word).is_some() || is_native(word)
}

pub fn is_native(word: &str) -> bool {
    // Pawn scripts only have the checksums of what the program does.
    if word.strip_prefix("native_").is_some_and(|h| h.len() == 8) {
        return true;
    }
    word.len() == 9 && word.starts_with(['c', 'e', 'f']) && word[1..].bytes().all(|b| b.is_ascii_digit() || (b'A'..=b'F').contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_get_their_names_back() {
        let state = hash_path("some.package");
        let list: &'static str = format!("talk\n{state:016x}.Event_01\n").leak();
        let names = Names::read(list);
        assert_eq!(names.get(&format!("F{:016X}", hash_path("talk"))), Some("talk"));
        assert_eq!(names.get(&format!("C{:016X}", hash_path("some.package.Event_01"))), Some("Event_01"));
        assert_eq!((names.get("F0000000000000001"), names.get("talk")), (None, None));
        assert!(is_hash("F0000000000000001") && is_native("f4BEF3427") && !is_hash("function1") && !is_hash("ä"));
        // The list itself is in order.
        assert!(Names::default().0.len() > 8000);
    }
}
