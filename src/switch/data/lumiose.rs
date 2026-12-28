//! Tables and places of Legends: Z-A. Spawners say what appears under which
//! conditions, other lists where the objects of the spawners stand.

use super::paldea::Paldea;
use super::scripts::Scripts;
use super::tables::{item_id, move_id};
use super::texts::Texts;
use crate::bytes::Bytes;
use crate::cast::readable;
use crate::gamedata::Dataset;
use crate::switch::flat;
use crate::switch::schema::{Row, Sheet, Sheets};
use crate::switch::trpfs::Trpfs;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

/// Rows of all files of a type. Most of them hold one list named "root".
fn each(fs: &Trpfs, sheets: &Sheets, name: &str, f: &mut dyn FnMut(&Row)) {
    for s in sheets.all(fs, name) {
        let rows = s.rows();
        for r in if rows.is_empty() { s.root().into_iter().collect() } else { rows } {
            match r.rows("root") {
                l if l.is_empty() => f(&r),
                l => l.iter().for_each(&mut *f),
            }
        }
    }
}

/// Conditions in short: groups of which one has to be met, joined by "|"
fn conditions(rows: &[Row]) -> Value {
    let one = |p: &Row| {
        let given = p.texts("param").join(",");
        let not = if p.int("op") == 0 { "" } else { "not " };
        let name = p.text("condition").unwrap_or_default().trim_end_matches("_condition").to_owned();
        (name != "force").then(|| if given.is_empty() { format!("{not}{name}") } else { format!("{not}{name}({given})") })
    };
    let group = |g: &Row| g.rows("param").iter().filter_map(one).collect::<Vec<_>>().join(" & ");
    let all: Vec<String> = rows.iter().flat_map(|r| r.rows("element")).map(|g| group(&g)).filter(|g| !g.is_empty()).collect();
    if all.is_empty() { Value::Null } else { json!(all.join(" | ")) }
}

/// The item table has no schema. It is known by the names of its icons.
fn item_file(fs: &Trpfs) -> Option<std::sync::Arc<Vec<u8>>> {
    let is = |d: &[u8]| flat::root(d).is_ok_and(|r| r.vec(0).tables().take(3).filter(|t| t.str(3).is_some_and(|n| n == format!("item_{:04}", t.u32(0, 0)))).count() == 3);
    (0..fs.packs.len() as u32).filter(|p| fs.packs[*p as usize].name.starts_with("arc/world")).find_map(|p| fs.unpack(p).ok()?.values().find(|d| is(d)).cloned())
}

const POCKETS: [&str; 8] = ["other", "balls", "medicine", "treasures", "items", "berries", "machines", "mega_stones"];

/// Reads the items and returns the machines by their move.
pub fn items(fs: &Trpfs, texts: &Texts, icon: &dyn Fn(usize) -> Option<String>, out: &mut Dataset) -> HashMap<u16, i64> {
    let mut machines = HashMap::new();
    let Some(data) = item_file(fs) else {
        out.notes.push("Die Werte der Items wurden nicht gefunden.".into());
        return machines;
    };
    let (names, described) = (texts.lines("common/itemname"), texts.lines("common/iteminfo"));
    for t in flat::root(&data).into_iter().flat_map(|r| r.vec(0).tables()) {
        let id = t.u32(0, 0) as usize;
        let Some(name) = names.get(id).filter(|n| id > 0 && readable(n)) else { continue };
        let teaches = t.field(11).and_then(|p| data.u16_at(p).ok()).unwrap_or(0);
        let mut effect = serde_json::Map::new();
        for (column, word) in [(29, "recv_power"), (30, "recv_percent"), (32, "revival"), (33, "experience")] {
            if t.i32(column, 0) > 0 {
                effect.insert(word.into(), json!(t.i32(column, 0)));
            }
        }
        let mut v = json!({
            "number": id, "price": t.i32(4, 0), "pocket": POCKETS.get(t.i32(5, 0) as usize), "description": described.get(id), "effect": effect,
        });
        if teaches > 0 {
            v["teaches"] = move_id(teaches.into());
            machines.insert(teaches, id as i64);
        }
        if let Some(p) = icon(id) {
            v["picture"] = json!(p);
        }
        out.add("items", format!("item/{id}"), *name, v);
    }
    machines
}

/// Moves in real time: seconds until the next use, and reach in meters
pub fn timing(fs: &Trpfs, sheets: &Sheets) -> HashMap<i64, Value> {
    let mut out = HashMap::new();
    each(fs, sheets, "ik.ai.fb.WazaParamDBArray", &mut |r| {
        let v = json!({
            "cooldown_seconds": r.float("wazaRecastTime"), "range_m": [r.float("wazaRangeMin"), r.float("wazaRangeMax")],
            "effect_seconds": r.float("effectTime"), "mega_power": r.float("addMegaPowerValue"),
        });
        out.entry(r.int("wazaId")).or_insert(v);
    });
    out
}

pub fn shops(fs: &Trpfs, texts: &Texts, out: &mut Dataset) {
    let file = |end: &str| {
        let pack = fs.packs.iter().position(|p| p.name.ends_with(&format!("{end}.trpak")))?;
        fs.unpack(pack as u32).ok()?.values().next().cloned()
    };
    let (Some(list), Some(offers)) = (file("shop_item.bin"), file("shop_item_lineup.bin")) else { return };
    let mut lineups: HashMap<String, Vec<Value>> = HashMap::new();
    for t in flat::root(&offers).into_iter().flat_map(|r| r.vec(0).tables()) {
        let one = |o: flat::Table| {
            let item = item_id(o.field(0).and_then(|p| o.buf.u32_at(p).ok()).unwrap_or(0).into());
            // An empty item is a reference the reader does not know.
            let known = item.as_str().and_then(|i| out.get(i))?;
            let when: Vec<String> = o.vec(2).tables().flat_map(|c| c.vec(0).tables().collect::<Vec<_>>()).flat_map(|g| g.vec(0).tables().collect::<Vec<_>>())
                .filter_map(|p| Some((p.str(0)?.trim_end_matches("_condition").to_owned(), p.vec(2).strs().collect::<Vec<_>>().join(","))))
                .filter(|(n, _)| n != "force").map(|(n, g)| format!("{n}({g})")).collect();
            let mut v = json!({"item": known.id, "price": known.value["price"]});
            if !when.is_empty() {
                v["condition"] = json!(when.join(" & "));
            }
            Some(v)
        };
        lineups.insert(t.str(0).unwrap_or_default().to_owned(), t.vec(1).tables().filter_map(one).collect());
    }
    for t in flat::root(&list).into_iter().flat_map(|r| r.vec(0).tables()) {
        let (Some(id), Some(lineup)) = (t.str(0), t.str(1)) else { continue };
        let name = [t.str(3), t.str(2)].into_iter().flatten().find_map(|l| texts.name(l)).unwrap_or(id);
        let v = json!({"inner_name": id, "currency": "money", "offers": lineups.get(lineup).cloned().unwrap_or_default()});
        out.add("shops", format!("shop/{id}"), name, v);
    }
}

/// Position and turn of the objects of spawners
fn spots(fs: &Trpfs, sheets: &Sheets) -> HashMap<String, (Value, f64)> {
    let mut out = HashMap::new();
    for kind in ["itemball", "placement_npc", "pokemon", "random_pop_item", "royale_card"] {
        each(fs, sheets, &format!("gfa.fb.spawner_transform_{kind}_spawner_transform.SpawnerTransformDataDBArray"), &mut |r| {
            let (Some(name), Some(p)) = (r.text("Name"), r.row("Position")) else { return };
            let round = |v: f64| (v * 100.0).round() / 100.0;
            let turn = r.row("Rotation").map_or(0.0, |t| round(t.float("Y").rem_euclid(360.0)));
            out.entry(name.to_owned()).or_insert((json!([round(p.float("X")), round(p.float("Y")), round(p.float("Z"))]), turn));
        });
    }
    out
}

/// The city, its zones and rooms, with everything that spawners put there
pub fn places(p: &Paldea, texts: &Texts, out: &mut Dataset) {
    let (fs, sheets) = (p.fs, p.sheets);
    let mut maps: BTreeMap<String, (String, Value)> = BTreeMap::new();
    let city = texts.name("PLACENAME_t1").or_else(|| texts.name("PLACENAME_T1")).unwrap_or("Illumina City").to_owned();
    let empty = |kind: &str| json!({
        "unit": "meters", "environment": kind, "people": [], "warps": [], "signs": [], "triggers": [], "items": [], "hidden_items": [], "pokemon": [],
    });
    maps.insert("t1".into(), (city, empty("world")));
    for (table, kind) in [("Main", "main"), ("Sub", "sub"), ("Scene", "inside"), ("WildZone", "wild_zone"), ("BattleZone", "battle_zone")] {
        let table = if table.ends_with("Zone") { format!("ik.Field{table}Array") } else { format!("ik.Field{table}AreaArray") };
        each(fs, sheets, &table, &mut |r| {
            let Some(i) = r.row("areaInfo") else { return };
            let Some(inner) = r.text("zoneID").or(i.text("areaName")) else { return };
            let label = |f: &str| i.text(f).and_then(|l| texts.name(l));
            let mut v = empty(if i.flag("isRoom") { "room" } else { "world" });
            for (k, x) in [("inner_name", json!(inner)), ("place", json!(label("mainAreaName"))), ("part", json!(label("subAreaName"))), ("area_kind", json!(kind)), ("music_name", json!(i.text("bgm"))), ("weather", json!(i.text("weatherTable")))] {
                v[k] = x;
            }
            if !i.flag("isRoom") {
                v["part_of"] = json!("map/t1");
            }
            let name = label("subAreaName").or(label("mainAreaName")).unwrap_or(inner).to_owned();
            maps.entry(inner.to_owned()).or_insert((name, v));
        });
    }
    let spots = spots(fs, sheets);
    let mut wild: HashMap<String, Value> = HashMap::new();
    each(fs, sheets, "ik.fb.wild_pokemon.EncountDataDBArray", &mut |r| {
        let id = p.index.pokemon(r.int("devNo"));
        let (Some(key), false) = (r.text("id"), id.is_null()) else { return };
        let moves: Vec<Value> = r.row("wazaList").map(|w| (1..=4).map(|k| w.int(&format!("waza{k}"))).filter(|m| *m > 0).map(move_id).collect()).unwrap_or_default();
        let mut v = json!({"pokemon": id, "min_level": r.int("minLevel"), "max_level": r.int("maxLevel"), "chance": null, "alpha_chance": r.float("oyabunProbability"), "alpha_extra_levels": r.int("oyabunAdditionalLevel")});
        if r.int("formNo") > 0 {
            v["form"] = json!(r.int("formNo"));
        }
        if !moves.is_empty() {
            v["moves"] = json!(moves);
        }
        wild.insert(key.to_owned(), v);
    });
    let mut areas: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut lost = 0;
    each(fs, sheets, "gfa.fb.pokemon_spawner.PokemonSpawnerDataDBArray", &mut |r| {
        let list = r.rows("encountDataInfoList");
        let slots: Vec<Value> = list.iter().filter_map(|e| {
            let mut v = wild.get(e.text("encountDataId")?)?.clone();
            v["weight"] = json!(if e.has("weight") { e.int("weight") } else { 1 });
            v["condition"] = conditions(&e.rows("activationCondition"));
            Some(v)
        }).collect();
        if slots.is_empty() {
            return;
        }
        for o in r.rows("appearanceSpawnerObjectInfoList") {
            let Some(name) = o.text("objectName") else { continue };
            let zone = o.row("zoneInfo").and_then(|z| z.text("zoneId")).filter(|z| maps.contains_key(*z)).unwrap_or("t1").to_owned();
            let Some((at, turn)) = spots.get(name) else {
                lost += 1;
                continue;
            };
            let mut e = slots[0].clone();
            for (k, x) in [("inner_name", json!(name)), ("position", at.clone()), ("rotation", json!(turn)), ("level", e["min_level"].clone()), ("condition", conditions(&r.rows("activationCondition")))] {
                e[k] = x;
            }
            if slots.len() > 1 {
                e["choices"] = json!(slots);
            }
            if let Some(l) = maps.get_mut(&zone).and_then(|m| m.1["pokemon"].as_array_mut()) {
                e["number"] = json!(l.len());
                l.push(e);
            }
            let area = areas.entry(zone).or_default();
            slots.iter().filter(|s| !area.contains(s)).cloned().collect::<Vec<_>>().into_iter().for_each(|s| area.push(s));
        }
    });
    // Items in balls: spawner -> table -> item
    let mut tables: HashMap<String, Vec<Value>> = HashMap::new();
    for name in ["ik.fb.item_ball.ItemBallItemDataDBArray", "ik.fb.random_pop_item.RandomPopItemTableDataDBArray"] {
        each(fs, sheets, name, &mut |r| {
            let list = r.rows("itemLotteryDataList");
            let items = list.iter().filter_map(|i| Some(json!({"item": item_id(i.text("itemId")?.parse().ok()?), "quantity": i.int("maxCount").max(1), "weight": i.int("weight")})));
            tables.insert(r.text("id").unwrap_or_default().to_owned(), items.collect());
        });
    }
    for name in ["ik.fb.item_ball.ItemBallSpawnerDataDBArray", "ik.fb.random_pop_item_spawner.RandomPopItemSpawnerDataDBArray"] {
        each(fs, sheets, name, &mut |r| {
            let found: Vec<Value> = r.rows("tableInfoList").iter().filter_map(|t| tables.get(t.text("tableId")?)).flatten().filter(|i| i["item"].as_str().is_some_and(|i| out.get(i).is_some())).cloned().collect();
            let Some(first) = found.first() else { return };
            for o in r.rows("appearanceSpawnerObjectInfoList") {
                let Some((at, turn)) = o.text("objectName").and_then(|n| spots.get(n)) else { continue };
                let mut e = json!({"item": first["item"], "quantity": first["quantity"], "inner_name": o.text("objectName"), "position": at, "rotation": turn});
                if found.len() > 1 {
                    e["choices"] = json!(found);
                }
                let zone = o.row("zoneInfo").and_then(|z| z.text("zoneId")).filter(|z| maps.contains_key(*z)).unwrap_or("t1").to_owned();
                if let Some(l) = maps.get_mut(&zone).and_then(|m| m.1["items"].as_array_mut()) {
                    e["number"] = json!(l.len());
                    l.push(e);
                }
            }
        });
    }
    each(fs, sheets, "ik.fb.placement_npc_spawner_data.PlacementNpcSpawnerDataDBArray", &mut |r| {
        for c in r.rows("appearingConditionList") {
            let when = conditions(&[c]);
            for o in c.rows("spawnerObjectInfoList") {
                let Some((name, (at, turn))) = o.text("objectName").and_then(|n| Some((n, spots.get(n)?))) else { continue };
                let tags: Vec<String> = o.rows("tagInfoList").iter().filter_map(|t| t.text("tag")).map(str::to_owned).collect();
                let e = json!({"inner_name": name, "position": at, "rotation": turn, "condition": when, "tags": tags, "movement": o.row("aiInfo").map(|a| a.int("actionId"))});
                if let Some(l) = maps.get_mut("t1").and_then(|m| m.1["people"].as_array_mut()) {
                    // The same person may be there under several conditions.
                    if !l.iter().rev().take(50).any(|x| x["inner_name"] == e["inner_name"]) {
                        let mut e = e;
                        e["number"] = json!(l.len());
                        l.push(e);
                    }
                }
            }
        }
    });
    let mut jumps = Vec::new();
    each(fs, sheets, "ik.FieldAreaJumpPointArray", &mut |r| {
        let Some(i) = r.row("info") else { return };
        let Some(at) = i.row("position") else { return };
        jumps.push(json!({"inner_name": i.text("name"), "position": [at.float("x"), at.float("y"), at.float("z")], "rotation": i.float("yaw"), "area": i.text("areaName")}));
    });
    if let Some(m) = maps.get_mut("t1") {
        m.1["fly_points"] = json!(jumps);
    }
    for (zone, slots) in areas {
        let name = maps.get(&zone).map_or(zone.clone(), |m| m.0.clone());
        let v = json!({"map": format!("map/{zone}"), "areas": [{"method": "overworld", "time": null, "rate": null, "slots": slots}]});
        out.add("encounters", format!("encounters/{zone}"), name, v);
    }
    for (id, (name, v)) in maps {
        out.add("maps", format!("map/{id}"), name, v);
    }
    if lost > 0 {
        out.notes.push(format!("{lost} Plätze wilder Pokémon haben keine feste Position (Hyperraum und Ereignisse)."));
    }
}

/// Trainers with the details that only this game has
pub fn trainer_extras(p: &Paldea, texts: &Texts, out: &mut Dataset) {
    let sheet: Option<Sheet> = p.sheets.one(p.fs, "trainer.TrdataMainArray");
    for t in sheet.iter().flat_map(Sheet::rows) {
        let Some(id) = t.text("trid") else { continue };
        let Some(r) = out.get_mut(&format!("trainer/{id}")) else { continue };
        // Classes are named by the hash of their label, people by their id.
        if let Some(c) = texts.by_hash(t.int("trtype") as u64).map(|p| texts.get(p)).filter(|n| readable(n)) {
            r.value["class"] = json!(c);
        }
        if let Some(n) = texts.place_in("trname", id).map(|p| texts.get(p)).filter(|n| readable(n)) {
            r.name = n.to_owned();
            r.value["name"] = json!(n);
        }
        r.value["rank"] = json!(t.word("zaRank").filter(|w| *w != "NONE"));
        r.value["sight"] = json!(t.float("viewRange"));
        r.value["mega_evolves"] = json!(t.flag("megEvolution"));
        r.value["hearing_range"] = json!(t.float("hearingRange"));
    }
}

pub fn scripts(fs: &Trpfs) -> Option<Scripts> {
    let file = |name: &&str| fs.read(&format!("script/lua/bin/release/{name}/{name}.blua")).ok();
    let files: Vec<_> = ["event_ik", "main", "main_dynamic"].iter().filter_map(file).collect();
    Scripts::read(&files.iter().map(|d| d.as_slice()).collect::<Vec<_>>())
}
