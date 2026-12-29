//! What is on the maps: people, warps, signs, hidden items, triggers, and
//! where one can walk at which height.

use super::code::Code;
use super::files::{Files, Pair};
use super::layout::{Ground, Matrix, PIECE, Slopes, Tile, Zone, zones};
use super::ranges;
use super::scripts::{Scripts, facing};
use super::tables::{Index, item_id};
use super::wild;
use super::{Assets, texts::Texts};
use crate::bytes::Bytes;
use crate::gamedata::{Dataset, field, grid};
use rayon::prelude::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Everything that several maps need
pub struct World<'a> {
    pub pair: Pair,
    pub zones: Vec<Zone>,
    pub matrices: Vec<Matrix>,
    pub names: Vec<String>,
    files: &'a Files<'a>,
    slopes: Slopes,
}

/// A map in the grid of its matrix, in cells
#[derive(Clone, Default)]
pub struct Frame {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
    /// Column, row and piece of the cells that belong to the map
    pub cells: Vec<(usize, usize, usize)>,
}

impl<'a> World<'a> {
    pub fn read(files: &'a Files<'a>, code: &Code, index: &Index, pair: Pair) -> Self {
        let zones = zones(files, code, pair);
        let matrices = files.matrices.iter().map(|d| if pair.fifth() { Matrix::fifth(d) } else { Matrix::fourth(d) }.unwrap_or_default()).collect();
        let place = |z: &Zone| index.places.get(z.name).map(|n| n.trim().to_owned()).filter(|n| !n.is_empty());
        let places: Vec<Option<String>> = zones.iter().map(place).collect();
        let mut seen: HashMap<&str, usize> = HashMap::new();
        places.iter().flatten().for_each(|p| *seen.entry(p).or_default() += 1);
        // Many rooms share the name of their town.
        let name = |(i, p): (usize, &Option<String>)| match p {
            Some(p) if seen[p.as_str()] == 1 => p.clone(),
            Some(p) => format!("{p} · {}", inner_name(files, i).unwrap_or_else(|| format!("{i:03}"))),
            None => inner_name(files, i).unwrap_or_else(|| format!("Karte {i:03}")),
        };
        let names = places.iter().enumerate().map(name).collect();
        Self { pair, zones, matrices, names, files, slopes: if pair.fifth() { Slopes::read(code) } else { Slopes::default() } }
    }

    fn ground(&self, piece: usize) -> Option<Ground> {
        let d = self.files.land.get(piece)?;
        if self.pair.fifth() { Ground::fifth(d, &self.slopes) } else { Ground::fourth(d, self.pair) }
    }
}

/// Where a map is in its matrix
pub fn frame(zones: &[Zone], matrices: &[Matrix], zone: usize) -> Frame {
    let own = &zones[zone];
    let cells = |z: usize| matrices.get(own.matrix).map(|m| m.cells(z)).unwrap_or_default();
    // Variants of a map use the cells of the one they belong to.
    let parent = own.parent.filter(|p| zones.get(*p).is_some_and(|p| p.matrix == own.matrix));
    let cells = Some(cells(zone)).filter(|c| !c.is_empty()).or_else(|| Some(cells(parent?))).unwrap_or_default();
    let (Some(x), Some(y)) = (cells.iter().map(|c| c.0).min(), cells.iter().map(|c| c.1).min()) else { return Frame::default() };
    let (right, bottom) = cells.iter().fold((0, 0), |a, c| (a.0.max(c.0), a.1.max(c.1)));
    Frame { x, y, width: right + 1 - x, height: bottom + 1 - y, cells }
}

/// "C01R0101", the name the makers gave a map
fn inner_name(files: &Files, zone: usize) -> Option<String> {
    files.map_names.get(16 * zone..16 * zone + 16).and_then(|d| d.fixed_str(0, 16).ok()).filter(|n| !n.is_empty())
}

/// Sign for a kind of ground of the fourth generation, and the sides one
/// cannot cross
fn fourth_sign(t: Tile, johto: bool) -> (char, &'static [&'static str]) {
    let sides: &[&str] = match t.kind {
        0x30 => &["right"],
        0x31 => &["left"],
        0x32 => &["up"],
        0x33 => &["down"],
        0x34 => &["up", "right"],
        0x35 => &["up", "left"],
        0x36 => &["down", "right"],
        0x37 => &["down", "left"],
        0x49 => &["up", "down"],
        0x4A => &["left", "right"],
        _ => &[],
    };
    let sign = match t.kind {
        0x38 | 0x5D => field::LEDGE_RIGHT,
        0x39 | 0x5C => field::LEDGE_LEFT,
        0x3A | 0x5A => field::LEDGE_UP,
        0x3B | 0x5B => field::LEDGE_DOWN,
        0x4B | 0x4C => field::ROCK_CLIMB,
        0x13 => field::WATERFALL,
        0x19 if johto => field::WHIRLPOOL,
        0x10 | 0x15 | 0x11 | 0x12 | 0x14 => field::WATER,
        0x80 => field::COUNTER,
        0x5E | 0x5F | 0x62..=0x65 | 0x67 | 0x69 | 0x6A..=0x6F => field::DOOR,
        _ if t.blocked => field::BLOCKED,
        0x02 | 0x03 | 0xA6 | 0xA7 => field::GRASS,
        0x20 => field::ICE,
        0xA4 | 0xA5 if !johto => field::MARSH,
        0xA1..=0xA3 if !johto => field::DEEP_SNOW,
        _ => field::FREE,
    };
    (sign, sides)
}

/// Sign for a kind of ground of the fifth generation
fn fifth_sign(t: Tile) -> (char, &'static [&'static str]) {
    let sides: &[&str] = match t.kind {
        0x51 => &["right"],
        0x52 => &["left"],
        0x53 => &["up"],
        0x54 => &["down"],
        0x55 => &["up", "right"],
        0x56 => &["up", "left"],
        0x57 => &["down", "right"],
        0x58 => &["down", "left"],
        _ => &[],
    };
    let sign = match t.kind {
        0x72 => field::LEDGE_RIGHT,
        0x73 => field::LEDGE_LEFT,
        0x74 => field::LEDGE_UP,
        0x75 => field::LEDGE_DOWN,
        0x40 => field::WATERFALL,
        0xD4 => field::COUNTER,
        // Surfing is possible here.
        _ if t.flags & 2 != 0 && t.flags != 0xFFFF => field::WATER,
        _ if t.blocked => field::BLOCKED,
        0x06 | 0x07 if t.flags & 0x20 != 0 => field::DARK_GRASS,
        _ if t.flags & 0x24 == 0x24 => field::GRASS,
        0x18 => field::ICE,
        0x0C | 0x0D => field::DEEP_SAND,
        _ => field::FREE,
    };
    (sign, sides)
}

/// Grid of a map, sides one cannot cross, heights and fields with several levels
struct Walk {
    rows: Vec<String>,
    barriers: Vec<Value>,
    heights: Value,
    stacked: Vec<Value>,
}

/// Two digits are enough, and more would show how numbers are stored.
fn short(v: f32) -> Value {
    json!(tidy(v as f64))
}

fn walk(world: &World, matrix: usize, frame: &Frame, ground: &HashMap<usize, Ground>) -> Walk {
    let (w, h) = (frame.width * PIECE, frame.height * PIECE);
    let mut rows = vec![vec![field::OUTSIDE; w]; h];
    let mut heights: Vec<Vec<Option<f32>>> = vec![vec![None; w]; h];
    let (mut barriers, mut stacked) = (Vec::new(), Vec::new());
    for (cx, cy, piece) in &frame.cells {
        let Some(g) = ground.get(piece) else { continue };
        let raised = world.matrices.get(matrix).and_then(|m| m.heights.get(cy * m.width + cx)).map_or(0.0, |h| *h as f32 / 2.0);
        for (i, t) in g.tiles.iter().enumerate() {
            let (x, y) = ((cx - frame.x) * PIECE + i % PIECE, (cy - frame.y) * PIECE + i / PIECE);
            let (sign, sides) = if world.pair.fifth() { fifth_sign(*t) } else { fourth_sign(*t, world.pair == Pair::HeartGoldSoulSilver) };
            rows[y][x] = sign;
            barriers.extend(sides.iter().map(|s| json!({"x": x, "y": y, "side": s})));
            let Some(levels) = g.heights.get(i) else { continue };
            if t.blocked && levels.is_empty() {
                continue;
            }
            let levels: Vec<f32> = levels.iter().map(|l| l + raised).collect();
            heights[y][x] = levels.first().copied();
            if levels.len() > 1 && !t.blocked {
                stacked.push(json!({"x": x, "y": y, "heights": levels.iter().map(|l| short(*l)).collect::<Vec<_>>()}));
            }
        }
    }
    let flat: HashSet<u32> = heights.iter().flatten().flatten().map(|h| h.to_bits()).collect();
    let heights = match flat.len() {
        0 => Value::Null,
        1 => heights.iter().flatten().flatten().next().map_or(Value::Null, |h| short(*h)),
        _ => heights.iter().map(|r| r.iter().map(|h| h.map_or(Value::Null, short)).collect::<Value>()).collect(),
    };
    Walk { rows: rows.into_iter().map(|r| r.into_iter().collect()).collect(), barriers, heights, stacked }
}

fn connections(world: &World, zone: usize, frames: &[Frame]) -> Vec<Value> {
    let Some(m) = world.matrices.get(world.zones[zone].matrix).filter(|m| !m.zones.is_empty()) else { return Vec::new() };
    let at = |x: i64, y: i64| {
        let inside = x >= 0 && y >= 0 && x < m.width as i64 && y < m.height as i64;
        let i = (y * m.width as i64 + x) as usize;
        inside.then(|| m.zones.get(i).copied().filter(|_| m.pieces.get(i).is_some_and(Option::is_some))).flatten()
    };
    // In the fourth generation the first zone stands for all places nobody can reach.
    let own = &frames[zone];
    let mut out: BTreeMap<(usize, usize), Value> = BTreeMap::new();
    for (x, y, _) in &own.cells {
        for (d, (name, dx, dy)) in [("north", 0, -1), ("south", 0, 1), ("west", -1, 0), ("east", 1, 0)].into_iter().enumerate() {
            let Some(other) = at(*x as i64 + dx, *y as i64 + dy).filter(|o| *o != zone && *o < frames.len() && (*o > 0 || world.pair.fifth())) else { continue };
            let f = &frames[other];
            let offset = if dx == 0 { f.x as i64 - own.x as i64 } else { f.y as i64 - own.y as i64 };
            out.entry((d, other)).or_insert_with(|| json!({"direction": name, "map": format!("map/{other}"), "offset": offset * PIECE as i64}));
        }
    }
    out.into_values().collect()
}

/// Movements of the fourth generation by number
pub const MOVEMENTS: [&str; 55] = [
    "still", "player", "look_around", "wander", "walk_up_down", "walk_left_right", "look_up_left", "look_up_right", "look_down_left", "look_down_right",
    "look_up_down_left", "look_up_down_right", "look_up_left_right", "look_down_left_right", "look_up", "look_down", "look_left", "look_right",
    "spin_counterclockwise", "spin_clockwise", "walk_back_and_forth", "walk_up_right_left_down", "walk_right_left_down_up",
    "walk_down_up_right_left", "walk_left_down_up_right", "walk_left_right_down_up", "walk_up_left_right_down", "walk_down_up_left_right",
    "walk_right_down_up_left", "walk_left_up_down_right", "walk_up_down_right_left", "walk_right_left_up_down", "walk_down_right_left_up",
    "walk_right_up_down_left", "walk_up_down_left_right", "walk_left_right_up_down", "walk_down_left_right_up", "walk_up_left_down_right",
    "walk_down_right_up_left", "walk_left_down_right_up", "walk_right_up_left_down", "walk_up_right_down_left", "walk_down_left_up_right",
    "walk_left_up_right_down", "walk_right_down_left_up", "look_up_down", "look_left_right", "berry_soil", "follow_player",
    "spin_for_rematch", "follow_partner", "hidden_in_snow", "hidden_in_sand", "hidden_in_rock", "hidden_in_grass",
];

/// Items hidden in the ground: number of the script, item and quantity
fn hidden_items(code: &Code, items: usize) -> HashMap<u16, (u16, u16)> {
    let word = |e: &[u8], k: usize| u16::from_le_bytes([e[2 * k], e[2 * k + 1]]);
    let valid = |e: &[u8]| (1..items as u16).contains(&word(e, 0)) && (1..100).contains(&e[2]) && e[3] < 16 && word(e, 2) == 0 && word(e, 3) < 400;
    let Some((d, n)) = code.table(8, valid).filter(|t| t.1 > 100) else { return HashMap::new() };
    d.chunks_exact(8).take(n).map(|e| (word(e, 3), (word(e, 0), e[2] as u16))).collect()
}

struct Reader<'a> {
    world: &'a World<'a>,
    zone: usize,
    frame: &'a Frame,
    hidden: &'a HashMap<u16, (u16, u16)>,
    assets: &'a Assets,
}

impl Reader<'_> {
    /// Fields from the corner of the map instead of the corner of the matrix
    fn place(&self, x: i64, y: i64) -> (i64, i64) {
        (x - (self.frame.x * PIECE) as i64, y - (self.frame.y * PIECE) as i64)
    }

    fn script(&self, scripts: &mut Scripts, number: u16, who: &str) -> Value {
        scripts.used(number, self.world.zones[self.zone].scripts, &format!("map/{}", self.zone), who)
    }

    /// Fills in what the number of a script says about a person: a trainer or an item.
    fn person(&self, v: &mut Value, scripts: &mut Scripts, number: u16) {
        match number {
            ranges::TRAINERS..ranges::ITEMS => {
                let base = if number >= ranges::PARTNERS { ranges::PARTNERS } else { ranges::TRAINERS };
                v["trainer"] = scripts.trainer((number - base) as usize + 1);
            }
            ranges::ITEMS..ranges::HIDDEN_ITEMS => {
                if let Some((item, count)) = scripts.item(number) {
                    (v["item"], v["quantity"]) = (item_id(item), json!(count));
                }
            }
            _ => {}
        }
    }

    fn fourth(&self, d: &[u8], scripts: &mut Scripts, out: &mut Value) {
        let long = |at: usize| d.i32_at(at).unwrap_or(0) as i64;
        let word = |at: usize| d.u16_at(at).unwrap_or(0);
        let mut at = 0;
        let mut list = |size: usize| -> Vec<usize> {
            let count = d.u32_at(at).unwrap_or(0).min(1000) as usize;
            let from = at + 4;
            at = from + size * count;
            (0..count).map(|i| from + size * i).filter(|e| e + size <= d.len()).collect()
        };
        let (mut signs, mut hidden) = (Vec::new(), Vec::new());
        for (i, e) in list(20).into_iter().enumerate() {
            let (x, y) = self.place(long(e + 4), long(e + 8));
            let (number, kind) = (word(e), word(e + 2));
            let height = long(e + 12);
            if kind == 2 {
                let item = number.checked_sub(ranges::HIDDEN_ITEMS).and_then(|n| self.hidden.get(&n)).copied().unwrap_or((0, 0));
                hidden.push(json!({"x": x, "y": y, "height": height, "item": item_id(item.0), "quantity": item.1}));
                continue;
            }
            let from = ["any", "up", "down", "left", "right", "left_or_right", "up_or_down"].get(word(e + 16) as usize);
            signs.push(json!({"number": i, "x": x, "y": y, "height": height, "kind": kind, "read_facing": from, "script": self.script(scripts, number, &format!("sign/{i}"))}));
        }
        let mut people = Vec::new();
        for e in list(32) {
            let number = word(e);
            let (x, y) = self.place(word(e + 24) as i64, word(e + 26) as i64);
            let script = word(e + 10);
            let movement = MOVEMENTS.get(word(e + 4) as usize).map_or_else(|| format!("movement_{}", word(e + 4)), |m| m.to_string());
            let mut v = json!({
                "number": number, "x": x, "y": y, "height": tidy(long(e + 28) as f64 / 65536.0), "facing": facing(word(e + 12)), "movement": movement,
                "range": {"x": word(e + 20) as i16, "y": word(e + 22) as i16}, "sprite_number": word(e + 2),
                "event_hides": if word(e + 8) == 0 { Value::Null } else { json!(word(e + 8)) },
                "script": self.script(scripts, script, &format!("person/{number}")),
            });
            self.assets.person(&mut v, word(e + 2));
            self.person(&mut v, scripts, script);
            if word(e + 6) != 0 || v.get("trainer").is_some() {
                v["sight"] = json!(word(e + 14));
            }
            people.push(v);
        }
        let mut warps = Vec::new();
        for (i, e) in list(12).into_iter().enumerate() {
            let (x, y) = self.place(word(e) as i64, word(e + 2) as i64);
            warps.push(self.warp(i, x, y, word(e + 4), word(e + 6)));
        }
        let mut triggers = Vec::new();
        for (i, e) in list(16).into_iter().enumerate() {
            let (x, y) = self.place(word(e + 2) as i16 as i64, word(e + 4) as i16 as i64);
            triggers.push(json!({
                "number": i, "x": x, "y": y, "height": word(e + 10) as i16, "width": word(e + 6), "depth": word(e + 8), "variable": format!("VAR_0x{:04X}", word(e + 14)),
                "value": word(e + 12), "script": self.script(scripts, word(e), &format!("trigger/{i}")),
            }));
        }
        (out["warps"], out["triggers"], out["signs"], out["hidden_items"], out["people"]) =
            (warps.into(), triggers.into(), signs.into(), hidden.into(), people.into());
    }

    fn warp(&self, i: usize, x: i64, y: i64, map: u16, warp: u16) -> Value {
        let mut w = json!({"number": i, "x": x, "y": y, "to_warp": warp, "to_map": Value::Null});
        if (map as usize) < self.world.zones.len() {
            w["to_map"] = json!(format!("map/{map}"));
        } else {
            // Filled in by the program, such as in elevators
            w["set_by_program"] = json!(true);
            w["to_warp"] = Value::Null;
        }
        w
    }

    fn fifth(&self, d: &[u8], scripts: &mut Scripts, out: &mut Value) {
        let word = |at: usize| d.u16_at(at).unwrap_or(0);
        let long = |at: usize| d.i32_at(at).unwrap_or(0) as i64;
        let count = |k: usize| d.get(4 + k).copied().unwrap_or(0) as usize;
        let mut at = 8;
        let mut list = |k: usize, size: usize| -> Vec<usize> {
            let from = at;
            at += size * count(k);
            (0..count(k)).map(|i| from + size * i).filter(|e| e + size <= d.len()).collect()
        };
        // Some areas count along a line instead of in fields. The numbers say
        // which one, how far along it and how far beside it.
        let place = |v: &mut Value, rail: bool, line: [usize; 3], x: i64, y: i64| {
            let (x, y) = self.place(x, y);
            (v["x"], v["y"]) = if rail { (Value::Null, Value::Null) } else { (json!(x), json!(y)) };
            if rail {
                v["on_rail"] = json!({"line": word(line[0]), "along": word(line[1]) as i16, "beside": word(line[2]) as i16});
            }
        };
        let (mut signs, mut hidden) = (Vec::new(), Vec::new());
        for (i, e) in list(0, 20).into_iter().enumerate() {
            let rail = word(e + 6) == 1;
            let number = word(e);
            let height = if rail { Value::Null } else { json!(tidy(long(e + 16) as f64 / 65536.0)) };
            let line = [e + 8, e + 10, e + 12];
            if (ranges::HIDDEN_ITEMS..ranges::HIDDEN_ITEMS + 800).contains(&number) {
                let item = scripts.item(number);
                let mut v = json!({"height": height, "item": item.map(|i| item_id(i.0)), "quantity": item.map(|i| i.1)});
                place(&mut v, rail, line, long(e + 8), long(e + 12));
                hidden.push(v);
                continue;
            }
            let mut v = json!({"number": i, "height": height, "kind": word(e + 2), "read_facing": word(e + 4), "script": self.script(scripts, number, &format!("sign/{i}"))});
            place(&mut v, rail, line, long(e + 8), long(e + 12));
            signs.push(v);
        }
        let mut people = Vec::new();
        for e in list(1, 36) {
            let number = word(e);
            let rail = d.u32_at(e + 24).is_ok_and(|v| v == 1);
            let script = word(e + 10);
            let mut v = json!({
                "number": number, "height": tidy(long(e + 32) as f64 / 65536.0), "facing": facing(word(e + 12)), "movement": format!("movement_{}", word(e + 4)),
                "range": {"x": word(e + 20), "y": word(e + 22)}, "sprite_number": word(e + 2),
                "event_hides": if word(e + 8) == 0 { Value::Null } else { json!(word(e + 8)) },
                "script": self.script(scripts, script, &format!("person/{number}")),
            });
            self.assets.person(&mut v, word(e + 2));
            self.person(&mut v, scripts, script);
            if v.get("trainer").is_some() {
                v["sight"] = json!(word(e + 14));
            }
            place(&mut v, rail, [e + 28, e + 30, e + 32], word(e + 28) as i64, word(e + 30) as i64);
            people.push(v);
        }
        let mut warps = Vec::new();
        for (i, e) in list(2, 20).into_iter().enumerate() {
            let rail = word(e + 6) == 1;
            let mut w = self.warp(i, 0, 0, word(e), word(e + 2));
            // Positions are in units, 16 of which make a field.
            place(&mut w, rail, [e + 8, e + 10, e + 12], word(e + 8) as i64 / 16, word(e + 12) as i64 / 16);
            (w["height"], w["width"], w["depth"]) = (json!(word(e + 10) as i16 as f64 / 16.0), json!(word(e + 14)), json!(word(e + 16)));
            warps.push(w);
        }
        let mut triggers = Vec::new();
        for (i, e) in list(3, 22).into_iter().enumerate() {
            let rail = word(e + 8) == 1;
            let mut v = json!({
                "number": i, "height": word(e + 18) as i16, "width": word(e + 14), "depth": word(e + 16), "variable": format!("VAR_0x{:04X}", word(e + 4)),
                "value": word(e + 2), "script": self.script(scripts, word(e), &format!("trigger/{i}")),
            });
            place(&mut v, rail, [e + 10, e + 12, e + 14], word(e + 10) as i64, word(e + 12) as i64);
            triggers.push(v);
        }
        (out["warps"], out["triggers"], out["signs"], out["hidden_items"], out["people"]) =
            (warps.into(), triggers.into(), signs.into(), hidden.into(), people.into());
    }

    /// Scripts that run by themselves, always or while variables have values
    fn callbacks(&self, d: &[u8], scripts: &mut Scripts, out: &mut Value) {
        let word = |at: usize| d.u16_at(at).unwrap_or(0);
        let (mut callbacks, mut scenes) = (Vec::new(), Vec::new());
        let mut at = 0;
        // The size of an entry differs: one byte, then four in the older games
        let step = if self.world.pair.fifth() { 6 } else { 5 };
        while callbacks.len() < 16 {
            let kind = if self.world.pair.fifth() { word(at) } else { d.get(at).copied().unwrap_or(0) as u16 };
            if kind == 0 {
                break;
            }
            let value = at + step - 4;
            if kind == 1 {
                let mut e = value + 4 + d.u32_at(value).unwrap_or(0) as usize;
                while word(e) != 0 && e + 6 <= d.len() && scenes.len() < 64 {
                    let i = scenes.len();
                    scenes.push(json!({"variable": format!("VAR_0x{:04X}", word(e)), "value": word(e + 2), "script": self.script(scripts, word(e + 4), &format!("scene/{i}"))}));
                    e += 6;
                }
            } else {
                let i = callbacks.len();
                let when = [None, None, Some("map_change"), Some("returning"), Some("map_load")].get(kind as usize).copied().flatten();
                callbacks.push(json!({"when": when.map_or_else(|| json!(kind), |w| json!(w)), "script": self.script(scripts, word(value), &format!("callback/{i}"))}));
            }
            at += step;
        }
        (out["callbacks"], out["scenes"]) = (callbacks.into(), scenes.into());
    }
}

fn tidy(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// The weather of a map. Numbers without a known meaning stay numbers.
fn weather(pair: Pair, number: u8) -> Value {
    const SINNOH: [&str; 17] = [
        "clear", "cloudy", "rain", "heavy_rain", "thunderstorm", "snow", "heavy_snow", "blizzard", "", "ash", "sandstorm", "hail",
        "rising_rocks", "", "fog", "deep_fog", "dark",
    ];
    // The other numbers are not used by any map with known weather.
    let name = match (pair, number) {
        (Pair::HeartGoldSoulSilver, 0) => "clear",
        (Pair::HeartGoldSoulSilver, 1) => "rain",
        (Pair::HeartGoldSoulSilver, 5) => "snow",
        (Pair::HeartGoldSoulSilver, 11) => "dark",
        (Pair::HeartGoldSoulSilver, _) => "",
        // The next bit marks maps outside of buildings.
        (Pair::BlackWhite | Pair::Black2White2, _) => match number & 63 {
            0 => "clear",
            3 => "sandstorm",
            n => return json!(n),
        },
        _ => SINNOH.get(number as usize).copied().unwrap_or_default(),
    };
    if name.is_empty() { json!(number) } else { json!(name) }
}

/// Writes the records of all maps and their wild Pokémon.
#[allow(clippy::too_many_arguments)]
pub fn write(world: &World, code: &Code, index: &Index, scripts: &mut Scripts, texts: &mut Texts, trees: &[&[u8]], assets: &Assets, out: &mut Dataset) {
    let (files, pair) = (world.files, world.pair);
    if world.zones.is_empty() {
        out.notes.push("Die Karten wurden nicht gefunden.".into());
        return;
    }
    let frames: Vec<Frame> = (0..world.zones.len()).map(|z| frame(&world.zones, &world.matrices, z)).collect();
    let used: HashSet<usize> = frames.iter().flat_map(|f| f.cells.iter().map(|c| c.2)).collect();
    let ground: HashMap<usize, Ground> = used.into_par_iter().filter_map(|p| Some((p, world.ground(p)?))).collect();
    let hidden = hidden_items(code, index.items.len());
    for (z, zone) in world.zones.iter().enumerate() {
        scripts.map(z, zone.scripts, zone.texts);
    }
    let mut list: Vec<Value> = Vec::new();
    for (z, zone) in world.zones.iter().enumerate() {
        let mut v = json!({});
        let r = Reader { world, zone: z, frame: &frames[z], hidden: &hidden, assets };
        let events = files.events.get(zone.events).copied().unwrap_or(&[]);
        if pair.fifth() { r.fifth(events, scripts, &mut v) } else { r.fourth(events, scripts, &mut v) }
        r.callbacks(files.scripts.get(zone.callbacks).copied().unwrap_or(&[]), scripts, &mut v);
        list.push(v);
    }
    // Where the warps of a map are
    let doors: Vec<Vec<(Value, Value)>> = list.iter().map(|m| m["warps"].as_array().into_iter().flatten().map(|w| (w["x"].clone(), w["y"].clone())).collect()).collect();
    for (z, (zone, mut v)) in world.zones.iter().zip(list).enumerate() {
        let frame = &frames[z];
        for w in v["warps"].as_array_mut().into_iter().flatten() {
            let to = w["to_map"].as_str().and_then(|t| t.strip_prefix("map/")?.parse::<usize>().ok());
            let at = to.zip(w["to_warp"].as_u64()).and_then(|(m, n)| doors.get(m)?.get(n as usize).cloned());
            (w["to_x"], w["to_y"]) = at.unwrap_or_default();
        }
        let ways = walk(world, zone.matrix, frame, &ground);
        v["number"] = json!(z);
        let picture = format!("map/{z}");
        if assets.paths.contains(&picture) {
            v["picture"] = json!(picture);
        }
        v["inner_name"] = json!(inner_name(files, z));
        (v["width"], v["height"]) = (json!(frame.width * PIECE), json!(frame.height * PIECE));
        v["matrix"] = json!({"number": zone.matrix, "x": frame.x, "y": frame.y, "width": frame.width, "height": frame.height});
        (v["place"], v["area"]) = (json!(index.places.get(zone.name)), json!(zone.area));
        v["environment"] = json!(zone.kind);
        if let Some(k) = zone.kanto {
            v["region"] = json!(if k { "kanto" } else { "johto" });
        }
        if let Some(p) = zone.parent.filter(|p| *p != z && *p < world.zones.len()) {
            v["part_of"] = json!(format!("map/{p}"));
        }
        let songs: Vec<Value> = zone.music.iter().map(|m| assets.song(*m)).collect();
        v["music"] = songs.first().cloned().unwrap_or_default();
        if songs.iter().any(|s| *s != songs[0]) {
            let names: &[&str] = if pair.fifth() { &["spring", "summer", "autumn", "winter"] } else { &["day", "night"] };
            v["music_by_time"] = names.iter().zip(&songs).map(|(n, s)| (n.to_string(), s.clone())).collect::<serde_json::Map<_, _>>().into();
        }
        v["weather"] = weather(pair, zone.weather);
        v["connections"] = connections(world, z, &frames).into();
        v["fields"] = grid(ways.rows);
        v["barriers"] = ways.barriers.into();
        // The fourth generation puts people on the ground, whatever their own height is.
        for p in v["people"].as_array_mut().into_iter().flatten().filter(|_| !pair.fifth()) {
            let (Some(x), Some(y), Some(own)) = (p["x"].as_u64(), p["y"].as_u64(), p["height"].as_f64()) else { continue };
            let ground = if ways.heights.is_array() { &ways.heights[y as usize][x as usize] } else { &ways.heights };
            let levels = ways.stacked.iter().find(|s| s["x"] == json!(x) && s["y"] == json!(y)).and_then(|s| s["heights"].as_array()).cloned();
            let levels = levels.unwrap_or_else(|| vec![ground.clone()]);
            let near = levels.iter().filter_map(Value::as_f64).min_by(|a, b| (a - own).abs().total_cmp(&(b - own).abs()));
            if let Some(h) = near {
                p["height"] = json!(h);
            }
        }
        v["heights"] = ways.heights;
        if !ways.stacked.is_empty() {
            v["levels"] = ways.stacked.into();
        }
        let mut areas = zone.wild.and_then(|w| files.wild.get(w)).map(|d| wild::areas(d, pair)).unwrap_or_default();
        areas.extend(trees.get(z).map(|d| wild::trees(d)).unwrap_or_default());
        if !areas.is_empty() {
            v["encounters"] = json!(format!("encounters/{z}"));
            out.add("encounters", format!("encounters/{z}"), world.names[z].clone(), json!({"map": format!("map/{z}"), "areas": areas}));
        }
        // The name shown when one enters
        if index.places_file > 0 {
            texts.used((0, index.places_file, zone.name), &format!("map/{z}"), "place");
        }
        out.add("maps", format!("map/{z}"), world.names[z].clone(), v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ground_has_signs_in_both_generations() {
        let t = |kind, blocked, flags| Tile { kind, blocked, flags };
        assert_eq!([fourth_sign(t(2, false, 0), false).0, fourth_sign(t(0x3B, true, 0), false).0, fourth_sign(t(0, true, 0), false).0], ['g', 'v', '#']);
        assert_eq!(fourth_sign(t(0x30, false, 0), false), ('.', &["right"][..]));
        assert_eq!([fifth_sign(t(4, false, 0x24)).0, fifth_sign(t(0x3F, true, 0x83)).0, fifth_sign(t(1, true, 0x81)).0], ['g', 'w', '#']);
        assert_eq!(fifth_sign(t(0x75, true, 1)).0, 'v');
    }
}
