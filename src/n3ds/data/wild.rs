//! Wild Pokémon with the chance of each place in the lists.

use super::files::Pair;
use super::tables::pokemon_id;
use crate::bytes::Bytes;
use serde_json::{Value, json};

/// Percent for the places of a list. The program has the same numbers next to
/// the lengths of the lists.
const GRASS: [u32; 12] = [10, 10, 10, 10, 10, 10, 10, 10, 10, 5, 4, 1];
const WATER: [u32; 5] = [50, 30, 15, 4, 1];
const FEW: [u32; 3] = [60, 35, 5];

/// Two flags and seven chances come before the places.
const HEAD: usize = 14;

/// Pokémon with its form in the upper bits, lowest and highest level
fn slot(e: &[u8], chance: u32) -> Value {
    let word = u16::from_le_bytes([e[0], e[1]]);
    let mut v = json!({"pokemon": pokemon_id((word & 0x7FF) as usize), "min_level": e[2], "max_level": e[3], "chance": chance});
    // The Pokémon that one finds with the DexNav have the level of the others.
    if e[2] == 0 {
        (v["min_level"], v["max_level"]) = (Value::Null, Value::Null);
    }
    match word >> 11 {
        0 => {}
        31 => v["form"] = json!("varies"),
        30 => v["form"] = json!("random"),
        f => v["form"] = json!(f),
    }
    v
}

/// Method, place of its chance in the head, and chances of the places
type List = (&'static str, usize, &'static [u32]);

const ORAS: [List; 8] = [
    ("grass", 2, &GRASS), ("long_grass", 2, &GRASS), ("dexnav", 2, &FEW), ("water", 3, &WATER), ("rock_smash", 4, &WATER),
    ("old_rod", 5, &FEW), ("good_rod", 6, &FEW), ("super_rod", 7, &FEW),
];

pub fn areas(d: &[u8], pair: Pair) -> Vec<Value> {
    let lists: &[List] = match pair {
        Pair::Oras => &ORAS,
        _ => return Vec::new(),
    };
    let mut out = Vec::new();
    let mut at = HEAD;
    let mut take = |chances: &[u32]| -> Vec<Value> {
        let list = chances.iter().enumerate().filter_map(|(i, c)| Some(slot(d.get(at + 4 * i..at + 4 * i + 4)?, *c))).filter(|s| !s["pokemon"].is_null()).collect();
        at += 4 * chances.len();
        list
    };
    for (method, rate, chances) in lists {
        let slots = take(chances);
        if !slots.is_empty() {
            out.push(json!({"method": method, "time": null, "rate": null, "rate_value": d.u8_at(*rate).unwrap_or(0), "slots": slots}));
        }
    }
    // Three groups of five that appear together
    for chance in FEW {
        let slots = take(&[100; 5]);
        if !slots.is_empty() {
            out.push(json!({"method": "horde", "time": null, "rate": null, "rate_value": d.u8_at(8).unwrap_or(0), "chance": chance, "slots": slots}));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_follow_each_other() {
        let mut d = vec![1, 0, 1, 9, 0, 50, 50, 50, 10, 0, 0, 0, 0, 0];
        let mut put = |at: usize, pokemon: u16, low: u8, high: u8| {
            d.resize(d.len().max(HEAD + 61 * 4), 0);
            d[HEAD + 4 * at..HEAD + 4 * at + 4].copy_from_slice(&[pokemon as u8, (pokemon >> 8) as u8, low, high]);
        };
        put(0, 265, 2, 3);
        put(24, 506, 0, 0);
        put(27, 278 | 1 << 11, 5, 10);
        put(46, 300, 7, 7);
        let a = areas(&d, Pair::Oras);
        assert_eq!(a.iter().map(|a| a["method"].as_str().unwrap()).collect::<Vec<_>>(), ["grass", "dexnav", "water", "horde"]);
        assert_eq!(a[0]["slots"][0], json!({"pokemon": "pokemon/265", "min_level": 2, "max_level": 3, "chance": 10}));
        assert_eq!((&a[1]["slots"][0]["min_level"], &a[2]["slots"][0]["form"], &a[3]["chance"]), (&Value::Null, &json!(1), &json!(60)));
    }
}
