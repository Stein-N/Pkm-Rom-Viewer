//! Tables and places of Let's Go Pikachu and Let's Go Eevee. Places and
//! scripts are like those of Sword and Shield, tables are older.

use super::Pictures;
use super::galar::{self, Reader, add, hash, numbers, rows, short, small, unwrapped, zone_record};
use super::pawn_scripts::{self, Source};
use super::program;
use super::tables::{self, Index, ability_id, item_id, move_id, stats, type_id};
use super::texts::Texts;
use crate::bytes::Bytes;
use crate::cast::readable;
use crate::gamedata::{Dataset, Users};
use crate::gfpak::files::Files;
use crate::gfpak::world::{Area, shapes};
use crate::switch::flat;
use crate::switch::trpfs::hash_path;
use glam::Vec3;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

const PLACES: &str = "bin/archive/field/placement.gfpak";
const SCRIPTS: &str = "bin/archive/script_amx.gfpak";
const LEARNED: &str = "bin/archive/waza_oboe.gfpak";
/// Bytes of a Pokémon in the table of values
const VALUES: usize = 84;
/// The last one is for items that the game does not have.
const POCKETS: [&str; 7] = ["medicine", "machines", "candies", "power_up", "balls", "battle_items", "items"];
const CATEGORIES: [&str; 3] = ["status", "physical", "special"];
/// Bits of a move for what it does or allows
const FLAGS: [&str; 17] = [
    "contact", "charge", "recharge", "protect", "magic_coat", "snatch", "mirror_move", "punch", "sound", "gravity", "defrost", "distance", "heal", "ignores_substitute", "", "", "dance",
];

fn word(d: &[u8], at: usize) -> i64 {
    d.u16_at(at).unwrap_or(0).into()
}

fn items(r: &Reader, texts: &Texts, pictures: &Pictures, machines: &BTreeMap<usize, (usize, i64)>, out: &mut Dataset) {
    let (names, described) = (texts.lines("common/itemname"), texts.lines("common/iteminfo"));
    let pockets = r.file("bin/pokelib/item/field_pocket.dat");
    for (i, name) in names.iter().enumerate().filter(|(i, n)| *i > 0 && readable(n)) {
        let data = r.file(&format!("bin/pokelib/item/item{i:03}.dat"));
        // Prices are in tens.
        let price = data.u16_at(0).ok().map(|p| 10 * u32::from(p));
        let mut v = json!({"number": i, "price": price, "description": described.get(i).filter(|d| readable(d)), "in_game": price.is_some()});
        if data.len() >= 7 {
            (v["held_effect"], v["parameter"], v["fling_power"]) = (json!(data[2]), json!(data[3]), json!(data[6]));
        }
        v["pocket"] = json!(pockets.get(i).and_then(|p| POCKETS.get(usize::from(p & 15))));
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
    let one = |row: usize, species: usize, form: usize| -> Option<Value> {
        let d = values.get(row * VALUES..(row + 1) * VALUES)?;
        // The game only has a name for some Pokémon. Zeros are no values.
        if d[..6] == [0; 6] {
            return Some(json!({"in_game": false}));
        }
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
        let mut evolutions: Vec<Value> = r.file(&format!("bin/pokelib/evolution/evo_{row:03}.bin")).as_chunks::<8>().0.iter().filter(|e| e[0] != 0).map(|e| {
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
        for m in r.file(&format!("bin/pokelib/mega_evolution/mega_{row:03}.bin")).as_chunks::<8>().0.iter().filter(|m| word(*m, 2) != 0) {
            let mut v = json!({"method": "mega", "to": format!("pokemon/{species}"), "to_form": word(m, 0)});
            if word(m, 4) > 0 {
                v["item"] = item_id(word(m, 4));
            }
            evolutions.push(v);
        }
        let female = match d[0x12] {
            255 => Value::Null,
            254 => json!(100),
            n => json!((f64::from(n) * 100.0 / 254.0 * 2.0).round() / 2.0),
        };
        let mut groups: Vec<&str> = [d[0x16], d[0x17]].iter().filter_map(|g| tables::EGG_GROUPS.get(*g as usize).copied()).filter(|g| !g.is_empty()).collect();
        groups.dedup();
        let mut v = json!({
            "stats": stats([hp, attack, defense, special_attack, special_defense, speed], true), "types": kinds, "abilities": abilities, "hidden_ability": ability_id(d[0x1A].into()),
            "catch_rate": d[8], "effort": stats(tables::EFFORT.map(|s| effort >> s & 3), false), "female_percent": female, "hatch_cycles": d[0x13], "friendship": d[0x14],
            "growth": tables::GROWTH.get(d[0x15] as usize), "egg_groups": groups, "base_experience": word(d, 0x22),
            "level_moves": level_moves, "machine_moves": taught, "evolutions": evolutions,
            "form_name": if form > 0 { json!(texts.name(&format!("ZKN_FORM_{species:03}_{form:03}"))) } else { Value::Null }, "icon": icon(species, form),
        });
        let written = texts.entries("common/zukan_comment_A").find(|(l, _)| l.ends_with(&format!("_{species:03}_{form:03}"))).map(|e| e.1).filter(|t| !t.trim().is_empty());
        v["dex"] = json!({"category": texts.name(&format!("ZKN_TYPE_{species:03}")), "height_m": word(d, 0x24) as f64 / 100.0, "weight_kg": word(d, 0x26) as f64 / 10.0});
        if let Some(t) = written {
            v["dex"]["text"] = json!(t);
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
        if !others.is_empty() {
            base["forms"] = others.into();
        }
        if let Some(b) = base.as_object_mut() {
            b.retain(|k, v| !(v.is_null() && ["form_name", "icon"].contains(&k.as_str())));
        }
        out.add("pokemon", format!("pokemon/{species}"), *name, base);
    }
}

fn trainers(r: &Reader, texts: &Texts, out: &mut Dataset) -> HashMap<u64, String> {
    let (names, classes) = (texts.lines("common/trname"), texts.lines("common/trtype"));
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
            v
        }).collect();
        let id = format!("trainer/{inner}");
        by.insert(*h, id.clone());
        let name = names.get(i).filter(|n| readable(n)).copied().unwrap_or(inner);
        let class = classes.get(word(&data, 0) as usize).filter(|c| readable(c)).copied().unwrap_or_default();
        out.add("trainers", id, name, json!({"number": i, "inner_name": inner, "class": class, "battle": if data.get(2) == Some(&1) { "double" } else { "single" }, "party": party}));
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
fn encounters(found: Wild, out: &mut Dataset) {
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
    for (zone, areas) in zones {
        let map = format!("map/{zone}");
        let name = out.get(&map).map_or(zone.clone(), |m| m.name.clone());
        let map = if out.get(&map).is_some() { json!(map) } else { Value::Null };
        out.add("encounters", format!("encounters/{zone}"), name, json!({"map": map, "areas": areas}));
    }
}

/// Pokémon that are given, traded or fought at a fixed place
fn gifts(r: &Reader, out: &mut Dataset) {
    let form = |v: &mut Value, n: i64| if n > 0 { v["form"] = json!(n) };
    for (i, d) in r.file("bin/script_event_data/add_poke.bin").as_chunks::<32>().0.iter().enumerate() {
        let mut v = json!({"kind": "gift", "pokemon": format!("pokemon/{}", word(d, 8)), "level": d[11]});
        form(&mut v, d[10].into());
        add(out, format!("gift/{i}"), v);
    }
    for (i, d) in r.file("bin/script_event_data/field_trade_data.bin").as_chunks::<88>().0.iter().enumerate() {
        let mut v = json!({"kind": "trade", "pokemon": format!("pokemon/{}", word(d, 8)), "level": d[12], "wants": format!("pokemon/{}", word(d, 66)), "trainer_id": d.u32_at(44).unwrap_or(0)});
        form(&mut v, d[10].into());
        if word(d, 68) > 0 {
            v["wants_form"] = json!(word(d, 68));
        }
        add(out, format!("gift/trade.{i}"), v);
    }
    for (i, d) in r.file("bin/script_event_data/event_encount.bin").as_chunks::<64>().0.iter().enumerate() {
        let moves: Vec<Value> = [32, 34, 36, 38].iter().map(|a| word(d, *a)).filter(|m| *m > 0).map(move_id).collect();
        let mut v = json!({"kind": "battle", "pokemon": format!("pokemon/{}", word(d, 8)), "level": d[11], "moves": moves});
        form(&mut v, d[10].into());
        add(out, format!("gift/battle.{i}"), v);
    }
}

/// Zones with everything in them
fn places(r: &Reader, scripts: &HashMap<u64, String>, trainers: &HashMap<u64, String>, areas: &[Area], wild: &Wild, texts: &Texts, out: &mut Dataset) -> HashMap<String, Users> {
    // List of the zone, whether its objects are deep, where they go and as what
    const LISTS: [(usize, bool, &str, &str); 11] = [
        (1, false, "people", ""), (4, false, "warps", "door"), (5, false, "pokemon", ""), (13, false, "items", ""), (14, false, "triggers", "script"),
        (15, true, "people", ""), (17, false, "signs", ""), (23, false, "fly_points", ""), (25, false, "warps", "passage"), (11, false, "triggers", "partner"),
        (18, false, "triggers", "unknown"),
    ];
    let mut users: HashMap<String, Users> = HashMap::new();
    let mut maps: BTreeMap<String, (String, Value)> = BTreeMap::new();
    let labels = texts.labels();
    let Some(pak) = r.files.pak(PLACES).and_then(|p| p.get()) else { return users };
    for d in (0..pak.entries.len()).filter_map(|i| pak.read(i).ok()) {
        let Ok(root) = flat::root(&d) else { continue };
        let Some(area) = r.name(hash(&root, 1)).map(str::to_owned) else { continue };
        let own = areas.iter().find(|a| a.name == area);
        let count = root.vec(0).len;
        if count > 1 && own.is_some() {
            maps.insert(area.clone(), (String::new(), json!({"unit": "meters", "inner_name": area, "environment": "world", "world_view": format!("area/{area}")})));
        }
        for zone in root.vec(0).tables() {
            let Some(head) = zone.table(0) else { continue };
            let Some(name) = r.name(hash(&head, 1)).filter(|n| !n.is_empty()).map(str::to_owned) else { continue };
            // An area with one zone may be called like it.
            let id = format!("map/{name}");
            let mut v = zone_record(&name, &area, own.is_some_and(|a| !a.is_room()));
            let label = labels.get(&hash(&head, 9)).and_then(|l| texts.place_in("place_name", l)).map(|p| texts.get(p).to_owned()).filter(|n| readable(n));
            if let Some(parent) = r.name(hash(&head, 13)).filter(|p| *p != name) {
                v["belongs_to"] = json!(format!("map/{parent}"));
            }
            if own.is_some() {
                v["world_view"] = json!(format!("area/{area}"));
                if count > 1 && name != area {
                    v["part_of"] = json!(format!("map/{area}"));
                }
            }
            for (column, is_deep, list, kind) in LISTS {
                for t in zone.vec(column).tables() {
                    let Some((o, at)) = unwrapped(t, is_deep) else { continue };
                    // Flowers are in this list as well. Only some shapes are for wild Pokémon.
                    let shape = o.str(1).filter(|p| column == 5 && p.contains("enc"));
                    if column == 5 && shape.is_none() {
                        continue;
                    }
                    let Some(mut s) = r.spot(&at) else { continue };
                    // Items that lie hidden are told by their names.
                    let list = if column == 13 && s.name.contains("Hide") { "hidden_items" } else { list };
                    let n = v[list].as_array().map_or(0, Vec::len);
                    let mut set = |k: &str, x: Value| {
                        if !x.is_null() {
                            s.values.insert(k.into(), x);
                        }
                    };
                    set("number", json!(n));
                    if !kind.is_empty() {
                        set("kind", json!(kind));
                    }
                    match column {
                        4 | 25 => {
                            let (zone, first) = if column == 4 { (hash(&o, 1), 2) } else { (hash(&o, 2), 3) };
                            set("to_map", json!(r.name(zone).map(|z| format!("map/{z}"))));
                            let round = |v: f32| f64::from(v.round()) / 100.0;
                            set("to_position", json!([0, 1, 2].map(|k| round(o.f32(first + k, 0.0)))));
                        }
                        5 => {
                            set("table", json!(wild.keys().any(|k| k.0 == name).then(|| format!("encounters/{name}"))));
                            set("kind", json!(if shape.is_some_and(|p| p.contains("sky")) { "sky" } else { "grass" }));
                            let points = shape.map(|p| shapes(&r.file(p))).unwrap_or_default();
                            let place = Vec3::new(at.f32(0, 0.0), at.f32(1, 0.0), at.f32(2, 0.0)) / 100.0;
                            let ends = points.iter().flat_map(|s| s.triangles.iter().flatten()).map(|p| (*p + place, *p + place)).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
                            if let Some((lo, hi)) = ends {
                                set("bounds", json!({"min": lo.to_array(), "max": hi.to_array()}));
                            }
                        }
                        13 => {
                            let (h, amounts, chances) = (o.vec(6), numbers(&o, 7), numbers(&o, 10));
                            let list: Vec<Value> = (0..h.len).filter_map(|i| {
                                let item = r.item(h.u64(i));
                                out.get(item.as_str()?)?;
                                let mut e = json!({"item": item, "quantity": amounts.get(i).copied().unwrap_or(1).max(1)});
                                if let Some(c) = chances.get(i).filter(|c| **c > 0) {
                                    e["weight"] = json!(c);
                                }
                                Some(e)
                            }).collect();
                            if let Some(f) = list.first() {
                                set("item", f["item"].clone());
                                set("quantity", f["quantity"].clone());
                            }
                            if list.len() > 1 {
                                set("choices", json!(list));
                            }
                        }
                        14 => {
                            set("variable", json!(r.name(hash(&o, 4))));
                            set("value", json!(short(&o, 5)));
                        }
                        15 => set("trainer", json!(trainers.get(&hash(&o, 2)))),
                        _ => {}
                    }
                    let who = format!("{}/{n}", if list == "people" { "person" } else { "trigger" });
                    if let Some(f) = scripts.get(&s.script).cloned() {
                        s.values.insert("script".into(), json!(format!("script/{f}")));
                        let l = users.entry(f).or_default();
                        if !l.contains(&(id.clone(), who.clone())) {
                            l.push((id.clone(), who));
                        }
                    }
                    if let Some(l) = v[list].as_array_mut() {
                        l.push(Value::Object(s.values));
                    }
                }
            }
            maps.insert(name.clone(), (label.unwrap_or_else(|| name.clone()), v));
        }
    }
    galar::finish(r.files, maps, areas, out);
    users
}

pub(super) fn read(files: &Files, game: &Path, areas: &[Area], pictures: &Pictures, icon: &dyn Fn(usize, usize) -> Option<String>, texts: &mut Texts, out: &mut Dataset) {
    let get = |p: &str| files.read(p).unwrap_or_default();
    let mut names: HashMap<u64, String> = HashMap::new();
    let tables = files.loose().filter(|p| p.ends_with(".tbl") && (p.starts_with("bin/flagwork/") || p.starts_with("bin/field/param/")));
    tables.for_each(|p| names.extend(galar::hashed(&get(p))));
    names.retain(|_, n| !n.is_empty());
    let mut index = Index::default();
    index.stones = (1..3000).map(|i| (i, i)).collect();
    let r = Reader { files, names, items: galar::item_numbers(&get("bin/pokelib/item/item_hash_to_index.dat")), index };
    let machines = galar::machines(texts);
    items(&r, texts, pictures, &machines, out);
    tables::types(texts, program::chart_of(game).as_ref(), out);
    moves(&get("bin/pokelib/waza/waza_data.bin"), texts, out);
    tables::abilities(texts, out);
    tables::natures(texts, out);
    pokemon(&r, texts, icon, &machines, out);
    let by = trainers(&r, texts, out);
    let (mut known, said) = galar::script_files(&get("bin/script/param/script_id/script_id_record.bin"));
    known.retain(|_, s| files.contains(&format!("bin/script/amx/{s}.amx")));
    let found = wild(&r);
    let users = places(&r, &known, &by, areas, &found, texts, out);
    encounters(found, out);
    galar::shops(&get("bin/app/shop/shop_data.bin"), &r, texts, out);
    gifts(&r, out);
    // Files in the archive only have a checksum. The list of the game explains some.
    let paths: HashMap<u64, &String> = known.values().map(|s| (hash_path(&format!("bin/script/amx/{s}.amx")), s)).collect();
    let mut sources = Vec::new();
    if let Some(g) = files.pak(SCRIPTS).and_then(|p| p.get()) {
        for (i, e) in g.entries.iter().enumerate() {
            let name = paths.get(&e.path).map_or_else(|| format!("{:016x}", e.path), |s| (*s).clone());
            sources.extend(g.read(i).ok().map(|data| Source { data, texts: said.get(&name).cloned(), name }));
        }
    }
    sources.sort_by(|a, b| a.name.cmp(&b.name));
    let nameless = sources.len() - paths.len().min(sources.len());
    if nameless > 0 {
        out.notes.push(format!("{nameless} Dateien mit Skripten haben im Spiel nur eine Prüfsumme und keinen Namen."));
    }
    let words = galar::words(&r, &known, &by, texts);
    pawn_scripts::read(&sources, &|n| words.get(&(n as u64)).cloned(), &users, texts, out);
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
