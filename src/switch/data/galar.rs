//! Tables and places of Sword and Shield.

use super::Pictures;
use super::pawn_scripts::{self, Source};
use super::tables::{self, Index, ability_id, item_id, move_id, stats, type_id};
use super::texts::Texts;
use super::program;
use crate::bytes::Bytes;
use crate::cast::readable;
use crate::gamedata::{Dataset, Users};
use crate::gfpak::files::Files;
use crate::gfpak::world::{Area, extent};
use crate::switch::flat::{self, Table};
use crate::switch::trpfs::hash_path;
use glam::Vec3;
use rayon::prelude::*;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

const TABLES: &str = "bin/archive/field/resident/data_table.gfpak";
const PLACES: &str = "bin/archive/field/resident/placement.gfpak";
/// Bytes of a Pokémon in the table of values
const VALUES: usize = 0xB0;
const NOTHING: u64 = 0xCBF2_9CE4_8422_2645;
const CATEGORIES: [&str; 3] = ["status", "physical", "special"];
/// Order of the tables for each area. The first nine are the weather, the
/// last two have places of their own.
const WEATHER: [&str; 9] = ["clear", "overcast", "rain", "thunderstorm", "harsh_sun", "snow", "blizzard", "sandstorm", "fog"];
const POCKETS: [&str; 9] = ["medicine", "balls", "battle_items", "berries", "items", "machines", "treasures", "ingredients", "key_items"];
/// What a move does or allows, in the order of the columns
const FLAGS: [&str; 17] = [
    "contact", "charge", "recharge", "protect", "magic_coat", "snatch", "mirror_move", "punch", "sound", "gravity", "defrost", "distance", "heal", "ignores_substitute", "", "", "dance",
];

/// Value that a move changes. Scarlet has one more before the last.
pub(super) fn changed(n: usize) -> Option<&'static str> {
    if n == 8 { Some("all") } else { tables::CHANGED.get(n).copied() }
}

/// Names with their checksums
pub fn hashed(d: &[u8]) -> Vec<(u64, String)> {
    let mut out = Vec::new();
    if d.get(..4) != Some(b"AHTB") {
        return out;
    }
    let mut at = 8;
    for _ in 0..d.u32_at(4).unwrap_or(0) {
        let (Ok(h), Ok(n)) = (d.u64_at(at), d.u16_at(at + 8)) else { break };
        let Some(name) = d.get(at + 10..at + 10 + n as usize) else { break };
        out.push((h, String::from_utf8_lossy(name).trim_end_matches('\0').to_owned()));
        at += 10 + n as usize;
    }
    out
}

pub fn hash(t: &Table, i: usize) -> u64 {
    t.field(i).and_then(|p| t.buf.u64_at(p).ok()).unwrap_or(0)
}

/// Whole numbers of any size, as far as the next field or four bytes
pub(super) fn small(t: &Table, i: usize) -> i64 {
    i64::from(t.u8(i, 0))
}

pub(super) fn short(t: &Table, i: usize) -> i64 {
    t.field(i).and_then(|p| t.buf.u16_at(p).ok()).unwrap_or(0).into()
}

pub(super) fn rows(d: &[u8], column: usize) -> Vec<Table<'_>> {
    flat::root(d).map(|r| r.vec(column).tables().collect()).unwrap_or_default()
}

pub(super) struct Reader<'a> {
    pub files: &'a Files,
    /// All names the game has for objects, areas, flags and variables
    pub names: HashMap<u64, String>,
    pub items: HashMap<u64, i64>,
    pub index: Index,
}

/// Position in meters, turn and name of an object, and the flag that hides it
pub(super) struct Spot {
    pub values: Map<String, Value>,
    pub name: String,
    pub script: u64,
}

impl Reader<'_> {
    pub fn file(&self, path: &str) -> Vec<u8> {
        self.files.read(path).unwrap_or_default()
    }

    /// A file of an archive by its name, whatever folder it is in
    pub fn packed(&self, archive: &str, name: &str) -> Vec<u8> {
        self.files.pak(archive).and_then(|p| p.get()).and_then(|g| g.read(g.find_name(name)?).ok()).unwrap_or_default()
    }

    pub fn name(&self, h: u64) -> Option<&str> {
        self.names.get(&h).map(String::as_str)
    }

    pub fn spot(&self, t: &Table) -> Option<Spot> {
        let round = |v: f32| (f64::from(v) * 100.0).round() / 100.0;
        let [x, y, z] = [0, 1, 2].map(|i| round(t.f32(i, 0.0) / 100.0));
        let name = self.name(hash(t, 9)).unwrap_or_default().to_owned();
        let mut values = Map::new();
        values.insert("inner_name".into(), json!(name));
        values.insert("position".into(), json!([x, y, z]));
        values.insert("rotation".into(), json!(round(t.f32(4, 0.0)).rem_euclid(360.0)));
        // Only what is no name of an object is a flag.
        if let Some(f) = self.name(hash(t, 10)).filter(|n| n.starts_with("F")) {
            values.insert("shown_by_flag".into(), json!(f));
        }
        (!(x == 0.0 && z == 0.0)).then_some(Spot { values, name, script: hash(t, 11) })
    }

    pub fn item(&self, h: u64) -> Value {
        self.items.get(&h).map_or(Value::Null, |i| item_id(*i))
    }
}

/// Lists hold objects within another table. Either that one has their values
/// and they are three levels deep, or it only wraps them.
pub fn unwrapped<'a>(t: Table<'a>, is_deep: bool) -> Option<(Table<'a>, Table<'a>)> {
    let first = t.table(0)?;
    if is_deep { Some((t, first.table(0)?.table(0)?)) } else { Some((first, first.table(0)?)) }
}

/// Whole numbers of a list
pub(super) fn numbers(t: &Table, i: usize) -> Vec<u32> {
    let v = t.vec(i);
    (0..v.len).map(|k| v.u32(k)).collect()
}

fn items(r: &Reader, texts: &Texts, pictures: &Pictures, machines: &BTreeMap<usize, (usize, i64)>, out: &mut Dataset) {
    const LIST: usize = 0x44;
    const SIZE: usize = 48;
    let data = r.file("bin/pml/item/item.dat");
    let (names, described) = (texts.lines("common/itemname"), texts.lines("common/iteminfo"));
    // The amount of records is in the head, they are at the end.
    let count = data.u16_at(4).unwrap_or(0) as usize;
    let start = data.len().saturating_sub(count * SIZE);
    for (i, name) in names.iter().enumerate().filter(|(i, n)| *i > 0 && readable(n)) {
        let at = data.u16_at(LIST + 2 * i).ok().map(usize::from).filter(|k| *k > 0 && *k < count && LIST + 2 * i < start).map(|k| start + SIZE * k);
        let mut v = json!({"number": i, "price": at.and_then(|a| data.u32_at(a).ok()), "description": described.get(i).filter(|d| crate::cast::readable_lines(d)), "in_game": at.is_some()});
        if let Some(d) = at.and_then(|a| data.get(a..a + SIZE)) {
            let pocket = POCKETS.get(usize::from(d[0x11] & 15));
            (v["pocket"], v["fling_power"], v["held_effect"], v["parameter"]) = (json!(pocket), json!(d[0x12]), json!(d[0xC]), json!(d[0xD]));
            for (at, name) in [(4, "watts"), (8, "battle_points")] {
                let price = d.u32_at(at).unwrap_or(0);
                if price > 0 {
                    v[name] = json!(price);
                }
            }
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

/// Machines by their number, TRs behind the TMs: item and move. The items
/// have the description of the move they teach.
pub(super) fn machines(texts: &Texts) -> BTreeMap<usize, (usize, i64)> {
    let (names, described, moves) = (texts.lines("common/itemname"), texts.lines("common/iteminfo"), texts.lines("common/wazainfo"));
    let mut by: HashMap<&str, Option<i64>> = HashMap::new();
    for (i, m) in moves.iter().enumerate().skip(1) {
        // Two moves with the same words cannot be told apart.
        by.entry(*m).and_modify(|e| *e = None).or_insert(Some(i as i64));
    }
    let number = |n: &str| {
        let (kind, digits) = n.split_at_checked(2)?;
        let digits: usize = digits.parse().ok().filter(|_| digits.len() == 2)?;
        match kind {
            "TM" => Some(digits),
            "TP" => Some(100 + digits),
            _ => None,
        }
    };
    names.iter().enumerate().filter_map(|(i, n)| Some((number(n)?, (i, (*by.get(described.get(i)?)?)?)))).collect()
}

fn moves(r: &Reader, texts: &Texts, out: &mut Dataset) {
    let (names, described) = (texts.lines("common/wazaname"), texts.lines("common/wazainfo"));
    for (i, name) in names.iter().enumerate().filter(|(i, n)| *i > 0 && readable(n)) {
        let d = r.file(&format!("bin/pml/waza/waza{i:04}.wazabin"));
        let Ok(t) = flat::root(&d) else { continue };
        let accuracy = small(&t, 7);
        let mut v = json!({
            "number": i, "in_game": small(&t, 2) != 0, "type": type_id(t.u8(3, 0)), "category": CATEGORIES.get(small(&t, 5) as usize),
            "power": small(&t, 6), "accuracy": if (1..=100).contains(&accuracy) { json!(accuracy) } else { Value::Null }, "pp": small(&t, 8), "priority": t.u8(9, 0) as i8,
            "target": tables::TARGETS.get(small(&t, 22) as usize), "effect": short(&t, 19), "description": described.get(i),
        });
        let changes: Vec<Value> = (0..3).filter(|k| small(&t, 23 + k) != 0).map(|k| {
            let chance = small(&t, 29 + k);
            json!({"stat": changed(small(&t, 23 + k) as usize), "stages": t.u8(26 + k, 0) as i8, "chance": if chance == 0 { 100 } else { chance }})
        }).collect();
        let flags: Vec<&str> = FLAGS.iter().enumerate().filter(|(k, _)| small(&t, 33 + k) != 0).map(|f| *f.1).filter(|n| !n.is_empty()).collect();
        (v["stat_changes"], v["flags"]) = (json!(changes), json!(flags));
        if small(&t, 10) > 0 {
            v["hits"] = json!([small(&t, 11), small(&t, 10)]);
        }
        let condition = short(&t, 12) as u16;
        if condition != 0 {
            v["condition"] = tables::CONDITIONS.iter().find(|c| c.0 == condition).map_or(json!(condition), |c| json!(c.1));
            v["effect_chance"] = json!(small(&t, 13));
        }
        for (k, name) in [(17, "critical_stage"), (18, "flinch_chance"), (20, "drain_percent"), (21, "heal_percent")] {
            let n = t.u8(k, 0) as i8;
            if n != 0 {
                v[name] = json!(n);
            }
        }
        if small(&t, 32) > 1 {
            v["max_move_power"] = json!(small(&t, 32));
        }
        out.add("moves", format!("move/{i}"), *name, v);
    }
}

fn pokemon(r: &Reader, texts: &Texts, icon: &dyn Fn(usize, usize) -> Option<String>, machines: &BTreeMap<usize, (usize, i64)>, tutors: &[Vec<i64>; 2], out: &mut Dataset) {
    let (values, learned) = (r.file("bin/pml/personal/personal_total.bin"), r.file("bin/pml/waza_oboe/wazaoboe_total.bin"));
    let names = texts.lines("common/monsname");
    // Each Pokémon has the same amount of room for its moves.
    let count = values.len() / VALUES;
    let room = learned.len() / count.max(1);
    let labels = |n: usize, f: usize| [format!("ZKN_TYPE_{n:03}"), format!("ZKN_FORM_{n:03}_{f:03}")];
    let one = |row: usize, species: usize, form: usize| -> Option<Value> {
        let d = values.get(row * VALUES..(row + 1) * VALUES)?;
        let word = |at: usize| u16::from_le_bytes([d[at], d[at + 1]]);
        // The game only has a name for some Pokémon. Zeros are no values.
        if d[..6] == [0; 6] {
            return Some(json!({"in_game": false}));
        }
        let [hp, attack, defense, speed, special_attack, special_defense] = std::array::from_fn(|i| i64::from(d[i]));
        let bit = |at: usize, n: usize| d[at + n / 8] >> (n % 8) & 1 != 0;
        let mut kinds = vec![type_id(d[6]), type_id(d[7])];
        kinds.dedup();
        let mut abilities = vec![ability_id(word(0x18)), ability_id(word(0x1A))];
        abilities.dedup();
        let mut level_moves = Vec::new();
        for m in learned.get(row * room..(row + 1) * room).unwrap_or_default().as_chunks::<4>().0 {
            let (number, level) = (u16::from_le_bytes([m[0], m[1]]), u16::from_le_bytes([m[2], m[3]]));
            if number == 0xFFFF {
                break;
            }
            let mut e = json!({"level": level, "move": move_id(number.into())});
            if level == 0 {
                e = json!({"level": null, "when": "evolution", "move": move_id(number.into())});
            }
            level_moves.push(e);
        }
        // Two lists with a bit for each: TMs and TRs
        let taught: Vec<Value> = machines.iter().filter(|(n, _)| if **n < 100 { bit(0x28, **n) } else { bit(0x3C, **n - 100) }).map(|(_, (i, m))| json!({"item": format!("item/{i}"), "move": move_id(*m)})).collect();
        let held: Vec<Value> = [(0xC, 50), (0xE, 5), (0x10, 1)].iter().filter(|(at, _)| word(*at) > 0).map(|(at, chance)| json!({"item": item_id(word(*at).into()), "chance": chance})).collect();
        let effort = word(0xA);
        let evs = stats(tables::EFFORT.map(|s| i64::from(effort >> s & 3)), false);
        let file = r.file(&format!("bin/pml/evolution/evo_{row:03}.bin"));
        let evolutions: Vec<Value> = file.as_chunks::<8>().0.iter().filter(|e| e[0] != 0).map(|e| {
            let word = |at: usize| i64::from(u16::from_le_bytes([e[at], e[at + 1]]));
            let mut v = tables::evolution(word(0), word(2), &r.index);
            // Trades and items have a level in the file as well, which plays no part.
            let method = v["method"].as_str().unwrap_or_default();
            if e[7] > 0 && !method.contains("trade") && !method.contains("item") {
                v["level"] = json!(e[7]);
            }
            v["to"] = json!(format!("pokemon/{}", word(4)));
            if e[6] as i8 > 0 {
                v["to_form"] = json!(e[6]);
            }
            v
        }).collect();
        let eggs = r.file(&format!("bin/pml/tamagowaza/tamagowaza_{row:04}.bin"));
        let amount = eggs.u16_at(2).unwrap_or(0) as usize;
        let egg_moves: Vec<Value> = (0..amount).filter_map(|i| eggs.u16_at(4 + 2 * i).ok()).map(|m| move_id(m.into())).collect();
        let dex: Map<String, Value> = [(0x5C, "galar"), (0xAC, "isle_of_armor"), (0xAE, "crown_tundra")].iter().filter(|(at, _)| word(*at) > 0).map(|(at, n)| ((*n).to_owned(), json!(word(*at)))).collect();
        let female = match d[0x12] {
            255 => Value::Null,
            254 => json!(100),
            n => json!((f64::from(n) * 100.0 / 254.0 * 2.0).round() / 2.0),
        };
        let [category, form_name] = labels(species, form);
        let entry = |file: &str| texts.entries(file).find(|(l, _)| l.ends_with(&format!("_{species:03}_{form:03}"))).map(|e| e.1).filter(|t| !t.trim().is_empty());
        let mut v = json!({
            "stats": stats([hp, attack, defense, special_attack, special_defense, speed], true), "types": kinds, "abilities": abilities, "hidden_ability": ability_id(word(0x1C)),
            "catch_rate": d[8], "effort": evs, "female_percent": female, "hatch_cycles": d[0x13], "friendship": d[0x14], "growth": tables::GROWTH.get(d[0x15] as usize),
            "base_experience": word(0x22),
            "level_moves": level_moves, "machine_moves": taught, "egg_moves": egg_moves, "held_items": held, "evolutions": evolutions, "dex_numbers": dex,
            "form_name": if form > 0 { json!(texts.name(&form_name)) } else { Value::Null }, "icon": icon(species, form), "in_game": d[0x21] & 0x40 != 0,
        });
        let mut groups: Vec<&str> = [d[0x16], d[0x17]].iter().filter_map(|g| tables::EGG_GROUPS.get(*g as usize).copied()).filter(|g| !g.is_empty()).collect();
        groups.dedup();
        v["egg_groups"] = json!(groups);
        let written: Map<String, Value> = [("zukan_comment_A", "sword"), ("zukan_comment_B", "shield")].iter().filter_map(|(f, e)| Some(((*e).to_owned(), json!(entry(&format!("common/{f}"))?)))).collect();
        v["dex"] = json!({"category": texts.name(&category), "height_m": f64::from(word(0x24)) / 100.0, "weight_kg": f64::from(word(0x26)) / 10.0});
        if !written.is_empty() {
            v["dex"]["texts_by_edition"] = json!(written);
        }
        // What teachers of moves can teach
        let taught: Vec<Value> = [(0x38, &tutors[0]), (0xA8, &tutors[1])].iter().flat_map(|(at, l)| l.iter().enumerate().filter(|(k, _)| bit(*at, *k)).map(|(_, m)| move_id(*m))).collect();
        if !taught.is_empty() {
            v["tutor_moves"] = json!(taught);
        }
        Some(v)
    };
    for (species, name) in names.iter().enumerate().filter(|(i, n)| *i > 0 && readable(n)) {
        let Some(mut base) = one(species, species, 0) else { continue };
        let d = &values[species * VALUES..];
        let (first, count) = (d.u16_at(0x1E).unwrap_or(0) as usize, d.get(0x20).copied().unwrap_or(1) as usize);
        let mut others = Vec::new();
        for form in 1..count.max(1) {
            if first == 0 {
                break;
            }
            let Some(mut v) = one(first + form - 1, species, form) else { break };
            if let (Some(own), Some(usual)) = (v.as_object_mut(), base.as_object()) {
                own.retain(|k, v| usual.get(k) != Some(v) || k == "in_game");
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

/// The first, second or hidden ability of a Pokémon, or none for any of them
fn ability(out: &Dataset, p: &Value, place: usize) -> Value {
    let Some(r) = p["pokemon"].as_str().and_then(|id| out.get(id)) else { return Value::Null };
    let form = r.value["forms"].as_array().into_iter().flatten().find(|f| f["form"] == p["form"]);
    let of = |key: &str| form.map(|f| &f[key]).filter(|v| !v.is_null()).unwrap_or(&r.value[key]);
    match place {
        1 => of("abilities")[0].clone(),
        2 => of("abilities").as_array().and_then(|l| l.last()).cloned().unwrap_or(Value::Null),
        3 => of("hidden_ability").clone(),
        _ => Value::Null,
    }
}

fn trainers(r: &Reader, texts: &Texts, out: &mut Dataset) -> HashMap<u64, String> {
    let ids = hashed(&r.file("bin/trainer/trainer_id_hash_table.tbl"));
    let (names, classes) = (texts.lines("common/trname"), texts.lines("common/trtype"));
    let mut by = HashMap::new();
    for (i, (h, inner)) in ids.iter().enumerate().skip(1) {
        let (data, team) = (r.file(&format!("bin/trainer/trainer_data/trainer_data_{i:03}.bin")), r.file(&format!("bin/trainer/trainer_poke/trainer_poke_{i:03}.bin")));
        let class = data.u16_at(0).unwrap_or(0) as usize;
        let party: Vec<Value> = team.as_chunks::<32>().0.iter().filter(|p| p[0xC] != 0 || p[0xD] != 0).map(|p| {
            let word = |at: usize| i64::from(u16::from_le_bytes([p[at], p[at + 1]]));
            let bits = u32::from_le_bytes([p[0x1C], p[0x1D], p[0x1E], p[0x1F]]);
            let ivs = [0, 5, 10, 20, 25, 15].map(|s| i64::from(bits >> s & 31));
            let evs = [2, 3, 4, 5, 6, 7].map(|k| i64::from(p[k]));
            let moves: Vec<Value> = [0x12, 0x14, 0x16, 0x18].iter().map(|a| word(*a)).filter(|m| *m > 0).map(move_id).collect();
            let mut v = json!({
                "pokemon": format!("pokemon/{}", word(0xC)), "level": word(0xA), "item": item_id(word(0x10)), "nature": format!("nature/{}", p[1]),
                "moves": moves,
                "iv": stats(ivs, true),
            });
            if evs.iter().any(|e| *e > 0) {
                v["ev"] = stats(evs, true);
            }
            if word(0xE) > 0 {
                v["form"] = json!(word(0xE));
            }
            if p[8] > 0 {
                v["dynamax_level"] = json!(p[8]);
            }
            if p[9] != 0 {
                v["gigantamax"] = json!(true);
            }
            if let Some(g) = [None, Some("male"), Some("female")].get(usize::from(p[0] & 15)).copied().flatten() {
                v["gender"] = json!(g);
            }
            v["ability"] = ability(out, &v, usize::from(p[0] >> 4));
            v
        }).collect();
        let id = format!("trainer/{inner}");
        by.insert(*h, id.clone());
        let name = names.get(i).filter(|n| readable(n)).copied().unwrap_or(inner);
        let given: Vec<Value> = [4, 6, 8, 10].iter().filter_map(|a| data.u16_at(*a).ok()).filter(|i| *i > 0).map(|i| item_id(i.into())).collect();
        let battle = if data.get(2) == Some(&1) { "double" } else { "single" };
        out.add("trainers", id, name, json!({"number": i, "inner_name": inner, "class": classes.get(class).filter(|c| readable(c)).copied().unwrap_or_default(), "battle": battle, "items": given, "party": party}));
    }
    by
}

/// Wild Pokémon of the zones in both editions
fn encounters(r: &Reader, out: &mut Dataset) {
    // Zone, method and weather -> levels and shares in both editions
    type Key = (String, &'static str, Option<&'static str>);
    let mut found: BTreeMap<Key, Vec<(i64, i64, [BTreeMap<(i64, i64), i64>; 2])>> = BTreeMap::new();
    for (e, letter) in ["k", "t"].iter().enumerate() {
        for (file, method) in [("encount_symbol", "overworld"), ("encount", "grass")] {
            let data = r.packed(TABLES, &format!("{file}_{letter}.bin"));
            for zone in rows(&data, 1).iter().chain(&rows(&data, 0)) {
                let Some(name) = r.name(hash(zone, 0)).map(str::to_owned) else { continue };
                for (w, t) in zone.vec(1).tables().enumerate() {
                    let (low, high) = (small(&t, 0), small(&t, 1));
                    let mut shares: BTreeMap<(i64, i64), i64> = BTreeMap::new();
                    t.vec(2).tables().filter(|s| short(s, 1) > 0 && small(s, 0) > 0).for_each(|s| *shares.entry((short(&s, 1), small(&s, 2))).or_default() += small(&s, 0));
                    if shares.is_empty() {
                        continue;
                    }
                    let (method, weather) = match w {
                        0..9 => (method, Some(WEATHER[w])),
                        9 => ("berry_tree", None),
                        _ => ("fishing", None),
                    };
                    let list = found.entry((name.clone(), method, weather)).or_default();
                    match list.iter_mut().find(|l| (l.0, l.1) == (low, high)) {
                        Some(l) => l.2[e] = shares,
                        None => {
                            let mut both = [BTreeMap::new(), BTreeMap::new()];
                            both[e] = shares;
                            list.push((low, high, both));
                        }
                    }
                }
            }
        }
    }
    let mut zones: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for ((zone, method, weather), list) in found {
        let mut slots: Vec<Value> = Vec::new();
        for (low, high, [sword, shield]) in list {
            let all: BTreeMap<(i64, i64), [i64; 2]> = sword.keys().chain(shield.keys()).map(|k| (*k, [sword.get(k).copied().unwrap_or(0), shield.get(k).copied().unwrap_or(0)])).collect();
            for ((species, form), [a, b]) in all {
                let slot = |chance: i64, edition: Option<&str>| {
                    let mut v = json!({"pokemon": format!("pokemon/{species}"), "min_level": low, "max_level": high, "chance": chance});
                    if form > 0 {
                        v["form"] = json!(form);
                    }
                    if let Some(e) = edition {
                        v["edition"] = json!(e);
                    }
                    v
                };
                if a == b {
                    slots.push(slot(a, None));
                } else {
                    slots.extend([(a, "sword"), (b, "shield")].iter().filter(|s| s.0 > 0).map(|(n, e)| slot(*n, Some(e))));
                }
            }
        }
        // The same Pokémon in all weather are listed once.
        let areas = zones.entry(zone).or_default();
        match areas.iter_mut().find(|a| a["method"] == method && a["slots"] == json!(slots)) {
            Some(a) => a["weather"].as_array_mut().into_iter().for_each(|l| l.extend(weather.map(|w| json!(w)))),
            None => {
                let mut v = json!({"method": method, "rate": null, "time": null, "slots": slots});
                if let Some(w) = weather {
                    v["weather"] = json!([w]);
                }
                areas.push(v);
            }
        }
    }
    for (zone, mut areas) in zones {
        for a in &mut areas {
            if a["weather"].as_array().is_some_and(|l| l.len() == WEATHER.len()) {
                a["weather"] = json!("all");
            }
        }
        let map = format!("map/{zone}");
        let name = out.get(&map).map_or(zone.clone(), |m| m.name.clone());
        out.add("encounters", format!("encounters/{zone}"), name, json!({"map": map, "areas": areas}));
    }
}

/// Raids: a den has a table for each edition, whose Pokémon depend on the stars.
fn raids(r: &Reader, texts: &Texts, out: &mut Dataset) {
    let (dens, levels) = (r.packed(TABLES, "nest_hole_encount.bin"), r.packed(TABLES, "nest_hole_level.bin"));
    let levels: HashMap<u64, Vec<[u32; 2]>> = rows(&levels, 0).iter().map(|t| (hash(t, 0), t.vec(1).tables().map(|l| [small(&l, 0) as u32, small(&l, 1) as u32]).collect())).collect();
    for (file, kind) in [("nest_hole_drop_rewards.bin", "raid"), ("nest_hole_bonus_rewards.bin", "raid_bonus")] {
        let data = r.packed(TABLES, file);
        for t in rows(&data, 0) {
            // Rewards depend on the stars: a chance for the usual ones, an amount for the others.
            let word = if kind == "raid" { "chances" } else { "quantities" };
            let prizes: Vec<Value> = t.vec(1).tables().filter(|i| short(i, 1) > 0).map(|i| json!({"item": item_id(short(&i, 1)), word: numbers(&i, 2)})).filter(|p| p["item"].as_str().is_some_and(|i| out.get(i).is_some())).collect();
            let id = format!("{:016x}", hash(&t, 0));
            out.add("rewards", format!("reward/{kind}.{id}"), id, json!({"kind": kind, "items": prizes}));
        }
    }
    _ = texts;
    let mut all: BTreeMap<u64, Vec<Value>> = BTreeMap::new();
    for t in rows(&dens, 0) {
        let edition = match small(&t, 1) {
            1 => json!("sword"),
            2 => json!("shield"),
            _ => Value::Null,
        };
        let slots: Vec<Value> = t.vec(2).tables().filter(|s| short(s, 1) > 0).map(|s| {
            let level = levels.get(&hash(&s, 3)).cloned().unwrap_or_default();
            let chances = numbers(&s, 8);
            let used: Vec<usize> = (0..5).filter(|i| chances.get(*i).is_some_and(|c| *c > 0)).collect();
            let (low, high) = (used.iter().filter_map(|i| level.get(*i)).map(|l| l[0]).min(), used.iter().filter_map(|i| level.get(*i)).map(|l| l[1]).max());
            let mut v = json!({
                "pokemon": format!("pokemon/{}", short(&s, 1)), "min_level": low, "max_level": high, "chance": null, "chances_by_stars": chances, "perfect_ivs": small(&s, 10),
                "rewards": format!("reward/raid.{:016x}", hash(&s, 6)), "bonus_rewards": format!("reward/raid_bonus.{:016x}", hash(&s, 7)),
            });
            if short(&s, 2) > 0 {
                v["form"] = json!(short(&s, 2));
            }
            if small(&s, 5) != 0 {
                v["gigantamax"] = json!(true);
            }
            v
        }).collect();
        all.entry(hash(&t, 0)).or_default().push(json!({"method": "raid", "edition": edition, "rate": null, "time": null, "slots": slots}));
    }
    for (h, areas) in all {
        out.add("encounters", format!("encounters/raid.{h:016x}"), format!("Dyna-Raid {h:016x}"), json!({"map": null, "areas": areas}));
    }
}

pub(super) fn shops(data: &[u8], r: &Reader, texts: &Texts, out: &mut Dataset) {
    let ids = |t: &Table| numbers(t, 0);
    let mut list: Vec<(u64, Vec<(u32, Value)>)> = Vec::new();
    for t in rows(data, 0) {
        list.push((hash(&t, 0), t.table(1).map(|i| ids(&i)).unwrap_or_default().into_iter().map(|i| (i, Value::Null)).collect()));
    }
    // Others offer more with every badge.
    for t in rows(data, 1) {
        let mut offers: Vec<(u32, Value)> = Vec::new();
        for (badges, i) in t.vec(1).tables().enumerate() {
            for item in ids(&i) {
                if !offers.iter().any(|o| o.0 == item) {
                    offers.push((item, if badges > 0 { json!(badges) } else { Value::Null }));
                }
            }
        }
        list.push((hash(&t, 0), offers));
    }
    for (h, offers) in list {
        let offers: Vec<Value> = offers.into_iter().filter_map(|(i, badges)| {
            let item = out.get(&format!("item/{i}"))?;
            let mut v = json!({"item": item.id, "price": item.value["price"]});
            if !badges.is_null() {
                v["badges"] = badges;
            }
            Some(v)
        }).collect();
        let name = r.name(h).map(str::to_owned).or_else(|| texts.by_hash(h).map(|p| texts.get(p).to_owned())).unwrap_or_else(|| format!("{h:016x}"));
        out.add("shops", format!("shop/{h:016x}"), name, json!({"currency": "money", "offers": offers}));
    }
}

/// Pokémon that are given, traded or fought at a fixed place
fn gifts(r: &Reader, out: &mut Dataset) {
    // Form, item, nature and values, as far as they are fixed
    let details = |v: &mut Value, t: &Table, [form, item, nature, values]: [usize; 4]| {
        if small(t, form) > 0 {
            v["form"] = json!(small(t, form));
        }
        if short(t, item) > 0 {
            v["item"] = item_id(short(t, item));
        }
        // 25 stands for any nature.
        if t.field(nature).is_some() && small(t, nature) < 25 {
            v["nature"] = json!(format!("nature/{}", small(t, nature)));
        }
        let all: Vec<i8> = (values..values + 6).map(|k| t.u8(k, 0) as i8).collect();
        if all[0] > 0 && all.iter().all(|a| *a == all[0]) {
            v["iv"] = stats([i64::from(all[0]); 6], true);
        }
    };
    let data = r.file("bin/script_event_data/add_poke.bin");
    for (i, t) in rows(&data, 0).iter().enumerate().filter(|(_, t)| short(t, 9) > 0) {
        let mut v = json!({"kind": "gift", "pokemon": format!("pokemon/{}", short(t, 9)), "level": small(t, 8)});
        details(&mut v, t, [1, 7, 18, 20]);
        if small(t, 6) == 1 {
            v["gigantamax"] = json!(true);
        }
        add(out, format!("gift/{i}"), v);
    }
    let data = r.file("bin/script_event_data/field_trade.bin");
    for (i, t) in rows(&data, 0).iter().enumerate().filter(|(_, t)| short(t, 8) > 0) {
        let mut v = json!({"kind": "trade", "pokemon": format!("pokemon/{}", short(t, 8)), "level": small(t, 7), "wants": format!("pokemon/{}", short(t, 18)), "trainer_id": t.i32(10, 0)});
        details(&mut v, t, [0, 6, 19, 24]);
        if small(t, 17) > 0 {
            v["wants_form"] = json!(small(t, 17));
        }
        add(out, format!("gift/trade.{i}"), v);
    }
    let data = r.file("bin/script_event_data/event_encount_data.bin");
    for t in rows(&data, 0).iter().filter(|t| short(t, 17) > 0) {
        let mut v = json!({"kind": "battle", "pokemon": format!("pokemon/{}", short(t, 17)), "level": small(t, 15), "moves": (28..32).map(|k| short(t, k)).filter(|m| *m > 0).map(move_id).collect::<Vec<_>>()});
        details(&mut v, t, [8, 14, 19, 21]);
        if small(t, 9) > 0 {
            v["dynamax_level"] = json!(small(t, 9));
        }
        add(out, format!("gift/battle.{:016x}", hash(t, 0)), v);
    }
}

pub(super) fn add(out: &mut Dataset, id: String, v: Value) {
    let name = v["pokemon"].as_str().and_then(|p| out.get(p)).map(|p| p.name.clone());
    if let Some(name) = name {
        out.add("gifts", id, name, v);
    }
}

/// Zones with everything in them
fn places(r: &Reader, scripts: &HashMap<u64, String>, trainers: &HashMap<u64, String>, areas: &[Area], texts: &mut Texts, out: &mut Dataset) -> HashMap<String, Users> {
    let mut users: HashMap<String, Users> = HashMap::new();
    let mut maps: BTreeMap<String, (String, Value)> = BTreeMap::new();
    let mut spots: HashMap<u64, (String, Value)> = HashMap::new();
    let mut doors: Vec<(String, usize, u64)> = Vec::new();
    let worlds = |p: &str| areas.iter().any(|a| p.strip_prefix("area/") == Some(&a.name));
    let labels = texts.labels();
    let Some(pak) = r.files.pak(PLACES).and_then(|p| p.get()) else { return users };
    for d in (0..pak.entries.len()).filter_map(|i| pak.read(i).ok()).filter(|d| d.get(..4) != Some(b"AHTB")) {
        let Ok(root) = flat::root(&d) else { continue };
        // Settings of areas are in files of the same archive.
        let Some(area) = r.name(hash(&root, 1)).filter(|n| n.starts_with("a_")).map(str::to_owned) else { continue };
        let count = root.vec(0).len;
        if count > 1 && worlds(&format!("area/{area}")) {
            let v = json!({"unit": "meters", "inner_name": area, "environment": "world", "world_view": format!("area/{area}")});
            maps.insert(area.clone(), (String::new(), v));
        }
        for zone in root.vec(0).tables() {
            let Some(head) = zone.table(0) else { continue };
            let Some(name) = r.name(hash(&head, 1)).filter(|n| !n.is_empty()).map(str::to_owned) else { continue };
            let id = format!("map/{name}");
            let mut v = zone_record(&name, &area, areas.iter().any(|a| a.name == area && !a.is_room()));
            if let Some(m) = head.str(5) {
                v["music_name"] = json!(m);
            }
            let label = labels.get(&hash(&head, 7)).and_then(|l| texts.place_in("place_name", l)).map(|p| texts.get(p).to_owned()).filter(|n| readable(n));
            if let Some(parent) = r.name(hash(&head, 12)).filter(|p| *p != name && !p.is_empty()) {
                v["belongs_to"] = json!(format!("map/{parent}"));
            }
            let path = format!("area/{area}");
            if worlds(&path) {
                v["world_view"] = json!(path);
                // Several zones share the ground of an area, which gets a record of its own.
                if count > 1 {
                    v["part_of"] = json!(format!("map/{area}"));
                }
            }
            // List of the zone, whether its objects are deep, where they go and as what
            const LISTS: [(usize, bool, &str, &str); 14] = [
                (3, false, "warps", "door"), (6, false, "items", ""), (7, false, "triggers", "script"), (8, true, "people", ""), (9, false, "signs", ""),
                (11, false, "fly_points", ""), (13, false, "triggers", "point"), (16, true, "people", ""), (18, false, "triggers", "fishing"), (19, false, "hidden_items", ""),
                (20, false, "pokemon", ""), (21, true, "raid_dens", ""), (22, true, "triggers", "berry_tree"), (26, false, "pokemon", ""),
            ];
            for (column, is_deep, list, kind) in LISTS {
                for t in zone.vec(column).tables() {
                    let Some((t, at)) = unwrapped(t, is_deep) else { continue };
                    // What a person says and the variable for it are one level above the position.
                    let who_is = t.table(0).and_then(|t| t.table(0));
                    let Some(mut s) = r.spot(&at) else { continue };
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
                    let who = format!("{}/{n}", if list == "people" { "person" } else { "trigger" });
                    match column {
                        3 => {
                            set("to_map", json!(r.name(hash(&t, 1)).map(|z| format!("map/{z}"))));
                            doors.push((name.clone(), n, hash(&t, 8)));
                        }
                        6 | 19 => {
                            let one = |h: u64, n: i64| json!({"item": r.item(h), "quantity": n});
                            let list: Vec<Value> = if column == 6 {
                                let (h, n) = (t.vec(6), numbers(&t, 7));
                                (0..h.len).map(|i| one(h.u64(i), n.get(i).copied().unwrap_or(1).into())).collect()
                            } else {
                                t.vec(2).tables().map(|i| { let mut v = one(hash(&i, 0), small(&i, 1).max(1)); v["weight"] = json!(small(&i, 2)); v }).collect()
                            };
                            let list: Vec<Value> = list.into_iter().filter(|i| i["item"].as_str().is_some_and(|i| out.get(i).is_some())).collect();
                            if let Some(f) = list.first() {
                                set("item", f["item"].clone());
                                set("quantity", f["quantity"].clone());
                            }
                            if list.len() > 1 {
                                set("choices", json!(list));
                            }
                        }
                        7 => {
                            set("variable", json!(r.name(hash(&t, 1))));
                            set("value", json!(short(&t, 2)));
                        }
                        8 => set("trainer", json!(trainers.get(&hash(&t, 2)))),
                        16 => {
                            if let Some(p) = who_is.and_then(|w| texts.by_hash(hash(&w, 6))) {
                                let text = texts.used(p, &id, &who);
                                set("text", text);
                            }
                            set("variable", json!([Some(t), who_is].into_iter().flatten().find_map(|t| r.name(hash(&t, 4)))));
                        }
                        20 => set("table", json!(r.name(hash(&t, 7)).map(|z| format!("encounters/{z}")))),
                        21 => {
                            set("common", json!(format!("encounters/raid.{:016x}", hash(&t, 3))));
                            set("rare", json!(format!("encounters/raid.{:016x}", hash(&t, 4))));
                        }
                        22 => {
                            let list: Vec<Value> = t.vec(1).tables().map(|i| json!({"item": r.item(hash(&i, 0)), "weight": small(&i, 1), "quantity": small(&i, 2).max(1)})).filter(|i| i["item"].is_string()).collect();
                            set("choices", json!(list));
                        }
                        _ => {}
                    }
                    // Scripts of the object, which is told by its name
                    let script = [s.script, hash(&t, 2)].iter().find_map(|h| scripts.get(h)).cloned();
                    if let Some(f) = script {
                        s.values.insert("script".into(), json!(format!("script/{f}")));
                        let l = users.entry(f).or_default();
                        if !l.contains(&(id.clone(), who.clone())) {
                            l.push((id.clone(), who));
                        }
                    }
                    if !s.name.is_empty() {
                        spots.insert(hash_path(&s.name), (name.clone(), s.values["position"].clone()));
                    }
                    if let Some(l) = v[list].as_array_mut() {
                        l.push(Value::Object(s.values));
                    }
                }
            }
            for t in zone.vec(2).tables() {
                let Some(mut s) = t.table(1).and_then(|o| r.spot(&o.table(0)?.table(0)?)) else { continue };
                let n = v["people"].as_array().map_or(0, Vec::len);
                s.values.insert("number".into(), json!(n));
                s.values.insert("kind".into(), json!("pokemon"));
                s.values.insert("pokemon".into(), json!(Some(format!("pokemon/{}", short(&t, 2))).filter(|p| out.get(p).is_some())));
                if let Some(f) = scripts.get(&s.script) {
                    s.values.insert("script".into(), json!(format!("script/{f}")));
                    users.entry(f.clone()).or_default().push((id.clone(), format!("person/{n}")));
                }
                if let Some(l) = v["people"].as_array_mut() {
                    l.push(Value::Object(s.values));
                }
            }
            maps.insert(name.clone(), (label.unwrap_or_else(|| name.clone()), v));
        }
    }
    for (zone, n, target) in doors {
        let at = spots.get(&target).map(|s| s.1.clone());
        if let Some(e) = maps.get_mut(&zone).and_then(|m| m.1["warps"].get_mut(n)) {
            if let Some(at) = at {
                e["to_position"] = at;
            }
        }
    }
    finish(r.files, maps, areas, out);
    users
}

/// What the places of all these games have in common: areas for several
/// zones, their ground, and whether the maps that are named exist
pub(super) fn finish(files: &Files, mut maps: BTreeMap<String, (String, Value)>, areas: &[Area], out: &mut Dataset) {
    // Areas are as large as their zones together and are called like them.
    let mut whole: BTreeMap<String, (Vec<String>, Value)> = BTreeMap::new();
    for (zone, (name, v)) in &mut maps {
        let Some(area) = v["part_of"].as_str().map(|a| a.trim_start_matches("map/").to_owned()) else { continue };
        super::hisui::bounds(v);
        let e = whole.entry(area).or_insert_with(|| (Vec::new(), v["bounds"].clone()));
        if name != zone && !e.0.contains(name) {
            e.0.push(name.clone());
        }
        for (side, pick) in [("min", f64::min as fn(f64, f64) -> f64), ("max", f64::max)] {
            for k in 0..3 {
                if let (Some(a), Some(b)) = (e.1[side][k].as_f64(), v["bounds"][side][k].as_f64()) {
                    e.1[side][k] = json!(pick(a, b));
                }
            }
        }
        if e.1.is_null() {
            e.1 = v["bounds"].clone();
        }
    }
    for (area, (names, bounds)) in whole {
        if let Some(m) = maps.get_mut(&area) {
            let more = if names.len() > 3 { " …" } else { "" };
            m.0 = if names.is_empty() { area } else { format!("{}{more} · {area}", names[..names.len().min(3)].join(", ")) };
            m.1["bounds"] = bounds;
        }
    }
    // Shapes one stands on or bumps into, by their material
    let shapes: Vec<(Option<String>, Vec<Value>)> = areas.par_iter().map(|a| {
        let round = |v: Vec3| v.to_array().map(|x| (f64::from(x) * 100.0).round() / 100.0);
        let list = a.shapes(files).into_iter().flat_map(|(file, l)| {
            let kind = if file.ends_with("_wall.gfbcol") { "wall" } else { "floor" };
            l.into_iter().filter_map(move |s| {
                let (lo, hi) = s.triangles.iter().flatten().fold((Vec3::MAX, Vec3::MIN), |b, p| (b.0.min(*p), b.1.max(*p)));
                (lo.x <= hi.x).then(|| json!({"kind": kind, "inner_name": file, "material": s.material, "triangles": s.triangles.len(), "bounds": {"min": round(lo), "max": round(hi)}}))
            }).collect::<Vec<_>>()
        }).collect();
        (a.map(), list)
    }).collect();
    for (map, list) in shapes {
        let Some(id) = map else { continue };
        if let Some(m) = maps.get_mut(id.trim_start_matches("map/")) {
            m.1["picture"] = json!(id);
        }
        if let Some(m) = maps.get_mut(id.trim_start_matches("map/")).filter(|_| !list.is_empty()) {
            // The ground is as large as the area. What lies beyond is parked there for scenes.
            let mut ends = list.iter().filter(|s| s["kind"] == "floor").flat_map(|s| [&s["bounds"]["min"], &s["bounds"]["max"]]).filter_map(|p| Some(Vec3::from([p[0].as_f64()? as f32, p[1].as_f64()? as f32, p[2].as_f64()? as f32]))).collect::<Vec<_>>();
            if !ends.is_empty() {
                let zones = areas.iter().filter(|a| a.map().as_deref() == Some(&id)).flat_map(|a| &a.zones);
                ends.extend(zones.filter_map(|z| extent(&z.points)).flat_map(|e| [e.0 - Vec3::splat(5.0), e.1 + Vec3::splat(5.0)]));
                let (lo, hi) = ends.iter().fold((Vec3::MAX, Vec3::MIN), |b, p| (b.0.min(*p), b.1.max(*p)));
                m.1["bounds"] = json!({"min": lo.to_array(), "max": hi.to_array()});
            }
            m.1["collision"] = json!(list);
        }
    }
    let extents: HashMap<String, Value> = maps.iter().filter(|m| !m.1.1["collision"].is_null()).map(|(k, m)| (format!("map/{k}"), m.1["bounds"].clone())).collect();
    for (_, v) in maps.values_mut() {
        if let Some(around) = v["part_of"].as_str().and_then(|a| extents.get(a)) {
            super::hisui::bounds_inside(v, around);
        }
    }
    let known: Vec<String> = maps.keys().map(|k| format!("map/{k}")).collect();
    let names: HashMap<String, String> = maps.iter().filter(|(k, m)| **k != m.0).map(|(k, m)| (format!("map/{k}"), m.0.clone())).collect();
    for (id, (mut name, mut v)) in maps {
        // Rooms without a name are told by the town they belong to.
        if let Some(town) = v["belongs_to"].as_str().and_then(|p| names.get(p)).filter(|_| name == id) {
            name = format!("{town} · {id}");
        }
        for w in v["warps"].as_array_mut().into_iter().flatten() {
            if w["to_map"].as_str().is_some_and(|m| !known.iter().any(|k| k == m)) {
                w["to_scene"] = w["to_map"].take();
            }
        }
        if v["belongs_to"].as_str().is_some_and(|m| !known.iter().any(|k| k == m)) {
            v["belongs_to"] = Value::Null;
        }
        if v["bounds"].is_null() {
            super::hisui::bounds(&mut v);
        }
        if let Some(o) = v.as_object_mut() {
            o.retain(|_, v| !v.is_null());
        }
        out.add("maps", format!("map/{id}"), name, v);
    }
}

/// An empty record for a zone
pub(super) fn zone_record(name: &str, area: &str, is_open: bool) -> Value {
    json!({
        "unit": "meters", "inner_name": name, "area": area, "environment": if is_open { "world" } else { "room" },
        "people": [], "warps": [], "signs": [], "triggers": [], "items": [], "hidden_items": [], "pokemon": [], "raid_dens": [], "fly_points": [],
    })
}

pub(super) fn read(files: &Files, game: &Path, areas: &[Area], pictures: &Pictures, icon: &dyn Fn(usize, usize) -> Option<String>, texts: &mut Texts, out: &mut Dataset) {
    let get = |p: &str| files.read(p).unwrap_or_default();
    let mut names: HashMap<u64, String> = HashMap::new();
    for archive in [PLACES, TABLES] {
        let Some(g) = files.pak(archive).and_then(|p| p.get()) else { continue };
        (0..g.entries.len()).filter_map(|i| g.read(i).ok()).for_each(|d| names.extend(hashed(&d)));
    }
    for kind in ["event_flags", "event_works", "scene_works", "system_flags", "system_works", "time_flags", "vanish_flags"] {
        names.extend(hashed(&get(&format!("bin/flagwork/{kind}.tbl"))));
    }
    names.remove(&NOTHING);
    let mut index = Index::default();
    index.stones = (1..3000).map(|i| (i, i)).collect();
    let r = Reader { files, names, items: item_numbers(&get("bin/pml/item/item_hash_to_index.dat")), index };
    let machines = machines(texts);
    let code = program::code_of(game);
    // Two lists of moves, found by their first ones
    let tutors = [[520, 519, 518], [805, 807, 812]].map(|start| program::numbers(&code, &start));
    items(&r, texts, pictures, &machines, out);
    tables::types(texts, program::type_chart(&code).as_ref(), out);
    moves(&r, texts, out);
    tables::abilities(texts, out);
    tables::natures(texts, out);
    pokemon(&r, texts, icon, &machines, &tutors, out);
    let by = trainers(&r, texts, out);
    let (known, said) = script_files(&get("bin/script/param/script_id/script_id_record.bin"));
    let users = places(&r, &known, &by, areas, texts, out);
    encounters(&r, out);
    raids(&r, texts, out);
    shops(&r.file("bin/appli/shop/bin/shop_data.bin"), &r, texts, out);
    gifts(&r, out);
    let mut sources: Vec<Source> = files.loose().filter(|p| p.starts_with("bin/script/amx/") && p.ends_with(".amx")).map(|p| Source { name: stem(p), data: get(p), texts: said.get(&stem(p)).cloned() }).collect();
    sources.sort_by(|a, b| a.name.cmp(&b.name));
    let words = words(&r, &known, &by, texts);
    pawn_scripts::read(&sources, &|n| words.get(&(n as u64)).cloned(), &users, texts, out);
}

/// Numbers of items by their checksums
pub(super) fn item_numbers(d: &[u8]) -> HashMap<u64, i64> {
    let count = (d.u32_at(0).unwrap_or(0) as usize).min(10_000);
    (0..count).filter_map(|i| Some((d.u64_at(4 + 16 * i).ok()?, i64::from(d.u32_at(12 + 16 * i).ok()?)))).collect()
}

/// Name of a file without folder and ending
pub(super) fn stem(p: &str) -> String {
    p.rsplit('/').next().unwrap_or(p).split('.').next().unwrap_or_default().to_owned()
}

/// Files of the scripts by their checksums, and the texts of a file
pub(super) fn script_files(list: &[u8]) -> (HashMap<u64, String>, HashMap<String, String>) {
    let (mut known, mut said) = (HashMap::new(), HashMap::new());
    for t in rows(list, 0) {
        if let Some(f) = t.str(1).map(stem) {
            known.insert(hash(&t, 0), f.clone());
            if let Some(x) = t.str(2) {
                said.entry(f).or_insert_with(|| x.trim_end_matches(".dat").to_owned());
            }
        }
    }
    (known, said)
}

/// Words for the checksums in scripts
pub(super) fn words(r: &Reader, known: &HashMap<u64, String>, trainers: &HashMap<u64, String>, texts: &Texts) -> HashMap<u64, String> {
    let mut out: HashMap<u64, String> = trainers.iter().map(|(h, t)| (*h, t.trim_start_matches("trainer/").to_owned())).collect();
    out.extend(texts.labels());
    out.extend(known.iter().map(|(h, s)| (*h, s.clone())));
    out.extend(r.names.iter().map(|(h, s)| (*h, s.clone())));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn things_parked_outside_do_not_make_a_map_larger() {
        let at = |x: f64, z: f64| json!({"position": [x, 0.0, z]});
        let mut v = json!({"people": [at(10.0, 20.0), at(1000.0, 1000.0)], "warps": [at(30.0, 40.0)]});
        super::super::hisui::bounds_inside(&mut v, &json!({"min": [0.0, 0.0, 0.0], "max": [100.0, 10.0, 100.0]}));
        assert_eq!(v["bounds"], json!({"min": [5.0, -5.0, 15.0], "max": [35.0, 5.0, 45.0]}));
    }

    #[test]
    fn names_come_with_their_checksums() {
        let mut d = b"AHTB\x02\0\0\0".to_vec();
        for (h, n) in [(5u64, "z_a\0"), (9, "b\0")] {
            d.extend(h.to_le_bytes());
            d.extend((n.len() as u16).to_le_bytes());
            d.extend(n.as_bytes());
        }
        assert_eq!(hashed(&d), [(5, "z_a".to_owned()), (9, "b".to_owned())]);
        // What is cut off is left out.
        assert_eq!(hashed(&d[..d.len() - 1]).len(), 1);
        assert!(hashed(b"other").is_empty());
    }
}
