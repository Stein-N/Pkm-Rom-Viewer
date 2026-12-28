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



/// Pokémon with its form in the upper bits, lowest and highest level
fn slot(e: &[u8], chance: u32) -> Value {
    let word = u16::from_le_bytes([e[0], e[1]]);
    let mut v = json!({"pokemon": pokemon_id((word & 0x7FF) as usize), "min_level": e[2], "max_level": e[3], "chance": chance});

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

/// Flowers come in three colors, each with a list of its own.
const XY: [List; 10] = [
    ("grass", 0, &GRASS), ("yellow_flowers", 1, &GRASS), ("purple_flowers", 2, &GRASS), ("red_flowers", 3, &GRASS), ("rough_terrain", 4, &GRASS),
    ("water", 5, &WATER), ("rock_smash", 6, &WATER), ("old_rod", 7, &FEW), ("good_rod", 8, &FEW), ("super_rod", 9, &FEW),
];

pub fn areas(d: &[u8], pair: Pair) -> Vec<Value> {
    // Lists, place of the chance of hordes, and where the lists start
    let (lists, hordes, head): (&[List], usize, usize) = match pair {
        Pair::Oras => (&ORAS, 8, 14),
        Pair::XY => (&XY, 10, 16),
        _ => return Vec::new(),
    };
    let mut out = Vec::new();
    let mut at = head;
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
            out.push(json!({"method": "horde", "time": null, "rate": null, "rate_value": d.u8_at(hordes).unwrap_or(0), "chance": chance, "slots": slots}));
        }
    }
    out
}

/// Pokémon of the Friend Safari: for each type three places with four of them,
/// of which every friend has one.
pub fn safari(d: &[u8]) -> Vec<Value> {
    const TYPES: usize = 18;
    d.as_chunks::<4>().0.chunks(12).take(TYPES).enumerate().flat_map(|(t, l)| {
        l.chunks(4).enumerate().map(move |(place, four)| {
            let mut slots: Vec<Value> = Vec::new();
            for e in four {
                let mut v = json!({"pokemon": pokemon_id(u16::from_le_bytes([e[0], e[1]]) as usize)});
                match u16::from_le_bytes([e[2], e[3]]) {
                    0 => {}
                    30 => v["form"] = json!("random"),
                    f => v["form"] = json!(f),
                }
                // Some are there twice to fill the place.
                if !slots.contains(&v) {
                    slots.push(v);
                }
            }
            json!({"method": "friend_safari", "time": null, "rate": null, "with_type": format!("type/{t}"), "slot": place + 1, "slots": slots})
        })
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: usize = 14;

    #[test]
    fn friends_have_one_of_four() {
        let mut d: Vec<u8> = (1..=216u32).flat_map(u32::to_le_bytes).collect();
        d[4 * 13..4 * 14].copy_from_slice(&(666u32 | 30 << 16).to_le_bytes());
        d.copy_within(4 * 14..4 * 15, 4 * 15);
        let a = safari(&d);
        assert_eq!((a.len(), &a[4]["with_type"], &a[4]["slot"], &a[0]["slots"][3]["pokemon"]), (54, &json!("type/1"), &json!(2), &json!("pokemon/4")));
        assert_eq!(a[3]["slots"], json!([{"pokemon": "pokemon/13"}, {"pokemon": "pokemon/666", "form": "random"}, {"pokemon": "pokemon/15"}]));
    }

    #[test]
    fn flowers_have_lists_of_their_own() {
        let mut d = vec![0u8; 16 + 94 * 4];
        (d[2], d[10]) = (3, 5);
        for (at, pokemon) in [(24, 669u16 | 3 << 11), (60, 183), (79, 43)] {
            let p = pokemon.to_le_bytes();
            d[16 + 4 * at..20 + 4 * at].copy_from_slice(&[p[0], p[1], 12, 13]);
        }
        let a = areas(&d, Pair::XY);
        assert_eq!(a.iter().map(|a| (a["method"].as_str().unwrap(), a["rate_value"].as_u64().unwrap())).collect::<Vec<_>>(), [("purple_flowers", 3), ("water", 0), ("horde", 5)]);
        assert_eq!((&a[0]["slots"][0]["form"], &a[1]["slots"][0]["chance"], &a[2]["chance"]), (&json!(3), &json!(50), &json!(60)));
    }
    #[test]
    fn lists_follow_each_other() {
        let mut d = vec![1, 0, 1, 9, 0, 50, 50, 50, 10, 0, 0, 0, 0, 0];
        let mut put = |at: usize, pokemon: u16, low: u8, high: u8| {
            d.resize(d.len().max(HEAD + 61 * 4), 0);
            d[HEAD + 4 * at..HEAD + 4 * at + 4].copy_from_slice(&[pokemon as u8, (pokemon >> 8) as u8, low, high]);
        };
        put(0, 265, 2, 3);
        put(24, 506, 2, 2);
        put(27, 278 | 1 << 11, 5, 10);
        put(46, 300, 7, 7);
        let a = areas(&d, Pair::Oras);
        assert_eq!(a.iter().map(|a| a["method"].as_str().unwrap()).collect::<Vec<_>>(), ["grass", "dexnav", "water", "horde"]);
        assert_eq!(a[0]["slots"][0], json!({"pokemon": "pokemon/265", "min_level": 2, "max_level": 3, "chance": 10}));
        assert_eq!((&a[1]["slots"][0]["min_level"], &a[2]["slots"][0]["form"], &a[3]["chance"]), (&json!(2), &json!(1), &json!(60)));
    }
}
