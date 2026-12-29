//! Tables and places of Let's Go Pikachu and Let's Go Eevee. Places and
//! scripts are like those of Sword and Shield, tables are older.

use super::Pictures;
use super::galar::{self, Reader, add, hash, rows, short, small};
use super::kanto_places::{self, Models};
use super::kanto_scripts::{self, Source, Words};
use super::program;
use super::tables::{self, Index, ability_id, item_id, move_id, stats, type_id};
use super::texts::Texts;
use crate::bytes::Bytes;
use crate::cast::{readable, readable_lines};
use crate::gamedata::{Dataset, Record};
use crate::gfpak::files::Files;
use crate::gfpak::world::Area;
use crate::library::Asset;
use crate::switch::trpfs::{extend_hash, hash_path};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

const SCRIPTS: &str = "bin/archive/script_amx.gfpak";
const SCRIPT_FOLDER: &str = "bin/script/amx/";
const LEARNED: &str = "bin/archive/waza_oboe.gfpak";
/// Bytes of a Pokémon in the table of values
const VALUES: usize = 84;
/// By the lowest three bits. The eighth is for items that the game does not have.
const POCKETS: [&str; 7] = ["medicine", "machines", "candies", "power_up", "balls", "battle_items", "items"];
const CATEGORIES: [&str; 3] = ["status", "physical", "special"];
/// Bits of a move for what it does or allows
const FLAGS: [&str; 17] = [
    "contact", "charge", "recharge", "protect", "magic_coat", "snatch", "mirror_move", "punch", "sound", "gravity", "defrost", "distance", "heal", "ignores_substitute", "", "", "dance",
];

fn word(d: &[u8], at: usize) -> i64 {
    d.u16_at(at).unwrap_or(0).into()
}

/// What a medicine does to a Pokémon
fn effects(d: &[u8], v: &mut Value) {
    const CURES: [&str; 6] = ["sleep", "poison", "burn", "freeze", "paralysis", "confusion"];
    const STATS: [&str; 6] = ["hp", "attack", "defense", "speed", "special_attack", "special_defense"];
    if v["pocket"] == "medicine" && d[16] & 0x3F != 0 && d[17] == 0 && (d[16].is_power_of_two() || d[16] == 0x3F) {
        v["cures"] = (0..6).filter(|k| d[16] >> k & 1 != 0).map(|k| CURES[k]).collect();
    }
    match d[29] {
        0 => {}
        253 => v["restores_hp"] = json!("quarter"),
        254 => v["restores_hp"] = json!("half"),
        255 => v["restores_hp"] = json!("all"),
        n => v["restores_hp"] = json!(n),
    }
    if d[30] != 0 {
        v["restores_pp"] = if d[30] == 127 { json!("all") } else { json!(d[30]) };
    }
    let effort: Map<String, Value> = STATS.iter().zip(&d[23..29]).filter(|(_, e)| **e != 0).map(|(s, e)| ((*s).to_owned(), json!(*e as i8))).collect();
    if !effort.is_empty() {
        v["effort"] = effort.into();
    }
    if d[31..34].iter().any(|f| *f != 0) {
        v["friendship_change"] = d[31..34].iter().map(|f| json!(*f as i8)).collect();
    }
}

fn items(r: &Reader, texts: &Texts, pictures: &Pictures, machines: &BTreeMap<usize, (usize, i64)>, out: &mut Dataset) {
    let (names, described) = (texts.lines("common/itemname"), texts.lines("common/iteminfo"));
    let pockets = r.file("bin/pokelib/item/field_pocket.dat");
    for (i, name) in names.iter().enumerate().filter(|(i, n)| *i > 0 && readable(n)) {
        let data = r.file(&format!("bin/pokelib/item/item{i:03}.dat"));
        let pocket = pockets.get(i).and_then(|p| POCKETS.get(usize::from(p & 7)));
        let mut v = json!({"number": i, "price": null, "pocket": pocket, "description": described.get(i).filter(|d| readable_lines(d)), "in_game": pocket.is_some()});
        if let Some(d) = data.get(..36) {
            // Prices are in tens.
            v["price"] = json!(10 * u32::from(d.u16_at(0).unwrap_or(0)));
            (v["held_effect"], v["parameter"], v["fling_power"]) = (json!(d[2]), json!(d[3]), json!(d[6]));
            (v["use_in_field"], v["use_in_battle"]) = (json!(d[10] != 0), json!(d[11] != 0));
            effects(d, &mut v);
        }
        if let Some((_, (_, m))) = machines.iter().find(|m| m.1.0 == i) {
            v["teaches"] = move_id(*m);
        }
        if let Some(p) = pictures.items.get(&i) {
            v["picture"] = json!(p);
        }
        out.add("items", format!("item/{i}"), *name, v);
    }
}

fn moves(data: &[u8], texts: &Texts, out: &mut Dataset) {
    let (names, described) = (texts.lines("common/wazaname"), texts.lines("common/wazainfo"));
    for (i, name) in names.iter().enumerate().filter(|(i, n)| *i > 0 && readable(n)) {
        if i >= word(data, 2) as usize {
            break;
        }
        let Some(d) = data.u32_at(4 + 4 * i).ok().and_then(|at| data.get(at as usize..at as usize + 40)) else { continue };
        let accuracy = d[4];
        let flags = d.u32_at(36).unwrap_or(0);
        let mut v = json!({
            "number": i, "type": type_id(d[0]), "category": CATEGORIES.get(d[2] as usize), "power": d[3],
            "accuracy": if (1..=100).contains(&accuracy) { json!(accuracy) } else { Value::Null }, "pp": d[5], "priority": d[6] as i8,
            "target": tables::TARGETS.get(d[20] as usize), "effect": word(d, 16), "description": described.get(i),
            "flags": FLAGS.iter().enumerate().filter(|(k, n)| flags >> k & 1 != 0 && !n.is_empty()).map(|f| f.1).collect::<Vec<_>>(),
        });
        let changes: Vec<Value> = (0..3).filter(|k| d[21 + k] != 0).map(|k| {
            json!({"stat": galar::changed(d[21 + k] as usize), "stages": d[24 + k] as i8, "chance": if d[27 + k] == 0 { 100 } else { d[27 + k] }})
        }).collect();
        v["stat_changes"] = json!(changes);
        if d[7] > 0 {
            v["hits"] = json!([d[7] & 15, d[7] >> 4]);
        }
        let condition = word(d, 8) as u16;
        if condition != 0 {
            v["condition"] = tables::CONDITIONS.iter().find(|c| c.0 == condition).map_or(json!(condition), |c| json!(c.1));
            v["effect_chance"] = json!(d[10]);
        }
        for (k, name) in [(14, "critical_stage"), (15, "flinch_chance"), (18, "drain_percent"), (19, "heal_percent")] {
            if d[k] != 0 {
                v[name] = json!(d[k] as i8);
            }
        }
        out.add("moves", format!("move/{i}"), *name, v);
    }
}

fn pokemon(r: &Reader, texts: &Texts, icon: &dyn Fn(usize, usize) -> Option<String>, machines: &BTreeMap<usize, (usize, i64)>, out: &mut Dataset) {
    let values = r.file("bin/pokelib/personal/personal_total.bin");
    let names = texts.lines("common/monsname");
    let learned = r.files.pak(LEARNED).and_then(|p| p.get());
    // The Pokédex of the game says which Pokémon it has.
    let numbers = r.file("bin/app/zukan_data/bin/zukan_chihoua_no.bin");
    let number = |species: usize| numbers.u16_at(2 * species).ok().filter(|n| *n > 0);
    let hearts = r.file("bin/poketool/heart_get/heart_get.bin");
    let candies: HashMap<i32, i32> = rows(&hearts, 6).iter().map(|t| (t.i32(0, 0), t.i32(5, 0))).collect();
    let eggs = |row: usize| r.file(&format!("bin/pokelib/tamagowaza/tamagowaza_{row:04}.bin"));
    let one = |row: usize, species: usize, form: usize| -> Option<Value> {
        let d = values.get(row * VALUES..(row + 1) * VALUES)?;
        let [hp, attack, defense, speed, special_attack, special_defense] = std::array::from_fn(|i| i64::from(d[i]));
        let mut kinds = vec![type_id(d[6]), type_id(d[7])];
        kinds.dedup();
        let mut abilities = vec![ability_id(d[0x18].into()), ability_id(d[0x19].into())];
        abilities.dedup();
        // One file for each row, in their order
        let list = learned.filter(|g| row < g.entries.len()).and_then(|g| g.read(row).ok()).unwrap_or_default();
        let mut level_moves = Vec::new();
        for m in list.as_chunks::<4>().0 {
            let (number, level) = (word(m, 0), word(m, 2));
            if number == 0xFFFF {
                break;
            }
            level_moves.push(if level == 0 { json!({"level": null, "when": "evolution", "move": move_id(number)}) } else { json!({"level": level, "move": move_id(number)}) });
        }
        // TM01 is the first bit.
        let bit = |n: usize| d[0x28 + n / 8] >> (n % 8) & 1 != 0;
        let taught: Vec<Value> = machines.iter().filter(|(n, _)| (1..=100).contains(*n) && bit(**n - 1)).map(|(_, (i, m))| json!({"item": format!("item/{i}"), "move": move_id(*m)})).collect();
        let effort = word(d, 0xA);
        let evolutions: Vec<Value> = r.file(&format!("bin/pokelib/evolution/evo_{row:03}.bin")).as_chunks::<8>().0.iter().filter(|e| e[0] != 0).map(|e| {
            let mut v = tables::evolution(word(e, 0), word(e, 2), &r.index);
            let method = v["method"].as_str().unwrap_or_default();
            if e[7] > 0 && !method.contains("trade") && !method.contains("item") {
                v["level"] = json!(e[7]);
            }
            v["to"] = json!(format!("pokemon/{}", word(e, 4)));
            if e[6] as i8 > 0 {
                v["to_form"] = json!(e[6]);
            }
            v
        }).collect();
        // Forms during a battle: the number of the form, how, and the stone
        let megas: Vec<Value> = r.file(&format!("bin/pokelib/mega_evolution/mega_{row:03}.bin")).as_chunks::<8>().0.iter().filter_map(|m| match word(m, 2) {
            1 => Some(json!({"to_form": word(m, 0), "item": item_id(word(m, 4))})),
            2 => Some(json!({"to_form": word(m, 0), "knows_move": "move/620"})),
            _ => None,
        }).collect();
        // Forms have a file of their own, whose number is in the one of the usual form.
        let first = eggs(species).u16_at(0).unwrap_or(0) as usize;
        let file = match form {
            0 => Some(species),
            _ => Some(first + form - 1).filter(|_| first > species),
        };
        let bred = file.map(eggs).unwrap_or_default();
        let egg_moves: Vec<Value> = (0..bred.u16_at(2).unwrap_or(0) as usize).filter_map(|i| bred.u16_at(4 + 2 * i).ok()).map(|m| move_id(m.into())).collect();
        let held: Vec<Value> = [(0xC, 50), (0xE, 5), (0x10, 1)].iter().filter(|(at, _)| word(d, *at) > 0).map(|(at, chance)| json!({"item": item_id(word(d, *at)), "chance": chance})).collect();
        let female = match d[0x12] {
            255 => Value::Null,
            254 => json!(100),
            n => json!(((f64::from(n) + 1.0) * 1000.0 / 256.0).round() / 10.0),
        };
        let mut groups: Vec<&str> = [d[0x16], d[0x17]].iter().filter_map(|g| tables::EGG_GROUPS.get(*g as usize).copied()).filter(|g| !g.is_empty()).collect();
        groups.dedup();
        let mut v = json!({
            "stats": stats([hp, attack, defense, special_attack, special_defense, speed], true), "types": kinds, "abilities": abilities, "hidden_ability": ability_id(d[0x1A].into()),
            "catch_rate": d[8], "effort": stats(tables::EFFORT.map(|s| effort >> s & 3), false), "female_percent": female, "hatch_cycles": d[0x13], "friendship": d[0x14],
            "growth": tables::GROWTH.get(d[0x15] as usize), "egg_groups": groups, "base_experience": word(d, 0x22),
            "level_moves": level_moves, "machine_moves": taught, "egg_moves": egg_moves, "held_items": held, "evolutions": evolutions,
            "color": tables::COLORS.get(usize::from(d[0x21] & 0x3F)),
            "form_name": if form > 0 { json!(texts.name(&format!("ZKN_FORM_{species:03}_{form:03}"))) } else { Value::Null }, "icon": icon(species, form),
        });
        let written = texts.entries("common/zukan_comment_A").find(|(l, _)| l.ends_with(&format!("_{species:03}_{form:03}"))).map(|e| e.1).filter(|t| !t.trim().is_empty());
        v["dex"] = json!({"category": texts.name(&format!("ZKN_TYPE_{species:03}")), "height_m": word(d, 0x24) as f64 / 100.0, "weight_kg": word(d, 0x26) as f64 / 10.0});
        if let Some(t) = written {
            v["dex"]["text"] = json!(t);
        }
        if !megas.is_empty() {
            v["mega_evolutions"] = megas.into();
        }
        Some(v)
    };
    for (species, name) in names.iter().enumerate().filter(|(i, n)| *i > 0 && readable(n)) {
        let Some(mut base) = one(species, species, 0) else { continue };
        let d = &values[species * VALUES..];
        let (first, count) = (word(d, 0x1C) as usize, d.get(0x20).copied().unwrap_or(1) as usize);
        let mut others = Vec::new();
        for form in 1..if first == 0 { 1 } else { count.max(1) } {
            let Some(mut v) = one(first + form - 1, species, form) else { break };
            if let (Some(own), Some(usual)) = (v.as_object_mut(), base.as_object()) {
                own.retain(|k, v| usual.get(k) != Some(v));
            }
            v["form"] = json!(form);
            others.push(v);
        }
        (base["number"], base["form_count"], base["german"]) = (json!(species), json!(others.len() + 1), json!(name));
        base["in_game"] = json!(number(species).is_some());
        if let Some(n) = number(species) {
            base["dex_numbers"] = json!({"kanto": n});
        }
        if let Some(c) = candies.get(&(species as i32)) {
            base["candy"] = item_id((*c).into());
        }
        if !others.is_empty() {
            base["forms"] = others.into();
        }
        if let Some(b) = base.as_object_mut() {
            b.retain(|k, v| !(v.is_null() && ["form_name", "icon"].contains(&k.as_str())));
        }
        out.add("pokemon", format!("pokemon/{species}"), *name, base);
    }
}

fn trainers(r: &Reader, texts: &mut Texts, out: &mut Dataset) -> HashMap<u64, String> {
    /// Columns of the lines
    const LINES: [&str; 3] = ["before", "beaten", "after"];
    let mut by = HashMap::new();
    for (i, (h, inner)) in galar::hashed(&r.file("bin/trainer/trainer_id_hash_table.tbl")).iter().enumerate().skip(1) {
        let (data, team) = (r.file(&format!("bin/trainer/trainer_data/trainer_data_{i:03}.bin")), r.file(&format!("bin/trainer/trainer_poke/trainer_poke_{i:03}.bin")));
        let party: Vec<Value> = team.as_chunks::<40>().0.iter().filter(|p| word(*p, 0x18) != 0).map(|p| {
            let bits = p.u32_at(0x10).unwrap_or(0);
            let moves: Vec<Value> = [0x20, 0x22, 0x24, 0x26].iter().map(|a| word(p, *a)).filter(|m| *m > 0).map(move_id).collect();
            let mut v = json!({
                "pokemon": format!("pokemon/{}", word(p, 0x18)), "level": word(p, 0x16), "item": item_id(word(p, 0x1C)), "nature": format!("nature/{}", p[1]), "moves": moves,
                "iv": stats([0, 5, 10, 20, 25, 15].map(|s| i64::from(bits >> s & 31)), true),
            });
            // Points from candies
            let awakened = [8, 9, 10, 11, 12, 13].map(|k| i64::from(p[k]));
            if awakened.iter().any(|e| *e > 0) {
                v["awakening"] = stats(awakened, true);
            }
            if let Some(g) = [None, Some("male"), Some("female")].get(usize::from(p[0] & 15)).copied().flatten() {
                v["gender"] = json!(g);
            }
            if word(p, 0x1A) > 0 {
                v["form"] = json!(word(p, 0x1A));
            }
            if p[20] > 0 {
                (v["mega_evolves"], v["mega_form"]) = (json!(true), json!(p[20]));
            }
            v
        }).collect();
        let id = format!("trainer/{inner}");
        by.insert(*h, id.clone());
        let said = r.file(&format!("bin/trainer_msg/trmsg_{i:03}.bin"));
        let places: Vec<_> = LINES.iter().enumerate().filter_map(|(k, when)| Some((when, texts.by_hash(said.u64_at(8 * k).ok()?)?))).collect();
        let lines: Vec<Value> = places.into_iter().map(|(when, p)| json!({"when": when, "text": texts.used(p, &id, "trainer")})).filter(|l| !l["text"].is_null()).collect();
        let (names, classes) = (texts.lines("common/trname"), texts.lines("common/trtype"));
        let name = names.get(i).filter(|n| readable(n)).copied().unwrap_or(inner).to_owned();
        let class = classes.get(word(&data, 0) as usize).filter(|c| readable(c)).copied().unwrap_or_default();
        let items: Vec<Value> = [4, 6, 8, 10].iter().map(|a| word(&data, *a)).filter(|i| *i > 0).map(item_id).collect();
        let mut v = json!({
            "number": i, "inner_name": inner, "class": class, "battle": if data.get(2) == Some(&1) { "double" } else { "single" }, "items": items,
            "behavior": data.u32_at(12).unwrap_or(0), "money_rate": data.get(17), "lines": lines, "party": party,
        });
        if word(&data, 20) > 0 {
            (v["prize"], v["prize_quantity"]) = (item_id(word(&data, 20)), json!(data.get(22)));
        }
        out.add("trainers", id, name, v);
    }
    by
}

/// Ways to meet wild Pokémon: first column of the settings, column of the list
const WAYS: [(&str, usize, usize); 3] = [("overworld", 3, 10), ("water", 11, 18), ("sky", 34, 41)];
/// Letters of the files, and editions
const EDITIONS: [(&str, &str); 2] = [("p", "pikachu"), ("e", "eevee")];
/// Pokémon and form -> shares for each edition
type Shares = BTreeMap<(i64, i64), [i64; 2]>;
/// Zone and way -> levels and shares
type Wild = BTreeMap<(String, usize), BTreeMap<(i64, i64), Shares>>;
/// Zone -> Pokémon that seldom shows up there
pub(super) type Rare = BTreeMap<String, i64>;

fn wild(r: &Reader) -> Wild {
    let mut found = Wild::new();
    for (e, (letter, _)) in EDITIONS.iter().enumerate() {
        for t in rows(&r.file(&format!("bin/field/param/encount/encount_data_{letter}.bin")), 0) {
            let Some(zone) = r.name(hash(&t, 0)).map(str::to_owned) else { continue };
            for (w, (_, first, list)) in WAYS.iter().enumerate() {
                for s in t.vec(*list).tables().filter(|s| short(s, 1) > 0 && small(s, 0) > 0) {
                    let levels = (small(&t, first + 4), small(&t, first + 5));
                    found.entry((zone.clone(), w)).or_default().entry(levels).or_default().entry((short(&s, 1), short(&s, 2))).or_default()[e] += small(&s, 0);
                }
            }
        }
    }
    found
}

/// Wild Pokémon of the zones in both editions
fn encounters(found: Wild, rare: &Rare, out: &mut Dataset) {
    let mut zones: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for ((zone, w), list) in found {
        let mut slots = Vec::new();
        for ((low, high), shares) in list {
            for ((species, form), chances) in shares {
                let whole = chances[0] == chances[1];
                for (chance, (_, edition)) in chances.iter().zip(&EDITIONS).filter(|c| *c.0 > 0).take(if whole { 1 } else { 2 }) {
                    let mut v = json!({"pokemon": format!("pokemon/{species}"), "min_level": low, "max_level": high, "chance": chance});
                    if form > 0 {
                        v["form"] = json!(form);
                    }
                    if !whole {
                        v["edition"] = json!(edition);
                    }
                    slots.push(v);
                }
            }
        }
        zones.entry(zone).or_default().push(json!({"method": WAYS[w].0, "rate": null, "time": null, "slots": slots}));
    }
    // Its chance is not in the tables.
    for (zone, species) in rare {
        let slot = json!({"pokemon": format!("pokemon/{species}"), "min_level": null, "max_level": null, "chance": null});
        zones.entry(zone.clone()).or_default().push(json!({"method": "rare_spawn", "rate": null, "time": null, "slots": [slot]}));
    }
    for (zone, areas) in zones {
        let map = format!("map/{zone}");
        let name = out.get(&map).map_or(zone.clone(), |m| m.name.clone());
        let map = if out.get(&map).is_some() { json!(map) } else { Value::Null };
        out.add("encounters", format!("encounters/{zone}"), name, json!({"map": map, "areas": areas}));
    }
}

/// Values that are fixed: all six, or how many are perfect for sure
fn fixed(v: &mut Value, values: [i64; 6]) {
    if values.iter().all(|i| (0..32).contains(i)) {
        v["iv"] = stats(values, true);
    } else if (-4..-1).contains(&values[0]) {
        v["perfect_ivs"] = json!(-values[0] - 1);
    } else if values.iter().any(|i| (0..32).contains(i)) {
        v["iv"] = tables::STATS.iter().zip(values).filter(|(_, i)| (0..32).contains(i)).map(|(n, i)| ((*n).to_owned(), json!(i))).collect::<Map<_, _>>().into();
    }
}

/// Pokémon that are given, traded or fought at a fixed place. Returns their
/// ids by the checksums that the scripts use.
fn gifts(r: &Reader, texts: &mut Texts, out: &mut Dataset) -> HashMap<u64, String> {
    let mut ids = HashMap::new();
    let key = |d: &[u8]| d.u64_at(0).unwrap_or(0);
    let form = |v: &mut Value, n: i64| if n > 0 { v["form"] = json!(n) };
    let bytes = |d: &[u8], at: usize| -> [i64; 6] { std::array::from_fn(|k| i64::from(d[at + k] as i8)) };
    for (i, d) in r.file("bin/script_event_data/add_poke.bin").as_chunks::<32>().0.iter().enumerate() {
        let mut v = json!({"kind": "gift", "pokemon": format!("pokemon/{}", word(d, 8)), "level": d[11]});
        form(&mut v, d[10].into());
        fixed(&mut v, bytes(d, 18));
        ids.insert(key(d), format!("gift/{i}"));
        add(out, format!("gift/{i}"), v);
    }
    for (i, d) in r.file("bin/script_event_data/field_trade_data.bin").as_chunks::<88>().0.iter().enumerate() {
        let id = format!("gift/trade.{i}");
        let mut v = json!({"kind": "trade", "pokemon": format!("pokemon/{}", word(d, 8)), "level": d[12], "wants": format!("pokemon/{}", word(d, 66)), "trainer_id": d.u32_at(44).unwrap_or(0)});
        form(&mut v, d[10].into());
        fixed(&mut v, std::array::from_fn(|k| i64::from(word(d, 14 + 2 * k) as u16 as i16)));
        if let Some(p) = d.u64_at(48).ok().and_then(|h| texts.by_hash(h)) {
            v["original_trainer"] = json!(texts.get(p));
            texts.used(p, &id, "trainer");
        }
        if word(d, 68) > 0 {
            v["wants_form"] = json!(word(d, 68));
        }
        ids.insert(key(d), id.clone());
        add(out, id, v);
    }
    for (i, d) in r.file("bin/script_event_data/event_encount.bin").as_chunks::<64>().0.iter().enumerate() {
        let moves: Vec<Value> = [32, 34, 36, 38].iter().map(|a| word(d, *a)).filter(|m| *m > 0).map(move_id).collect();
        let mut v = json!({"kind": "battle", "pokemon": format!("pokemon/{}", word(d, 8)), "level": d[11], "moves": moves});
        form(&mut v, d[10].into());
        fixed(&mut v, bytes(d, 44));
        // Values that are higher from the start
        let raised: Vec<&str> = ["attack", "defense", "special_attack", "special_defense", "speed"].iter().zip(&d[56..61]).filter(|s| *s.1 > 0).map(|s| *s.0).collect();
        if !raised.is_empty() {
            v["raised_stats"] = json!(raised);
        }
        ids.insert(key(d), format!("gift/battle.{i}"));
        add(out, format!("gift/battle.{i}"), v);
    }
    ids
}

/// What the lady of the day care gives, by the experience a Pokémon has gained
fn rewards(r: &Reader, out: &mut Dataset) {
    let d = r.file("bin/script_event_data/sodateya_item_data.bin");
    let numbers: Vec<u32> = d.as_chunks::<4>().0.iter().map(|n| u32::from_le_bytes(*n)).collect();
    let (heads, mut rest) = numbers.split_at(numbers.len().min(10));
    for [experience, count] in heads.as_chunks::<2>().0 {
        let Some((own, next)) = rest.split_at_checked(3 * *count as usize) else { break };
        rest = next;
        let items: Vec<Value> = own.as_chunks::<3>().0.iter().map(|[item, quantity, weight]| json!({"item": item_id((*item).into()), "quantity": quantity, "weight": weight})).collect();
        out.add("rewards", format!("reward/day_care.{experience}"), format!("Pension · {experience}"), json!({"kind": "day_care", "experience": experience, "items": items}));
    }
}

/// Shops do not have a name in the game.
fn shops(r: &Reader, texts: &Texts, out: &mut Dataset) -> HashMap<u64, String> {
    let data = r.file("bin/app/shop/shop_data.bin");
    galar::shops(&data, r, texts, out);
    (0..2).flat_map(|c| rows(&data, c)).map(|t| hash(&t, 0)).map(|h| (h, format!("shop/{h:016x}"))).collect()
}

/// Names for the scripts of objects. The game only has their checksums, but
/// they follow the labels of the texts, the names of the files and the zones.
fn case_names(wanted: &HashSet<u64>, labels: &HashMap<u64, String>, files: &HashSet<&str>) -> HashMap<u64, String> {
    const ENDS: [&str; 7] = ["", "_TALK", "_BG_TALK", "_POS", "_BG", "_STOP_TALK", "_POS_TALK"];
    let start = hash_path("SCRID_");
    let mut out = HashMap::new();
    let mut check = |word: &str| {
        let h = extend_hash(start, word);
        for e in ENDS {
            let h = extend_hash(h, e);
            if wanted.contains(&h) {
                out.entry(h).or_insert_with(|| format!("SCRID_{word}{e}"));
            }
        }
    };
    let mut sorted: Vec<String> = labels.values().map(|l| l.to_uppercase()).collect();
    sorted.sort();
    for l in &sorted {
        // "msg_road001_childm_01", also without the last parts
        let mut word = l.strip_prefix("MSG_").unwrap_or(l);
        loop {
            check(word);
            (1..6).for_each(|n| check(&format!("{word}_{n:02}")));
            let Some((rest, _)) = word.rsplit_once('_') else { break };
            word = rest;
        }
    }
    let mut files: Vec<String> = files.iter().map(|f| f.to_uppercase()).collect();
    files.sort();
    for f in &files {
        check(f);
        (0..60).for_each(|n| check(&format!("{f}_{n:02}")));
    }
    out
}

/// Files with scripts. Most of them have a name in a list of the game, others
/// are called like a zone.
fn sources(files: &Files, said: &HashMap<String, String>, listed: &HashSet<&str>, zones: &[String]) -> (Vec<Source>, usize) {
    let all = listed.iter().map(|s| (*s).to_owned()).chain(zones.iter().flat_map(|z| [z.clone(), format!("init_{z}")])).chain((0..10_000).map(|n| format!("main_event_{n:04}")));
    let paths: HashMap<u64, String> = all.map(|s| (hash_path(&format!("{SCRIPT_FOLDER}{s}.amx")), s)).collect();
    let mut out = Vec::new();
    let mut nameless = 0;
    if let Some(g) = files.pak(SCRIPTS).and_then(|p| p.get()) {
        for (i, e) in g.entries.iter().enumerate() {
            let name = paths.get(&e.path).cloned().unwrap_or_else(|| {
                nameless += 1;
                format!("{:016x}", e.path)
            });
            // What sets up a zone has no texts of its own.
            let texts = said.get(&name).or_else(|| said.get(name.trim_start_matches("init_"))).cloned();
            out.extend(g.read(i).ok().map(|data| Source { data, texts: Some(texts.unwrap_or_else(|| format!("script/{name}"))), name }));
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    (out, nameless)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn read(files: &Files, game: &Path, assets: &[Asset], areas: &[Area], pictures: &Pictures, icon: &dyn Fn(usize, usize) -> Option<String>, music: &dyn Fn(u32) -> Option<String>, texts: &mut Texts, out: &mut Dataset) {
    let get = |p: &str| files.read(p).unwrap_or_default();
    let mut names: HashMap<u64, String> = HashMap::new();
    let mut words = Words::default();
    for p in files.loose().filter(|p| p.ends_with(".tbl") && (p.starts_with("bin/flagwork/") || p.starts_with("bin/field/param/"))) {
        let list = galar::hashed(&get(p)).into_iter().filter(|(_, n)| !n.is_empty());
        let kind = if p.contains("flags") || p.contains("VanishFlag") { Some(&mut words.flags) } else if p.contains("works") { Some(&mut words.variables) } else { None };
        match kind {
            Some(k) => list.for_each(|(h, n)| {
                k.insert(n.clone());
                names.insert(h, n);
            }),
            None => names.extend(list),
        }
    }
    let mut index = Index::default();
    index.stones = (1..3000).map(|i| (i, i)).collect();
    let r = Reader { files, names, items: galar::item_numbers(&get("bin/pokelib/item/item_hash_to_index.dat")), index };
    let machines = galar::machines(texts);
    let code = program::code_of(game);
    items(&r, texts, pictures, &machines, out);
    tables::types(texts, program::type_chart(&code).as_ref(), out);
    moves(&get("bin/pokelib/waza/waza_data.bin"), texts, out);
    tables::abilities(texts, out);
    tables::natures(texts, out);
    pokemon(&r, texts, icon, &machines, out);
    let by = trainers(&r, texts, out);
    let gifts = gifts(&r, texts, out);
    let shops = shops(&r, texts, out);
    rewards(&r, out);

    // Scripts of objects by their checksums, and the files they are in
    let record = get("bin/script/param/script_id/script_id_record.bin");
    let (known, said) = galar::script_files(&record);
    let listed: HashSet<&str> = known.values().map(String::as_str).collect();
    let labels = texts.labels();
    let called = case_names(&known.keys().copied().collect(), &labels, &listed);
    words.cases = known.iter().map(|(h, file)| (*h, (called.get(h).cloned().unwrap_or_else(|| format!("{h:#018x}")), file.clone()))).collect();
    words.program = kanto_scripts::program_words(&code);
    words.names.extend(by.iter().map(|(h, t)| (*h, t.trim_start_matches("trainer/").to_owned())));
    words.names.extend(labels);
    words.names.extend(r.names.iter().map(|(h, s)| (*h, s.clone())));
    words.names.extend(gifts);
    words.names.extend(shops);

    let zones = kanto_places::zones(&r);
    let (sources, nameless) = sources(files, &said, &listed, &zones);
    if nameless > 0 {
        out.notes.push(format!("{nameless} Dateien mit Skripten haben im Spiel nur eine Prüfsumme und keinen Namen."));
    }
    let scripts = kanto_scripts::Reader::new(sources, &words);
    let found = wild(&r);
    let with_wild: HashSet<String> = found.keys().map(|k| k.0.clone()).collect();
    let models = Models::read(&r, assets);
    let (users, rare) = kanto_places::read(&r, &scripts, &by, areas, &with_wild, &models, music, texts, out);
    encounters(found, &rare, out);
    scripts.finish(&users, texts, out);
    partner_moves(out);
}

/// Attacks that only the partner learns. The teacher has a table for each
/// edition, whose rows have a label, the attack and from when on it is taught.
fn partner_moves(out: &mut Dataset) {
    /// What a script gets if it asks for the edition
    const PIKACHU: &str = "== 42)";
    let teaches = |r: &Record| r.id.starts_with("script/waza_oshie.") && r.value["tables"].as_array().is_some_and(|t| t.len() == 2);
    let Some(script) = out.table("scripts").iter().find(|r| teaches(r)) else { return };
    let commands = script.value["commands"].as_array().cloned().unwrap_or_default();
    if !commands.iter().any(|c| c["condition"].as_str().is_some_and(|c| c.contains(PIKACHU))) {
        return;
    }
    // The first value that is returned is the one for this edition.
    let of: Vec<Vec<Value>> = commands.iter().filter(|c| c["command"] == "return").filter_map(|c| {
        let text = c["values"][0]["expression"].as_str()?;
        let table = script.value["tables"].as_array()?.iter().find(|t| text.contains(&format!("&{}[", t["address"])))?;
        Some(table["rows"].as_array()?.iter().filter_map(|r| r[1].as_i64()).map(move_id).filter(|m| m.as_str().is_some_and(|m| out.get(m).is_some())).collect())
    }).collect();
    let partners: Vec<(Value, Value)> = ["gift/0", "gift/1"].iter().filter_map(|g| out.get(g)).map(|g| (g.value["pokemon"].clone(), g.value["form"].clone())).collect();
    for ((pokemon, form), moves) in partners.into_iter().zip(of) {
        let Some(r) = pokemon.as_str().and_then(|p| out.get_mut(p)) else { continue };
        if let Some(f) = r.value["forms"].as_array_mut().into_iter().flatten().find(|f| f["form"] == form) {
            (f["tutor_moves"], f["partner"]) = (moves.into(), json!(true));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::switch::data::texts::Loose;
    use std::sync::Arc;

    #[test]
    fn damaged_moves_do_not_panic() {
        let texts = Texts::read(Arc::new(Loose(std::path::PathBuf::from("no such folder"))));
        for d in [&b""[..], &[0; 3], &[0x57, 0x44, 255, 255, 255, 255, 255, 255, 1, 0, 0, 0]] {
            moves(d, &texts, &mut Dataset::default());
        }
        assert_eq!((word(&[1], 0), word(&[1, 2], 0)), (0, 0x201));
    }
}
