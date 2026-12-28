//! Values of Pokémon, moves, items, types, trainers and wild Pokémon.

use super::rom::{ANY, BANK, Rom, best_list, list, text};
use super::texts;
use crate::bytes::Bytes;
use crate::gamedata::Dataset;
use crate::species;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

/// Numbers of the Pokémon as the first generation stores them, and all other
/// lists that several tables need
#[derive(Default)]
pub struct Index {
    /// First generation: number in the Pokédex by internal number
    order: Vec<usize>,
    pub items: Vec<String>,
    pub moves: Vec<String>,
    /// Move of each machine, TM01 first
    machines: Vec<u8>,
    /// Attacks a Pokémon knows from the start and learns by level
    learned: HashMap<usize, Vec<(u8, u8)>>,
}

pub fn read(rom: &Rom, out: &mut Dataset) -> Index {
    let mut index = Index::read(rom);
    types(rom, out);
    moves(rom, &index, out);
    items(rom, &index, out);
    if rom.second {
        pokemon_second(rom, &mut index, out);
        trainers_second(rom, &index, out);
        wild_second(rom, out);
    } else {
        pokemon_first(rom, &mut index, out);
        trainers_first(rom, &index, out);
        wild_first(rom, &index, out);
    }
    index
}

/// First machine and the numbers in between that are other items
const MACHINES: [(usize, &[usize]); 2] = [(0xC9, &[]), (0xBF, &[0xC3, 0xDC])];
/// First HM of the first generation; they come before the TMs there.
const HIDDEN_FIRST: usize = 0xC4;

impl Index {
    fn read(rom: &Rom) -> Self {
        let d = &rom.data;
        let order = if rom.second { None } else { rom.find_bytes(&[112, 115, 32, 35, 21]) };
        let order = order.and_then(|o| d.get(o..o + 190)).map(|o| o.iter().map(|b| *b as usize).collect()).unwrap_or_default();
        // "MASTER BALL", and "POUND" followed by "KARATE"
        let items = rom.find_bytes(&[0x8C, 0x80, 0x92, 0x93, 0x84, 0x91, 0x7F, 0x81, 0x80, 0x8B, 0x8B, 0x50]);
        let items_count = if rom.second { 256 } else { 97 };
        let moves = rom.find_bytes(&[0x8F, 0x8E, 0x94, 0x8D, 0x83, 0x50, 0x8A, 0x80, 0x91]);
        let tms: &[u8] = if rom.second { &[0xDF, 0x1D, 0xAE, 0xCD, 0x2E] } else { &[0x05, 0x0D, 0x0E, 0x12, 0x19] };
        let count = if rom.second { 57 } else { 55 };
        let machines = rom.find_bytes(tms).and_then(|t| d.get(t..t + count)).map(<[u8]>::to_vec).unwrap_or_default();
        Self {
            order,
            items: items.map(|i| list(d, i, items_count)).unwrap_or_default(),
            moves: moves.map(|m| list(d, m, if rom.second { 251 } else { 165 })).unwrap_or_default(),
            machines,
            learned: HashMap::new(),
        }
    }

    /// Number in the Pokédex of a Pokémon as it is stored
    pub fn number(&self, stored: u8) -> usize {
        if self.order.is_empty() { stored as usize } else { self.order.get((stored as usize).wrapping_sub(1)).copied().unwrap_or(0) }
    }

    /// Item of a machine, counted from 0 through TMs and HMs
    fn machine_item(&self, second: bool, i: usize) -> usize {
        if !second {
            return if i >= 50 { HIDDEN_FIRST + i - 50 } else { MACHINES[0].0 + i };
        }
        let (first, others) = MACHINES[1];
        (first..).filter(|n| !others.contains(n)).nth(i).unwrap_or(0)
    }

    /// The four attacks a Pokémon has at a level if nothing else is said
    fn moves_at(&self, number: usize, level: u8) -> Vec<Value> {
        let mut out: Vec<u8> = Vec::new();
        for &(l, m) in self.learned.get(&number).into_iter().flatten() {
            if l <= level && !out.contains(&m) {
                if out.len() == 4 {
                    out.remove(0);
                }
                out.push(m);
            }
        }
        out.into_iter().map(move_id).collect()
    }
}

pub fn move_id(m: u8) -> Value {
    if m == 0 { Value::Null } else { json!(format!("move/{m}")) }
}

pub fn item_id(i: u8) -> Value {
    if i == 0 { Value::Null } else { json!(format!("item/{i}")) }
}

pub fn pokemon_id(n: usize) -> Value {
    if (1..=251).contains(&n) { json!(format!("pokemon/{n}")) } else { Value::Null }
}

/// One of 256 as percent
fn percent(v: u8) -> f64 {
    (v as f64 * 1000.0 / 256.0).round() / 10.0
}

/// "???", the type of the attack Curse
const NO_TYPE: u8 = 0x13;

fn type_id(t: u8) -> Value {
    json!(format!("type/{t}"))
}

fn types(rom: &Rom, out: &mut Dataset) {
    let Some(normal) = rom.find_bytes(&[0x8D, 0x8E, 0x91, 0x8C, 0x80, 0x8B, 0x50]) else { return };
    let highest = if rom.second { 0x1B } else { 0x1A };
    let Some(names) = rom.pointers_to(normal, 0, highest + 1) else { return };
    // Water against fire, or normal against rock, and the ones that follow
    let first: &[u8] = if rom.second { &[0, 5, 5, 0, 9, 5, 20, 20, 5] } else { &[21, 20, 20, 20, 22, 20, 20, 25, 20] };
    let chart = rom.find_bytes(first);
    let mut against: HashMap<(u8, u8), f64> = HashMap::new();
    let mut at = chart.unwrap_or(rom.data.len());
    // Ghosts are behind a mark, as an attack can take away their protection.
    let mut lists = 0;
    while let Some(&[a, d, v]) = rom.data.get(at..at + 3).and_then(|e| <&[u8; 3]>::try_from(e).ok()) {
        match a {
            0xFF => break,
            0xFE => {
                lists += 1;
                at += 1;
                if lists > 1 {
                    break;
                }
                continue;
            }
            _ => _ = against.insert((a, d), v as f64 / 10.0),
        }
        at += 3;
    }
    let used: Vec<u8> = (0..=highest as u8).filter(|t| against.keys().any(|k| k.0 == *t || k.1 == *t) || rom.second && *t == NO_TYPE).collect();
    for &t in &used {
        let name = rom.follow(names, t as usize).map(|p| text(&rom.data[p..], 12)).unwrap_or_default();
        let row: Map<String, Value> =
            used.iter().map(|d| (format!("type/{d}"), json!(against.get(&(t, *d)).copied().unwrap_or(1.0)))).collect();
        // In these games the type decides about the kind of damage.
        out.add("types", format!("type/{t}"), name, json!({"number": t, "damage": if t >= 0x14 { "special" } else { "physical" }, "attack_factors": row}));
    }
    if chart.is_none() {
        out.notes.push("Die Typentabelle wurde nicht gefunden.".into());
    }
}

fn moves(rom: &Rom, index: &Index, out: &mut Dataset) {
    let (pattern, size): (&[u8], usize) =
        if rom.second { (&[1, 0, 40, 0, 0xFF, 35, 0, 2], 7) } else { (&[1, 0, 40, 0, 0xFF, 35, 2, 0, 50], 6) };
    let Some(table) = rom.find_bytes(pattern) else {
        out.notes.push("Die Werte der Attacken wurden nicht gefunden.".into());
        return;
    };
    // "Pounds with fore-"
    let texts = rom.find_bytes(&[0x8F, 0xAE, 0xB4, 0xAD, 0xA3, 0xB2, 0x7F, 0xB6, 0xA8, 0xB3, 0xA7, 0x7F, 0xA5]);
    let texts = texts.filter(|_| rom.second).and_then(|t| rom.pointers_to(t, 0, 251));
    for (i, name) in index.moves.iter().enumerate() {
        let Some(e) = rom.data.get(table + size * i..table + size * (i + 1)) else { break };
        let mut v = json!({
            "number": i + 1, "type": type_id(e[3]), "power": e[2], "accuracy": percent(e[4]), "pp": e[5], "effect": e[1],
        });
        if rom.second {
            v["effect_chance"] = json!(percent(e[6]));
            v["description"] = json!(texts.and_then(|t| rom.follow(t, i)).map(|p| texts::lines(rom, p)));
        }
        out.add("moves", format!("move/{}", i + 1), name, v);
    }
}

fn items(rom: &Rom, index: &Index, out: &mut Dataset) {
    let d = &rom.data;
    // Second generation: master ball without a price, then the ultra ball for 1200
    let values = if rom.second { rom.find(0..d.len(), &[0, 0, 0, 0, 0x40, ANY, ANY, 0xB0, 0x04, 0, 0]) } else { rom.find_bytes(&[0, 0, 0, 0, 0x12, 0, 0, 0x06, 0, 0, 0x02, 0]) };
    // Prices of the machines in thousands, two in each byte
    let machine_prices = if rom.second { None } else { rom.find_bytes(&[0x32, 0x21, 0x34, 0x24, 0x34]) };
    // "The best BALL"
    let texts = rom.find_bytes(&[0x93, 0xA7, 0xA4, 0x7F, 0xA1, 0xA4, 0xB2, 0xB3, 0x7F, 0x81, 0x80, 0x8B, 0x8B]);
    let texts = texts.filter(|_| rom.second).and_then(|t| rom.pointers_to(t, 0, 200));
    let machine: HashMap<usize, u8> = index.machines.iter().enumerate().map(|(i, m)| (index.machine_item(rom.second, i), *m)).collect();
    let pocket = |p: u8| ["", "items", "key_items", "balls", "machines"].get(p as usize).copied().unwrap_or("");
    for n in 1..=if rom.second { 249 } else { 250usize } {
        let taught = machine.get(&n).copied();
        let mut name = index.items.get(n - 1).filter(|_| rom.second || n <= 83).cloned().unwrap_or_default();
        if let (Some(_), false) = (taught, rom.second) {
            name = if n < MACHINES[0].0 { format!("HM{:02}", n - HIDDEN_FIRST + 1) } else { format!("TM{:02}", n - MACHINES[0].0 + 1) };
        }
        if name.is_empty() || name == "TERU-SAMA" || name == "?" {
            continue;
        }
        let mut v = json!({"number": n});
        if let Some(m) = taught {
            v["teaches"] = move_id(m);
        }
        if rom.second {
            if let Some(e) = values.and_then(|t| d.get(t + 7 * (n - 1)..t + 7 * n)) {
                v["price"] = json!(u16::from_le_bytes([e[0], e[1]]));
                v["held_effect"] = json!(e[2]);
                v["parameter"] = json!(e[3]);
                v["pocket"] = json!(pocket(e[5]));
                v["use_in_field"] = json!(e[6] >> 4 != 0);
                v["use_in_battle"] = json!(e[6] & 15 != 0);
            }
            v["description"] = json!(texts.and_then(|t| rom.follow(t, n - 1)).map(|p| texts::lines(rom, p)));
        } else {
            let decimal = |e: &[u8]| e.iter().fold(0u32, |v, b| v * 100 + (b >> 4) as u32 * 10 + (b & 15) as u32);
            let thousands = machine_prices.filter(|_| n >= MACHINES[0].0).and_then(|t| rom.byte(t + (n - MACHINES[0].0) / 2));
            v["price"] = match thousands {
                Some(b) => json!((if (n - MACHINES[0].0) % 2 == 0 { b >> 4 } else { b & 15 }) as u32 * 1000),
                None if taught.is_some() => json!(0),
                None => json!(values.and_then(|t| d.get(t + 3 * (n - 1)..t + 3 * n)).map(decimal)),
            };
        }
        out.add("items", format!("item/{n}"), name, v);
    }
}

const GROWTH: [&str; 6] = ["medium_fast", "slightly_fast", "slightly_slow", "medium_slow", "fast", "slow"];

/// Machines a Pokémon can use, from a list of bits
fn machines(rom: &Rom, index: &Index, bits: &[u8]) -> Vec<Value> {
    let able = |i: &usize| bits.get(i / 8).is_some_and(|b| b >> (i % 8) & 1 != 0);
    let entry = |i: usize| json!({"item": format!("item/{}", index.machine_item(rom.second, i)), "move": move_id(index.machines[i])});
    (0..index.machines.len()).filter(able).map(entry).collect()
}

/// Evolutions and attacks by level, which follow each other
fn growing(rom: &Rom, index: &Index, mut at: usize) -> (Vec<Value>, Vec<(u8, u8)>) {
    let byte = |at: usize| rom.byte(at).unwrap_or(0);
    let mut evolutions = Vec::new();
    while byte(at) != 0 && evolutions.len() < 8 {
        let (kind, a, b) = (byte(at), byte(at + 1), byte(at + 2));
        let (mut v, size) = match (kind, rom.second) {
            (1, _) => (json!({"method": "level", "level": a}), 3),
            (2, false) => (json!({"method": "item", "item": item_id(a), "level": b}), 4),
            (2, true) => (json!({"method": "item", "item": item_id(a)}), 3),
            (3, false) => (json!({"method": "trade", "level": a}), 3),
            (3, true) => (json!({"method": "trade", "item": if a == 0xFF { Value::Null } else { item_id(a) }}), 3),
            (4, true) => {
                let time = ["", "day", "night"].get((a as usize).wrapping_sub(1)).filter(|t| !t.is_empty());
                (json!({"method": "friendship", "time": time}), 3)
            }
            (5, true) => {
                let than = ["attack_above_defense", "attack_below_defense", "attack_equals_defense"];
                (json!({"method": "level", "level": a, "condition": than.get((b as usize).wrapping_sub(1))}), 4)
            }
            _ => break,
        };
        v["to"] = pokemon_id(index.number(byte(at + size - 1)));
        evolutions.push(v);
        at += size;
    }
    at += 1;
    let mut learned = Vec::new();
    while byte(at) != 0 && learned.len() < 64 {
        learned.push((byte(at), byte(at + 1)));
        at += 2;
    }
    (evolutions, learned)
}

fn by_level(list: &[(u8, u8)]) -> Vec<Value> {
    list.iter().map(|(l, m)| json!({"level": l, "move": move_id(*m)})).collect()
}

fn pokemon_first(rom: &Rom, index: &mut Index, out: &mut Dataset) {
    let d = &rom.data;
    let values = rom.find_bytes(&[1, 45, 49, 49, 45, 65]);
    let mew = rom.find_bytes(&[151, 100, 100, 100, 100, 100]);
    let stored = |n: usize| index.order.iter().position(|o| *o == n).unwrap_or(0);
    let bulbasaur = stored(1);
    // "RHYDON" is the first internal number.
    let names = rom.find_bytes(&[0x91, 0x87, 0x98, 0x83, 0x8E, 0x8D, 0x50, 0x50, 0x50, 0x50]);
    // Becomes Ivysaur at level 16 and learns Leech Seed at level 7.
    let grow = rom.find_bytes(&[1, 16, 9, 0, 7, 0x49]).and_then(|t| rom.pointers_to(t, bulbasaur, 190));
    // "SEED", 2 feet 4 inches, 15 pounds
    let dex = rom.find_bytes(&[0x92, 0x84, 0x84, 0x83, 0x50, 2, 4, 150, 0]).and_then(|t| rom.pointers_to(t, bulbasaur, 190));
    if values.is_none() || grow.is_none() {
        out.notes.push("Die Werte der Pokémon wurden nicht vollständig gefunden.".into());
    }
    for n in 1..=151usize {
        let own = values.map(|v| v + 28 * (n - 1)).filter(|v| rom.byte(*v) == Some(n as u8));
        let Some(e) = own.or(mew.filter(|_| n == 151)).and_then(|a| d.get(a..a + 28)) else { continue };
        let i = stored(n);
        let (evolutions, by) = grow.and_then(|g| rom.follow(g, i)).map(|a| growing(rom, index, a)).unwrap_or_default();
        let mut learned: Vec<(u8, u8)> = e[15..19].iter().filter(|m| **m != 0).map(|m| (1, *m)).collect();
        learned.extend(by);
        let mut v = json!({
            "number": n, "german": species::GERMAN[n - 1], "internal_number": i + 1,
            "stats": {"hp": e[1], "attack": e[2], "defense": e[3], "speed": e[4], "special": e[5]},
            "types": if e[6] == e[7] { vec![type_id(e[6])] } else { vec![type_id(e[6]), type_id(e[7])] },
            "catch_rate": e[8], "base_experience": e[9], "growth": GROWTH.get(e[19] as usize),
            "evolutions": evolutions, "level_moves": by_level(&learned), "machine_moves": machines(rom, index, &e[20..27]),
            "pictures": [format!("pokemon/{n}/front"), format!("pokemon/{n}/back")], "cry": format!("cry/{n}"),
        });
        if let Some(a) = dex.and_then(|t| rom.follow(t, i)) {
            let category = text(&d[a..], 16);
            let after = a + d[a..].iter().take(16).position(|b| *b == 0x50).unwrap_or(0) + 1;
            let words = rom.data.sub(after, 8).map(<[u8]>::to_vec).unwrap_or_else(|_| vec![0; 8]);
            // Metric games have one byte for the height less.
            v["dex"] = json!({
                "category": category, "height_feet": words[0], "height_inches": words[1],
                "weight_pounds": u16::from_le_bytes([words[2], words[3]]) as f64 / 10.0, "text": texts::lines(rom, after + 4),
            });
        }
        let name = names.map(|t| text(&d[t + 10 * i..], 10)).unwrap_or_default();
        out.add("pokemon", format!("pokemon/{n}"), name, v);
        index.learned.insert(n, learned);
    }
}

fn pokemon_second(rom: &Rom, index: &mut Index, out: &mut Dataset) {
    let d = &rom.data;
    let Some(values) = rom.find_bytes(&[1, 45, 49, 49, 45, 65, 65]) else {
        out.notes.push("Die Werte der Pokémon wurden nicht gefunden.".into());
        return;
    };
    let names = rom.find_bytes(&[0x81, 0x94, 0x8B, 0x81, 0x80, 0x92, 0x80, 0x94, 0x91, 0x50, 0x88, 0x95, 0x98]);
    let names = names.or_else(|| rom.find_bytes(&[0x81, 0x94, 0x8B, 0x81, 0x80, 0x92, 0x80, 0x94, 0x91, 0x50, 0x88, 0x95]));
    let names = names.or_else(|| rom.find(0..d.len(), &[0x81, 0x94, 0x8B, 0x81, 0x80, 0x92, 0x80, 0x94, 0x91, ANY, 0x88, 0x95, 0x98, 0x92, 0x80, 0x94, 0x91]));
    let grow = rom.find_bytes(&[1, 16, 2, 0, 1, 0x21]).and_then(|t| rom.pointers_to(t, 0, 251));
    // Lists of attacks for each Pokémon; most have the same empty one.
    let eggs = (BANK..d.len() - 502).find(|&t| {
        (t % BANK) < BANK - 502 && rom.follow(t, 0).is_some_and(|a| d[a] != 0xFF) && (0..251).all(|i| {
            rom.follow(t, i).is_some_and(|a| d.get(a..a + 10).is_some_and(|l| l.iter().take_while(|m| **m != 0xFF).all(|m| (1..=251).contains(m)) && l.contains(&0xFF)))
        })
    });
    let dex = dex_second(rom);
    if grow.is_none() || eggs.is_none() || dex.is_none() {
        out.notes.push("Entwicklungen, Ei-Attacken oder Pokédex-Texte wurden nicht vollständig gefunden.".into());
    }
    let group = |g: u8| {
        ["", "monster", "water_1", "bug", "flying", "ground", "fairy", "plant", "humanshape", "water_3", "mineral", "indeterminate", "water_2", "ditto", "dragon", "none"][g as usize & 15]
    };
    for n in 1..=251usize {
        let Some(e) = d.get(values + 32 * (n - 1)..values + 32 * n) else { break };
        let (evolutions, learned) = grow.and_then(|g| rom.follow(g, n - 1)).map(|a| growing(rom, index, a)).unwrap_or_default();
        let egg: Vec<Value> = eggs.and_then(|t| rom.follow(t, n - 1)).map(|a| d[a..].iter().take_while(|m| **m != 0xFF).map(|m| move_id(*m)).collect()).unwrap_or_default();
        let items: Vec<Value> = [(e[11], 23), (e[12], 2)].iter().filter(|i| i.0 != 0).map(|(i, c)| json!({"item": item_id(*i), "chance": c})).collect();
        let mut groups = vec![group(e[23] >> 4), group(e[23] & 15)];
        groups.dedup();
        let mut v = json!({
            "number": n, "german": species::GERMAN[n - 1],
            "stats": {"hp": e[1], "attack": e[2], "defense": e[3], "speed": e[4], "special_attack": e[5], "special_defense": e[6]},
            "types": if e[7] == e[8] { vec![type_id(e[7])] } else { vec![type_id(e[7]), type_id(e[8])] },
            "catch_rate": e[9], "base_experience": e[10], "held_items": items,
            "female_percent": match e[13] { 0xFF => Value::Null, 0xFE => json!(100.0), 0 => json!(0.0), v => json!(((v as f64 + 1.0) / 256.0 * 1000.0).round() / 10.0) },
            "hatch_cycles": e[15], "growth": GROWTH.get(e[22] as usize), "egg_groups": groups,
            "evolutions": evolutions, "level_moves": by_level(&learned), "machine_moves": machines(rom, index, &e[24..32]), "egg_moves": egg,
            "pictures": [format!("pokemon/{n}/front"), format!("pokemon/{n}/back")], "cry": format!("cry/{n}"),
        });
        if n == 201 {
            v["pictures"] = json!((b'A'..=b'Z').flat_map(|l| ["front", "back"].map(|s| format!("pokemon/201/{}/{s}", l as char))).collect::<Vec<_>>());
        }
        if let Some(a) = dex.as_ref().and_then(|t| t.get(n - 1)) {
            let category = text(&d[*a..], 16);
            let after = a + d[*a..].iter().take(16).position(|b| *b == 0x50).unwrap_or(0) + 1;
            let (height, weight) = (d.u16_at(after).unwrap_or(0), d.u16_at(after + 2).unwrap_or(0));
            v["dex"] = json!({
                "category": category, "height_feet": height / 100, "height_inches": height % 100, "weight_pounds": weight as f64 / 10.0,
                // Two pages, each with its own end
                "text": texts::pages(rom, after + 4, 2),
            });
        }
        let name = names.map(|t| text(&d[t + 10 * (n - 1)..], 10)).unwrap_or_default();
        out.add("pokemon", format!("pokemon/{n}"), name, v);
        index.learned.insert(n, learned);
    }
}

/// Positions of the entries of the Pokédex, 64 to a bank
fn dex_second(rom: &Rom) -> Option<Vec<usize>> {
    let d = &rom.data;
    let seed = [0x92, 0x84, 0x84, 0x83, 0x50, 0xCC, 0, 150, 0];
    let first = rom.find_bytes(&seed)?;
    let word = ((first % BANK + BANK) as u16).to_le_bytes();
    let good = |bank: usize, p: usize| {
        let a = rom.at(bank, p);
        d.get(a..a + 12).and_then(|e| e.iter().position(|b| *b == 0x50)).is_some_and(|n| n > 1 && d[a..a + n].iter().all(|b| (0x80..=0x99).contains(b) || matches!(b, 0x7F | 0xE3 | 0xE1 | 0xE2)))
    };
    // The next one follows right behind the first.
    let tables = (BANK..d.len() - 502).filter(|&t| d[t..t + 2] == word && (0..251).all(|i| rom.pointer(t + 2 * i).is_some()));
    tables.into_iter().find_map(|t| {
        let mut out = Vec::new();
        for quarter in 0..4 {
            let range = quarter * 64..(quarter * 64 + 64).min(251);
            let fits = |b: &usize| range.clone().all(|i| rom.pointer(t + 2 * i).is_some_and(|p| good(*b, p)));
            let bank = if quarter == 0 { Some(first / BANK).filter(fits) } else { (1..d.len() / BANK).find(fits) }?;
            out.extend(range.filter_map(|i| Some(rom.at(bank, rom.pointer(t + 2 * i)?))));
        }
        Some(out)
    })
}

fn trainers_first(rom: &Rom, index: &Index, out: &mut Dataset) {
    let d = &rom.data;
    // Youngster: Rattata and Ekans at level 11
    let first = rom.find_bytes(&[11, 0xA5, 0x6C, 0]);
    let Some(table) = first.and_then(|f| rom.pointers_to(f, 0, 47)) else {
        out.notes.push("Die Teams der Trainer wurden nicht gefunden.".into());
        return;
    };
    // "YOUNGSTER", "BUG"
    let names = best_list(rom, &[0x98, 0x8E, 0x94, 0x8D, 0x86, 0x92, 0x93, 0x84, 0x91, 0x50, 0x81, 0x94, 0x86], 47);
    // Money for the last Pokémon per level, behind the pointer to the picture
    let money = (0..d.len() - 16).find(|&i| [(0, 0x15), (5, 0x10), (10, 0x15)].iter().all(|(k, m)| d[i + k + 2..i + k + 5] == [0, *m, 0] && (0x40..0x80).contains(&d[i + k + 1])));
    // Attacks of the arena leaders: place in the team and attack, by arena
    let special = rom.find_bytes(&[1, 0x75, 1, 0x3D]);
    let leader = |class: usize, party: usize| match class {
        34..=38 => Some(class - 34),
        40 => Some(5),
        39 => Some(6),
        29 if party == 3 => Some(7),
        _ => None,
    };
    // Yellow: class, number, then Pokémon, place and attack up to a zero
    let mut changed: HashMap<(usize, usize), Vec<(u8, u8, u8)>> = HashMap::new();
    if let Some(mut at) = rom.find_bytes(&[2, 15, 2, 2, 0x21, 2, 3, 0x51, 0]) {
        while let Some(&[class, number]) = d.get(at..at + 2).and_then(|e| <&[u8; 2]>::try_from(e).ok()).filter(|e| e[0] != 0xFF) {
            at += 2;
            let list = changed.entry((class as usize, number as usize)).or_default();
            while d.get(at).is_some_and(|b| *b != 0) {
                list.push((d[at], d[at + 1], d[at + 2]));
                at += 3;
            }
            at += 1;
        }
    }
    let starts: Vec<usize> = (0..47).filter_map(|i| rom.follow(table, i)).collect();
    for class in 1..=47usize {
        // Classes nobody has point to the teams of the next one.
        let Some(mut at) = rom.follow(table, class - 1).filter(|a| !starts[class.min(starts.len())..].contains(a)) else { continue };
        let end = starts.iter().copied().filter(|s| *s > at).min().unwrap_or(at + 0x40);
        let mut party = 1;
        while at < end {
            let mut team = Vec::new();
            let head = d[at];
            let own_levels = head == 0xFF;
            at += 1;
            while at < end && d[at] != 0 {
                let (level, stored) = if own_levels { (d[at], d[at + 1]) } else { (head, d[at]) };
                at += if own_levels { 2 } else { 1 };
                let number = index.number(stored);
                team.push(json!({"pokemon": pokemon_id(number), "level": level, "moves": index.moves_at(number, level)}));
            }
            at += 1;
            if team.is_empty() {
                continue;
            }
            // Behind the last class other data begin.
            if team.iter().any(|p| p["pokemon"].is_null() || !p["level"].as_u64().is_some_and(|l| (1..=100).contains(&l))) {
                break;
            }
            if let Some((place, m)) = special.zip(leader(class, party)).and_then(|(s, l)| Some((rom.byte(s + 2 * l)? as usize, rom.byte(s + 2 * l + 1)?)))
                && let Some(moves) = team.get_mut(place).and_then(|t| t["moves"].as_array_mut())
            {
                // The game writes it over the third attack.
                moves.resize(moves.len().max(3), Value::Null);
                moves[2] = move_id(m);
            }
            for (place, at, m) in changed.get(&(class, party)).into_iter().flatten() {
                if let Some(moves) = team.get_mut((*place as usize).wrapping_sub(1)).and_then(|t| t["moves"].as_array_mut()) {
                    let at = (*at as usize).clamp(1, 4) - 1;
                    moves.resize(moves.len().max(at + 1), Value::Null);
                    moves[at] = move_id(*m);
                }
            }
            let name = names.get(class - 1).cloned().unwrap_or_default();
            let last = team.last().and_then(|t| t["level"].as_u64()).unwrap_or(0);
            let base = money.and_then(|m| d.get(m + 5 * (class - 1) + 2..m + 5 * class)).map(|b| b.iter().fold(0u64, |v, b| v * 100 + (b >> 4) as u64 * 10 + (b & 15) as u64) / 100);
            out.add("trainers", format!("trainer/{class}/{party}"), name.clone(), json!({
                "class": name, "class_number": class, "number": party, "party": team, "reward": base.map(|b| b * last), "picture": format!("trainer/{class}"),
            }));
            party += 1;
        }
    }
}

fn trainers_second(rom: &Rom, index: &Index, out: &mut Dataset) {
    let d = &rom.data;
    // "FALKNER"
    let first = rom.find_bytes(&[0x85, 0x80, 0x8B, 0x8A, 0x8D, 0x84, 0x91, 0x50, 1]);
    let classes = rom.find_bytes(&[0x8B, 0x84, 0x80, 0x83, 0x84, 0x91, 0x50].repeat(5));
    let count = if rom.title.starts_with("PM_CRYSTAL") { 67 } else { 66 };
    let Some(table) = first.and_then(|f| rom.pointers_to(f, 0, count)) else {
        out.notes.push("Die Teams der Trainer wurden nicht gefunden.".into());
        return;
    };
    let classes = classes.map(|c| list(d, c, count)).unwrap_or_default();
    let starts: Vec<usize> = (0..count).filter_map(|i| rom.follow(table, i)).collect();
    // Two items, money, two bytes for the behavior and two for using items
    let values = rom.find(first.unwrap_or(0) / BANK * BANK..(first.unwrap_or(0) / BANK + 1) * BANK, &[0, 0, 25, ANY, ANY, ANY, ANY, ANY, ANY, 25, ANY, ANY, ANY, ANY, ANY, ANY, 25]);
    for class in 1..=count {
        let Some(mut at) = rom.follow(table, class - 1) else { continue };
        let end = starts.iter().copied().filter(|s| *s > at).min();
        let mut number = 1;
        while end.map_or(number <= 40, |e| at < e) {
            let Some(length) = d.get(at..at + 14).and_then(|n| n.iter().position(|b| *b == 0x50)) else { break };
            let name = text(&d[at..], length);
            at += length + 1;
            let kind = d[at];
            at += 1;
            if kind > 3 || length == 0 {
                break;
            }
            let mut team = Vec::new();
            while d.get(at).is_some_and(|b| *b != 0xFF) && team.len() < 6 {
                let (level, pokemon) = (d[at], d[at + 1] as usize);
                at += 2;
                let mut v = json!({"pokemon": pokemon_id(pokemon), "level": level});
                if kind & 2 != 0 {
                    v["item"] = item_id(d[at]);
                    at += 1;
                }
                v["moves"] = if kind & 1 != 0 {
                    at += 4;
                    d[at - 4..at].iter().filter(|m| **m != 0).map(|m| move_id(*m)).collect()
                } else {
                    index.moves_at(pokemon, level).into()
                };
                team.push(v);
            }
            at += 1;
            let mut v = json!({
                "class": classes.get(class - 1), "class_number": class, "number": number, "party": team, "picture": format!("trainer/{class}"),
            });
            if let Some(e) = values.and_then(|t| d.get(t + 7 * (class - 1)..t + 7 * class)) {
                let last = v["party"].as_array().and_then(|p| p.last()?["level"].as_u64()).unwrap_or(0);
                v["items"] = e[..2].iter().filter(|i| **i != 0).map(|i| item_id(*i)).collect();
                v["reward"] = json!(e[2] as u64 * last * 4);
            }
            out.add("trainers", format!("trainer/{class}/{number}"), name, v);
            number += 1;
        }
    }
}

fn slot(pokemon: usize, level: u8, chance: f64) -> Value {
    json!({"pokemon": pokemon_id(pokemon), "min_level": level, "max_level": level, "chance": chance})
}

fn wild_first(rom: &Rom, index: &Index, out: &mut Dataset) {
    let d = &rom.data;
    // ld hl, table / ld a, (map) / ld c, a / ld b, 0 / add hl, bc (2 x) / ld a, (hl+)
    let code = rom.find(0..d.len(), &[0x21, ANY, ANY, 0xFA, ANY, ANY, 0x4F, 6, 0, 9, 9, 0x2A, 0x66, 0x6F, 0x2A, 0xEA]);
    let Some(table) = code.and_then(|c| Some(rom.at(c / BANK, rom.pointer(c + 1)?))) else {
        out.notes.push("Die wilden Pokémon wurden nicht gefunden.".into());
        return;
    };
    // Shares of 256 of the ten places
    const CHANCES: [f64; 10] = [19.9, 19.9, 15.2, 9.8, 9.8, 9.8, 5.1, 5.1, 4.3, 1.2];
    // Super rod: groups by map
    let rods = super_rod(rom, index);
    for map in 0..248usize {
        let Some(mut at) = rom.follow(table, map) else { continue };
        let mut areas = Vec::new();
        for method in ["grass", "water"] {
            let Some(&rate) = d.get(at) else { break };
            at += 1;
            if rate == 0 {
                continue;
            }
            let slots: Vec<Value> = d[at..].chunks_exact(2).take(10).zip(CHANCES).map(|(e, c)| slot(index.number(e[1]), e[0], c)).collect();
            areas.push(json!({"method": method, "time": null, "rate": percent(rate), "slots": slots}));
            at += 20;
        }
        if let Some(list) = rods.get(&map) {
            areas.push(json!({"method": "old_rod", "time": null, "rate": 100.0, "slots": [slot(129, 5, 100.0)]}));
            areas.push(json!({"method": "good_rod", "time": null, "rate": 50.0, "slots": [slot(118, 10, 50.0), slot(60, 10, 50.0)]}));
            let share = (1000.0 / list.len().max(1) as f64).round() / 10.0;
            let slots: Vec<Value> = list.iter().map(|(l, p)| slot(index.number(*p), *l, share)).collect();
            areas.push(json!({"method": "super_rod", "time": null, "rate": 50.0, "slots": slots}));
        }
        if !areas.is_empty() {
            out.add("encounters", format!("encounters/{map}"), format!("Karte {map:03}"), json!({"map": format!("map/{map}"), "areas": areas}));
        }
    }
}

/// Level and Pokémon for the super rod by map
fn super_rod(rom: &Rom, index: &Index) -> HashMap<usize, Vec<(u8, u8)>> {
    let d = &rom.data;
    let good = |level: u8, pokemon: u8| (1..=100).contains(&level) && index.number(pokemon) > 0;
    // ld de, 3 / ld hl, table: maps with the address of a list, which starts
    // with its length
    for code in rom.find_all(&[0x11, 3, 0, 0x21, ANY, ANY]) {
        let Some(mut at) = rom.pointer(code + 4).map(|p| rom.at(code / BANK, p)) else { continue };
        let mut found = HashMap::new();
        while let Some(&map) = d.get(at).filter(|m| **m != 0xFF) {
            let list = rom.pointer(at + 1).map(|p| rom.at(code / BANK, p)).and_then(|l| {
                let list = d.get(l + 1..l + 1 + 2 * *d.get(l)? as usize)?;
                Some(list.chunks_exact(2).map(|e| (e[0], e[1])).collect::<Vec<_>>())
            });
            let Some(list) = list.filter(|l| (1..=6).contains(&l.len()) && l.iter().all(|e| good(e.0, e.1))) else { break };
            found.insert(map as usize, list);
            at += 3;
        }
        if found.len() > 15 && d.get(at) == Some(&0xFF) {
            return found;
        }
    }
    // Yellow: map, then four times Pokémon and level. The first town comes first.
    let read = |start: usize| {
        let mut found = HashMap::new();
        for e in d[start..].chunks_exact(9).take(60) {
            if e[0] == 0xFF {
                return Some(found).filter(|f| f.len() > 15);
            }
            let list: Vec<(u8, u8)> = e[1..].chunks_exact(2).map(|p| (p[1], p[0])).collect();
            if !list.iter().all(|e| good(e.0, e.1)) || found.insert(e[0] as usize, list).is_some() {
                return None;
            }
        }
        None
    };
    (BANK..d.len()).filter(|a| d[*a] == 0).find_map(read).unwrap_or_default()
}

/// Rate and lists for each of the three rods: share, Pokémon and level. Lists
/// that depend on the time have one for the day and one for the night.
type Rods = Vec<(&'static str, f64, [Vec<Value>; 2], bool)>;

/// Groups of fishing places; maps name theirs by number, from 1.
pub fn fishing_groups(rom: &Rom) -> Vec<Rods> {
    const GROUPS: usize = 13;
    let d = &rom.data;
    // Shares add up to 255. Pokémon 0 stands for an entry in the list of those
    // that depend on the time.
    let list = |at: usize| -> Option<&[u8]> {
        let count = (0..8).find(|k| d.get(at + 3 * k) == Some(&0xFF))? + 1;
        let l = d.get(at..at + 3 * count)?;
        let rising = l.chunks_exact(3).zip(l.chunks_exact(3).skip(1)).all(|(a, b)| a[0] < b[0]);
        (rising && l.chunks_exact(3).all(|e| e[1] <= 251 && e[2] <= 100)).then_some(l)
    };
    let places = |t: usize, i: usize, rod: usize| rom.pointer(t + 7 * i + 1 + 2 * rod).map(|p| rom.at(t / BANK, p));
    // The lists follow right behind the table.
    let table = (BANK..d.len() - 7 * GROUPS).find(|&t| {
        places(t, 0, 0) == Some(t + 7 * GROUPS) && (0..3 * GROUPS).all(|k| places(t, k / 3, k % 3).and_then(list).is_some())
    });
    let Some(t) = table else { return Vec::new() };
    let last = (0..3 * GROUPS).filter_map(|k| places(t, k / 3, k % 3)).max().unwrap_or(t);
    let times = last + list(last).map_or(0, <[u8]>::len);
    let rods = |i: usize| -> Rods {
        let rod = |(k, name): (usize, &'static str)| {
            let l = places(t, i, k).and_then(list).unwrap_or(&[]);
            let slots = |night: usize| {
                let mut before = 0.0;
                l.chunks_exact(3)
                    .map(|e| {
                        let share = (e[0] as f64 + 1.0) / 2.56;
                        let chance = ((share - before) * 10.0).round() / 10.0;
                        before = share;
                        let entry = times + 4 * e[2] as usize + 2 * night;
                        let (pokemon, level) = if e[1] == 0 { (d[entry], d[entry + 1]) } else { (e[1], e[2]) };
                        slot(pokemon as usize, level, chance)
                    })
                    .collect()
            };
            (name, percent(d[t + 7 * i]), [slots(0), slots(1)], l.chunks_exact(3).any(|e| e[1] == 0))
        };
        ["old_rod", "good_rod", "super_rod"].into_iter().enumerate().map(rod).collect()
    };
    (0..GROUPS).map(rods).collect()
}

/// Areas of encounters of a fishing group
pub fn fishing(group: &Rods) -> Vec<Value> {
    let mut out = Vec::new();
    for (method, rate, [day, night], timed) in group {
        if *timed {
            for (time, slots) in [("morning", day), ("day", day), ("night", night)] {
                out.push(json!({"method": method, "time": time, "rate": rate, "swarm": false, "slots": slots}));
            }
        } else {
            out.push(json!({"method": method, "time": null, "rate": rate, "swarm": false, "slots": day}));
        }
    }
    out
}

/// Pokémon in trees and rocks, by map
pub fn trees(rom: &Rom) -> Vec<(String, Vec<Value>)> {
    let d = &rom.data;
    // cp number of sets / jr nc / and a / jr z / ld e, a / ld d, 0 / ld hl, sets
    // / add hl, de (2 x) / ld a, (hl+)
    let code = rom.find(0..d.len(), &[0xFE, ANY, 0x30, ANY, 0xA7, 0x28, ANY, 0x5F, 0x16, 0, 0x21, ANY, ANY, 0x19, 0x19, 0x2A]);
    let Some((code, sets)) = code.and_then(|c| Some((c, rom.at(c / BANK, rom.pointer(c + 11)?)))) else { return Vec::new() };
    let count = d[code + 1];
    let slots = |at: usize| -> Option<(Vec<Value>, usize)> {
        let length = (0..12).find(|k| d.get(at + 3 * k) == Some(&0xFF))?;
        let l = d.get(at..at + 3 * length)?;
        let good = l.iter().step_by(3).map(|s| *s as u32).sum::<u32>() == 100;
        good.then(|| (l.chunks_exact(3).map(|e| slot(e[1] as usize, e[2], e[0] as f64)).collect(), at + 3 * length + 1))
    };
    // Two lists of maps end in front of the program: trees, then rocks.
    let back = |end: usize| {
        let start = (0..80).map(|k| end - 3 * k).take_while(|s| *s >= 3).find(|s| d[s - 1] == 0xFF || d[s - 1] >= 0xC0);
        start.map_or(&[][..], |s| &d[s..end])
    };
    let rocks = back(code - 1);
    let woods = back(code - 1 - rocks.len() - 1);
    let mut out: Vec<(String, Vec<Value>)> = Vec::new();
    for (maps, rock) in [(woods, false), (rocks, true)] {
        for e in maps.chunks_exact(3).filter(|e| e[2] > 0 && e[2] < count) {
            let Some((first, next)) = rom.follow(sets, e[2] as usize).and_then(slots) else { continue };
            let area = |method: &str, slots: Vec<Value>| json!({"method": method, "time": null, "rate": null, "swarm": false, "slots": slots});
            let areas = if rock {
                vec![area("rock_smash", first)]
            } else {
                [Some(area("headbutt", first)), slots(next).map(|s| area("headbutt_rare", s.0))].into_iter().flatten().collect()
            };
            out.push((format!("{}.{}", e[0], e[1]), areas));
        }
    }
    out
}

fn wild_second(rom: &Rom, out: &mut Dataset) {
    let d = &rom.data;
    // Second floor of the Sprout Tower: only Rattata in the morning
    let Some(mut at) = rom.find(0..d.len(), &[3, 2, 5, 5, 5, 3, 19, 4, 19]) else {
        out.notes.push("Die wilden Pokémon wurden nicht gefunden.".into());
        return;
    };
    const GRASS: [f64; 7] = [30.0, 30.0, 20.0, 10.0, 5.0, 4.0, 1.0];
    const WATER: [f64; 3] = [60.0, 30.0, 10.0];
    let mut areas: std::collections::BTreeMap<(u8, u8), Vec<Value>> = Default::default();
    // Johto and Kanto one after the other, then those of the mass outbreaks
    for (grass, swarm) in [(true, false), (false, false), (true, false), (false, false), (true, true), (false, true)] {
        while let Some(&[group, map]) = d.get(at..at + 2).and_then(|e| <&[u8; 2]>::try_from(e).ok()) {
            if group == 0xFF {
                break;
            }
            let list = areas.entry((group, map)).or_default();
            if grass {
                for (t, time) in ["morning", "day", "night"].iter().enumerate() {
                    let slots: Vec<Value> = d[at + 5 + 14 * t..].chunks_exact(2).take(7).zip(GRASS).map(|(e, c)| slot(e[1] as usize, e[0], c)).collect();
                    list.push(json!({"method": "grass", "time": time, "rate": percent(d[at + 2 + t]), "swarm": swarm, "slots": slots}));
                }
                at += 47;
            } else {
                let slots: Vec<Value> = d[at + 3..].chunks_exact(2).take(3).zip(WATER).map(|(e, c)| slot(e[1] as usize, e[0], c)).collect();
                list.push(json!({"method": "water", "time": null, "rate": percent(d[at + 2]), "swarm": swarm, "slots": slots}));
                at += 9;
            }
        }
        at += 1;
    }
    for ((group, map), list) in areas {
        out.add("encounters", format!("encounters/{group}.{map}"), format!("Karte {group}.{map}"), json!({"map": format!("map/{group}.{map}"), "areas": list}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rom(parts: &[(usize, &[u8])]) -> Rom {
        let mut d = vec![0; 4 * BANK];
        for (at, p) in parts {
            d[*at..at + p.len()].copy_from_slice(p);
        }
        Rom::new(d).unwrap()
    }

    #[test]
    fn fishing_depends_on_the_time() {
        // 13 groups that share their lists: one Pokémon, or one per time
        let lists = BANK + 7 * 13;
        let group = [128, 0x5B, 0x40, 0x5E, 0x40, 0x5B, 0x40];
        let r = rom(&[(BANK, &group.repeat(13)), (lists, &[0xFF, 129, 10, 127, 129, 20, 0xFF, 0, 1]), (lists + 9, &[1, 1, 2, 2, 222, 20, 120, 21])]);
        let groups = fishing_groups(&r);
        assert_eq!(groups.len(), 13);
        let areas = fishing(&groups[0]);
        let kinds: Vec<_> = areas.iter().map(|a| (a["method"].as_str().unwrap(), a["time"].as_str())).collect();
        assert_eq!(kinds, [("old_rod", None), ("good_rod", Some("morning")), ("good_rod", Some("day")), ("good_rod", Some("night")), ("super_rod", None)]);
        assert_eq!(areas[1]["slots"][1], json!({"pokemon": "pokemon/222", "min_level": 20, "max_level": 20, "chance": 50.0}));
        assert_eq!((&areas[3]["slots"][1]["pokemon"], &areas[3]["slots"][1]["min_level"]), (&json!("pokemon/120"), &json!(21)));
    }

    #[test]
    fn trees_and_rocks_have_lists() {
        // The program in front of the lists ends with "ret".
        let maps = [0xC9, 24, 1, 1, 24, 2, 0, 0xFF, 3, 78, 2, 0xFF];
        let code = [0xFE, 3, 0x30, 9, 0xA7, 0x28, 9, 0x5F, 0x16, 0, 0x21, 0, 0x50, 0x19, 0x19, 0x2A];
        let r = rom(&[
            (BANK + 0x100, &maps), (BANK + 0x100 + maps.len(), &code), (0x5000, &[0, 0, 0x10, 0x50, 0x20, 0x50]),
            (0x5010, &[60, 16, 5, 40, 17, 6, 0xFF, 100, 18, 7, 0xFF]), (0x5020, &[100, 213, 15, 0xFF]),
        ]);
        let found = trees(&r);
        let short: Vec<_> = found.iter().map(|(m, a)| (m.as_str(), a.iter().map(|a| a["method"].as_str().unwrap()).collect::<Vec<_>>())).collect();
        assert_eq!(short, [("24.1", vec!["headbutt", "headbutt_rare"]), ("3.78", vec!["rock_smash"])]);
        assert_eq!(found[1].1[0]["slots"][0]["pokemon"], "pokemon/213");
        assert!(trees(&rom(&[])).is_empty() && fishing_groups(&rom(&[])).is_empty());
    }
}
