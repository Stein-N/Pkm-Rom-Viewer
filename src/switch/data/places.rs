//! Maps of Scarlet and Violet: areas of the open worlds and rooms, with
//! everything that the scenes place in them.

use super::paldea::{Areas, FlyPoint, shop_of};
use super::scripts::Scripts;
use super::tables::item_id;
use super::texts::Texts;
use crate::gamedata::Dataset;
use crate::switch::havok::{self, Mesh};
use crate::switch::scene::{self, Entry};
use crate::switch::trpfs::{Trpfs, hash_path, other_ending};
use crate::switch::world::{REGIONS, room, room_scene};
use glam::{Mat4, Vec3};
use rayon::prelude::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

/// Something with a place, before it is known where that belongs
struct Thing {
    /// List of the map it belongs to
    list: &'static str,
    name: String,
    at: Mat4,
    value: Value,
    /// Label and file of what it says
    says: Vec<(String, String, Value)>,
    scripts: Vec<String>,
    /// Scene and object that a door leads to, with the offset there
    leads: Option<(String, String, Vec3)>,
    door: Option<String>,
}

struct Scene {
    name: String,
    things: Vec<Thing>,
    /// Areas: name, shape file and place
    shapes: Vec<(String, String, Mat4)>,
    /// All objects, for doors that lead to them
    spots: Vec<(String, Mat4)>,
    /// Names of the scenes it loads, for lists of events
    includes: Vec<String>,
}

/// Endings of the two editions for all kinds of scene files
const KINDS: [&str; 2] = [".trscn", ".trsog"];

/// Whether a scene belongs to the edition. All scenes exist once for each, most
/// of them with the same contents.
fn own(fs: &Trpfs, hash: u64, name: &str, edition: usize) -> bool {
    let end = |e: usize, k: &str| format!("_{e}{k}");
    // The hashes of the two only show that they belong together, not which is which.
    let twin = KINDS.iter().find_map(|k| Some(other_ending(hash, &end(0, k), &end(1, k))).filter(|h| fs.pack_of_hash(*h).is_some()));
    let Some(twin) = twin else { return true };
    let (Some(mine), Some(other)) = (fs.pack_of_hash(hash), fs.pack_of_hash(twin)) else { return true };
    let pack = &fs.packs[mine as usize].name;
    if mine != other {
        return KINDS.iter().any(|k| pack.ends_with(&format!("{}.trpak", end(edition, k))));
    }
    // Both lie in the pack of a room, which is named after one of its scenes.
    let folders = room_scene(pack).map(|(dir, scene)| [dir.clone(), format!("{dir}{}/", room(scene))]);
    let paths = folders.iter().flatten().map(|dir| hash_path(&format!("{dir}{name}_/{name}{}", end(edition, KINDS[0]))));
    match paths.into_iter().find(|p| *p == hash || *p == twin) {
        Some(p) => p == hash,
        None => hash < twin,
    }
}


fn text<'a>(v: &'a Value, path: &[&str]) -> &'a str {
    path.iter().fold(v, |v, k| &v[*k]).as_str().unwrap_or_default()
}

fn number(v: &Value, path: &[&str]) -> f64 {
    path.iter().fold(v, |v, k| &v[*k]).as_f64().unwrap_or(0.0)
}

fn vector(v: &Value) -> Vec3 {
    Vec3::new(number(v, &["x"]) as f32, number(v, &["y"]) as f32, number(v, &["z"]) as f32)
}

fn round(v: f32) -> f64 {
    (v as f64 * 100.0).round() / 100.0
}

pub fn point(v: Vec3) -> Value {
    json!([round(v.x), round(v.y), round(v.z)])
}

/// Everything of interest in one entry of a scene
fn things(e: &Entry, at: Mat4, above: &[&str], out: &mut Scene) {
    let sheets = e.sheets();
    let name = match e.name() {
        // Settings may lie in a part of their own below the object.
        n if n.ends_with("_property") || n.ends_with("_param") => above.last().copied().unwrap_or(n),
        n => n,
    };
    if !e.name().is_empty() {
        out.spots.push((e.name().to_owned(), at));
    }
    for (kind, v) in &sheets {
        let list = match *kind {
            "event_category_npc" | "event_category_trainer" | "event_category_npc_pokemon" => "people",
            "event_category_item" | "coin_box_symbol_point" | "coin_walk_symbol_point" => "items",
            "hidden_item_repop_data" | "event_category_hidden_item" => "hidden_items",
            "fixed_symbol_point" => "pokemon",
            "raid_point_data" => "raid_dens",
            "event_category_map_change" | "event_category_map_change_hole" | "event_category_map_change_atlantis" | "event_category_bg_elevator_event" => "warps",
            "event_category_bg_event" | "event_category_bg_switch_event" | "event_category_bg_sex_event" => "signs",
            "event_category_pos_event" | "event_category_pos_event_intr" | "event_category_pos_event_once" | "event_category_pos_talk"
            | "event_category_dan_rush" | "event_stopper" | "event_stopper_warp" => "triggers",
            _ => continue,
        };
        // Trainers have both sheets; the general one says less.
        if *kind == "event_category_npc" && sheets.iter().any(|s| s.0 == "event_category_trainer") {
            continue;
        }
        let mut t = Thing { list, name: name.to_owned(), at, value: json!({}), says: Vec::new(), scripts: Vec::new(), leads: None, door: None };
        let mut say = |file: &str, label: &str, more: Value| {
            if !label.is_empty() {
                t.says.push((file.to_owned(), label.to_owned(), more));
            }
        };
        match *kind {
            "event_category_trainer" => {
                let i = &v["trainerinfo"];
                t.value = json!({
                    "trainer": if text(i, &["trid"]).is_empty() { name } else { text(i, &["trid"]) }, "sight": number(i, &["eyeLen"]),
                    "sight_angle": number(i, &["eyeAngleH"]), "movement": text(i, &["moveType"]).to_lowercase(),
                });
            }
            "event_category_item" => {
                t.value = json!({"item": item_id(number(v, &["itemInfo", "itemNo"]) as i64), "quantity": number(v, &["itemInfo", "num"]) as i64});
            }
            "coin_box_symbol_point" | "coin_walk_symbol_point" => {
                t.value = json!({"kind": if kind.contains("box") { "coin_chest" } else { "coin" }, "quantity": number(v, &["firstNum"]) as i64});
            }
            "hidden_item_repop_data" => {
                t.value = json!({"table": text(v, &["itemTableId"]), "chance": number(v, &["repopPercent"]) as i64});
            }
            "fixed_symbol_point" => t.value = json!({"key": text(v, &["tableKey"])}),
            "raid_point_data" => t.value = json!({"number": text(v, &["pointNo"])}),
            "event_category_map_change" | "event_category_map_change_hole" => {
                let i = &v["mapChangeInfo"];
                t.value = json!({"kind": text(i, &["type"]).to_lowercase()});
                if !text(i, &["destScene"]).is_empty() {
                    t.leads = Some((text(i, &["destScene"]).to_owned(), text(i, &["destLocation"]).to_owned(), vector(&i["destOffset"])));
                }
                if !text(i, &["shopId"]).is_empty() {
                    t.door = Some(text(i, &["shopId"]).to_owned());
                }
                if !text(i, &["stopperFlag"]).is_empty() {
                    t.value["closed_by_flag"] = json!(text(i, &["stopperFlag"]));
                }
            }
            "event_category_map_change_atlantis" | "event_category_bg_elevator_event" => {
                t.value = json!({"kind": if kind.contains("elevator") { "elevator" } else { "door" }});
                t.leads = Some((text(v, &["destScene"]).to_owned(), text(v, &["destLocation"]).to_owned(), vector(&v["destOffset"])));
            }
            "event_category_bg_event" => say("bg_event", text(v, &["bgEventInfo", "messageLabel"]), json!({})),
            "event_category_bg_switch_event" => {
                for (k, on) in [("onMessageInfo", true), ("offMessageInfo", false)] {
                    let i = &v["animationSwitchInfo"][k];
                    say(text(i, &["messageFile"]), text(i, &["messageLabel"]), json!({"switched_on": on}));
                }
            }
            "event_category_bg_sex_event" => {
                say("", text(v, &["maleMessageInfo"]), json!({"player": "male"}));
                say("", text(v, &["femaleMessageInfo"]), json!({"player": "female"}));
            }
            "event_stopper" | "event_stopper_warp" => say(text(v, &["messageFile"]), text(v, &["messageLabel"]), json!({})),
            _ => {}
        }
        if *kind == "event_category_npc_pokemon" {
            t.value["kind"] = json!("pokemon");
        }
        say(text(v, &["easyTalkInfo", "messageFile"]), text(v, &["easyTalkInfo", "messageLabel"]), json!({}));
        let scripts = &v["scriptInfo"];
        let general = text(scripts, &["generalScriptId"]);
        t.scripts.extend((!general.is_empty()).then(|| general.to_owned()));
        t.scripts.extend(scripts["scenarioScriptId"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned));
        if list == "people" {
            t.value["model"] = json!(e.template);
            for part in e.children().filter(Entry::is_object) {
                for (kind, v) in part.sheets().into_iter().chain(part.children().filter(Entry::is_object).flat_map(|p| p.sheets())) {
                    match kind {
                        "npc_easytalk" => for c in v["case"].as_array().into_iter().flatten() {
                            t.says.push((text(c, &["message_file"]).to_owned(), text(c, &["message_label"]).to_owned(), json!({"condition": c["condition_id"]})));
                        },
                        "npc_appearances" => {
                            let motion = text(&v, &["motion", "motion"]);
                            if !motion.is_empty() && motion != "DefaultWait" {
                                t.value["motion"] = json!(motion);
                            }
                        }
                        "event_category_popup" => {
                            let label = text(&v, &["message_id"]);
                            if !label.is_empty() {
                                t.says.push(("popup".into(), label.to_owned(), json!({"when": "near"})));
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        out.things.push(t);
    }
    // What one cannot walk through
    for c in e.children().filter(|c| c.kind == "trinity_CollisionComponent" && !out.name.contains("area_col")) {
        let Some(file) = c.data.table(1).and_then(|t| t.table(1)?.str(0)).filter(|f| f.ends_with(".trcol")) else { continue };
        let shape = file.rsplit('/').next().unwrap_or(file).trim_end_matches(".trcol");
        let (scale, ..) = at.to_scale_rotation_translation();
        let mut value = json!({"shape": shape});
        if (scale - 1.0).abs().max_element() > 0.001 {
            value["scale"] = point(scale);
        }
        out.things.push(Thing { list: "collision", name: String::new(), at, value, says: Vec::new(), scripts: Vec::new(), leads: None, door: None });
    }
    // Collision shapes of areas
    if out.name.ends_with("area_collision") || out.name.ends_with("_area_col") {
        let file = e.component("trinity_CollisionComponent").and_then(|c| Some(c.table(1)?.table(1)?.str(0)?.to_owned()));
        if let Some(f) = file.filter(|f| f.ends_with(".trcol")) {
            out.shapes.push((e.name().to_owned(), f, at));
        }
    }
}

fn read(fs: &Trpfs, edition: usize) -> Vec<Scene> {
    let packs: Vec<u32> = (0..fs.packs.len() as u32)
        .filter(|p| fs.packs[*p as usize].name.starts_with("arc/worldscene"))
        .collect();
    let mut found: Vec<(u64, Scene)> = packs.into_par_iter().flat_map_iter(|p| {
        let files = fs.unpack(p).unwrap_or_default();
        let scene = |(h, d): (&u64, &Arc<Vec<u8>>)| {
            let name = scene::name(d).filter(|n| own(fs, *h, n, edition))?;
            let mut s = Scene { name: name.to_owned(), things: Vec::new(), shapes: Vec::new(), spots: Vec::new(), includes: Vec::new() };
            if name.ends_with("_scenario") || name.starts_with("a_") {
                s.includes = scene::included(d).into_iter().map(str::to_owned).collect();
            }
            scene::walk(scene::entries(d), Mat4::IDENTITY, &mut Vec::new(), &mut |e, at, above| things(e, at, above, &mut s));
            (!s.spots.is_empty() || !s.includes.is_empty()).then_some((*h, s))
        };
        files.iter().filter_map(scene).collect::<Vec<_>>()
    }).collect();
    // Always in the same order
    found.sort_by(|a, b| (&a.1.name, a.0).cmp(&(&b.1.name, b.0)));
    found.dedup_by_key(|s| s.0);
    found.into_iter().map(|s| s.1).collect()
}

/// Where the events of a list take place
#[derive(Clone, Debug, PartialEq)]
enum Home {
    Region(usize),
    Room(String),
}

/// Phases of an event, each of which has a scene
const PHASES: [&str; 5] = ["_pre_start", "_main", "_always", "_post_end", "_post_start"];

fn event_of(scene: &str) -> &str {
    PHASES.iter().find_map(|p| scene.strip_suffix(p)).unwrap_or(scene)
}

/// Every world loads the events that happen in it with a list of its own. The
/// lists of a room begin with its name. Another list has the events of all worlds.
fn homes<'a>(lists: impl Iterator<Item = (&'a str, &'a [String])>, room: &dyn Fn(&str) -> Option<String>) -> HashMap<&'a str, Vec<Home>> {
    let mut out: HashMap<&str, Vec<Home>> = HashMap::new();
    for (name, events) in lists {
        let has = |start: &str| events.iter().any(|e| e.starts_with(start));
        let home = match room(name) {
            Some(r) => Home::Room(r),
            // The stories of Kitakami and the academy
            _ if name == "event_scenario" => match (has("sdc01"), has("sdc02")) {
                (true, true) => continue,
                (true, false) => Home::Region(1),
                (false, true) => Home::Region(2),
                (false, false) => Home::Region(0),
            },
            _ => continue,
        };
        for e in events {
            let list = out.entry(e.as_str()).or_default();
            if !list.contains(&home) {
                list.push(home.clone());
            }
        }
    }
    out
}

/// Region of a scene by its name: 1 for Kitakami, 2 for the terrarium
fn region_of(name: &str) -> Option<usize> {
    let starts = |l: &[&str]| l.iter().any(|w| name.starts_with(w));
    match () {
        _ if starts(&["sdc01", "s1_", "su1_"]) || name.contains("_su1") => Some(1),
        _ if starts(&["sdc02", "s2_", "su2_", "bb_"]) || name.contains("_su2") => Some(2),
        _ => None,
    }
}

/// Area of an open world with its shape
struct Ground {
    name: String,
    region: usize,
    mesh: Mesh,
    /// Smaller areas lie inside of the main ones.
    rank: usize,
    low: Vec3,
    high: Vec3,
}

/// Meters between the things in a room and its walls
const MARGIN: f32 = 2.0;
/// Rooms are smaller than this many meters.
const NEAR: f32 = 400.0;
/// Length of the beginning that names of scenes in the same town share: "town_t02"
const TOWN: usize = 8;
/// Main areas that consist of water
const SEAS: [&str; 4] = ["a_w24", "a_w25", "a_w26", "a_w27"];

/// Inner name and title of the open worlds in the order of the regions
pub const WORLDS: [(&str, &str); 3] = [("paldea", "Paldea"), ("kitakami", "Kitakami"), ("blueberry", "Blaubeer-Terrarium")];

#[allow(clippy::too_many_arguments)]
/// Reads all maps. `fixed` are the Pokémon that stand at certain points.
pub fn maps(fs: &Trpfs, edition: usize, areas: &Areas, fixed: &HashMap<String, Value>, mut scripts: Option<&mut Scripts>, pictures: &dyn Fn(&str) -> bool, flights: Vec<FlyPoint>, texts: &mut Texts, out: &mut Dataset) {
    let scenes = read(fs, edition);
    let grounds: Vec<Ground> = scenes.par_iter().filter(|s| s.name == "resident_area_collision").flat_map_iter(|s| {
        let region = match () {
            _ if s.shapes.iter().any(|a| a.0.starts_with("a_su01")) => 1,
            _ if s.shapes.iter().any(|a| a.0.starts_with("a_su02")) => 2,
            _ => 0,
        };
        s.shapes.iter().filter_map(move |(name, file, at)| {
            let mut mesh = havok::mesh(&fs.read(file).ok()?).ok()?;
            mesh.vertices.iter_mut().for_each(|v| *v = at.transform_point3(*v));
            let (low, high) = mesh.bounds()?;
            let rank = match areas.get(name).map(|a| a.kind) {
                Some("main") => 3,
                Some("sub") => 2,
                _ => 1,
            };
            Some(Ground { name: name.clone(), region, mesh, rank, low, high })
        }).collect::<Vec<_>>()
    }).collect();
    let mut maps: BTreeMap<String, Value> = BTreeMap::new();
    let mut titles: HashMap<String, String> = HashMap::new();
    for (i, (id, name)) in WORLDS.iter().enumerate() {
        maps.insert((*id).to_owned(), json!({"unit": "meters", "environment": "world", "place": name, "world_view": format!("region#{i}")}));
        titles.insert((*id).to_owned(), (*name).to_owned());
    }
    for a in areas.values() {
        let mut v = a.value.clone();
        v["unit"] = json!("meters");
        if let Some(g) = grounds.iter().find(|g| g.name == a.inner) {
            v["bounds"] = json!({"min": point(g.low), "max": point(g.high)});
            v["part_of"] = json!(format!("map/{}", WORLDS[g.region].0));
        }
        titles.insert(a.inner.clone(), a.name.clone());
        maps.insert(a.inner.clone(), v);
    }
    // The smallest area around a point of an open world
    let around = |region: Option<usize>, p: Vec3| -> Option<(&str, usize)> {
        let fits = |g: &&Ground| region.is_none_or(|r| r == g.region) && p.x >= g.low.x && p.x <= g.high.x && p.z >= g.low.z && p.z <= g.high.z
            // Flat outlines count at any height, caves only inside.
            && (g.high.y - g.low.y < 1.0 || p.y >= g.low.y - 5.0 && p.y <= g.high.y + 5.0) && g.mesh.covers(p.x, p.z);
        grounds.iter().filter(fits).min_by(|a, b| (a.rank, (a.high.x - a.low.x) * (a.high.z - a.low.z)).partial_cmp(&(b.rank, (b.high.x - b.low.x) * (b.high.z - b.low.z))).unwrap_or(std::cmp::Ordering::Equal)).map(|g| (g.name.as_str(), g.region))
    };
    let named = |scene: &str| -> Option<String> {
        if !scene.starts_with("a_") {
            return None;
        }
        // The longest name of an area that the scene starts with, or the room itself
        let known = areas.keys().filter(|a| scene.strip_prefix(a.as_str()).is_some_and(|r| r.is_empty() || r.starts_with('_'))).max_by_key(|a| a.len());
        let room = room(scene);
        Some(known.filter(|k| k.len() >= room.len() || areas.get(*k).is_some_and(|a| a.kind == "inside" || a.kind == "dungeon")).cloned().unwrap_or_else(|| room.to_owned()))
    };
    // Rooms reach as far as the things in their own scenes. Models with their
    // place in the vertices are at zero and say nothing.
    let mut extents: HashMap<String, (Vec3, Vec3)> = HashMap::new();
    for s in scenes.iter().filter(|s| s.name.starts_with("a_")) {
        let points = s.spots.iter().map(|(_, at)| at.w_axis.truncate()).filter(|p| p.is_finite() && *p != Vec3::ZERO);
        if let (Some((lo, hi)), Some(id)) = (points.map(|p| (p, p)).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))), named(&s.name)) {
            extents.entry(id).and_modify(|e| *e = (e.0.min(lo), e.1.max(hi))).or_insert((lo, hi));
        }
    }
    let homes = homes(scenes.iter().map(|s| (s.name.as_str(), s.includes.as_slice())), &named);
    let place = |s: &Scene, p: Vec3| -> String {
        if let Some(room) = named(&s.name) {
            return room;
        }
        let event = || format!("scene.{}", s.name);
        let own = homes.get(event_of(&s.name)).map_or(&[][..], Vec::as_slice);
        // One of the rooms that load the event, if it is the only one there
        let mut inside = own.iter().filter_map(|h| match h {
            Home::Room(r) => extents.get(r).filter(|e| holds(e, p)).map(|_| r),
            Home::Region(_) => None,
        });
        if let (Some(r), None) = (inside.next(), inside.next()) {
            return r.clone();
        }
        let mut regions = own.iter().filter_map(|h| if let Home::Region(r) = h { Some(*r) } else { None });
        let region = match (regions.next(), regions.next()) {
            // Paldea needs no care for overlaps, its rooms do.
            (Some(0), None) if p.length() >= NEAR => return around(Some(0), p).map_or(WORLDS[0].0, |a| a.0).to_owned(),
            (Some(0), None) => None,
            (Some(r), None) => Some(r),
            _ => region_of(&s.name),
        };
        // Events in rooms have coordinates of their own. Around the origin of
        // Paldea there is only water.
        if region.is_none() && p.length() < NEAR {
            return event();
        }
        // Coordinates of the regions overlap, so the name of the scene comes first.
        let found = around(region.or(Some(0)), p);
        let found = match (region, found) {
            (None, None) => around(None, p),
            // A name of the story of a region, but a place in Paldea. Near the
            // origin it is in a room.
            (Some(_), None) if p.length() >= NEAR => around(Some(0), p),
            // Nobody stands on the open sea if there is land in another region.
            (None, Some((name, _))) if SEAS.contains(&name) => (1..WORLDS.len()).find_map(|r| around(Some(r), p)).or(found),
            _ => found,
        };
        match found {
            Some((name, _)) => name.to_owned(),
            None if p.length() < NEAR || region.is_none() && p.x < 0.0 => event(),
            None => WORLDS[region.unwrap_or(0)].0.to_owned(),
        }
    };
    let mut spots: HashMap<(&str, &str), (usize, Mat4)> = HashMap::new();
    for (i, s) in scenes.iter().enumerate() {
        for (name, at) in &s.spots {
            spots.entry((s.name.as_str(), name.as_str())).or_insert((i, *at));
        }
    }
    // Doors may name a neighbouring scene of the one they lie in.
    let mut all: HashMap<&str, Vec<(usize, Mat4)>> = HashMap::new();
    for (i, s) in scenes.iter().enumerate() {
        s.spots.iter().for_each(|(name, at)| all.entry(name).or_default().push((i, *at)));
    }
    let near = |scene: &str, spot: &str| -> Option<(usize, Mat4)> {
        let same = |i: usize| scenes[i].name.bytes().zip(scene.bytes()).take_while(|(a, b)| a == b).count();
        let list = all.get(spot)?;
        let best = list.iter().map(|l| same(l.0)).max()?;
        let mut close = list.iter().filter(|l| same(l.0) == best);
        let first = close.next()?;
        // The scene has to be a part of the same town, unless there is only one object.
        let sure = list.len() == 1 || best >= TOWN && close.all(|l| l.1.w_axis.distance(first.1.w_axis) < 1.0);
        sure.then_some(*first)
    };
    let rooms: HashSet<String> = scenes.iter().filter_map(|s| named(&s.name)).chain(areas.keys().cloned()).collect();
    let mut lost = Vec::new();
    for s in &scenes {
        for t in &s.things {
            // Templates lie at the origin and stand nowhere.
            let position = t.at.transform_point3(Vec3::ZERO);
            if position == Vec3::ZERO && t.name == s.name {
                continue;
            }
            let id = place(s, position);
            let map = format!("map/{id}");
            let v = maps.entry(id.clone()).or_insert_with(|| json!({"unit": "meters", "environment": if id.starts_with("scene.") { "event" } else { "room" }}));
            let count = v[t.list].as_array().map_or(0, Vec::len);
            let who = format!("{}/{count}", match t.list { "people" => "person", "signs" => "sign", "triggers" => "trigger", l => l });
            let mut e = t.value.clone();
            if t.list == "collision" {
                e["position"] = point(position);
                e["rotation"] = json!(round(scene::heading(&t.at)));
                push(v, t.list, e);
                continue;
            }
            e["number"] = json!(count);
            e["inner_name"] = json!(t.name);
            e["position"] = point(position);
            e["rotation"] = json!(round(scene::heading(&t.at)));
            e["scene"] = json!(s.name);
            if t.list == "raid_dens" {
                e["den"] = t.value["number"].clone();
            }
            if let Some(id) = e["trainer"].as_str().map(|t| format!("trainer/{t}")) {
                if out.get(&id).is_some() { e["trainer"] = json!(id) } else { lost.push(id) }
            }
            if t.list == "pokemon" {
                let Some(p) = e["key"].as_str().and_then(|k| fixed.get(k)) else { continue };
                p.as_object().into_iter().flatten().for_each(|(k, v)| e[k] = v.clone());
            }
            if t.list == "hidden_items" && let Some(table) = e["table"].as_str() {
                let part = match region_of(&s.name) { Some(1) => "su1.", Some(2) => "su2.", _ if s.name.ends_with("_lc") => "lc.", _ => "" };
                let id = format!("reward/hidden.{part}{table}");
                e["table"] = if out.get(&id).is_some() { json!(id) } else { Value::Null };
            }
            let mut said = Vec::new();
            for (file, label, more) in &t.says {
                let place = if file.is_empty() { texts.place(label) } else { texts.place_in(file, label) };
                let Some(p) = place else { continue };
                let id = texts.used(p, &map, &who);
                if !id.is_null() {
                    let mut line = more.clone();
                    line["text"] = id;
                    said.push(line);
                }
            }
            match &said[..] {
                [] => {}
                [one] if one.as_object().is_some_and(|o| o.len() == 1) => e["text"] = one["text"].clone(),
                _ => e["talks"] = json!(said),
            }
            let mut found = Vec::new();
            for event in &t.scripts {
                if let Some(id) = scripts.as_ref().and_then(|s| s.id(event)) {
                    found.push(id);
                }
                if let Some(s) = scripts.as_mut() {
                    s.used(event, &map, &who);
                }
            }
            match &found[..] {
                [] if t.scripts.is_empty() => {}
                // Not in the program under this name
                [] => e["script_name"] = json!(t.scripts.join(", ")),
                [one] => e["script"] = json!(one),
                l => e["scripts"] = json!(l),
            }
            if let Some((scene, spot, offset)) = &t.leads {
                let found = spots.get(&(scene.as_str(), spot.as_str())).copied().or_else(|| near(scene, spot));
                match found {
                    Some((i, at)) => {
                        let to = at.transform_point3(Vec3::ZERO);
                        // The offset turns with the door.
                        let turned = at.transform_vector3(*offset).normalize_or_zero() * offset.length();
                        e["to_map"] = json!(format!("map/{}", place(&scenes[i], to)));
                        e["to_position"] = point(to + turned);
                    }
                    // At least the room is known.
                    None if named(scene).is_some_and(|r| rooms.contains(&r)) => {
                        e["to_map"] = json!(named(scene).map(|r| format!("map/{r}")));
                        e["to_position"] = Value::Null;
                    }
                    None => {
                        e["to_map"] = Value::Null;
                        e["to_scene"] = json!(scene);
                        lost.push(format!("{scene}/{spot}"));
                    }
                }
            }
            if let Some(d) = &t.door {
                match shop_of(d, out) {
                    Some(id) => e["shop"] = json!(id),
                    None => e["shop_name"] = json!(d),
                }
            }
            push(v, t.list, e);
        }
    }
    for (r, (id, _)) in REGIONS.iter().zip(WORLDS) {
        if let (Some((lo, hi)), Some(v)) = (r.extent(fs), maps.get_mut(id)) {
            v["bounds"] = json!({"min": [lo[0], 0.0, lo[1]], "max": [hi[0], 0.0, hi[1]]});
        }
    }
    // Rooms are as large as their collision, or as what is in them.
    for s in scenes.iter().filter(|s| s.name.starts_with("a_") && s.name.ends_with("_area_col")) {
        let Some(v) = maps.get_mut(room(&s.name)).filter(|v| v["bounds"].is_null()) else { continue };
        let mesh = |(_, file, at): &(String, String, Mat4)| {
            let m = havok::mesh(&fs.read(file).ok()?).ok()?;
            m.vertices.iter().map(|p| at.transform_point3(*p)).map(|p| (p, p)).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
        };
        if let Some((lo, hi)) = s.shapes.iter().filter_map(mesh).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))) {
            v["bounds"] = json!({"min": point(lo), "max": point(hi)});
        }
    }
    fly_points(flights, &|scene, name| spots.get(&(scene, name)).map(|s| s.1.w_axis.truncate()), &mut maps);
    // The outline of a room may leave out some of the things in it, such as
    // the edges of a cave, and some rooms have none.
    for (id, (lo, hi)) in &extents {
        let Some(v) = maps.get_mut(id).filter(|v| v["part_of"].is_null()) else { continue };
        let (lo, hi) = match corners(&v["bounds"]) {
            Some((a, b)) => (a.min(*lo), b.max(*hi)),
            None => (*lo - MARGIN, *hi + MARGIN),
        };
        v["bounds"] = json!({"min": point(lo), "max": point(hi)});
    }
    // Maps inside of others, and where they are
    for (id, mut v) in maps {
        if pictures(&format!("map/{id}")) {
            v["picture"] = json!(format!("map/{id}"));
            if !WORLDS.iter().any(|w| w.0 == id) {
                v["world_view"] = json!(format!("room/{id}"));
            }
        }
        let title = titles.get(&id).cloned().unwrap_or_else(|| id.trim_start_matches("scene.").to_owned());
        for list in ["people", "warps", "signs", "triggers", "items", "hidden_items", "pokemon", "raid_dens", "collision"] {
            if v[list].is_null() {
                v[list] = json!([]);
            }
        }
        v["inner_name"] = json!(id);
        out.add("maps", format!("map/{id}"), title, v);
    }
    lost.sort();
    lost.dedup();
    if !lost.is_empty() {
        out.notes.push(format!("{} Verweise auf Karten führen ins Leere: {}", lost.len(), lost.iter().take(5).cloned().collect::<Vec<_>>().join(", ")));
    }
}

/// Whether a point lies in a box, with some room for walls
fn holds((lo, hi): &(Vec3, Vec3), p: Vec3) -> bool {
    p.cmpge(*lo - 2.0 * MARGIN).all() && p.cmple(*hi + 2.0 * MARGIN).all()
}

fn corners(bounds: &Value) -> Option<(Vec3, Vec3)> {
    let end = |k: &str| Some(Vec3::new(bounds[k][0].as_f64()? as f32, bounds[k][1].as_f64()? as f32, bounds[k][2].as_f64()? as f32));
    Some((end("min")?, end("max")?))
}

fn push(map: &mut Value, list: &str, e: Value) {
    match map[list].as_array_mut() {
        Some(l) => l.push(e),
        None => map[list] = json!([e]),
    }
}

/// Adds the places one can fly to. An icon may be at an object of a scene,
/// and without either its place stays open.
fn fly_points(points: Vec<FlyPoint>, spot: &dyn Fn(&str, &str) -> Option<Vec3>, maps: &mut BTreeMap<String, Value>) {
    for p in points {
        let Some(map) = WORLDS.get(p.region).and_then(|w| maps.get_mut(w.0)) else { continue };
        let object = p.object.as_ref().and_then(|(scene, name)| spot(scene, name)).map(|v| v + p.offset);
        let mut v = p.value;
        v.insert("position".into(), p.at.or(object).map_or(Value::Null, point));
        push(map, "fly_points", Value::Object(v));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_belong_to_the_world_that_loads_them() {
        let list = |l: &[&str]| l.iter().map(|e| (*e).to_owned()).collect::<Vec<_>>();
        let (all, paldea) = (list(&["sdc01_0010", "sdc02_0010", "s1_sub_004", "s2_sub_013"]), list(&["s1_sub_004", "s2_sub_013"]));
        let (kitakami, zero) = (list(&["sdc01_0010", "s1_sub_010"]), list(&["s2_sub_013"]));
        let lists = [("event_scenario", all.as_slice()), ("event_scenario", &paldea), ("event_scenario", &kitakami), ("a_w23_field_scenario", &zero), ("other", &all)];
        let found = homes(lists.into_iter(), &|n| n.starts_with("a_").then(|| "a_w23_field".to_owned()));
        assert_eq!(found.get("s1_sub_004"), Some(&vec![Home::Region(0)]));
        assert_eq!(found.get("s1_sub_010"), Some(&vec![Home::Region(1)]));
        assert_eq!(found.get("s2_sub_013"), Some(&vec![Home::Region(0), Home::Room("a_w23_field".into())]));
        // Only in the list of everything
        assert_eq!(found.get("sdc02_0010"), None);
        let room = (Vec3::ZERO, Vec3::splat(10.0));
        assert!(holds(&room, Vec3::new(12.0, 0.0, -3.0)) && !holds(&room, Vec3::new(20.0, 0.0, 0.0)));
        assert_eq!(corners(&json!({"min": [0, 1, 2], "max": [3, 4, 5]})), Some((Vec3::new(0.0, 1.0, 2.0), Vec3::new(3.0, 4.0, 5.0))));
        assert_eq!((event_of("s1_sub_004_pre_start"), event_of("world_npc")), ("s1_sub_004", "world_npc"));
    }

    #[test]
    fn fly_points_use_the_icon_or_an_object() {
        let point = |at, object: Option<&str>| FlyPoint { region: 0, value: Default::default(), at, object: object.map(|o| ("landing".to_owned(), o.to_owned())), offset: Vec3::Y };
        let mut maps = BTreeMap::from([("paldea".to_owned(), json!({}))]);
        let points = vec![point(Some(Vec3::new(1.0, 2.0, -3.0)), Some("a")), point(None, Some("a")), point(None, None)];
        fly_points(points, &|s, n| (s == "landing" && n == "a").then_some(Vec3::new(5.0, 0.0, -6.0)), &mut maps);
        let list: Vec<&Value> = maps["paldea"]["fly_points"].as_array().unwrap().iter().map(|p| &p["position"]).collect();
        assert_eq!(list, [&json!([1.0, 2.0, -3.0]), &json!([5.0, 1.0, -6.0]), &Value::Null]);
    }

    #[test]
    fn scenes_belong_to_rooms_and_regions() {
        assert_eq!(["sdc01_0130_always", "world_su2_item", "s2_sub_001", "common_0065", "world_npc"].map(region_of), [Some(1), Some(2), Some(2), None, None]);
    }
}
