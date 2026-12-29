//! What is on the maps of the seventh generation, their wild Pokémon, and the
//! Pokémon and shops that are in tables of their own. Positions become meters.

use super::files::{Files, Members, Pair, find_in};
use super::islands::{self, Islands, entries, things};
use super::scripts::Scripts;
use super::tables::{Index, item_id, move_id, pokemon_id, ultra_tutors};
use super::texts::{STORY, SYSTEM, Texts};
use super::super::alola_world::{METER, extent, ground, walls};
use super::super::gf::{self, Parts};
use super::super::rom::{Garc, Rom, package};
use crate::bytes::Bytes;
use crate::cast::readable;
use crate::gamedata::Dataset;
use glam::Vec3;
use rayon::prelude::*;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Lists with the things of an area, by their place, and the size of an entry
const EVENTS: (usize, usize) = (0, 60);
const PEOPLE: (usize, usize) = (1, 120);
const WARPS: (usize, usize) = (2, 88);
const TRIGGERS: (usize, usize) = (3, 60);
const OBJECTS: (usize, usize) = (4, 56);
const GRASS: (usize, usize) = (6, 28);
const TRAINERS: (usize, usize) = (7, 84);
const AMBUSHES: (usize, usize) = (8, 76);
const ITEMS: (usize, usize) = (10, 64);
const BERRIES: (usize, usize) = (11, 68);
const FISHING: (usize, usize) = (12, 88);

const STATS: [&str; 6] = ["hp", "attack", "defense", "special_attack", "special_defense", "speed"];

/// Numbers of variables start here, flags are below.
const VARIABLES: u32 = 0x4000;

fn round(v: f32) -> Value {
    json!((f64::from(v) * 100.0).round() / 100.0)
}

fn point(v: Vec3) -> Value {
    v.to_array().iter().map(|x| round(*x)).collect()
}

/// Entries of a list for a zone
fn list<'a>(all: &'a [Vec<&'a [u8]>], (kind, size): (usize, usize), part: usize) -> Vec<&'a [u8]> {
    all.get(kind).and_then(|l| l.get(part)).map(|d| entries(d, size).collect()).unwrap_or_default()
}

/// Position and turn of something
fn spot(e: &[u8], number: usize) -> Option<Map<String, Value>> {
    let (at, turn) = islands::place(e)?;
    let mut m = Map::new();
    m.insert("number".into(), json!(number));
    m.insert("position".into(), point(at * METER));
    m.insert("rotation".into(), round((turn.to_degrees() + 360.0) % 360.0));
    // Either a flag that hides it, or a variable and the value it needs
    match e.u32_at(0x24).unwrap_or(0) {
        0 => {}
        variable @ VARIABLES.. => _ = (m.insert("variable".into(), json!(variable)), m.insert("value".into(), json!(e.u32_at(0x28).unwrap_or(0)))),
        flag => _ = m.insert("event_hides".into(), json!(flag)),
    }
    Some(m)
}

/// Names of the models of an area, by the number that its objects have
fn objects(d: &[u8]) -> HashMap<u32, String> {
    let files = package(d).map(|p| p.1).unwrap_or_default();
    let named = |f: &&[u8]| {
        let number = package(f)?.1.first()?.u16_at(0).ok()?;
        let mut parts = Parts::default();
        gf::collect(f, &mut parts);
        Some((u32::from(number), parts.models.first()?.name()))
    };
    files.iter().filter_map(named).collect()
}

/// What an object is that one can use, by the name of its model
fn object_kind(model: &str) -> &'static str {
    match model {
        m if m.contains("_board") || m.contains("_sign") => "sign",
        "com_bm_itemspecial04" => "zygarde_cell",
        "com_bm_itemspecial03" => "zygarde_core",
        "com_bm_itemspecial08" => "totem_sticker",
        _ => "object",
    }
}

// ------------------------------------------------------------------- wild Pokémon

/// Percent with which each of the lists for allies comes
const CALLS: [u32; 7] = [1, 1, 1, 10, 10, 10, 67];
/// Sizes: one table, and the whole file with day and night behind an empty word
const TABLE: usize = 0x164;

fn species(v: u32) -> Option<Map<String, Value>> {
    let id = pokemon_id((v & 0x7FF) as usize);
    if id.is_null() {
        return None;
    }
    let mut m = Map::new();
    m.insert("pokemon".into(), id);
    match v >> 11 & 31 {
        0 => {}
        31 => _ = m.insert("form".into(), json!("varies")),
        30 => _ = m.insert("form".into(), json!("random")),
        f => _ = m.insert("form".into(), json!(f)),
    }
    Some(m)
}

/// Pokémon of a table with their chance, whom they call for help, and who comes in rain,
/// hail or a sandstorm
fn slots(d: &[u8]) -> (Vec<Value>, Vec<Value>) {
    let [low, high] = [0, 1].map(|k| d.get(k).copied().unwrap_or(0));
    let entry = |set: usize, k: usize| d.u32_at(12 + 40 * set + 4 * k).unwrap_or(0);
    let list = (0..10).filter_map(|k| {
        let chance = d.get(2 + k).copied().filter(|c| *c > 0)?;
        let mut m = species(entry(0, k))?;
        (m.insert("min_level".into(), json!(low)), m.insert("max_level".into(), json!(high)), m.insert("chance".into(), json!(chance)));
        let mut calls: Vec<Map<String, Value>> = Vec::new();
        for (set, chance) in CALLS.iter().enumerate() {
            let Some(mut ally) = species(entry(set + 1, k)) else { continue };
            // The same one several times
            match calls.iter_mut().find(|c| c.get("pokemon") == ally.get("pokemon") && c.get("form") == ally.get("form")) {
                Some(c) => c["chance"] = json!(c["chance"].as_u64().unwrap_or(0) + u64::from(*chance)),
                None => {
                    ally.insert("chance".into(), json!(chance));
                    calls.push(ally);
                }
            }
        }
        if !calls.is_empty() {
            m.insert("calls".into(), json!(calls));
        }
        Some(Value::Object(m))
    }).collect();
    let weather = (0..6).filter_map(|k| {
        let mut m = species(d.u32_at(TABLE - 24 + 4 * k).unwrap_or(0))?;
        // Two places for each kind of weather
        m.insert("weather".into(), json!(["rain", "hail", "sandstorm"][k / 2]));
        Some(Value::Object(m))
    }).collect();
    (list, weather)
}

/// Lists for day and night, or a single one if they are the same
fn wild(d: &[u8], method: &str) -> Vec<Value> {
    let [day, night] = [4, 4 + TABLE].map(|at| d.get(at..at + TABLE).unwrap_or(&[]));
    // Unused tables have Pikipek in every place, or in all of those for the weather.
    const FILLER: u32 = 731;
    let is_unused = |t: &[u8]| (0..6).all(|k| t.u32_at(TABLE - 24 + 4 * k).is_ok_and(|s| s == FILLER));
    if day.first().is_none_or(|level| *level == 0) || is_unused(day) {
        return Vec::new();
    }
    let area = |t: &[u8], time: Value| {
        let (slots, weather) = slots(t);
        let mut v = json!({"method": method, "time": time, "rate": null, "slots": slots});
        if !weather.is_empty() {
            v["weather_calls"] = weather.into();
        }
        // Also covers those without anything
        let filler = pokemon_id(FILLER as usize);
        Some(v).filter(|v| v["slots"].as_array().is_some_and(|s| !s.iter().all(|s| s["pokemon"] == filler)))
    };
    if day == night { area(day, Value::Null).into_iter().collect() } else { [area(day, json!("day")), area(night, json!("night"))].into_iter().flatten().collect() }
}

/// How one meets the Pokémon of a table by its first number
fn method(d: &[u8]) -> &'static str {
    match d.u32_at(0).unwrap_or(0) {
        0 => "grass",
        1 => "flowers",
        2 | 8 => "cave",
        3 => "sand",
        4 => "water",
        6 => "fishing",
        _ => "other",
    }
}

/// Tables that the things of a zone name, with how one meets them
fn tables_of(all: &[Vec<&[u8]>], part: usize) -> Vec<(usize, Option<&'static str>)> {
    let word = |e: &[u8], at: usize| e.u32_at(at).unwrap_or(u32::MAX) as usize;
    let mut out: Vec<(usize, Option<&'static str>)> = Vec::new();
    out.extend(list(all, GRASS, part).iter().map(|e| (word(e, 4), None)));
    out.extend(list(all, AMBUSHES, part).iter().map(|e| (word(e, 0x34), Some("ambush"))));
    out.extend(list(all, BERRIES, part).iter().map(|e| (word(e, 0x28), Some("berry_pile"))));
    for e in list(all, FISHING, part) {
        out.push((word(e, 0x34), Some("fishing")));
        // The upper half is the chance that the spot is a good one.
        if e.u16_at(0x32).is_ok_and(|n| n > 0) {
            out.push((word(e, 0x40), Some("fishing_bubbles")));
        }
    }
    let mut seen = HashSet::new();
    out.retain(|t| seen.insert(*t));
    out
}

// ------------------------------------------------------------------------- maps

/// Things of all areas by their number, before they become records
struct Area {
    things: Vec<u8>,
    wild: Vec<u8>,
    objects: HashMap<u32, String>,
}

struct Warp {
    to: (usize, u32),
    /// Where one stands after coming from the other side
    at: Vec3,
}

/// Everything that the records of the maps need
pub struct Context<'a> {
    pub rom: &'a Rom,
    pub islands: &'a Islands,
    pub index: &'a Index,
    pub paths: &'a HashSet<&'a str>,
    /// Archive with the models of people, by their number, and what models are the same as others
    pub models: Option<String>,
    pub same: &'a HashMap<String, String>,
    pub songs: &'a dyn Fn(u32) -> Value,
}

/// Scripts of all zones: the one with what things start, and the one that sets them up
pub fn scripts_of(rom: &Rom, islands: &Islands) -> Vec<(usize, bool, Vec<u8>)> {
    let Ok(areas) = Garc::parse(rom.data(islands.at.areas)) else { return Vec::new() };
    let mut out = Vec::new();
    for (z, zone) in islands.zones.iter().enumerate().filter(|z| z.1.area != usize::MAX) {
        for (what, setup) in [(islands::SCRIPTS, false), (islands::SETUPS, true)] {
            let d = areas.get(zone.area * islands::PER_AREA + what);
            let Some(s) = package(&d).and_then(|p| p.1.get(zone.part).copied()).filter(|s| s.len() > 16) else { continue };
            // The file goes on with zeros.
            let end = s.u32_at(0).map_or(s.len(), |n| (n as usize).min(s.len()));
            out.push((z, setup, s[..end].to_vec()));
        }
    }
    out
}

pub fn write(c: &Context, scripts: &mut Scripts, texts: &mut Texts, out: &mut Dataset) {
    let Ok(archive) = Garc::parse(c.rom.data(c.islands.at.areas)) else { return };
    let numbers: BTreeSet<usize> = c.islands.zones.iter().map(|z| z.area).filter(|a| *a != usize::MAX).collect();
    let areas: BTreeMap<usize, Area> = numbers.into_par_iter().map(|a| {
        let get = |what: usize| archive.get(a * islands::PER_AREA + what).into_owned();
        (a, Area { things: get(islands::THINGS), wild: get(islands::WILD), objects: objects(&get(islands::OBJECTS)) })
    }).collect();
    let lists: BTreeMap<usize, Vec<Vec<&[u8]>>> = areas.iter().map(|(n, a)| (*n, things(&a.things))).collect();
    let empty = Vec::new();
    let of = |area: usize| lists.get(&area).unwrap_or(&empty);

    let mut warps: HashMap<(usize, u32), Warp> = HashMap::new();
    for (z, zone) in c.islands.zones.iter().enumerate() {
        for e in list(of(zone.area), WARPS, zone.part) {
            let word = |at: usize| e.u32_at(at).unwrap_or(0);
            let at = Vec3::from([0x3C, 0x40, 0x44].map(|at| e.f32_at(at).unwrap_or(0.0)));
            warps.insert((z, word(0x2C)), Warp { to: (e.u16_at(0x36).unwrap_or(0) as usize, word(0x30)), at: at * METER });
        }
    }
    // Tables that nothing names belong to the first zone of their area.
    let mut used: HashMap<usize, HashSet<usize>> = HashMap::new();
    for zone in &c.islands.zones {
        used.entry(zone.area).or_default().extend(tables_of(of(zone.area), zone.part).into_iter().map(|t| t.0));
    }

    let empty = c.islands.empty.iter().filter(|e| **e).count();
    if empty > 0 {
        out.notes.push(format!("{empty} Karten ohne jeden Inhalt sind Platzhalter des Spiels und fehlen."));
    }
    for (z, zone) in c.islands.zones.iter().enumerate().filter(|z| !c.islands.empty[z.0]) {
        let own = of(zone.area);
        let word = |e: &[u8], at: usize| e.u32_at(at).unwrap_or(0);
        let script = |e: &[u8], at: usize| u16::try_from(word(e, at)).unwrap_or(0);
        // Objects by their number, which what one does with them has as well
        let models: HashMap<u32, &String> = list(own, OBJECTS, zone.part).into_iter().filter_map(|e| Some((word(e, 0x2C), areas.get(&zone.area)?.objects.get(&word(e, 0x30))?))).collect();

        let mut people: Vec<Value> = Vec::new();
        let model = |n: usize| {
            let path = format!("{}#{n}.0", c.models.as_ref()?);
            if c.paths.contains(path.as_str()) { Some(path) } else { c.same.get(&path).cloned() }
        };
        for (kind, look, does) in [(PEOPLE, 0x34, 0x38), (TRAINERS, 0x30, 0x34)] {
            for e in list(own, kind, zone.part) {
                let n = people.len();
                let Some(mut v) = spot(e, n) else { continue };
                let (look, number) = (word(e, look), script(e, does));
                v.insert("sprite_number".into(), json!(look));
                if let Some(path) = model(look as usize) {
                    v.insert("model".into(), json!(path));
                }
                if kind == PEOPLE {
                    v.insert("movement".into(), json!(format!("movement_{}", word(e, 0x30))));
                }
                v.insert("script".into(), scripts.used(number, z, &format!("person/{n}")));
                if let Some(t) = scripts.trainer(number) {
                    v.insert("trainer".into(), t);
                }
                people.push(Value::Object(v));
            }
        }

        let exits: Vec<Value> = list(own, WARPS, zone.part).into_iter().enumerate().filter_map(|(i, e)| {
            let mut v = spot(e, i)?;
            let to = warps.get(&(z, word(e, 0x2C)))?.to;
            v.insert("to_map".into(), if to.0 < c.islands.zones.len() { json!(format!("map/{}", to.0)) } else { Value::Null });
            if let Some(target) = warps.get(&to) {
                v.insert("to_position".into(), point(target.at));
            }
            Some(Value::Object(v))
        }).collect();

        let (mut triggers, mut signs): (Vec<Value>, Vec<Value>) = (Vec::new(), Vec::new());
        for e in list(own, EVENTS, zone.part) {
            let n = triggers.len();
            let Some(mut v) = spot(e, n) else { continue };
            v.insert("kind".into(), json!("event"));
            v.insert("script".into(), scripts.used(script(e, 0x2C), z, &format!("trigger/{n}")));
            triggers.push(Value::Object(v));
        }
        // Those without a script are only there to be seen.
        for e in list(own, TRIGGERS, zone.part).into_iter().filter(|e| word(e, 0x30) != 0) {
            let model = models.get(&word(e, 0x2C));
            let kind = model.map_or("script", |m| object_kind(m));
            let (to, name) = if kind == "sign" { (&mut signs, "sign") } else { (&mut triggers, "trigger") };
            let n = to.len();
            let Some(mut v) = spot(e, n) else { continue };
            if kind != "sign" {
                v.insert("kind".into(), json!(kind));
            }
            if let Some(m) = model {
                v.insert("object".into(), json!(m));
            }
            v.insert("script".into(), scripts.used(script(e, 0x30), z, &format!("{name}/{n}")));
            to.push(Value::Object(v));
        }
        for (kind, name) in [(FISHING, "fishing"), (BERRIES, "berry_tree"), (AMBUSHES, "ambush")] {
            for e in list(own, kind, zone.part) {
                let n = triggers.len();
                let Some(mut v) = spot(e, n) else { continue };
                v.insert("kind".into(), json!(name));
                match name {
                    "berry_tree" => {
                        // How many there are, then the berries, the usual ones first
                        let mut seen = HashSet::new();
                        let list: Vec<Value> = (0x36..0x44).step_by(2).filter_map(|at| e.u16_at(at).ok().filter(|i| *i > 0 && seen.insert(*i))).map(item_id).collect();
                        v.insert("one_of".into(), list.into());
                        v.remove("event_hides");
                    }
                    _ => {}
                }
                triggers.push(Value::Object(v));
            }
        }

        let (mut items, mut hidden) = (Vec::new(), Vec::new());
        for e in list(own, ITEMS, zone.part) {
            let is_seen = word(e, 0x38) != 0;
            let to: &mut Vec<Value> = if is_seen { &mut items } else { &mut hidden };
            let Some(mut v) = spot(e, to.len()) else { continue };
            v.insert("item".into(), item_id(word(e, 0x30) as u16));
            v.insert("quantity".into(), json!(e.u16_at(0x34).unwrap_or(1)));
            v.remove("rotation");
            to.push(Value::Object(v));
        }

        let id = format!("map/{z}");
        let base = c.islands.map(zone.world);
        let place = c.islands.places.get(zone.name).filter(|n| readable(n));
        let songs = zone.songs.map(|s| (c.songs)(s));
        let mut v = json!({
            "number": z, "unit": "meters", "place": place, "area": zone.area, "music": songs[0], "environment": if c.islands.worlds[zone.world].areas.len() > 1 { "world" } else { "room" },
            "signs": signs, "people": people, "warps": exits, "triggers": triggers, "items": items, "hidden_items": hidden, "setup": scripts.start(z),
        });
        if songs[1] != songs[0] {
            v["music_by_time"] = json!({"day": songs[0], "night": songs[1]});
        }
        if base != id {
            v["part_of"] = json!(base);
        }
        let shapes = c.islands.worlds[zone.world].zones.iter().find(|s| s.0 == z).map(|s| s.2.as_slice()).unwrap_or(&[]);
        let (lo, hi) = shapes.iter().flatten().fold((glam::Vec2::MAX, glam::Vec2::MIN), |b, p| (b.0.min(*p), b.1.max(*p)));
        if lo.x < hi.x && base != id {
            let heights = heights(&v).unwrap_or((zone.spot.y * METER, zone.spot.y * METER));
            v["bounds"] = json!({"min": point(Vec3::new(lo.x * METER, heights.0, lo.y * METER)), "max": point(Vec3::new(hi.x * METER, heights.1, hi.y * METER))});
        }

        let files = areas.get(&zone.area).and_then(|a| package(&a.wild)).map(|p| p.1).unwrap_or_default();
        let mut tables = tables_of(own, zone.part);
        if zone.part == 0 {
            tables.extend((0..files.len()).filter(|t| !used.get(&zone.area).is_some_and(|u| u.contains(t))).map(|t| (t, None)));
        }
        let mut all: Vec<Value> = Vec::new();
        for (t, how) in tables {
            let Some(d) = files.get(t).filter(|d| d.len() >= 4 + 2 * TABLE) else { continue };
            for a in wild(d, how.unwrap_or_else(|| method(d))) {
                // Several patches of grass have the same Pokémon.
                if !all.contains(&a) {
                    all.push(a);
                }
            }
        }
        if !all.is_empty() {
            v["encounters"] = json!(format!("encounters/{z}"));
            out.add("encounters", format!("encounters/{z}"), c.islands.names[z].clone(), json!({"map": id, "areas": all}));
        }
        if let Some(file) = c.index.places_file {
            texts.used((SYSTEM, file, zone.name), &id, "place");
        }
        if c.paths.contains(id.as_str()) {
            v["picture"] = json!(id);
        }
        if base == id {
            cover(c, zone.world, &mut v);
        }
        out.add("maps", id, c.islands.names[z].clone(), v);
    }
    // Worlds with several zones have a record of their own.
    for w in c.islands.used() {
        let id = c.islands.map(w);
        if !id.starts_with("map/world.") {
            continue;
        }
        let mut v = json!({"unit": "meters", "environment": "world", "signs": [], "people": [], "warps": [], "triggers": [], "items": [], "hidden_items": []});
        if c.paths.contains(id.as_str()) {
            v["picture"] = json!(id);
        }
        cover(c, w, &mut v);
        out.add("maps", id, format!("{} · Gesamt", c.islands.title(w)), v);
    }
}

/// Lowest and highest place of anything on a map
fn heights(v: &Value) -> Option<(f32, f32)> {
    let lists = ["people", "warps", "signs", "triggers", "items", "hidden_items"].iter().flat_map(|k| v[*k].as_array().into_iter().flatten());
    lists.filter_map(|e| e["position"][1].as_f64()).map(|h| h as f32).map(|h| (h, h)).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
}

/// The view of a world, its size, and the ground one stands on
fn cover(c: &Context, world: usize, v: &mut Value) {
    v["world_view"] = json!(format!("world/{world}"));
    let list = ground(c.rom, c.islands, world).unwrap_or_default();
    let corners = || list.iter().flatten().copied().filter(|p| p.is_finite());
    let (lo, hi) = corners().fold((Vec3::MAX, Vec3::MIN), |b, p| (b.0.min(p), b.1.max(p)));
    if let Some((from, to)) = extent(c.rom, c.islands, world) {
        v["bounds"] = json!({"min": point(from), "max": point(to)});
    }
    if lo.x < hi.x {
        let mut shapes = vec![json!({"kind": "floor", "triangles": list.len(), "bounds": {"min": point(lo), "max": point(hi)}})];
        let walls = walls(c.rom, c.islands, world).unwrap_or_default();
        if !walls.is_empty() {
            let (lo, hi) = walls.iter().flatten().fold((Vec3::MAX, Vec3::MIN), |b, p| (b.0.min(*p), b.1.max(*p)));
            shapes.push(json!({"kind": "wall", "triangles": walls.len(), "bounds": {"min": point(lo), "max": point(hi)}}));
        }
        v["collision"] = shapes.into();
    }
}

// ------------------------------------------------------- gifts, battles and shops

/// Archive with gifts, fixed battles and trades: the starters come first.
fn events(small: &[Members]) -> Option<&Members> {
    const GIFT: usize = 20;
    small.iter().find(|m| m.len() >= 5 && m[0].len().is_multiple_of(GIFT) && m[1].len().is_multiple_of(56) && m[4].len().is_multiple_of(52) && [722u16, 725, 728].iter().enumerate().all(|(i, s)| m[0].u16_at(GIFT * i).is_ok_and(|v| v == *s) && m[0].get(GIFT * i + 3) == Some(&5)))
}

/// Values from 0 to 31. A negative number in front says how many are perfect by chance.
fn values(e: &[u8], v: &mut Map<String, Value>) {
    let first = e[0] as i8;
    if first < -1 {
        v.insert("perfect_ivs".into(), json!(-(first + 1)));
    }
    let fixed: Map<String, Value> = STATS.iter().zip(e).filter(|(_, v)| **v <= 31).map(|(s, v)| ((*s).to_owned(), json!(v))).collect();
    if !fixed.is_empty() {
        v.insert("iv".into(), fixed.into());
    }
}

fn add(out: &mut Dataset, id: String, index: &Index, species: usize, mut m: Map<String, Value>) {
    m.insert("pokemon".into(), pokemon_id(species));
    m.retain(|_, x| !x.is_null());
    out.add("gifts", id, index.pokemon.get(species).cloned().unwrap_or_default(), m.into());
}

pub fn gifts(small: &[Members], texts: &Texts, index: &Index, out: &mut Dataset) {
    let Some(files) = events(small) else {
        out.notes.push("Die Geschenke, festen Kämpfe und Tausche wurden nicht gefunden.".into());
        return;
    };
    let word = |e: &[u8], at: usize| e.u16_at(at).unwrap_or(0);
    let base = |kind: &str, form: u8, level: u8| {
        let mut m = Map::new();
        (m.insert("kind".into(), json!(kind)), m.insert("level".into(), json!(level)));
        if form > 0 {
            m.insert("form".into(), json!(form));
        }
        m
    };
    for (i, e) in files[0].as_chunks::<20>().0.iter().enumerate().filter(|(_, e)| word(*e, 0) > 0) {
        let mut m = base("gift", e[2], e[3]);
        if e[10] == 1 {
            m.insert("egg".into(), json!(true));
        }
        m.insert("item".into(), item_id(word(e, 8)));
        // Without a number any of them may come.
        if e[6] <= 2 {
            m.insert("ability".into(), index.ability(word(e, 0) as usize, e[2] as usize, e[6] + 1));
        }
        if e[7] < 25 {
            m.insert("nature".into(), json!(format!("nature/{}", e[7])));
        }
        values(&e[14..20], &mut m);
        add(out, format!("gift/{i}"), index, word(e, 0) as usize, m);
    }
    for (i, e) in files[1].as_chunks::<56>().0.iter().enumerate().filter(|(_, e)| word(*e, 0) > 0) {
        let mut m = base("battle", e[2], e[3]);
        m.insert("item".into(), if word(e, 4) == u16::MAX { Value::Null } else { item_id(word(e, 4)) });
        let moves: Vec<Value> = (0..4).map(|k| word(e, 12 + 2 * k)).filter(|m| *m > 0).map(move_id).collect();
        if !moves.is_empty() {
            m.insert("moves".into(), moves.into());
        }
        values(&e[0x15..0x1B], &mut m);
        add(out, format!("gift/battle.{i}"), index, word(e, 0) as usize, m);
    }
    let trades = files[4].as_chunks::<52>().0;
    // Nicknames and the names of the trainers are lines of the same file.
    let lines: Vec<usize> = trades.iter().flat_map(|e| [word(e, 2) as usize, word(e, 24) as usize]).collect();
    let last = lines.iter().max().copied().unwrap_or(0);
    let name = |l: &[String], n: usize| l.get(n).is_some_and(|t| readable(t) && t.chars().count() <= 12);
    // They stand among what people say. No other file starts with that many names.
    let file = texts.find_story(|l| l.len() > last && lines.iter().all(|n| name(l, *n)));
    for (i, e) in trades.iter().enumerate() {
        let line = |n: u16| file.and_then(|f| texts.get((STORY, f, n as usize))).map_or(Value::Null, |t| json!(t));
        let mut m = base("trade", e[4], e[5]);
        values(&e[6..12], &mut m);
        m.insert("nickname".into(), line(word(e, 2)));
        m.insert("original_trainer".into(), line(word(e, 24)));
        m.insert("ability".into(), index.ability(word(e, 0) as usize, e[4] as usize, e[12] + 1));
        m.insert("nature".into(), json!(format!("nature/{}", e[13])));
        m.insert("gender".into(), json!(["male", "female"].get(e[14] as usize)));
        m.insert("trainer_id".into(), json!(e.u32_at(16).unwrap_or(0)));
        m.insert("item".into(), item_id(word(e, 20)));
        m.insert("wants".into(), pokemon_id(word(e, 44) as usize));
        add(out, format!("gift/trade.{i}"), index, word(e, 0) as usize, m);
    }
}

/// Shops. A list of bytes says how much each one sells: eight are the usual one by the
/// number of trials, the shops for points stand in front.
pub fn shops(files: &Files, out: &mut Dataset) {
    const USUAL: usize = 8;
    let points = if files.pair == Pair::Ultra { 7 } else { 6 };
    let d = files.part("Shop");
    let word = |at: usize| d.u16_at(at).unwrap_or(0);
    let start = find_in(d, &[4u16, 17, 18, 22].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>());
    // The usual lists grow from 9 on and all start with a ball or a seal for trials.
    let fits = |at: usize| {
        let mut from = start?;
        let counts = d.get(at..at + USUAL)?;
        if counts[0] != 9 || counts.windows(2).any(|w| w[0] >= w[1] || w[1] > 40) {
            return None;
        }
        for (i, n) in counts.iter().enumerate() {
            // Every list ends before the next one starts.
            if i > 0 && !matches!(word(from), 4 | 846) {
                return None;
            }
            from += 2 * *n as usize;
        }
        Some((at, from))
    };
    let found = (points..d.len().saturating_sub(USUAL)).find_map(fits);
    let (Some(first), Some((at, _))) = (start, found) else {
        out.notes.push("Die Listen der Händler wurden nicht gefunden.".into());
        return;
    };
    let item = |i: u16, out: &Dataset| out.get(&format!("item/{i}")).map(|r| (r.id.clone(), r.value["price"].clone()));
    let (mut from, mut end) = (first, at);
    let mut offers: Vec<Value> = Vec::new();
    for (n, count) in d[at..].iter().take(40).map(|c| *c as usize).enumerate() {
        let list: Vec<(String, Value)> = (0..count).filter_map(|k| item(word(from + 2 * k), out)).collect();
        if n >= USUAL && (count == 0 || from + 2 * count > at - points || list.len() < count) {
            break;
        }
        from += 2 * count;
        end = at + n + 1;
        if n >= USUAL {
            let offers: Vec<Value> = list.into_iter().map(|(id, price)| json!({"item": id, "price": price})).collect();
            out.add("shops", format!("shop/{n}"), format!("Laden {n}"), json!({"currency": "money", "offers": offers}));
            continue;
        }
        for (id, price) in list {
            if !offers.iter().any(|o| o["item"] == id) {
                offers.push(if n > 0 { json!({"item": id, "price": price, "trials": n}) } else { json!({"item": id, "price": price}) });
            }
        }
        if n + 1 == USUAL {
            out.add("shops", "shop/general", "Pokémon-Supermarkt", json!({"currency": "money", "offers": offers}));
        }
    }
    // Pairs of item and price behind the counts
    let counts = &d[at - points..at];
    let total: usize = counts.iter().map(|c| *c as usize).sum();
    let pairs = |from: usize| (0..total).all(|k| (1..1000).contains(&word(from + 4 * k)) && (1..1000).contains(&word(from + 4 * k + 2)) && item(word(from + 4 * k), out).is_some());
    let Some(mut from) = (end..end + 8).filter(|p| p.is_multiple_of(2)).find(|p| pairs(*p)) else { return };
    for (n, count) in counts.iter().enumerate() {
        let offers: Vec<Value> = (0..*count as usize).filter_map(|k| Some(json!({"item": item(word(from + 4 * k), out)?.0, "price": word(from + 4 * k + 2)}))).collect();
        from += 4 * *count as usize;
        out.add("shops", format!("shop/points.{n}"), format!("Punkteladen {}", n + 1), json!({"currency": "battle_points", "offers": offers}));
    }
    // Four tutors, whose attacks and prices are in a list as well. The counts are before the
    // ones of the shops for points.
    let known = ultra_tutors(files);
    let Some(counts) = (at - points).checked_sub(4).and_then(|c| d.get(c..c + 4)).filter(|c| !known.is_empty() && c.iter().map(|n| *n as usize).sum::<usize>() == known.len()) else { return };
    let taught = |from: usize| (0..known.len()).all(|k| known.contains(&word(from + 4 * k)) && (1..100).contains(&word(from + 4 * k + 2)));
    let Some(mut from) = (0..d.len().saturating_sub(4 * known.len())).step_by(2).find(|p| taught(*p)) else { return };
    for (n, count) in counts.iter().enumerate() {
        let offers: Vec<Value> = (0..*count as usize).map(|k| json!({"move": move_id(word(from + 4 * k)), "price": word(from + 4 * k + 2)})).collect();
        from += 4 * *count as usize;
        out.add("shops", format!("shop/tutor.{n}"), format!("Attacken-Lehrer {}", n + 1), json!({"currency": "battle_points", "offers": offers}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wild_pokemon_call_others() {
        let mut t = vec![0u8; TABLE];
        (t[0], t[1], t[2], t[3]) = (2, 3, 80, 20);
        let mut put = |set: usize, k: usize, v: u32| t[12 + 40 * set + 4 * k..16 + 40 * set + 4 * k].copy_from_slice(&v.to_le_bytes());
        put(0, 0, 734);
        put(0, 1, 19 | 1 << 11);
        (1..=6).for_each(|s| put(s, 0, 734));
        put(7, 0, 735);
        t[TABLE - 20..TABLE - 16].copy_from_slice(&351u32.to_le_bytes());
        let d = [&[0u8; 4][..], &t, &t].concat();
        let a = wild(&d, "grass");
        assert_eq!((a.len(), &a[0]["time"], &a[0]["weather_calls"][0]), (1, &Value::Null, &json!({"pokemon": "pokemon/351", "weather": "rain"})));
        assert_eq!(a[0]["slots"][0], json!({"pokemon": "pokemon/734", "min_level": 2, "max_level": 3, "chance": 80, "calls": [{"pokemon": "pokemon/734", "chance": 33}, {"pokemon": "pokemon/735", "chance": 67}]}));
        assert_eq!((&a[0]["slots"][1]["form"], &a[0]["slots"][1]["chance"]), (&json!(1), &json!(20)));
        let mut other = t.clone();
        other[1] = 9;
        assert_eq!(wild(&[&[0u8; 4][..], &t, &other].concat(), "water").iter().map(|a| a["time"].clone()).collect::<Vec<_>>(), [json!("day"), json!("night")]);
        assert!(wild(&[0; 4 + 2 * TABLE], "grass").is_empty());
        (0..10).for_each(|k| t[12 + 4 * k..16 + 4 * k].copy_from_slice(&731u32.to_le_bytes()));
        assert!(wild(&[&[0u8; 4][..], &t, &t].concat(), "fishing").is_empty());
    }

    #[test]
    fn things_wait_for_a_flag_or_a_variable() {
        let entry = |number: u32| [0u32, 100f32.to_bits(), 0, 0, 0, 0, 0, 1f32.to_bits(), 0, number, 3].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        let (flag, variable) = (spot(&entry(608), 0).unwrap(), spot(&entry(16689), 1).unwrap());
        assert_eq!((&flag["position"], &flag["event_hides"], flag.contains_key("variable")), (&json!([1.0, 0.0, 0.0]), &json!(608), false));
        assert_eq!((&variable["variable"], &variable["value"], variable.contains_key("event_hides")), (&json!(16689), &json!(3), false));
        assert_eq!(["com_bm_boardtoku", "f0201h0401_bm_sign01", "com_bm_itemspecial04", "com_bm_itemspecial08", "com_bm_tv01"].map(object_kind), ["sign", "sign", "zygarde_cell", "totem_sticker", "object"]);
    }

    #[test]
    fn values_may_be_perfect_by_chance() {
        let of = |e: [u8; 6]| { let mut m = Map::new(); values(&e, &mut m); Value::Object(m) };
        assert_eq!(of([0xFC, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]), json!({"perfect_ivs": 3}));
        assert_eq!(of([0xFF, 31, 0xFF, 0xFF, 0xFF, 0xFF]), json!({"iv": {"attack": 31}}));
        assert_eq!(of([0xFF; 6]), json!({}));
    }
}
