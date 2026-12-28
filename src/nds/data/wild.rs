//! Wild Pokémon with the chance of each place in the lists.

use super::files::Pair;
use super::tables::{item_id, pokemon_id};
use crate::bytes::Bytes;
use crate::gamedata::Dataset;
use crate::nds::rom::{Rom, narc};
use serde_json::{Value, json};

/// Percent for the places of a list
const GRASS: [u32; 12] = [20, 20, 10, 10, 10, 10, 5, 5, 4, 4, 1, 1];
const WATER: [u32; 5] = [60, 30, 5, 4, 1];
const FISHING: [u32; 5] = [40, 40, 15, 4, 1];
const FISHING_JOHTO: [u32; 5] = [40, 30, 15, 10, 5];
const HEADBUTT: [u32; 6] = [50, 15, 15, 10, 5, 5];
const HONEY: [u32; 6] = [40, 20, 20, 10, 5, 5];

const SEASONS: [&str; 4] = ["spring", "summer", "autumn", "winter"];
const TIMES: [&str; 3] = ["morning", "day", "night"];

/// The upper bits of the fifth generation are the form.
fn slot(pokemon: u16, low: u8, high: u8, chance: u32) -> Value {
    let mut v = json!({"pokemon": pokemon_id((pokemon & 0x7FF) as usize), "min_level": low.min(high), "max_level": low.max(high), "chance": chance});
    match pokemon >> 11 {
        0 => {}
        // The form depends on something else, such as the season.
        31 => v["form"] = json!("varies"),
        30 => v["form"] = json!("random"),
        f => v["form"] = json!(f),
    }
    v
}

/// The program compares the rate with a random number and other values, so it is
/// no percentage.
fn area(method: &str, time: Option<&str>, rate: u32, slots: Vec<Value>) -> Value {
    json!({"method": method, "time": time, "rate": null, "rate_value": rate, "slots": slots})
}

/// Whether a list says something. Unused ones have no Pokémon at all.
fn filled(slots: &[Value]) -> bool {
    slots.iter().any(|s| !s["pokemon"].is_null())
}

/// All areas of the wild Pokémon of a map
pub fn areas(d: &[u8], pair: Pair) -> Vec<Value> {
    let list = match pair {
        Pair::DiamondPearl | Pair::Platinum => sinnoh(d),
        Pair::HeartGoldSoulSilver => johto(d),
        _ => unova(d),
    };
    list.into_iter().filter(|a| a["slots"].as_array().is_some_and(|s| filled(s))).collect()
}

fn sinnoh(d: &[u8]) -> Vec<Value> {
    let long = |k: usize| d.u32_at(4 * k).unwrap_or(0);
    let mut out = Vec::new();
    let rate = long(0);
    // Level and Pokémon; some lists only have a Pokémon for given places.
    let base = |i: usize| (long(1 + 2 * i) as u8, long(2 + 2 * i) as u16);
    let with = |changed: &[(usize, usize)]| -> Vec<Value> {
        let pick = |i: usize| changed.iter().find(|c| c.0 == i).map_or(base(i).1, |c| long(c.1) as u16);
        (0..12).map(|i| slot(pick(i), base(i).0, base(i).0, GRASS[i])).collect()
    };
    if rate != 0 {
        // Morning, day and night differ in two places.
        for (time, changed) in [("morning", vec![]), ("day", vec![(2, 27), (3, 28)]), ("night", vec![(2, 29), (3, 30)])] {
            out.push(area("grass", Some(time), rate, with(&changed)));
        }
        let mut special = |method: &str, places: &[(usize, usize)], extra: (&str, Value)| {
            let slots: Vec<Value> = places.iter().filter(|p| long(p.1) != 0 && long(p.1) as u16 != base(p.0).1).map(|&(i, at)| slot(long(at) as u16, base(i).0, base(i).0, GRASS[i])).collect();
            let mut a = area(method, None, rate, slots);
            a[extra.0] = extra.1;
            out.push(a);
        };
        special("grass", &[(0, 25), (1, 26)], ("swarm", json!(true)));
        special("poke_radar", &[(4, 31), (5, 32), (10, 33), (11, 34)], ("replaces_slots", json!([4, 5, 10, 11])));
        for (k, game) in ["ruby", "sapphire", "emerald", "firered", "leafgreen"].iter().enumerate() {
            special("grass", &[(8, 41 + 2 * k), (9, 42 + 2 * k)], ("game_in_second_slot", json!(game)));
        }
    }
    // Five lists with a rate, the highest and lowest level and the Pokémon
    for (method, at, chances) in [("water", 51, WATER), ("old_rod", 73, WATER), ("good_rod", 84, FISHING), ("super_rod", 95, FISHING)] {
        if long(at) != 0 {
            let slots = chances.iter().enumerate().map(|(i, c)| {
                let levels = long(at + 1 + 2 * i);
                slot(long(at + 2 + 2 * i) as u16, (levels >> 8) as u8, levels as u8, *c)
            });
            out.push(area(method, None, long(at), slots.collect()));
        }
    }
    out
}

/// Lowest and highest level, then the Pokémon
fn ranges(d: &[u8], at: usize, chances: &[u32]) -> Vec<Value> {
    let entry = |(i, c): (usize, &u32)| {
        let e = d.get(at + 4 * i..at + 4 * i + 4)?;
        Some(slot(u16::from_le_bytes([e[2], e[3]]), e[0], e[1], *c))
    };
    chances.iter().enumerate().filter_map(entry).collect()
}

fn johto(d: &[u8]) -> Vec<Value> {
    let at = |k: usize| d.get(k).copied().unwrap_or(0);
    let word = |k: usize| d.u16_at(k).unwrap_or(0);
    let mut out = Vec::new();
    let level = |i: usize| at(8 + i);
    if at(0) != 0 {
        for (t, time) in TIMES.iter().enumerate() {
            out.push(area("grass", Some(time), at(0) as u32, (0..12).map(|i| slot(word(20 + 24 * t + 2 * i), level(i), level(i), GRASS[i])).collect()));
        }
        // Music of other regions on the radio replaces four places.
        for (k, name) in ["hoenn", "sinnoh"].iter().enumerate() {
            let places = [(2, 0), (3, 0), (4, 1), (5, 1)];
            let mut a = area("grass", None, at(0) as u32, places.iter().map(|&(i, n)| slot(word(92 + 4 * k + 2 * n), level(i), level(i), GRASS[i])).collect());
            a["radio"] = json!(name);
            out.push(a);
        }
        // Maps without an outbreak repeat their first Pokémon here.
        if word(188) != 0 && word(188) != word(20) {
            let mut a = area("grass", None, at(0) as u32, [0, 1].iter().map(|&i| slot(word(188), level(i), level(i), GRASS[i])).collect());
            a["swarm"] = json!(true);
            out.push(a);
        }
    }
    for (method, rate, from, chances) in [
        ("water", 1, 100, &WATER[..]), ("rock_smash", 2, 120, &[80, 20]), ("old_rod", 3, 128, &FISHING_JOHTO), ("good_rod", 4, 148, &FISHING_JOHTO),
        ("super_rod", 5, 168, &FISHING_JOHTO),
    ] {
        if at(rate) != 0 {
            out.push(area(method, None, at(rate) as u32, ranges(d, from, chances)));
        }
    }
    for (method, rate, from) in [("water", 1, 190), ("fishing", 4, 194)] {
        // The Pokémon of the outbreak has the levels of the first places.
        let (base, number) = (if method == "water" { 100 } else { 148 }, word(from));
        if at(rate) != 0 && number != 0 && number != word(base + 2) {
            let mut a = area(method, None, at(rate) as u32, vec![slot(number, at(base), at(base + 1), if method == "water" { WATER[0] } else { FISHING_JOHTO[0] })]);
            a["swarm"] = json!(true);
            out.push(a);
        }
    }
    out
}

fn unova(d: &[u8]) -> Vec<Value> {
    // With seasons there are four lists.
    let seasons = d.len() / 232;
    let mut out = Vec::new();
    for (s, part) in d.chunks_exact(232).enumerate() {
        let mut at = 8;
        for (rate, method, chances) in [
            (0, "grass", &GRASS[..]), (1, "dark_grass", &GRASS), (2, "rustling_grass", &GRASS), (3, "water", &WATER), (4, "rippling_water", &WATER),
            (5, "super_rod", &FISHING), (6, "super_rod_rippling_water", &FISHING),
        ] {
            let slots = chances.iter().enumerate().filter_map(|(i, c)| {
                let e = part.get(at + 4 * i..at + 4 * i + 4)?;
                Some(slot(u16::from_le_bytes([e[0], e[1]]), e[2], e[3], *c))
            });
            let slots: Vec<Value> = slots.collect();
            at += 4 * chances.len();
            if part[rate] == 0 {
                continue;
            }
            let mut a = area(method, None, part[rate] as u32, slots);
            if seasons == 4 {
                a["season"] = json!(SEASONS[s]);
            }
            out.push(a);
        }
    }
    out
}

/// Trees that drop Pokémon when hit: how common a tree is decides about the list.
pub fn trees(d: &[u8]) -> Vec<Value> {
    let count = |k: usize| d.u16_at(k).unwrap_or(0);
    if count(0) == 0 && count(2) == 0 {
        return Vec::new();
    }
    let list = |k: usize| -> Vec<Value> {
        let entry = |(i, c): (usize, &u32)| {
            let e = d.get(4 + 24 * k + 4 * i..4 + 24 * k + 4 * i + 4)?;
            Some(slot(u16::from_le_bytes([e[0], e[1]]), e[2], e[3], *c))
        };
        HEADBUTT.iter().enumerate().filter_map(entry).collect()
    };
    let kinds = [("common", 0), ("rare", 1), ("special", 2)];
    kinds.iter().map(|(tree, k)| (tree, list(*k))).filter(|(_, l)| filled(l)).map(|(tree, l)| json!({"method": "headbutt", "time": null, "rate": null, "tree": tree, "slots": l})).collect()
}

/// Wild Pokémon that no map refers to, since the program puts them somewhere
pub fn others(rom: &Rom, pair: Pair, names: &dyn Fn(&str) -> String, out: &mut Dataset) {
    let named = |path: &str| rom.files.iter().position(|f| f.path.ends_with(path)).map(|i| rom.data(i));
    let longs = |d: &[u8]| d.chunks_exact(4).map(|e| u16::from_le_bytes([e[0], e[1]])).collect::<Vec<_>>();
    let mut add = |key: &str, areas: Vec<Value>, note: &str| {
        if !areas.is_empty() {
            out.add("encounters", format!("encounters/{key}"), names(key), json!({"map": null, "areas": areas, "note": note}));
        }
    };
    if matches!(pair, Pair::DiamondPearl | Pair::Platinum)
        && let Some(m) = named("arc/encdata_ex.narc").and_then(|d| narc(d).ok()).filter(|m| m.len() > 10)
    {
        // The second half is for Pearl.
        let from = if rom.code.starts_with("APA") { 5 } else { 2 };
        let trees = ["common", "uncommon", "rare"].iter().enumerate().map(|(k, tree)| {
            let slots = longs(m[from + k]).iter().zip(HONEY).map(|(p, c)| json!({"pokemon": pokemon_id(*p as usize), "min_level": 5, "max_level": 15, "chance": c})).collect::<Vec<_>>();
            json!({"method": "honey_tree", "time": null, "rate": null, "tree": tree, "slots": slots})
        });
        add("honey_trees", trees.collect(), "one_list_for_all_trees");
        let daily = |method: &str, list: Vec<u16>, national: bool| {
            let slots: Vec<Value> = list.iter().filter(|p| **p != 0).map(|p| json!({"pokemon": pokemon_id(*p as usize), "chance": null})).collect();
            json!({"method": method, "time": null, "rate": null, "needs_national_dex": national, "slots": slots})
        };
        add("trophy_garden", vec![daily("daily_grass", longs(m[8]), true)], "one_or_two_of_them_each_day");
        add("great_marsh", vec![daily("daily_grass", longs(m[10]), false), daily("daily_grass", longs(m[9]), true)], "one_of_them_each_day_in_each_area");
    }
    if pair == Pair::HeartGoldSoulSilver {
        if let Some(d) = named("mushi/mushi_encount.bin") {
            let lists = d.chunks_exact(80).enumerate().map(|(k, list)| {
                let mut before = 100u32;
                let slots = list.chunks_exact(8).map(|e| {
                    let chance = before.saturating_sub(e[4] as u32);
                    before = e[4] as u32;
                    let mut s = slot(u16::from_le_bytes([e[0], e[1]]), e[2], e[3], chance);
                    s["points"] = json!(e[5]);
                    s
                });
                json!({"method": "bug_contest", "time": null, "rate": null, "list": k, "slots": slots.collect::<Vec<_>>()})
            });
            add("bug_contest", lists.collect(), "list_depends_on_day_and_national_dex");
        }
        // Twelve areas with five kinds of places; objects change some of the Pokémon.
        let safari = rom.files.iter().enumerate().filter_map(|(i, _)| narc(rom.data(i)).ok()).find(|m| m.len() == 12 && m.iter().all(|d| d.len() == 912));
        for (n, d) in safari.unwrap_or_default().iter().enumerate() {
            let mut at = 8;
            let mut areas = Vec::new();
            for (k, method) in ["grass", "water", "old_rod", "good_rod", "super_rod"].iter().enumerate() {
                let count = d[k] as usize;
                for with_objects in [false, true] {
                    let size = if with_objects { count } else { 10 };
                    for time in TIMES {
                        let slots = d.get(at..at + 4 * size).unwrap_or(&[]).chunks_exact(4).map(|e| json!({"pokemon": pokemon_id(u16::from_le_bytes([e[0], e[1]]) as usize), "min_level": e[2], "max_level": e[2], "chance": if with_objects { Value::Null } else { json!(10) }}));
                        areas.push(json!({"method": method, "time": time, "rate": null, "needs_objects": with_objects, "slots": slots.collect::<Vec<_>>()}));
                        at += 4 * size;
                    }
                }
                at += 4 * count;
            }
            add(&format!("safari.{n}"), areas, "area_can_be_placed_freely");
        }
    }
    if pair == Pair::Black2White2 {
        let hollows = rom.files.iter().enumerate().filter_map(|(i, _)| narc(rom.data(i)).ok()).find(|m| m.len() == 20 && m.iter().all(|d| d.len() == 220));
        let black = usize::from(rom.code.starts_with("IRE"));
        for (n, d) in hollows.unwrap_or_default().iter().enumerate() {
            let word = |at: usize| d.u16_at(at).unwrap_or(0);
            // White 2 comes second.
            let from = 78 * (1 - black);
            let pokemon = (0..3).map(|r| {
                let at = from + 26 * r;
                let slots: Vec<Value> = (0..4).map(|g| slot(word(at + 2 * g), d[at + 12 + g], d[at + 8 + g], 25)).collect();
                json!({"method": "hidden_grotto", "time": null, "rate": null, "rarity": r, "female_percent": d[at + 16], "slots": slots})
            });
            let areas: Vec<Value> = pokemon.collect();
            let items: Vec<Value> = (0..16).map(|k| item_id(word(156 + 2 * k))).filter(|i| !i.is_null()).collect();
            let hidden: Vec<Value> = (0..16).map(|k| item_id(word(188 + 2 * k))).filter(|i| !i.is_null()).collect();
            let id = format!("grotto.{n}");
            out.add("encounters", format!("encounters/{id}"), names(&id), json!({"map": null, "areas": areas, "items": items, "hidden_items": hidden}));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grass_changes_with_the_time() {
        let mut d = vec![0; 424];
        let mut put = |k: usize, v: u32| d[4 * k..4 * k + 4].copy_from_slice(&v.to_le_bytes());
        put(0, 30);
        (0..12).for_each(|i| {
            put(1 + 2 * i, 5);
            put(2 + 2 * i, 396);
        });
        put(27, 399);
        put(25, 100);
        put(51, 10);
        put(52, 20 | 40 << 8);
        put(53, 72);
        let a = areas(&d, Pair::DiamondPearl);
        assert_eq!(a[0]["slots"][2], json!({"pokemon": "pokemon/396", "min_level": 5, "max_level": 5, "chance": 10}));
        assert_eq!((&a[1]["time"], &a[1]["slots"][2]["pokemon"]), (&json!("day"), &json!("pokemon/399")));
        assert_eq!((&a[3]["swarm"], a[3]["slots"].as_array().unwrap().len()), (&json!(true), 1));
        let w = a.last().unwrap();
        assert_eq!((&w["method"], &w["slots"][0]["min_level"], &w["slots"][0]["max_level"]), (&json!("water"), &json!(20), &json!(40)));
    }

    #[test]
    fn seasons_and_forms_of_the_fifth_generation() {
        let mut part = vec![0; 232];
        part[0] = 8;
        part[8..12].copy_from_slice(&[(585 & 255) as u8, (585 >> 8) as u8 | 1 << 3, 20, 22]);
        let a = areas(&part.repeat(4), Pair::BlackWhite);
        assert_eq!((a.len(), &a[3]["season"]), (4, &json!("winter")));
        assert_eq!(a[0]["slots"][0], json!({"pokemon": "pokemon/585", "min_level": 20, "max_level": 22, "chance": 20, "form": 1}));
        assert_eq!(areas(&part, Pair::BlackWhite)[0].get("season"), None);
    }
}
