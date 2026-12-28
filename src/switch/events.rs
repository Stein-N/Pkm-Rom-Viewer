//! Names for the sounds of Wwise banks.
//!
//! The banks only have numbers. The game starts sounds through events, whose
//! numbers are hashes of names, so names from other files lead to the sounds.

use super::gallery::Names;
use super::wwise::Banks;
use crate::bytes::Bytes;
use crate::library::{Asset, Kind};
use std::collections::{HashMap, HashSet};

/// FNV-1 hash of a name in lower case
pub fn event_id(name: &str) -> u32 {
    name.bytes().fold(0x811C_9DC5, |h: u32, b| h.wrapping_mul(0x0100_0193) ^ b.to_ascii_lowercase() as u32)
}

/// How the names of all events that play something begin
const PLAY: &str = "play_";

/// Names of events in a file
pub fn words(d: &[u8]) -> impl Iterator<Item = String> + '_ {
    d.split(|b| !b.is_ascii_alphanumeric() && *b != b'_')
        .filter(|w| w.len() > PLAY.len() && w[..PLAY.len()].eq_ignore_ascii_case(PLAY.as_bytes()))
        .map(|w| String::from_utf8_lossy(w).into_owned())
}

/// Names that follow a pattern: cries by species, form and number, and moves
fn patterns() -> impl Iterator<Item = String> {
    let short = (1..=1025).flat_map(|n| (0..10).flat_map(move |form| (0..10).map(move |k| format!("PLAY_PV_{n:03}_{form:02}_{k:02}"))));
    let long = (1..=1025).map(|n| format!("PLAY_PV_{n:04}"));
    let moves = (1..=950).flat_map(|n| (0..20).flat_map(move |k| ["EW", "EMW"].map(|p| format!("PLAY_{p}{n:04}_{k:02}"))));
    short.chain(long).chain(moves)
}

/// "PLAY_PV_025_00_03" -> "0025 Pikachu · 00_03", "PLAY_EW0007_01" with the
/// name of the move, anything else without its beginning
fn describe(event: &str, names: &Names) -> String {
    let event = event.get(PLAY.len()..).unwrap_or(event);
    let cut = |rest: &str| -> Option<(usize, String)> {
        let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        Some((rest[..end].parse().ok()?, rest[end..].trim_start_matches('_').to_owned()))
    };
    let owner = if let Some((number, rest)) = event.strip_prefix("PV_").and_then(cut) {
        names.by_number(number).map(|n| (n, rest))
    } else {
        ["EW", "EMW", "EPW"].iter().find_map(|p| cut(event.strip_prefix(p)?)).and_then(|(number, rest)| Some((names.of_move(number)?, rest)))
    };
    match owner {
        Some((name, rest)) if rest.is_empty() => name,
        Some((name, rest)) => format!("{name} · {rest}"),
        None => event.to_owned(),
    }
}

/// The sounds of all banks, called after what plays them, and by their names.
pub fn assets(banks: &Banks, mut found: Vec<String>, names: &Names) -> Vec<Asset> {
    found.sort();
    found.dedup();
    found.extend(patterns());
    let events = self::names(banks, &found);
    // Some banks repeat sounds of others.
    let mut seen = HashSet::new();
    let mut out: Vec<Asset> = banks.entries.iter().enumerate()
        .filter(|(_, e)| seen.insert(e.id))
        .map(|(i, e)| {
            let name = events.get(&e.id).map_or_else(|| e.id.to_string(), |n| format!("{} · {}", describe(n, names), e.id));
            Asset { kind: Kind::Sound, group: e.bank_label(), name, path: format!("{}#{i}", e.file_name()) }
        })
        .collect();
    // Sounds without a name go last.
    out.sort_by_cached_key(|a| (a.name.bytes().all(|b| b.is_ascii_digit()), a.name.clone()));
    out
}

struct Object<'a> {
    kind: u8,
    body: &'a [u8],
}

const SOUND: u8 = 2;
const ACTION: u8 = 3;
const EVENT: u8 = 4;
const TRACK: u8 = 11;
/// Kinds that have other objects below them
const PARENTS: [u8; 7] = [5, 6, 7, 9, 10, 12, 13];
/// Containers name their parent near the start and their children at the end.
const PARENT_LIMIT: usize = 56;

/// All objects of a bank by number
fn objects(d: &[u8]) -> HashMap<u32, Object<'_>> {
    let mut out = HashMap::new();
    let mut p = 0;
    while let (Ok(head), Ok(n)) = (d.sub(p, 4), d.u32_at(p + 4)) {
        if head == b"HIRC" {
            let mut q = p + 12;
            for _ in 0..d.u32_at(p + 8).unwrap_or(0) {
                let (Ok(kind), Ok(len)) = (d.u8_at(q), d.u32_at(q + 1)) else { break };
                let Ok(body) = d.sub(q + 5, len as usize) else { break };
                if let Ok(id) = body.u32_at(0) {
                    out.insert(id, Object { kind, body });
                }
                q += 5 + len as usize;
            }
        }
        p += 8 + n as usize;
    }
    out
}

/// The object above. Its number follows a varying amount of settings, but
/// hardly any other four bytes happen to be the number of an object.
fn parent(id: u32, o: &Object, all: &HashMap<u32, Object>) -> Option<u32> {
    let end = if o.kind == TRACK { o.body.len() } else { PARENT_LIMIT.min(o.body.len()) };
    // Sounds first have the number of their stream.
    let start = if o.kind == SOUND { 18 } else { 4 };
    (start..end.saturating_sub(3)).filter_map(|i| o.body.u32_at(i).ok()).find(|p| *p != id && all.get(p).is_some_and(|p| PARENTS.contains(&p.kind)))
}

/// Streams a sound or a track of music plays
fn streams(o: &Object) -> Vec<u32> {
    match o.kind {
        SOUND => o.body.u32_at(9).into_iter().collect(),
        TRACK => {
            let count = o.body.u32_at(5).unwrap_or(0).min(256) as usize;
            (0..count).filter_map(|i| o.body.u32_at(9 + 14 * i + 5).ok()).collect()
        }
        _ => Vec::new(),
    }
}

/// Name of an event for each stream it plays. The first of several counts.
pub fn names(banks: &Banks, words: &[String]) -> HashMap<u32, String> {
    let known: HashMap<u32, &String> = words.iter().rev().map(|w| (event_id(w), w)).collect();
    let mut all = HashMap::new();
    for (_, bank) in banks.files.iter().filter(|(_, d)| d.magic(b"BKHD")) {
        all.extend(objects(bank));
    }
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for (id, o) in all.iter().filter(|(_, o)| PARENTS.contains(&o.kind) || [SOUND, TRACK].contains(&o.kind)) {
        if let Some(p) = parent(*id, o, &all) {
            children.entry(p).or_default().push(*id);
        }
    }
    let mut events: Vec<(&u32, &Object)> = all.iter().filter(|(id, o)| o.kind == EVENT && known.contains_key(id)).collect();
    events.sort_by_key(|(id, _)| known.get(id));
    let mut found: HashMap<u32, String> = HashMap::new();
    for (id, event) in events {
        let Some(name) = known.get(id) else { continue };
        let actions = event.body.u8_at(4).unwrap_or(0) as usize;
        let mut open: Vec<u32> = (0..actions)
            .filter_map(|i| all.get(&event.body.u32_at(5 + 4 * i).ok()?))
            // Others stop sounds or change their volume.
            .filter(|a| a.kind == ACTION && a.body.u8_at(5).is_ok_and(|k| k == 4))
            .filter_map(|a| a.body.u32_at(6).ok())
            .collect();
        let mut seen = HashSet::new();
        while let Some(at) = open.pop() {
            if !seen.insert(at) {
                continue;
            }
            for stream in all.get(&at).map(streams).unwrap_or_default() {
                found.entry(stream).or_insert_with(|| (*name).clone());
            }
            open.extend(children.get(&at).into_iter().flatten());
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(kind: u8, id: u32, body: &[u8]) -> Vec<u8> {
        let mut o = vec![kind];
        o.extend((body.len() as u32 + 4).to_le_bytes());
        o.extend(id.to_le_bytes());
        o.extend(body);
        o
    }

    #[test]
    fn events_lead_to_streams() {
        let mut sound = vec![0; 5];
        sound.extend(77u32.to_le_bytes());
        sound.extend([0; 9]);
        sound.extend(500u32.to_le_bytes());
        let mut action = vec![3, 4];
        action.extend(500u32.to_le_bytes());
        let mut event = vec![1];
        event.extend(300u32.to_le_bytes());
        let mut bank = b"HIRC".to_vec();
        let list = [
            object(SOUND, 400, &sound),
            object(5, 500, &[0; 8]),
            object(ACTION, 300, &action),
            object(EVENT, event_id("PLAY_X"), &event),
        ];
        bank.extend((list.iter().map(Vec::len).sum::<usize>() as u32 + 4).to_le_bytes());
        bank.extend(4u32.to_le_bytes());
        list.iter().for_each(|o| bank.extend(o));
        let all = objects(&bank);
        assert_eq!(all.len(), 4);
        assert_eq!(parent(400, &all[&400], &all), Some(500));
        assert_eq!(streams(&all[&400]), [77]);
    }

    #[test]
    fn events_name_pokemon_and_moves() {
        let names = Names { species: vec!["Ei".into(), "Bisasam".into()], moves: vec!["-".into(), "Pfund".into()], ..Names::default() };
        assert_eq!(describe("PLAY_PV_001_00_03", &names), "0001 Bisasam · 00_03");
        assert_eq!(describe("PLAY_PV_0001", &names), "0001 Bisasam");
        assert_eq!(describe("PLAY_EMW0001_02", &names), "0001 Pfund · 02");
        assert_eq!(describe("Play_Ba_sys", &names), "Ba_sys");
        assert_eq!(words(b"\0PLAY_X\0x.Play_y_1;PLAY_").collect::<Vec<_>>(), ["PLAY_X", "Play_y_1"]);
    }

    #[test]
    fn names_are_hashed_in_lower_case() {
        assert_eq!(event_id("Play_X"), event_id("PLAY_X"));
        assert_eq!(event_id(""), 0x811C_9DC5);
    }
}
