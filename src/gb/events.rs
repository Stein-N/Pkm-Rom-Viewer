//! What is on the maps: people, warps, signs, hidden items, triggers, and
//! where one can walk.

use super::maps::{Map, Maps};
use super::rom::{BANK, Rom};
use super::scripts::{self, Scripts};
use super::tables::{Index, item_id, pokemon_id};
use crate::bytes::Bytes;
use crate::gamedata::{Dataset, field, grid};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

pub fn read(rom: &Rom, maps: &Maps, index: &Index, out: &mut Dataset) {
    if maps.maps.is_empty() {
        out.notes.push("Die Karten wurden nicht gefunden.".into());
        return;
    }
    let walk = Walking::read(rom, maps);
    let mut scripts = Scripts::new(rom, maps.maps.iter().map(|m| m.key.clone()).collect());
    let list: Vec<Value> = if rom.second {
        maps.maps.iter().map(|m| second(rom, maps, m, &mut scripts)).collect()
    } else {
        let first = First::read(rom);
        maps.maps.iter().map(|m| first.map(rom, maps, m, index, &mut scripts)).collect()
    };
    let list = targets(list);
    let names = names(maps, &list);
    for (i, (map, mut value)) in maps.maps.iter().zip(list).enumerate() {
        let (rows, barriers) = walk.fields(rom, maps, map);
        value["group"] = json!(map.group);
        (value["width"], value["height"]) = (json!(2 * map.w), json!(2 * map.h));
        value["tileset"] = json!(format!("tileset/{}", map.tileset));
        value["picture"] = json!(format!("map/{}", map.key));
        value["connections"] = connections(maps, map);
        value["fields"] = grid(rows);
        value["barriers"] = barriers.into();
        out.add("maps", format!("map/{}", map.key), names[i].clone(), value);
    }
    for (i, t) in maps.tilesets.iter().enumerate() {
        let mut value = walk.tileset(rom, t);
        value["picture"] = json!(format!("tileset/{i}"));
        out.add("tilesets", format!("tileset/{i}"), format!("Kacheln {i:02}"), value);
    }
    if rom.second { scripts.translate(rom, out) } else { scripts.finish(rom, out) }
}

fn connections(maps: &Maps, map: &Map) -> Value {
    let list = map.links.iter().map(|&(n, x, y)| {
        let other = &maps.maps[n];
        let (direction, offset) = match () {
            _ if y == -(other.h as i32) => ("north", x),
            _ if y == map.h as i32 => ("south", x),
            _ if x == -(other.w as i32) => ("west", y),
            _ => ("east", y),
        };
        // Along the edge, in fields
        json!({"direction": direction, "map": format!("map/{}", other.key), "offset": 2 * offset})
    });
    list.collect()
}

/// Fills in where warps end: on the warp of the other map with the given
/// number. Warps back to "the last map" lead to the one that leads here, if
/// there is only one.
fn targets(mut list: Vec<Value>) -> Vec<Value> {
    let key = |v: &Value| v["key"].as_str().unwrap_or_default().to_owned();
    let places: HashMap<String, Vec<(Value, Value)>> = list
        .iter()
        .map(|m| (key(m), m["warps"].as_array().into_iter().flatten().map(|w| (w["x"].clone(), w["y"].clone())).collect()))
        .collect();
    let mut from: HashMap<String, Vec<String>> = HashMap::new();
    for m in &list {
        for to in m["warps"].as_array().into_iter().flatten().filter_map(|w| w["to_map"].as_str()) {
            let known = from.entry(to.trim_start_matches("map/").to_owned()).or_default();
            if !known.contains(&key(m)) {
                known.push(key(m));
            }
        }
    }
    for m in &mut list {
        let own = key(m);
        for w in m["warps"].as_array_mut().into_iter().flatten() {
            if w["to_last_map"] == json!(true) {
                let doors = from.get(&own).cloned().unwrap_or_default();
                w["to_map"] = if doors.len() == 1 { json!(format!("map/{}", doors[0])) } else { Value::Null };
                if doors.len() > 1 {
                    w["possible_maps"] = doors.iter().map(|d| format!("map/{d}")).collect();
                }
            }
            let to = w["to_map"].as_str().and_then(|t| places.get(t.trim_start_matches("map/")));
            let at = w["to_warp"].as_u64().and_then(|n| to?.get(n as usize).cloned());
            (w["to_x"], w["to_y"]) = at.unwrap_or_default();
        }
        if let Some(o) = m.as_object_mut() {
            o.remove("key");
        }
    }
    list
}

/// Rooms without a name get that of the place through whose doors they are reached.
fn names(maps: &Maps, list: &[Value]) -> Vec<String> {
    let index: HashMap<&str, usize> = maps.maps.iter().enumerate().map(|(i, m)| (m.key.as_str(), i)).collect();
    let mut place: Vec<Option<usize>> = maps.maps.iter().enumerate().map(|(i, m)| (!m.name.starts_with("Karte ")).then_some(i)).collect();
    let mut open: Vec<usize> = (0..place.len()).filter(|i| place[*i].is_some()).collect();
    while !open.is_empty() {
        let mut next = Vec::new();
        for i in open {
            for to in list[i]["warps"].as_array().into_iter().flatten().filter_map(|w| w["to_map"].as_str()) {
                if let Some(&n) = index.get(to.trim_start_matches("map/"))
                    && place[n].is_none()
                {
                    place[n] = place[i];
                    next.push(n);
                }
            }
        }
        open = next;
    }
    let name = |(i, m): (usize, &Map)| match place[i] {
        Some(p) if p != i => format!("{} · {}", maps.maps[p].name, m.name),
        _ => m.name.clone(),
    };
    maps.maps.iter().enumerate().map(name).collect()
}

/// What the program knows about tiles and blocks
struct Walking {
    second: bool,
    /// First generation: tiles that hinder each other: set, two tiles
    pairs: Vec<[u8; 3]>,
    /// Sets with water
    wet: Vec<u8>,
    /// Second generation: kind of ground by its number
    kinds: Option<usize>,
}

/// Tiles one jumps down from in the first generation
const LEDGES: [(u8, char); 5] =
    [(0x37, field::LEDGE_DOWN), (0x36, field::LEDGE_DOWN), (0x27, field::LEDGE_LEFT), (0x0D, field::LEDGE_RIGHT), (0x1D, field::LEDGE_RIGHT)];

impl Walking {
    fn read(rom: &Rom, _maps: &Maps) -> Self {
        let d = &rom.data;
        let pairs = rom.find_bytes(&[0x11, 0x20, 5, 0x11, 0x41, 5]).map(|p| d[p..].chunks_exact(3).take_while(|e| e[0] != 0xFF).take(40).map(|e| [e[0], e[1], e[2]]).collect());
        let wet = rom.find_bytes(&[0, 3, 5, 7, 0x0D, 0x0E, 0x11]).map(|w| d[w..].iter().copied().take_while(|b| *b != 0xFF).take(20).collect());
        let kinds = rom.find(0..d.len(), &[0, 0, 0, 0, 0, 0, 0, 15, 0, 0, 0, 0, 0, 0, 0, 15, 0, 0, 0x1F, 0, 0, 0x1F]);
        Self { second: rom.second, pairs: pairs.unwrap_or_default(), wet: wet.unwrap_or_default(), kinds }
    }

    fn passable(rom: &Rom, record: usize) -> HashSet<u8> {
        // The list is in the first bank, or in Yellow in the second.
        let Some(p) = rom.data.u16_at(record + 5).ok().map(usize::from) else { return HashSet::new() };
        let at = if p < BANK { p } else { rom.at(1, p) };
        rom.data[at.min(rom.data.len())..].iter().copied().take_while(|b| *b != 0xFF).take(120).collect()
    }

    /// One sign for each field, and pairs of neighbors one cannot step between
    fn fields(&self, rom: &Rom, maps: &Maps, map: &Map) -> (Vec<String>, Vec<Value>) {
        let Some(set) = maps.tilesets.get(map.tileset) else { return Default::default() };
        let (w, h) = (2 * map.w, 2 * map.h);
        let block = |x: usize, y: usize| rom.byte(map.blocks + y / 2 * map.w + x / 2).unwrap_or(0) as usize;
        let mut barriers = Vec::new();
        if self.second {
            // Four kinds of ground for each block
            let kinds = rom.byte(set.record + 6).zip(rom.pointer(set.record + 7)).map(|(b, p)| rom.at(b as usize, p)).unwrap_or(0);
            let kind = |x: usize, y: usize| rom.byte(kinds + 4 * block(x, y) + y % 2 * 2 + x % 2).unwrap_or(0xFF);
            for y in 0..h {
                for x in 0..w {
                    // Walls at some sides of a field
                    let sides: &[&str] = match kind(x, y) {
                        0xB0 | 0xC0 => &["right"],
                        0xB1 | 0xC1 => &["left"],
                        0xB2 | 0xC2 => &["up"],
                        0xB3 | 0xC3 => &["down"],
                        0xB4 | 0xC4 => &["down", "right"],
                        0xB5 | 0xC5 => &["down", "left"],
                        0xB6 | 0xC6 => &["up", "right"],
                        0xB7 | 0xC7 => &["up", "left"],
                        _ => &[],
                    };
                    barriers.extend(sides.iter().map(|s| json!({"x": x, "y": y, "side": s})));
                }
            }
            return ((0..h).map(|y| (0..w).map(|x| self.sign(rom, kind(x, y))).collect()).collect(), barriers);
        }
        // The lower left of the four tiles decides.
        let tile = |x: usize, y: usize| rom.byte(set.blocks + 16 * block(x, y) + (y % 2 * 2 + 1) * 4 + x % 2 * 2).unwrap_or(0);
        let free = Self::passable(rom, set.record);
        let extra = rom.data.get(set.record + 7..set.record + 12).unwrap_or(&[0xFF; 5]);
        let wet = self.wet.contains(&(map.tileset as u8));
        let sign = |t: u8| match t {
            0x14 | 0x32 | 0x48 if wet && !free.contains(&t) => field::WATER,
            t if extra[3] != 0xFF && t == extra[3] => field::GRASS,
            0x3D if map.tileset == 0 => field::CUT_TREE,
            0x50 if map.tileset == 7 => field::CUT_TREE,
            t if extra[..3].contains(&t) && t != 0xFF => field::COUNTER,
            t if map.tileset == 0 && !free.contains(&t) => LEDGES.iter().find(|l| l.0 == t).map_or(field::BLOCKED, |l| l.1),
            t if free.contains(&t) => field::FREE,
            _ => field::BLOCKED,
        };
        let hinder = |a: u8, b: u8| self.pairs.iter().any(|p| p[0] as usize == map.tileset && (p[1..] == [a, b] || p[1..] == [b, a]));
        for y in 0..h {
            for x in 0..w {
                if x + 1 < w && hinder(tile(x, y), tile(x + 1, y)) {
                    barriers.push(json!({"x": x, "y": y, "side": "right"}));
                }
                if y + 1 < h && hinder(tile(x, y), tile(x, y + 1)) {
                    barriers.push(json!({"x": x, "y": y, "side": "down"}));
                }
            }
        }
        ((0..h).map(|y| (0..w).map(|x| sign(tile(x, y))).collect()).collect(), barriers)
    }

    /// Sign for a kind of ground of the second generation
    fn sign(&self, rom: &Rom, kind: u8) -> char {
        match kind {
            0x12 | 0x1A => field::CUT_TREE,
            0x10 | 0x14 | 0x18 | 0x1C | 0x48..=0x4C => field::GRASS,
            0x23 | 0x2B => field::ICE,
            0x24 | 0x2C => field::WHIRLPOOL,
            0x33 => field::WATERFALL,
            0x70..=0x7F => field::DOOR,
            0x90 | 0x98 => field::COUNTER,
            0xA0 => field::LEDGE_RIGHT,
            0xA1 => field::LEDGE_LEFT,
            0xA2 => field::LEDGE_UP,
            0xA3..=0xA5 => field::LEDGE_DOWN,
            _ => match self.kinds.and_then(|k| rom.byte(k + kind as usize)).map(|v| v & 15) {
                Some(0) => field::FREE,
                Some(1) => field::WATER,
                Some(_) => field::BLOCKED,
                None => if kind == 7 { field::BLOCKED } else { field::FREE },
            },
        }
    }

    fn tileset(&self, rom: &Rom, set: &super::maps::Tileset) -> Value {
        if self.second {
            return json!({});
        }
        let mut free: Vec<u8> = Self::passable(rom, set.record).into_iter().collect();
        free.sort();
        let grass = rom.byte(set.record + 10).filter(|g| *g != 0xFF);
        json!({"passable_tiles": free, "grass_tile": grass})
    }
}

/// Parts of the program of the first generation that several maps need
struct First {
    /// Song and bank for each map
    music: Option<usize>,
    /// Hidden things by map: position, item or other value, routine
    hidden: HashMap<usize, Vec<([u8; 3], usize)>>,
    /// Routine that gives hidden items
    hidden_item: usize,
}

impl First {
    fn read(rom: &Rom) -> Self {
        let d = &rom.data;
        let music = rom.find_bytes(&[0xBA, 2, 0xC3, 2, 0xC3, 2, 0xC7, 2, 0xD4, 2]);
        let mut out = Self { music, hidden: HashMap::new(), hidden_item: 0 };
        // Numbers of maps up to a mark, then as many pointers
        let table = (BANK..d.len() - 512).find_map(|s| {
            let n = d[s..s + 130].iter().position(|b| *b == 0xFF).filter(|n| (50..125).contains(n))?;
            let list = &d[s..s + n];
            let distinct = list.iter().collect::<HashSet<_>>().len();
            let entry = |i: usize| {
                let p = rom.at(s / BANK, rom.pointer(s + n + 1 + 2 * i)?);
                d.get(p..p + 7).filter(|e| e[0] < 144 && e[1] < 120 && e[3] > 0 && (e[3] as usize) < d.len() / BANK && (0x40..0x80).contains(&e[5]) || e[0] == 0xFF)
            };
            (distinct == n && (0..n).all(|i| entry(i).is_some())).then_some((s, n))
        });
        let Some((start, count)) = table else { return out };
        for i in 0..count {
            let Some(mut at) = rom.pointer(start + count + 1 + 2 * i).map(|p| rom.at(start / BANK, p)) else { continue };
            let mut list = Vec::new();
            while let Some(e) = d.get(at..at + 6).filter(|e| e[0] != 0xFF) {
                list.push(([e[1], e[0], e[2]], rom.at(e[3] as usize, u16::from_le_bytes([e[4], e[5]]) as usize)));
                at += 6;
            }
            out.hidden.insert(d[start + i] as usize, list);
        }
        // The forest of Vertania only has hidden items.
        out.hidden_item = out.hidden.get(&0x33).and_then(|l| l.first()).map_or(0, |e| e.1);
        out
    }

    fn map(&self, rom: &Rom, maps: &Maps, map: &Map, index: &Index, scripts: &mut Scripts) -> Value {
        let d = &rom.data;
        let id: usize = map.key.parse().unwrap_or(0);
        let bank = map.header / BANK;
        let byte = |at: usize| rom.byte(at).unwrap_or(0);
        let place = format!("map/{}", map.key);
        let texts_at = rom.pointer(map.header + 5).map(|p| rom.at(bank, p));
        let script = rom.pointer(map.header + 7).map(|p| rom.at(bank, p));
        let mut text = |n: u8, who: &str| -> Value {
            let Some(at) = texts_at.and_then(|t| rom.pointer(t + 2 * (n.max(1) as usize - 1))).map(|p| rom.at(bank, p)) else { return Value::Null };
            scripts.first(rom, at, &place, who, index)
        };
        let Some(mut at) = rom.pointer(map.behind).map(|p| rom.at(bank, p)) else { return json!({"key": map.key}) };
        let border = byte(at);
        let count = byte(at + 1) as usize;
        at += 2;
        let mut warps = Vec::new();
        for i in 0..count.min(64) {
            let (y, x, to, target) = (byte(at), byte(at + 1), byte(at + 2), byte(at + 3));
            at += 4;
            let known = maps.index(&target.to_string()).is_some();
            let mut w = json!({"number": i, "x": x, "y": y, "to_warp": to, "to_map": if known { json!(format!("map/{target}")) } else { Value::Null }});
            if target == 0xFF {
                w["to_last_map"] = json!(true);
            } else if !known {
                // Filled in by the program, such as in the elevators
                w["set_by_program"] = json!(true);
                w["unused_map_number"] = json!(target);
            }
            warps.push(w);
        }
        let count = byte(at) as usize;
        at += 1;
        let mut signs = Vec::new();
        for i in 0..count.min(64) {
            let mut v = json!({"number": i, "x": byte(at + 1), "y": byte(at)});
            merge(&mut v, text(byte(at + 2), &format!("sign/{i}")));
            signs.push(v);
            at += 3;
        }
        let count = byte(at) as usize;
        at += 1;
        let mut people = Vec::new();
        for i in 0..count.min(32) {
            let e = &d[at.min(d.len() - 8)..][..8];
            at += 6;
            let (walks, range) = (e[3], e[4]);
            let directions = ["down", "up", "left", "right"];
            let mut v = json!({
                "number": i + 1, "x": e[2].wrapping_sub(4), "y": e[1].wrapping_sub(4), "sprite": format!("figure/{}", e[0]),
                "movement": if walks == 0xFE { "walk" } else { "stay" },
                // For those who stand still the direction, for others the axis they move along
                "facing": match range { 0xD0..=0xD3 => json!(directions[(range - 0xD0) as usize]), _ => Value::Null },
                "axis": match range { 0 => json!("any"), 1 => json!("vertical"), 2 => json!("horizontal"), _ => Value::Null },
            });
            if e[5] & 0x40 != 0 {
                if e[6] > 200 {
                    v["trainer"] = json!(format!("trainer/{}/{}", e[6] - 200, e[7]));
                } else {
                    v["pokemon"] = pokemon_id(index.number(e[6]));
                    v["level"] = json!(e[7]);
                }
                at += 2;
            } else if e[5] & 0x80 != 0 {
                v["item"] = item_id(e[6]);
                at += 1;
            }
            merge(&mut v, text(e[5] & 0x3F, &format!("person/{}", i + 1)));
            people.push(v);
        }
        let (mut hidden, mut others) = (Vec::new(), Vec::new());
        for ([x, y, what], routine) in self.hidden.get(&id).into_iter().flatten() {
            if *routine == self.hidden_item {
                hidden.push(json!({"x": x, "y": y, "item": item_id(*what)}));
            } else {
                others.push(json!({"x": x, "y": y, "value": what, "program": scripts::address(*routine)}));
            }
        }
        let music = self.music.and_then(|m| d.get(m + 2 * id..m + 2 * id + 2)).filter(|e| e[0] != 0);
        let script = script.map(|s| scripts.program(rom, s, &place, "map", index));
        json!({
            "key": map.key, "number": id, "border_block": border,
            "music": music.map(|e| format!("music/{:x}/{:x}", e[1], e[0])),
            "warps": warps, "signs": signs, "people": people, "hidden_items": hidden, "hidden_objects": others, "script": script,
        })
    }
}

/// Takes over the fields of another object.
fn merge(v: &mut Value, other: Value) {
    if let (Some(v), Value::Object(o)) = (v.as_object_mut(), other) {
        v.extend(o);
    }
}

/// How people of the second generation move, by number
const MOVEMENTS: [&str; 37] = [
    "none", "still", "wander", "spin_random_slow", "walk_up_down", "walk_left_right", "stand_down", "stand_up", "stand_left", "stand_right",
    "spin_random_fast", "player", "unused_0c", "unused_0d", "unused_0e", "unused_0f", "unused_10", "unused_11", "unused_12", "following",
    "scripted", "big_doll_symmetric", "pokemon", "sudowoodo", "smashable_rock", "strength_boulder", "follow_not_exact", "shadow", "emote",
    "screen_shake", "spin_counterclockwise", "spin_clockwise", "big_doll_asymmetric", "big_doll", "boulder_dust", "grass", "swim_wander",
];

fn second(rom: &Rom, maps: &Maps, map: &Map, scripts: &mut Scripts) -> Value {
    let d = &rom.data;
    let byte = |at: usize| rom.byte(at).unwrap_or(0);
    let word = |at: usize| d.u16_at(at).unwrap_or(0);
    let place = format!("map/{}", map.key);
    let bank = byte(map.more + 6) as usize;
    let in_bank = |at: usize| rom.pointer(at).map(|p| rom.at(bank, p));
    let environment = ["", "town", "route", "indoor", "cave", "environment_5", "gate", "dungeon"][byte(map.header + 2) as usize & 7];
    let mut out = json!({
        "key": map.key, "group_number": map.key.split('.').next(), "border_block": byte(map.more), "environment": environment,
        "music": Value::Null, "fishing_group": byte(map.header + 8),
    });
    let song = byte(map.header + 6);
    out["music"] = match song {
        0 => Value::Null,
        // The shop in Mahagonia City and the radio tower change with the story.
        0x64 => {
            out["music_changes"] = json!("mahogany_mart");
            Value::Null
        }
        s if s & 0x80 != 0 => {
            out["music_changes"] = json!("radio_tower");
            json!(format!("music/{:x}/{:x}", scripts.music_bank, s & 0x7F))
        }
        s => json!(format!("music/{:x}/{:x}", scripts.music_bank, s)),
    };
    // Scenes and routines that run by themselves
    if let Some(mut at) = in_bank(map.more + 7) {
        let count = byte(at) as usize;
        at += 1;
        let mut scenes = Vec::new();
        for i in 0..count.min(20) {
            scenes.push(json!({"scene": i, "script": in_bank(at).map(|s| scripts.second(rom, s, &place, &format!("scene/{i}")))}));
            at += 4;
        }
        let kinds = ["", "tiles", "objects", "command_queue", "sprites", "new_map"];
        let count = byte(at) as usize;
        at += 1;
        let mut callbacks = Vec::new();
        for i in 0..count.min(10) {
            callbacks.push(json!({
                "when": kinds.get(byte(at) as usize), "script": in_bank(at + 1).map(|s| scripts.second(rom, s, &place, &format!("callback/{i}"))),
            }));
            at += 3;
        }
        (out["scenes"], out["callbacks"]) = (scenes.into(), callbacks.into());
    }
    let Some(mut at) = in_bank(map.more + 9) else { return out };
    let own = at;
    at += 2;
    let mut warps = Vec::new();
    for i in 0..byte(at).min(64) as usize {
        let e = at + 1 + 5 * i;
        let (group, number) = (byte(e + 3), byte(e + 4));
        let key = format!("{group}.{number}");
        let mut w = json!({"number": i, "x": byte(e + 1), "y": byte(e), "to_warp": match byte(e + 2) { 0xFF => Value::Null, n => json!(n.wrapping_sub(1)) }, "to_map": Value::Null});
        match () {
            _ if group == 0xFF || byte(e + 2) == 0xFF => {
                w["to_last_map"] = json!(true);
                if group != 0xFF && maps.index(&key).is_some() {
                    w["to_map"] = json!(format!("map/{key}"));
                }
            }
            _ if maps.index(&key).is_some() => w["to_map"] = json!(format!("map/{key}")),
            _ => w["set_by_program"] = json!(true),
        }
        warps.push(w);
    }
    at += 1 + 5 * byte(at) as usize;
    let mut triggers = Vec::new();
    for i in 0..byte(at).min(64) as usize {
        let e = at + 1 + 8 * i;
        triggers.push(json!({
            "number": i, "x": byte(e + 2), "y": byte(e + 1), "scene": byte(e), "script": in_bank(e + 4).map(|s| scripts.second(rom, s, &place, &format!("trigger/{i}"))),
        }));
    }
    at += 1 + 8 * byte(at) as usize;
    let (mut signs, mut hidden) = (Vec::new(), Vec::new());
    for i in 0..byte(at).min(64) as usize {
        let e = at + 1 + 5 * i;
        let (x, y, kind) = (byte(e + 1), byte(e), byte(e + 2));
        let Some(target) = in_bank(e + 3) else { continue };
        let who = format!("sign/{i}");
        match kind {
            7 => hidden.push(json!({"x": x, "y": y, "item": item_id(byte(target + 2)), "event": word(target)})),
            5 | 6 => signs.push(json!({
                "number": i, "x": x, "y": y, "only_if_event": word(target), "is_set": kind == 5,
                "script": in_bank(target + 2).map(|s| scripts.second(rom, s, &place, &who)),
            })),
            _ => {
                let from = ["any", "up", "down", "right", "left"].get(kind as usize);
                signs.push(json!({"number": i, "x": x, "y": y, "read_facing": from, "script": scripts.second(rom, target, &place, &who)}));
            }
        }
    }
    at += 1 + 5 * byte(at) as usize;
    let mut people = Vec::new();
    for i in 0..byte(at).min(32) as usize {
        let e = at + 1 + 13 * i;
        let (kind, event) = (byte(e + 7) & 15, word(e + 11));
        let movement = MOVEMENTS.get(byte(e + 3) as usize).copied().unwrap_or("unknown");
        let sprite = byte(e);
        let mut v = json!({
            // The first two numbers are the player and the last one talked to.
            "number": i + 2, "x": byte(e + 2).wrapping_sub(4), "y": byte(e + 1).wrapping_sub(4),
            "movement": movement, "facing": movement.strip_prefix("stand_"),
            "range": {"x": byte(e + 4) & 15, "y": byte(e + 4) >> 4}, "sight": byte(e + 8),
            "event_hides": if event == 0xFFFF { Value::Null } else { json!(event) },
        });
        if sprite < 0x80 && sprite as usize <= scripts.sprites {
            v["sprite"] = json!(format!("figure/{sprite}"));
        } else {
            // Pokémon and places for figures that scripts fill
            v["special_sprite"] = json!(sprite);
        }
        // Hours between two values, or a sum of times of the day
        match (byte(e + 5), byte(e + 6)) {
            (0xFF, 0xFF) => {}
            (0xFF, t) => {
                let times = [(1, "morning"), (2, "day"), (4, "night")];
                v["times"] = times.iter().filter(|x| t & x.0 != 0).map(|x| x.1).collect();
            }
            (a, b) => v["hours"] = json!([a, b]),
        }
        let who = format!("person/{}", i + 2);
        match (kind, in_bank(e + 9)) {
            (1, Some(t)) => {
                v["item"] = item_id(byte(t));
                v["quantity"] = json!(byte(t + 1));
            }
            (2, Some(t)) => {
                v["trainer"] = json!(format!("trainer/{}/{}", byte(t + 2), byte(t + 3)));
                v["event_beaten"] = json!(word(t));
                for (k, name) in ["text_before", "text_beaten", "text_player_lost"].iter().enumerate() {
                    v[*name] = in_bank(t + 4 + 2 * k).map_or(Value::Null, |p| scripts.text(rom, p, &place, &who));
                }
                v["script"] = in_bank(t + 10).map_or(Value::Null, |s| scripts.second(rom, s, &place, &who));
            }
            // People without a script point to this very list.
            (0, Some(s)) if s != own => v["script"] = scripts.second(rom, s, &place, &who),
            _ => {}
        }
        people.push(v);
    }
    (out["warps"], out["triggers"], out["signs"], out["hidden_items"], out["people"]) =
        (warps.into(), triggers.into(), signs.into(), hidden.into(), people.into());
    out
}
