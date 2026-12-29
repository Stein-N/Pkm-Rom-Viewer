//! Tables and places of Legends: Z-A. Spawners say what appears under which
//! conditions, other lists where the objects of the spawners stand.

use super::paldea::Paldea;
use super::scripts::Scripts;
use super::tables::{item_id, move_id};
use super::texts::Texts;
use super::triggers::{self, Triggers};
use crate::bytes::Bytes;
use crate::cast::readable;
use crate::gamedata::Dataset;
use crate::gamedata::effects;
use crate::gamedata::Users;
use crate::switch::havok::{self, Mesh};
use crate::switch::{flat, scene};
use glam::{Mat4, Vec3};
use rayon::prelude::*;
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

/// The same conditions as in the triggers, from tables with a schema
fn conditions(rows: &[Row]) -> Value {
    let one = |p: &Row| (p.text("condition").unwrap_or_default().to_owned(), p.int("op"), p.texts("param").iter().map(|t| (*t).to_owned()).collect::<Vec<_>>());
    triggers::join(rows.iter().flat_map(|r| r.rows("element")).map(|g| g.rows("param").iter().map(one).collect()))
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
        let mut v = json!({"number": id, "price": t.i32(4, 0), "pocket": POCKETS.get(t.i32(5, 0) as usize), "description": described.get(id)});
        effects::usual(&mut effect, &mut v);
        v["effect"] = effect.into();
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

/// Items by the names that scripts have for them
pub fn item_names(fs: &Trpfs) -> HashMap<String, String> {
    let Some(d) = item_file(fs) else { return HashMap::new() };
    flat::root(&d).into_iter().flat_map(|r| r.vec(0).tables().collect::<Vec<_>>()).filter_map(|t| Some((t.str(2)?.to_owned(), format!("item/{}", t.u32(0, 0))))).collect()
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

/// Position, turn, and whether both are offsets from the person it belongs to
type Spot = (Value, f64, bool);

/// Place next to someone, in front of whom z points
fn beside((at, turn, _): &Spot, (offset, own, _): &Spot) -> Spot {
    let v = |p: &Value| [0, 1, 2].map(|k| p[k].as_f64().unwrap_or(0.0));
    let ([x, y, z], [dx, dy, dz], (sin, cos)) = (v(at), v(offset), turn.to_radians().sin_cos());
    let round = |v: f64| (v * 100.0).round() / 100.0;
    (json!([round(x + dx * cos + dz * sin), round(y + dy), round(z - dx * sin + dz * cos)]), round((turn + own).rem_euclid(360.0)), false)
}

/// Places of the objects of spawners
fn spots(fs: &Trpfs, sheets: &Sheets) -> HashMap<String, Spot> {
    let mut out = HashMap::new();
    for kind in ["itemball", "placement_npc", "pokemon", "random_pop_item", "royale_card"] {
        each(fs, sheets, &format!("gfa.fb.spawner_transform_{kind}_spawner_transform.SpawnerTransformDataDBArray"), &mut |r| {
            let (Some(name), Some(p)) = (r.text("Name"), r.row("Position")) else { return };
            let round = |v: f64| (v * 100.0).round() / 100.0;
            let turn = r.row("Rotation").map_or(0.0, |t| round(t.float("Y").rem_euclid(360.0)));
            out.entry(name.to_owned()).or_insert((json!([round(p.float("X")), round(p.float("Y")), round(p.float("Z"))]), turn, r.flag("AttachTransformEnable")));
        });
    }
    out
}

/// An object of a scene that is of interest here
struct Found {
    area: String,
    scene: String,
    name: String,
    template: Option<String>,
    at: Mat4,
    /// Object that a hologram leads to
    target: Option<String>,
}

/// What the scenes tell: objects, and the outlines of zones and districts
struct Survey {
    found: Vec<Found>,
    outlines: Vec<(String, Mesh)>,
    /// Smallest and largest place of things in each area
    extents: HashMap<String, (Vec3, Vec3)>,
}

/// "t1_i011_gimmick" -> "t1_i011": the longest name of an area at the start
fn area_of<'a>(scene: &str, areas: &'a [String]) -> Option<&'a String> {
    areas.iter().filter(|a| scene.strip_prefix(a.as_str()).is_some_and(|r| r.is_empty() || r.starts_with('_'))).max_by_key(|a| a.len())
}

/// Points that belong to the story are in lists of their own: which area they
/// are in, the name of their place, and where that is.
fn registered(d: &[u8]) -> Vec<Found> {
    let (mut areas, mut places) = (Vec::new(), HashMap::new());
    for e in flat::root(d).into_iter().flat_map(|r| r.vec(4).tables().collect::<Vec<_>>()) {
        let Ok(list) = flat::root(e.vec(1).bytes()) else { continue };
        let Some(rows) = list.table(1).map(|t| t.vec(0).tables().collect::<Vec<_>>()) else { continue };
        for r in rows {
            let Some(name) = r.str(0) else { continue };
            match list.u8(0, 0) {
                3 => _ = places.insert(name.to_owned(), (r.floats::<3>(1), r.floats::<3>(2))),
                4 => areas.extend(r.str(1).zip(r.vec(2).tables().find_map(|p| p.str(0))).map(|(a, p)| (name.to_owned(), a.to_owned(), p.to_owned()))),
                _ => {}
            }
        }
    }
    let place = |(name, area, place): (String, String, String)| {
        let (at, turn) = places.get(&place)?;
        let at = Mat4::from_translation((*at)?.into()) * Mat4::from_rotation_y((*turn)?[1].to_radians());
        Some(Found { area, scene: "placement_data".into(), name, template: None, at, target: None })
    };
    areas.into_iter().filter_map(place).collect()
}

/// "spawner_npc_talk_t1_i008_1_0001" -> "t1_i008_1": the longest name of an area within
fn area_in<'a>(name: &str, areas: &'a [String]) -> Option<&'a String> {
    let starts = std::iter::once(0).chain(name.match_indices('_').map(|(i, _)| i + 1));
    starts.filter_map(|i| area_of(&name[i..], areas)).max_by_key(|a| a.len())
}

fn survey(fs: &Trpfs, areas: &[String]) -> Survey {
    let packs: Vec<u32> = (0..fs.packs.len() as u32).filter(|p| fs.packs[*p as usize].name.starts_with("arc/worldik_scene")).collect();
    let mut out = Survey { found: Vec::new(), outlines: Vec::new(), extents: HashMap::new() };
    let mut seen = std::collections::HashSet::new();
    let mut shapes: Vec<(String, String, Mat4)> = Vec::new();
    for p in packs {
        let Ok(files) = fs.unpack(p) else { continue };
        let mut files: Vec<_> = files.iter().filter(|(h, _)| seen.insert(**h)).map(|(h, d)| (*h, d.clone())).collect();
        files.sort_by_key(|f| f.0);
        type One = (Vec<Found>, Vec<(String, String, Mat4)>, Option<(String, Vec3, Vec3)>);
        let read = |(_, d): &(u64, std::sync::Arc<Vec<u8>>)| -> Option<One> {
            let name = scene::name(d)?;
            if name == "placement_data" {
                return Some((registered(d), Vec::new(), None));
            }
            let is_outline = name == "t1_field_area" || name == "area_collision" || name.ends_with("_field_area");
            let area = area_of(name, areas);
            let (mut list, mut outlines, mut extent) = (Vec::new(), Vec::new(), None::<(Vec3, Vec3)>);
            scene::walk(scene::entries(d), Mat4::IDENTITY, &mut Vec::new(), &mut |e, at, _| {
                let label = e.name();
                if is_outline {
                    outlines.extend(crate::switch::areas::outline(e).map(|(n, s)| (n, s, at)));
                    return;
                }
                let p = at.w_axis.truncate();
                // What is at zero has its place in its vertices.
                if p.is_finite() && p != Vec3::ZERO {
                    extent = Some(extent.map_or((p, p), |(a, b)| (a.min(p), b.max(p))));
                }
                let kind = e.template.as_deref();
                let wanted = label.starts_with("mj_") || label.starts_with("pos_") || kind.is_some_and(|t| ["signs_event", "hologram_warp"].contains(&t));
                // Templates are in files of their own, at no place.
                if !wanted || area.is_none() && (kind.is_none() && !label.starts_with("pos_") || p == Vec3::ZERO) {
                    return;
                }
                // Points of the story are all in one scene. Their names say where they are.
                let area = area.or_else(|| area_of(label.trim_start_matches("pos_"), areas)).map_or("t1", |a| a);
                let target = (kind == Some("hologram_warp")).then(|| e.sheets().iter().find_map(|(_, v)| v["TargetWarpObjectId"].as_str().filter(|t| !t.is_empty()).map(str::to_owned))).flatten();
                list.push(Found { area: area.to_owned(), scene: name.to_owned(), name: label.to_owned(), template: kind.map(str::to_owned), at, target });
            });
            Some((list, outlines, area.cloned().zip(extent).map(|(a, (lo, hi))| (a, lo, hi))))
        };
        for (list, outlines, extent) in files.par_iter().filter_map(read).collect::<Vec<_>>() {
            out.found.extend(list);
            shapes.extend(outlines);
            if let Some((a, lo, hi)) = extent {
                out.extents.entry(a).and_modify(|e| *e = (e.0.min(lo), e.1.max(hi))).or_insert((lo, hi));
            }
        }
    }
    shapes.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    shapes.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    let mesh = |(n, p, at): (String, String, Mat4)| {
        let mut m = fs.read(&p).and_then(|d| havok::mesh(&d)).ok().filter(|m| !m.triangles.is_empty())?;
        // The outlines are turned by half a circle.
        m.vertices.iter_mut().for_each(|v| *v = at.transform_point3(*v));
        Some((n, m))
    };
    out.outlines = shapes.into_par_iter().filter_map(mesh).collect();
    out
}

fn point(v: Vec3) -> Value {
    json!(v.to_array().map(|x| (f64::from(x) * 100.0).round() / 100.0))
}

fn push(map: Option<&mut (String, Value)>, list: &str, mut e: Value) {
    let Some(l) = map.and_then(|m| m.1[list].as_array_mut()) else { return };
    // The same thing may be in several states of a scene.
    if l.iter().any(|o| o["inner_name"] == e["inner_name"] && o["position"] == e["position"]) {
        return;
    }
    e["number"] = json!(l.len());
    l.push(e);
}

/// The city, its zones and rooms, with everything that spawners put there
pub fn places(p: &Paldea, pictures: &dyn Fn(&str) -> bool, scripts: &mut Scripts, texts: &mut Texts, out: &mut Dataset) {
    let (fs, sheets) = (p.fs, p.sheets);
    let mut maps: BTreeMap<String, (String, Value)> = BTreeMap::new();
    let city = texts.name(crate::switch::areas::CITY_NAME).unwrap_or("t1").to_owned();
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
    let events = Triggers::read(fs);
    let areas: Vec<String> = maps.keys().cloned().collect();
    let survey = survey(fs, &areas);
    // The smallest outline below a place in the city: a zone, a street or a district
    let mut outlines: Vec<(&str, &Mesh, f32)> = survey.outlines.iter().filter(|o| maps.contains_key(&o.0)).filter_map(|(n, m)| {
        let (lo, hi) = m.bounds()?;
        Some((n.as_str(), m, (hi.x - lo.x) * (hi.z - lo.z)))
    }).collect();
    outlines.sort_by(|a, b| a.2.total_cmp(&b.2));
    let around = |at: &Value| -> String {
        let [x, z] = [0, 2].map(|k| at[k].as_f64().unwrap_or(0.0) as f32);
        outlines.iter().find(|o| o.1.covers(x, z)).map_or("t1", |o| o.0).to_owned()
    };
    // Spawners name the scene for what they create.
    let ends = survey.outlines.iter().filter_map(|o| o.1.bounds()).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
    let in_city = |at: &Value| {
        let [x, z] = [0, 2].map(|k| at[k].as_f64().unwrap_or(0.0) as f32);
        ends.is_none_or(|(lo, hi)| x >= lo.x && x <= hi.x && z >= lo.z && z <= hi.z)
    };
    // The corner of the city reaches the origin, around which all rooms are.
    let at_origin = |at: &Value| [0, 2].iter().all(|k| at[*k].as_f64().unwrap_or(0.0).abs() < 100.0);
    // None for rooms that only a script knows
    let home = |o: &Row, at: &Value| -> Option<String> {
        let zone = o.row("zoneInfo").and_then(|z| z.text("zoneId").map(str::to_owned)).filter(|z| areas.contains(z));
        let scene = o.text("createScenePath").and_then(|s| area_of(s.rsplit('/').next().unwrap_or(s), &areas)).cloned();
        // Some only say "here". Their names contain the area.
        let named = o.text("objectName").and_then(|n| area_in(n, &areas)).cloned();
        match zone.or(scene).or(named) {
            Some(a) if a != "t1" => Some(a),
            _ => in_city(at).then(|| around(at)).filter(|a| a != "t1" || !at_origin(at)),
        }
    };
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
    let mut wild_areas: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let (mut lost, mut homeless) = (0, 0);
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
            let Some((at, turn, _)) = spots.get(name).filter(|s| !s.2) else {
                lost += 1;
                continue;
            };
            let Some(zone) = home(&o, at) else {
                homeless += 1;
                continue;
            };
            let mut e = slots[0].clone();
            for (k, x) in [("inner_name", json!(name)), ("position", at.clone()), ("rotation", json!(turn)), ("level", e["min_level"].clone()), ("condition", conditions(&r.rows("activationCondition")))] {
                e[k] = x;
            }
            if slots.len() > 1 {
                e["choices"] = json!(slots);
            }
            push(maps.get_mut(&zone), "pokemon", e);
            let area = wild_areas.entry(zone).or_default();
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
                let Some((at, turn, _)) = o.text("objectName").and_then(|n| spots.get(n)) else { continue };
                let mut e = json!({"item": first["item"], "quantity": first["quantity"], "inner_name": o.text("objectName"), "position": at, "rotation": turn});
                if found.len() > 1 {
                    e["choices"] = json!(found);
                }
                match home(&o, at) {
                    Some(map) => push(maps.get_mut(&map), "items", e),
                    None => homeless += 1,
                }
            }
        });
    }
    let mut users: HashMap<String, Users> = HashMap::new();
    each(fs, sheets, "ik.fb.placement_npc_spawner_data.PlacementNpcSpawnerDataDBArray", &mut |r| {
        let id = r.text("id").unwrap_or_default().to_owned();
        for c in r.rows("appearingConditionList") {
            let when = conditions(&[c]);
            let list = c.rows("spawnerObjectInfoList");
            let found: Vec<(&Row, &str, &Spot)> = list.iter().filter_map(|o| Some((o, o.text("objectName")?, spots.get(o.text("objectName")?)?))).collect();
            let leader = found.iter().find(|f| !f.2.2).copied();
            for (o, name, spot) in found {
                // Companions stand next to the first person of their group.
                let (at, turn, _) = &match (spot.2, leader) {
                    (true, Some(l)) => beside(l.2, spot),
                    (true, None) => continue,
                    (false, _) => spot.clone(),
                };
                let Some(map) = home(if spot.2 { leader.map_or(o, |l| l.0) } else { o }, at) else {
                    homeless += 1;
                    continue;
                };
                let group = o.row("groupAppearingCharacterInfo");
                let id = group.as_ref().and_then(|g| g.text("id")).unwrap_or(&id).to_owned();
                let tags: Vec<String> = o.rows("tagInfoList").iter().filter_map(|t| t.text("tag")).map(str::to_owned).collect();
                let trainer = o.row("placementNpcInfo").and_then(|i| i.text("trainerId").map(|t| format!("trainer/{t}"))).filter(|t| out.get(t).is_some());
                // The same person may be there under several conditions.
                if maps.get(&map).and_then(|m| m.1["people"].as_array()).is_some_and(|l| l.iter().any(|x| x["inner_name"] == name)) {
                    continue;
                }
                let who = format!("person/{}", maps.get(&map).and_then(|m| m.1["people"].as_array()).map_or(0, Vec::len));
                let mut e = json!({
                    "inner_name": name, "script_name": id, "position": at, "rotation": turn, "condition": when, "tags": tags,
                    "model": group.as_ref().and_then(|g| g.text("assetId").or(g.text("encountId"))).or(r.text("assetId")),
                    "movement": o.row("aiInfo").map(|a| a.int("actionId")), "script": events.id(&id), "trainer": trainer,
                    "talks": events.talks(&id, texts, &format!("map/{map}"), &who),
                });
                if let Some(v) = e.as_object_mut() {
                    v.retain(|_, v| !v.is_null() && v.as_array().is_none_or(|l| !l.is_empty()));
                }
                users.entry(id.clone()).or_default().push((format!("map/{map}"), who));
                push(maps.get_mut(&map), "people", e);
            }
        }
    });
    // Doors, signs and places that start something
    let doors: HashMap<&str, &triggers::Door> = events.doors.iter().map(|d| (d.name.as_str(), d)).collect();
    let places: HashMap<&str, &Found> = survey.found.iter().rev().map(|f| (f.name.as_str(), f)).collect();
    let mut open: std::collections::BTreeSet<&str> = Default::default();
    let map_of = |f: &Found| if f.area == "t1" { around(&point(f.at.w_axis.truncate())) } else { f.area.clone() };
    for f in &survey.found {
        let at = point(f.at.w_axis.truncate());
        let map = map_of(f);
        let mut e = json!({"inner_name": f.name, "scene": f.scene, "position": at, "rotation": scene::heading(&f.at)});
        if let Some(s) = events.id(&f.name) {
            users.entry(f.name.clone()).or_default().push((format!("map/{map}"), "trigger".to_owned()));
            e["script"] = json!(s);
        }
        let list = match f.template.as_deref() {
            Some("signs_event") => "signs",
            Some("hologram_warp") => "warps",
            _ if f.name.starts_with("mj_") => "warps",
            // Points without anything to happen are of no use.
            _ if e["script"].is_null() => continue,
            _ => "triggers",
        };
        if list == "warps" {
            e["kind"] = json!(if f.name.starts_with("mj_") { "door" } else { "hologram" });
            if let Some(d) = doors.get(f.name.as_str()) {
                e["to_map"] = json!(areas.contains(&d.to_area).then(|| format!("map/{}", d.to_area)));
                e["to_position"] = json!(places.get(d.to_door.as_str()).map(|t| point(t.at.w_axis.truncate())));
            } else if let Some(t) = f.target.as_deref().and_then(|t| places.get(t)) {
                (e["to_map"], e["to_position"]) = (json!(format!("map/{}", map_of(t))), point(t.at.w_axis.truncate()));
            } else if f.name.starts_with("mj_") {
                open.insert(&f.name);
            }
        }
        push(maps.get_mut(&map), list, e);
    }
    if !open.is_empty() {
        out.notes.push(format!("{} Türen haben im Spiel kein Ziel: {}", open.len(), open.iter().take(6).copied().collect::<Vec<_>>().join(", ")));
    }
    let mut jumps = Vec::new();
    each(fs, sheets, "ik.FieldAreaJumpPointArray", &mut |r| {
        let Some(i) = r.row("info") else { return };
        let Some(at) = i.row("position") else { return };
        let area = i.text("areaName").unwrap_or("t1").to_owned();
        jumps.push((area, json!({"inner_name": i.text("name"), "position": [at.float("x"), at.float("y"), at.float("z")], "rotation": i.float("yaw")})));
    });
    for (area, e) in jumps {
        if let Some(m) = maps.get_mut(&area) {
            if m.1["fly_points"].is_null() {
                m.1["fly_points"] = json!([]);
            }
            push(Some(m), "fly_points", e);
        }
    }
    for (zone, slots) in wild_areas {
        let name = maps.get(&zone).map_or(zone.clone(), |m| m.0.clone());
        let v = json!({"map": format!("map/{zone}"), "areas": [{"method": "overworld", "time": null, "rate": null, "slots": slots}]});
        out.add("encounters", format!("encounters/{zone}"), name, v);
    }
    let mut outer = None::<(Vec3, Vec3)>;
    for (name, mesh) in &survey.outlines {
        let (Some(m), Some((lo, hi))) = (maps.get_mut(name), mesh.bounds()) else { continue };
        // Outlines lie flat below the city.
        m.1["bounds"] = json!({"min": point(lo), "max": point(hi)});
        outer = Some(outer.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi))));
    }
    for (name, m) in &mut maps {
        let own = survey.extents.get(name).copied();
        if let Some((lo, hi)) = if name == "t1" { outer } else { own.filter(|_| m.1["bounds"].is_null()).map(|(a, b)| (a - 3.0, b + 3.0)) } {
            m.1["bounds"] = json!({"min": point(lo), "max": point(hi)});
        }
        if pictures(&format!("map/{name}")) {
            (m.1["picture"], m.1["world_view"]) = (json!(format!("map/{name}")), json!(format!("area/{name}")));
        }
    }
    for (id, (name, v)) in maps {
        out.add("maps", format!("map/{id}"), name, v);
    }
    events.quests(texts, out);
    events.finish(scripts, &item_names(fs), &users, texts, out);
    if homeless > 0 {
        out.notes.push(format!("Zu {homeless} Personen, Pokémon und Items nennt das Spiel nur einen Ort in einem Raum, aber nicht den Raum. Sie fehlen auf den Karten."));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn companions_stand_next_to_their_person() {
        let person = (json!([10.0, 1.0, 20.0]), 90.0, false);
        // One meter in front, looking the other way
        assert_eq!(beside(&person, &(json!([0.0, 0.5, 1.0]), 180.0, true)), (json!([11.0, 1.5, 20.0]), 270.0, false));
    }

    #[test]
    fn points_of_the_story_have_an_area_and_a_place() {
        use crate::switch::flat::build::{V, file};
        let floats = |v: [f32; 3]| V::Struct(v.iter().flat_map(|v| v.to_le_bytes()).collect());
        let list = |kind, rows| V::List(file(&V::Table(vec![V::U8(kind), V::Table(vec![V::List(rows)])])).into_iter().map(V::U8).collect());
        let places = list(3, vec![V::Table(vec![V::text("pos_a_pos"), floats([1.0, 2.0, 3.0]), floats([0.0, 90.0, 0.0])])]);
        let link = |n: &str, p: &str| V::Table(vec![V::text(n), V::text("t1"), V::List(vec![V::Table(vec![V::text(p)])])]);
        let areas = list(4, vec![link("pos_a", "pos_a_pos"), link("pos_b", "pos_b_pos")]);
        let entry = |v| V::Table(vec![V::text("trinity_PlacementRegistry"), v]);
        let found = registered(&file(&V::Table(vec![V::text("placement_data"), V::None, V::None, V::None, V::List(vec![entry(places), entry(areas)])])));
        // The place of the second one is unknown.
        assert_eq!(found.iter().map(|f| (f.name.as_str(), f.area.as_str(), f.at.w_axis.truncate())).collect::<Vec<_>>(), [("pos_a", "t1", Vec3::new(1.0, 2.0, 3.0))]);
    }

    #[test]
    fn scenes_belong_to_the_longest_area() {
        let areas = ["t1", "t1_i011", "t1_i01"].map(str::to_owned);
        assert_eq!(area_of("t1_i011_gimmick", &areas).map(String::as_str), Some("t1_i011"));
        assert_eq!(area_of("t1_bk01", &areas).map(String::as_str), Some("t1"));
        assert_eq!(area_of("t10_a", &areas), None);
        assert_eq!(area_in("spawner_npc_talk_t1_i011_0001", &areas).map(String::as_str), Some("t1_i011"));
        assert_eq!(area_in("spawner_subgift_001", &areas), None);
    }
}
