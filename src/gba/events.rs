//! Maps with their people, warps, signs, triggers and where one can walk.

use super::figures;
use super::maps::{Atlas, Header, Layout, Tileset};
use super::rom::Rom;
use super::scripts::{Scripts, map_id};
use super::tables::Index;
use crate::bytes::Bytes;
use crate::gamedata::{Dataset, field, grid};
use serde_json::{Value, json};
use std::collections::HashMap;

/// Number that leads back to where one came from
const DYNAMIC: u8 = 0x7F;

const KINDS: [&str; 10] = ["none", "town", "city", "route", "cave", "underwater", "ocean_route", "unknown", "indoor", "secret_base"];
const WEATHER: [&str; 16] = [
    "none", "sunny_clouds", "sunny", "rain", "snow", "thunderstorm", "fog", "volcanic_ash", "sandstorm", "fog_diagonal", "underwater", "shade",
    "drought", "downpour", "underwater_bubbles", "abnormal",
];
const SIDES: [&str; 7] = ["", "south", "north", "west", "east", "dive", "emerge"];
const MOVEMENTS: [&str; 0x3D] = [
    "none", "look_around", "wander_around", "wander_up_and_down", "wander_down_and_up", "wander_left_and_right", "wander_right_and_left", "face_up",
    "face_down", "face_left", "face_right", "player", "berry_tree_growth", "face_down_and_up", "face_left_and_right", "face_up_and_left",
    "face_up_and_right", "face_down_and_left", "face_down_and_right", "face_down_up_and_left", "face_down_up_and_right", "face_up_left_and_right",
    "face_down_left_and_right", "rotate_counterclockwise", "rotate_clockwise", "walk_up_and_down", "walk_down_and_up", "walk_left_and_right",
    "walk_right_and_left", "walk_sequence_up_right_left_down", "walk_sequence_right_left_down_up", "walk_sequence_down_up_right_left",
    "walk_sequence_left_down_up_right", "walk_sequence_up_left_right_down", "walk_sequence_left_right_down_up", "walk_sequence_down_up_left_right",
    "walk_sequence_right_down_up_left", "walk_sequence_left_up_down_right", "walk_sequence_up_down_right_left", "walk_sequence_right_left_up_down",
    "walk_sequence_down_right_left_up", "walk_sequence_right_up_down_left", "walk_sequence_up_down_left_right", "walk_sequence_left_right_up_down",
    "walk_sequence_down_left_right_up", "walk_sequence_up_left_down_right", "walk_sequence_down_right_up_left", "walk_sequence_left_down_right_up",
    "walk_sequence_right_up_left_down", "walk_sequence_up_right_down_left", "walk_sequence_down_left_up_right", "walk_sequence_left_up_right_down",
    "walk_sequence_right_down_left_up", "copy_player", "copy_player_opposite", "copy_player_counterclockwise", "copy_player_clockwise", "tree_disguise",
    "mountain_disguise", "copy_player_in_grass", "copy_player_opposite_in_grass",
];

/// Number of the picture and size in pixels
type Figure = Option<(usize, (u16, u16))>;

/// Header of a map with its group and number in it
struct Map<'a> {
    header: &'a Header,
    group: u8,
    number: u8,
}

/// Groups by the lists of addresses that make up the table of maps
fn groups<'a>(rom: &Rom, atlas: &'a Atlas) -> Vec<Map<'a>> {
    let (start, end) = (atlas.table, atlas.table + 4 * atlas.maps.len());
    let inside = |i: usize| rom.place(rom.word(i)).filter(|a| (start..end).contains(a));
    let fits = |i: usize, k: usize| inside(i).is_some_and(|a| if k == 0 { a == start } else { inside(i - 1).is_some_and(|b| b < a) });
    let Some(&(table, count)) = rom.tables(1, 5, fits).iter().max_by_key(|t| t.1) else { return Vec::new() };
    let starts: Vec<usize> = (0..count).filter_map(|k| rom.follow(table + 4 * k).ok()).collect();
    let mut out = Vec::new();
    for (i, header) in atlas.maps.iter().enumerate() {
        let at = start + 4 * i;
        let group = starts.partition_point(|s| *s <= at) - 1;
        if let (Ok(g), Ok(n)) = (u8::try_from(group), u8::try_from((at - starts[group]) / 4)) {
            out.push(Map { header, group: g, number: n });
        }
    }
    out
}

pub fn read(rom: &Rom, atlas: &Atlas, index: &Index, songs: HashMap<String, String>, out: &mut Dataset) {
    let maps = groups(rom, atlas);
    if maps.is_empty() {
        out.notes.push("Die Karten konnten nicht gelesen werden.".into());
        return;
    }
    let mut scripts = Scripts::new(rom, index, songs);
    scripts.maps = maps.iter().map(|m| (m.group, m.number)).collect();
    let places: HashMap<(u8, u8), usize> = maps.iter().enumerate().map(|(i, m)| ((m.group, m.number), i)).collect();
    let figures = figures::looks(rom);
    // Several maps of a place carry the same name.
    let mut total: HashMap<String, usize> = HashMap::new();
    maps.iter().for_each(|m| *total.entry(atlas.name(m.header)).or_default() += 1);
    let mut values = Vec::new();
    for m in &maps {
        let base = atlas.name(m.header);
        // The outside of a place keeps the plain name.
        let outside = matches!(m.header.kind, 1..=3 | 6);
        let name = if total[&base] > 1 && !outside { format!("{base} · Karte {}.{}", m.group, m.number) } else { base };
        let mut value = map(rom, atlas, m, &figures, &mut scripts);
        value["group"] = json!(match m.header.kind {
            4 | 5 => "Höhlen & Unterwasser",
            8 | 9 => "Innenräume",
            _ => "Städte & Routen",
        });
        values.push((name, value));
    }
    // Where warps end: at the warp with the given number on the other map
    let ends: Vec<Vec<(i64, i64)>> = values
        .iter()
        .map(|(_, v)| v["warps"].as_array().into_iter().flatten().map(|w| (w["x"].as_i64().unwrap_or(0), w["y"].as_i64().unwrap_or(0))).collect())
        .collect();
    for (_, v) in &mut values {
        for w in v["warps"].as_array_mut().into_iter().flatten() {
            let key = w["to_map"].as_str().and_then(|m| m.strip_prefix("map/")?.split_once('.')).and_then(|(g, n)| Some((g.parse().ok()?, n.parse().ok()?)));
            let end = key.and_then(|k| places.get(&k)).and_then(|i| ends[*i].get(w["to_warp"].as_u64()? as usize));
            if let Some((x, y)) = end {
                (w["to_x"], w["to_y"]) = (json!(x), json!(y));
            }
        }
    }
    for (m, (name, value)) in maps.iter().zip(values) {
        out.add("maps", map_id(m.group, m.number), name, value);
    }
    for (i, set) in atlas.sets.iter().enumerate() {
        out.add("tilesets", format!("tileset/{i}"), format!("Kacheln {i:03}"), json!({"picture": format!("tileset/{i}"), "secondary": set[0] != set[1]}));
    }
    scripts.finish(out);
    people_from_scripts(out);
}

/// Trainers and things on the ground are only known from their scripts.
fn people_from_scripts(out: &mut Dataset) {
    let ids: Vec<String> = out.table("maps").iter().map(|m| m.id.clone()).collect();
    for id in ids {
        let Some(mut people) = out.get(&id).map(|m| m.value["people"].clone()) else { continue };
        for p in people.as_array_mut().into_iter().flatten() {
            let Some(s) = p["script"].as_str().and_then(|s| out.get(s)) else { continue };
            let commands = s.value["commands"].as_array().into_iter().flatten();
            let mut item = Value::Null;
            for c in commands {
                if c["command"] == "trainerbattle" && p["trainer"].is_null() && c["trainer"].as_str().is_some_and(|t| t.starts_with("trainer/")) {
                    p["trainer"] = c["trainer"].clone();
                }
                // The item goes into a variable, then the standard script runs.
                if c["variable"] == "VAR_0x8000" {
                    item = c["value"].clone();
                }
                if c["standard_script"] == "find_item"
                    && let Some(n) = item.as_u64()
                    && out.get(&format!("item/{n}")).is_some()
                {
                    p["item"] = json!(format!("item/{n}"));
                }
            }
        }
        if let Some(m) = out.get_mut(&id) {
            m.value["people"] = people;
        }
    }
}

fn map(rom: &Rom, atlas: &Atlas, m: &Map, figures: &[Figure], scripts: &mut Scripts) -> Value {
    let d = &rom.data;
    let place = map_id(m.group, m.number);
    let at = m.header.at;
    let word = |o: usize| d.u16_at(o).unwrap_or(0);
    let signed = |o: usize| word(o) as i16;
    let byte = |o: usize| d.get(o).copied().unwrap_or(0);
    let music = word(at + 16);
    let mut out = json!({
        "group_number": m.group, "number": m.number, "picture": format!("map/{}", m.header.layout), "layout": m.header.layout,
        "environment": KINDS.get(m.header.kind as usize), "music": scripts.song(music),
        "weather": WEATHER.get(byte(at + 22) as usize).map_or(json!(byte(at + 22)), |w| json!(w)), "needs_flash": byte(at + 21) != 0,
        "connections": [], "warps": [], "people": [], "signs": [], "hidden_items": [], "triggers": [],
    });
    // 0xFFFF keeps the music, 0x7FFF is none.
    if out["music"].is_null() && music != 0xFFFF {
        out["music_number"] = json!(music);
    }
    if let Some(l) = atlas.layouts.get(m.header.layout - 1).and_then(Option::as_ref) {
        (out["width"], out["height"]) = (json!(l.size.0), json!(l.size.1));
        let set = |t: Tileset| atlas.sets.iter().position(|s| s[1] == t).map(|i| format!("tileset/{i}"));
        out["tileset"] = json!(set(l.sets[0]));
        out["second_tileset"] = json!(set(l.sets[1]));
        fields(rom, l, &mut out);
    }
    if let Ok(list) = rom.follow(at + 12)
        && let Ok(first) = rom.follow(list + 4)
    {
        let entry = |i: usize| {
            let e = first + 12 * i;
            let (group, number) = (byte(e + 8), byte(e + 9));
            let map = scripts.maps.contains(&(group, number)).then(|| map_id(group, number));
            json!({"direction": SIDES.get(byte(e) as usize), "offset": d.u32_at(e + 4).unwrap_or(0) as i32, "map": map})
        };
        out["connections"] = (0..d.u32_at(list).unwrap_or(0).min(16) as usize).map(entry).collect();
    }
    if let Ok(list) = rom.follow(at + 8) {
        map_scripts(rom, list, &place, scripts, &mut out);
    }
    let Ok(events) = rom.follow(at + 4) else { return out };
    let count = |k: usize| byte(events + k) as usize;
    if let Ok(list) = rom.follow(events + 4) {
        let people = (0..count(0)).map(|i| person(rom, list + 24 * i, &place, figures, scripts)).collect::<Vec<_>>();
        out["people"] = people.into();
    }
    if let Ok(list) = rom.follow(events + 8) {
        let warp = |i: usize| {
            let e = list + 8 * i;
            let (to, number, group) = (byte(e + 5), byte(e + 6), byte(e + 7));
            let mut w = json!({"number": i, "x": signed(e), "y": signed(e + 2), "elevation": byte(e + 4), "to_map": Value::Null, "to_warp": to});
            if scripts.maps.contains(&(group, number)) {
                w["to_map"] = json!(map_id(group, number));
            } else if (group, number) == (DYNAMIC, DYNAMIC) {
                w["set_by_program"] = json!(true);
                w["to_warp"] = Value::Null;
            } else {
                w["unused_map_number"] = json!(format!("{group}.{number}"));
            }
            w
        };
        out["warps"] = (0..count(1)).map(warp).collect();
    }
    if let Ok(list) = rom.follow(events + 12) {
        let mut triggers = Vec::new();
        for i in 0..count(2) {
            let e = list + 16 * i;
            let mut t = json!({"number": i, "x": signed(e), "y": signed(e + 2), "elevation": byte(e + 4)});
            match rom.follow(e + 12) {
                Ok(s) => {
                    t["variable"] = json!(format!("VAR_0x{:04X}", word(e + 6)));
                    t["value"] = json!(word(e + 8));
                    t["script"] = scripts.script(s, &place, &format!("trigger/{i}"));
                }
                Err(_) => t["weather"] = json!(word(e + 6)),
            }
            triggers.push(t);
        }
        out["triggers"] = triggers.into();
    }
    if let Ok(list) = rom.follow(events + 16) {
        let (mut signs, mut hidden) = (Vec::new(), Vec::new());
        let kanto = atlas.layouts.iter().flatten().next().is_some_and(|l| l.sets[0].wide);
        for i in 0..count(3) {
            let e = list + 12 * i;
            let mut v = json!({"number": i, "x": word(e), "y": word(e + 2), "elevation": byte(e + 4)});
            match byte(e + 5) {
                kind @ 0..=4 => {
                    v["read_facing"] = json!(["any", "up", "down", "right", "left"][kind as usize]);
                    v["script"] = rom.follow(e + 8).map_or(Value::Null, |s| scripts.script(s, &place, &format!("sign/{i}")));
                    signs.push(v);
                }
                5..=7 => {
                    v["item"] = scripts.item(word(e + 8));
                    if kanto {
                        v["quantity"] = json!((byte(e + 11) & 127).max(1));
                        v["needs_itemfinder"] = json!(byte(e + 11) >> 7 != 0);
                        v["hidden_number"] = json!(byte(e + 10));
                    } else {
                        v["hidden_number"] = json!(word(e + 10));
                    }
                    hidden.push(v);
                }
                8 => {
                    v["service"] = json!("secret_base");
                    v["secret_base"] = json!(word(e + 8));
                    signs.push(v);
                }
                kind => {
                    v["kind"] = json!(kind);
                    signs.push(v);
                }
            }
        }
        (out["signs"], out["hidden_items"]) = (signs.into(), hidden.into());
    }
    out
}

fn person(rom: &Rom, e: usize, place: &str, figures: &[Figure], scripts: &mut Scripts) -> Value {
    let word = |o: usize| rom.data.u16_at(e + o).unwrap_or(0);
    let byte = |o: usize| rom.data.get(e + o).copied().unwrap_or(0);
    let figure = byte(1) as usize;
    let mut v = json!({"number": byte(0), "x": word(4) as i16, "y": word(6) as i16});
    if let Some(Some((f, (w, h)))) = figures.get(figure) {
        v["sprite"] = json!(format!("figure/{f}"));
        v["sprite_size"] = json!({"width": w, "height": h});
    } else {
        // The game chooses them with a variable.
        v["special_sprite"] = json!(figure);
    }
    // FireRed and LeafGreen show people of neighbors at the edge.
    if byte(2) == 0xFF {
        v["copy_of"] = json!({"map": scripts.maps.contains(&(word(14) as u8, word(12) as u8)).then(|| map_id(word(14) as u8, word(12) as u8)), "person": byte(8)});
        return v;
    }
    let movement = MOVEMENTS.get(byte(9) as usize).map_or_else(|| format!("movement_{:02x}", byte(9)), |m| (*m).to_owned());
    let facing = movement.strip_prefix("face_").filter(|f| ["up", "down", "left", "right"].contains(f)).map(str::to_owned);
    v["elevation"] = json!(byte(8));
    v["range"] = json!({"x": byte(10) & 15, "y": byte(10) >> 4});
    v["facing"] = json!(facing);
    match (movement.as_str(), word(12)) {
        ("berry_tree_growth", _) => v["berry_tree"] = json!(word(14)),
        (_, 0) => v["sight"] = json!(0),
        (_, kind) => {
            v["sight"] = json!(word(14));
            // The others only notice somebody in front of them.
            v["sees_all_directions"] = json!(kind == 2);
        }
    }
    v["movement"] = json!(movement);
    if let Ok(s) = rom.follow(e + 16) {
        v["script"] = scripts.script(s, place, &format!("person/{}", byte(0)));
    }
    v["event_hides"] = if word(20) == 0 { Value::Null } else { json!(word(20)) };
    v
}

fn map_scripts(rom: &Rom, mut at: usize, place: &str, scripts: &mut Scripts, out: &mut Value) {
    let (mut callbacks, mut scenes) = (Vec::new(), Vec::new());
    for _ in 0..10 {
        let kind = rom.data.get(at).copied().unwrap_or(0);
        let when = ["", "load", "frame", "transition", "warp_into_map", "resume", "dive_warp", "return_to_field"];
        let (Some(when), Ok(to)) = (when.get(kind as usize).filter(|_| kind != 0), rom.follow(at + 1)) else { break };
        at += 5;
        if !matches!(kind, 2 | 4) {
            callbacks.push(json!({"when": when, "script": scripts.script(to, place, &format!("callback/{when}"))}));
            continue;
        }
        // Scripts for certain values of a variable
        for k in 0..40 {
            let e = to + 8 * k;
            let (Ok(variable), Ok(value)) = (rom.data.u16_at(e), rom.data.u16_at(e + 2)) else { break };
            let Some(s) = rom.follow(e + 4).ok().filter(|_| variable != 0) else { break };
            let n = scenes.len();
            scenes.push(json!({
                "when": when, "variable": format!("VAR_0x{variable:04X}"), "value": value, "script": scripts.script(s, place, &format!("scene/{n}")),
            }));
        }
    }
    (out["callbacks"], out["scenes"]) = (callbacks.into(), scenes.into());
}

/// Signs for the fields, barriers at their sides and the levels of height
fn fields(rom: &Rom, l: &Layout, out: &mut Value) {
    let (w, h) = l.size;
    let blocks = rom.u16s(l.blocks, w * h).unwrap_or_default();
    let share = l.sets[0].share().0;
    let wide = l.sets[0].wide;
    let behavior = |block: usize| -> u8 {
        let (set, k) = if block < share { (0, block) } else { (1, block - share) };
        let at = l.sets[set].attributes + if wide { 4 } else { 2 } * k;
        rom.data.get(at).copied().unwrap_or(0)
    };
    let (mut rows, mut heights, mut barriers) = (Vec::new(), Vec::new(), Vec::new());
    for (y, row) in blocks.chunks(w).enumerate() {
        let (mut signs, mut levels) = (String::new(), String::new());
        for (x, v) in row.iter().enumerate() {
            let kind = behavior((v & 0x3FF) as usize);
            signs.push(sign(kind, v >> 10 & 3 != 0, wide));
            levels.push(char::from_digit((v >> 12) as u32, 16).unwrap_or('0'));
            let sides: &[&str] = match kind {
                0x30 => &["right"],
                0x31 => &["left"],
                0x32 => &["up"],
                0x33 => &["down"],
                0x34 => &["up", "right"],
                0x35 => &["up", "left"],
                0x36 => &["down", "right"],
                0x37 => &["down", "left"],
                _ => &[],
            };
            barriers.extend(sides.iter().map(|s| json!({"x": x, "y": y, "side": s})));
        }
        rows.push(signs);
        heights.push(levels);
    }
    out["fields"] = grid(rows);
    out["fields"]["elevation"] = heights.into();
    out["barriers"] = barriers.into();
}

/// What a kind of block means. Most numbers are the same in all five games.
fn sign(kind: u8, blocked: bool, kanto: bool) -> char {
    match kind {
        // One can jump over ledges although they are blocked.
        0x38 => field::LEDGE_RIGHT,
        0x39 => field::LEDGE_LEFT,
        0x3A => field::LEDGE_UP,
        0x3B => field::LEDGE_DOWN,
        0x60 | 0x61 | 0x66..=0x6B => field::DOOR,
        0x80 if blocked => field::COUNTER,
        _ if blocked => field::BLOCKED,
        0x02 | 0x03 => field::GRASS,
        0x24 if !kanto => field::GRASS,
        0x13 => field::WATERFALL,
        0x10..=0x12 | 0x14 | 0x15 | 0x50..=0x53 => field::WATER,
        0x19..=0x1B if kanto => field::WATER,
        0x18..=0x1A | 0x22 | 0x2A => field::WATER,
        0x20 if !kanto => field::ICE,
        0x23 if kanto => field::ICE,
        _ => field::FREE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_have_a_meaning() {
        let hoenn = |k, b| sign(k, b, false);
        assert_eq!((hoenn(0, false), hoenn(0, true), hoenn(2, false), hoenn(0x15, false)), ('.', '#', 'g', 'w'));
        assert_eq!((hoenn(0x3B, true), hoenn(0x69, true), hoenn(0x80, true), hoenn(0x15, true)), ('v', 'd', 'c', '#'));
        assert_eq!((sign(0x20, false, false), sign(0x20, false, true), sign(0x23, false, true)), ('i', '.', 'i'));
    }
}
