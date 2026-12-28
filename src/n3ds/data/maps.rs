//! What is on the maps of the sixth generation: people, ways to other maps,
//! signs, triggers, and where one can walk at which height.

use super::files::{Files, Members, Pair};
use super::layout::{BLOCK, Frame, Grid, Ground, OnRail, Rails, SIDE, Spot, UNIT, Zone};
use super::scripts::Scripts;
use super::tables::{Index, item_id};
use super::texts::{SYSTEM, Texts};
use super::wild;
use crate::bytes::Bytes;
use crate::cast::readable;
use crate::gamedata::{Dataset, field, grid};
use crate::n3ds::bch::Bch;
use crate::n3ds::rom::{Garc, Rom, package};
use rayon::prelude::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Archives with the maps
#[derive(Clone, Copy)]
pub struct Places {
    pub zones: &'static str,
    pub grids: &'static str,
    pub pieces: &'static str,
    /// Textures and animations of a region, and models that stand on the pieces
    pub areas: &'static str,
    pub objects: &'static str,
    /// Models of people, and the list that says which one a number means
    pub models: &'static str,
    pub people: &'static str,
}

pub fn places(pair: Pair) -> Places {
    match pair {
        Pair::XY => Places { zones: "a/0/1/2", grids: "a/0/4/2", pieces: "a/0/4/1", areas: "a/0/1/3", objects: "a/0/2/4", models: "a/0/2/1", people: "a/0/2/2" },
        _ => Places { zones: "a/0/1/3", grids: "a/0/4/0", pieces: "a/0/3/9", areas: "a/0/1/4", objects: "a/0/2/3", models: "a/0/2/1", people: "a/0/2/2" },
    }
}

/// Maps of a game without what is on them
pub struct Plan {
    pub zones: Vec<Zone>,
    pub grids: Vec<Grid>,
    /// Names of the maps as in their records
    pub names: Vec<String>,
    /// Internal name of each map: "t101r0101"
    pub inner: Vec<String>,
}

fn all(rom: &Rom, path: &str) -> Members {
    rom.find(path).map(|f| super::files::members(rom, f)).unwrap_or_default()
}

impl Plan {
    pub fn read(rom: &Rom, pair: Pair, places_of: &[String]) -> Self {
        let p = places(pair);
        let zones = Zone::all(&all(rom, p.zones));
        let grids: Vec<Grid> = all(rom, p.grids).iter().map(|d| Grid::parse(d).unwrap_or_default()).collect();
        // Map pieces are named after the place they show: "t101r0101_00_00".
        let pieces = rom.find(p.pieces).and_then(|f| Garc::parse(rom.data(f)).ok());
        let first = |z: &Zone| grids.get(z.grid)?.pieces.iter().flatten().next().copied();
        let wanted: HashSet<usize> = zones.iter().filter_map(first).collect();
        let found: HashMap<usize, String> = wanted.into_par_iter().filter_map(|i| {
            let d = pieces.as_ref()?.get(i);
            let name = Bch::parse(package(&d)?.1.get(1)?).ok()?.model_names().into_iter().next()?;
            Some((i, name.split('_').next()?.to_owned()))
        }).collect();
        let inner: Vec<String> = zones.iter().map(|z| first(z).and_then(|p| found.get(&p)).cloned().unwrap_or_default()).collect();
        let name = |z: &Zone| places_of.get(z.name).filter(|n| readable(n) && *n != "???");
        let mut seen: HashMap<&str, usize> = HashMap::new();
        zones.iter().filter_map(name).for_each(|n| *seen.entry(n).or_default() += 1);
        // Many rooms share the name of their town.
        // The place itself: the first one that belongs to no other. Test maps come before all.
        let mut main: HashMap<&str, usize> = HashMap::new();
        for (i, n) in zones.iter().enumerate().filter(|(i, z)| z.parent == *i && !inner[*i].starts_with("test")).filter_map(|(i, z)| Some((i, name(z)?))) {
            main.entry(n).or_insert(i);
        }
        let names = zones.iter().enumerate().map(|(i, z)| match name(z) {
            Some(n) if seen[n.as_str()] == 1 || main.get(n.as_str()) == Some(&i) => n.clone(),
            Some(n) if inner[i].is_empty() || inner[i].starts_with("world") => format!("{n} · {i:03}"),
            Some(n) => format!("{n} · {} ({i:03})", inner[i]),
            None => format!("Karte {i:03}"),
        }).collect();
        Self { zones, grids, names, inner }
    }

    pub fn frame(&self, zone: usize) -> Frame {
        self.zones.get(zone).and_then(|z| self.grids.get(z.grid)).map(|g| g.frame(zone)).unwrap_or_default()
    }
}

/// Items hidden in the ground: map, position in its grid with the height in
/// between, and the items. If there are several, one of them lies there by chance.
struct Hidden {
    zone: usize,
    at: [i16; 3],
    items: Vec<u16>,
    quantity: Option<i64>,
}

/// Two lists in the program whose rows are numbered on from 1: things that lie
/// there once, and right after them things that come back. X and Y have only the
/// first one, which leaves the item to a script (`given` by the place in the list).
fn hidden_items(code: &[(String, Vec<u8>)], zones: usize, items: usize, given: Option<&dyn Fn(usize) -> Option<(u16, i64)>>) -> Vec<Hidden> {
    let word = |d: &[u8], at: usize| d.u16_at(at).unwrap_or(0);
    let place = |d: &[u8]| std::array::from_fn(|k| d.i16_at(4 + 2 * k).unwrap_or(0));
    let is_item = |v: u16| (1..items).contains(&(v as usize));
    let once = |d: &[u8], number: usize| -> Option<Hidden> {
        if word(d, 2) as usize != number || word(d, 10) as usize >= zones {
            return None;
        }
        let (item, quantity) = match given {
            Some(g) => Some(g(number - 1)?).filter(|_| word(d, 0) as usize == number - 1).map(|g| (g.0, Some(g.1)))?,
            None => (word(d, 0), None),
        };
        is_item(item).then(|| Hidden { zone: word(d, 10) as usize, at: place(d), items: vec![item], quantity })
    };
    let again = |d: &[u8], number: usize| -> Option<Hidden> {
        let list: Vec<u16> = (0..6).map(|k| word(d, 10 + 2 * k)).collect();
        let fits = (word(d, 0) as usize) < zones && (word(d, 2) & 0x7FFF) as usize == number && list.iter().all(|i| is_item(*i));
        fits.then(|| Hidden { zone: word(d, 0) as usize, at: place(d), items: list, quantity: None })
    };
    for (_, d) in code {
        for from in (0..d.len().saturating_sub(14)).step_by(2) {
            if once(&d[from..], 1).is_none() {
                continue;
            }
            let mut out: Vec<Hidden> = d[from..].chunks_exact(14).zip(1..).map_while(|(r, n)| once(r, n)).collect();
            if out.len() < 20 {
                continue;
            }
            let (rest, first) = (&d[from + 14 * out.len()..], out.len() + 1);
            out.extend(rest.chunks_exact(22).zip(first..).map_while(|(r, n)| again(r, n)));
            return out;
        }
    }
    Vec::new()
}

/// Two digits are enough, and more would show how numbers are stored.
fn tidy(v: f32) -> Value {
    json!((v as f64 * 100.0).round() / 100.0)
}

/// Grid of a map with its heights
struct Walk {
    rows: Vec<String>,
    barriers: Vec<Value>,
    heights: Value,
    stacked: Vec<Value>,
}

fn walk(g: &Grid, zone: usize, f: Frame, ground: &HashMap<usize, Ground>, curved: Option<&Vec<Option<bool>>>) -> Walk {
    let (w, h) = (f.width * BLOCK, f.height * BLOCK);
    let mut rows = vec![vec![field::OUTSIDE; w]; h];
    let mut heights: Vec<Vec<Option<f32>>> = vec![vec![None; w]; h];
    let (mut barriers, mut stacked) = (Vec::new(), Vec::new());
    for (y, row) in rows.iter_mut().enumerate() {
        for (x, sign) in row.iter_mut().enumerate() {
            let (gx, gy) = (x + f.x * BLOCK, y + f.y * BLOCK);
            let Some(p) = g.pieces.get(gy / SIDE * g.width + gx / SIDE).copied().flatten().and_then(|p| ground.get(&p)) else { continue };
            if !g.is_of(zone, gx / BLOCK, gy / BLOCK) {
                continue;
            }
            let Some(t) = p.tiles.get(gy % SIDE * SIDE + gx % SIDE) else { continue };
            let levels = p.heights(gx % SIDE, gy % SIDE);
            let (s, sides) = match curved {
                // The fields of the piece itself are empty where ways are curved.
                Some(l) => match l.get(gy * g.width * SIDE + gx).copied().flatten() {
                    Some(true) => (field::FREE, &[][..]),
                    Some(false) => (field::BLOCKED, &[][..]),
                    // Beside the lines there may be ordinary ground. Its blocked fields go on
                    // where nothing is to be seen.
                    None if !levels.is_empty() && t.sign().0 != field::BLOCKED => t.sign(),
                    None => continue,
                },
                None => t.sign(),
            };
            *sign = s;
            barriers.extend(sides.iter().map(|s| json!({"x": x, "y": y, "side": s})));
            heights[y][x] = levels.first().copied();
            if levels.len() > 1 && s != field::BLOCKED {
                stacked.push(json!({"x": x, "y": y, "heights": levels.iter().map(|l| tidy(*l)).collect::<Vec<_>>()}));
            }
        }
    }
    let different: HashSet<u32> = heights.iter().flatten().flatten().map(|h| h.to_bits()).collect();
    let heights = match different.len() {
        0 => Value::Null,
        1 => heights.iter().flatten().flatten().next().map_or(Value::Null, |h| tidy(*h)),
        _ => heights.iter().map(|r| r.iter().map(|h| h.map_or(Value::Null, tidy)).collect::<Value>()).collect(),
    };
    Walk { rows: rows.into_iter().map(|r| r.into_iter().collect()).collect(), barriers, heights, stacked }
}

/// The compass of the lists: direction and the step behind the edge
const SIDES: [(&str, i64, i64); 4] = [("north", 0, -1), ("south", 0, 1), ("west", -1, 0), ("east", 1, 0)];

fn facing(v: u16) -> Value {
    match v {
        0 => json!("up"),
        1 => json!("down"),
        2 => json!("left"),
        3 => json!("right"),
        n => json!(n),
    }
}

/// A way to another map: its place in the lists of the maps
struct Way {
    zone: usize,
    index: usize,
    /// One walks on without a door. The direction is the one of travel.
    open: Option<&'static str>,
    x: i64,
    y: i64,
}

/// Field of a place on a line, counted from the corner of the map, and its height
fn field_of(s: &Spot, f: Frame) -> (i64, i64, f32) {
    let field = |v: f32, from: usize| (v / UNIT).floor() as i64 - (from * BLOCK) as i64;
    (field(s.at[0], f.x), field(s.at[2], f.y), s.at[1] / UNIT)
}

impl Way {
    fn parse(e: &[u8], f: Frame, rails: Option<&Rails>) -> Option<(Self, f32, usize, usize)> {
        if let (Some(on), Some(rails)) = (OnRail::parse(e, 6, 8, false), rails) {
            let s = rails.spot(on)?;
            let (x, y, height) = field_of(&s, f);
            let toward = match e[4] {
                0 => Some(s.down),
                1 => Some(s.down.map(|v| -v)),
                2 => Some(s.right),
                3 => Some(s.right.map(|v| -v)),
                _ => None,
            };
            let open = toward.filter(|_| e[5] == 5).map(|[x, z]| match (x.abs() > z.abs(), x > 0.0, z > 0.0) {
                (true, true, _) => "east",
                (true, false, _) => "west",
                (_, _, true) => "south",
                _ => "north",
            });
            // The size is given along the line and to its side.
            let size = |at: usize| e.i16_at(at).map(|n| n.unsigned_abs().max(1) as usize).ok();
            return Some((Self { zone: e.u16_at(0).ok()? as usize, index: e.u16_at(2).ok()? as usize, open, x, y }, height, size(16)?, size(18)?));
        }
        let (width, depth) = (e.u16_at(14).ok()? as usize, e.u16_at(16).ok()? as usize);
        // The middle of the first field in world units
        let corner = |at: usize| Some((e.i16_at(at).ok()? as f32 / UNIT).floor() as i64);
        let open = (e[5] == 5).then(|| ["south", "north", "east", "west"].get(e[4] as usize).copied()).flatten();
        let way = Self {
            zone: e.u16_at(0).ok()? as usize, index: e.u16_at(2).ok()? as usize, open,
            x: corner(8)? - (f.x * BLOCK) as i64, y: corner(12)? - (f.y * BLOCK) as i64,
        };
        Some((way, e.i16_at(10).ok()? as f32 / UNIT, width, depth))
    }
}

/// Maps next to each other: those in the same grid, and those one walks on to
fn connections(plan: &Plan, zone: usize, frames: &[Frame], ways: &[Vec<Way>]) -> Vec<Value> {
    let own = &frames[zone];
    let g = &plan.grids[plan.zones[zone].grid];
    let mut out: BTreeMap<(usize, usize), Value> = BTreeMap::new();
    if g.is_shared() {
        for (x, y) in (own.y..own.y + own.height).flat_map(|y| (own.x..own.x + own.width).map(move |x| (x, y))).filter(|(x, y)| g.neighbor(*x as i64, *y as i64) == Some(zone)) {
            for (d, (name, dx, dy)) in SIDES.into_iter().enumerate() {
                let Some(other) = g.neighbor(x as i64 + dx, y as i64 + dy).filter(|o| *o != zone && *o < frames.len()) else { continue };
                let o = &frames[other];
                let offset = if dx == 0 { o.x as i64 - own.x as i64 } else { o.y as i64 - own.y as i64 };
                out.entry((d, other)).or_insert_with(|| json!({"direction": name, "map": format!("map/{other}"), "offset": offset * BLOCK as i64}));
            }
        }
    }
    for w in &ways[zone] {
        let Some((d, direction)) = w.open.and_then(|o| Some((SIDES.iter().position(|s| s.0 == o)?, o))) else { continue };
        let Some(t) = ways.get(w.zone).and_then(|l| l.get(w.index)) else { continue };
        let offset = if matches!(direction, "north" | "south") { w.x - t.x } else { w.y - t.y };
        out.entry((d, w.zone)).or_insert_with(|| json!({"direction": direction, "map": format!("map/{}", w.zone), "offset": offset}));
    }
    out.into_values().collect()
}

/// The lines of all grids on which a map places something
pub fn rails(rom: &Rom, zones: &[Zone], grids: &[Grid], pieces: &str) -> HashMap<usize, Rails> {
    let on_lines = |z: &Zone| {
        z.lists().iter().zip([(6, 8, false), (36, 40, true), (6, 8, false), (8, 12, false), (8, 12, false)]).any(|(l, (flag, at, short))| l.iter().any(|e| OnRail::parse(e, flag, at, short).is_some()))
    };
    let used: HashSet<usize> = zones.iter().filter(|z| on_lines(z)).map(|z| z.grid).collect();
    let Some(archive) = rom.find(pieces).and_then(|f| Garc::parse(rom.data(f)).ok()) else { return HashMap::new() };
    let read = |n: usize| -> Option<(usize, Rails)> {
        let g = grids.get(n)?;
        let mut out = Rails::default();
        for (i, p) in g.pieces.iter().enumerate().filter_map(|(i, p)| Some((i, (*p)?))) {
            let middle = |k: usize| (k as f32 + 0.5) * SIDE as f32 * UNIT;
            out.add(&archive.get(p), middle(i % g.width), middle(i / g.width));
        }
        Some((n, out)).filter(|r| !r.1.is_empty())
    };
    used.into_par_iter().filter_map(read).collect()
}

/// Writes the records of all maps and their wild Pokémon.
#[allow(clippy::too_many_arguments)]
pub fn write(rom: &Rom, files: &Files, plan: &Plan, index: &Index, scripts: &mut Scripts, texts: &mut Texts, paths: &HashSet<&str>, out: &mut Dataset) {
    let p = places(files.pair);
    if plan.zones.is_empty() {
        out.notes.push("Die Karten wurden nicht gefunden.".into());
        return;
    }
    let frames: Vec<Frame> = (0..plan.zones.len()).map(|z| plan.frame(z)).collect();
    let pieces = rom.find(p.pieces).and_then(|f| Garc::parse(rom.data(f)).ok());
    let used: HashSet<usize> = plan.zones.iter().filter_map(|z| plan.grids.get(z.grid)).flat_map(|g| g.pieces.iter().flatten().copied()).collect();
    let ground: HashMap<usize, Ground> = used.into_par_iter().filter_map(|i| Some((i, Ground::parse(&pieces.as_ref()?.get(i))?))).collect();
    // Number of a person's look -> member with the model
    let models: HashMap<u16, u16> = all(rom, p.people).iter().filter_map(|d| Some((d.u16_at(0).ok()?, d.u16_at(20).ok()?))).collect();
    let rails = rails(rom, &plan.zones, &plan.grids, p.pieces);
    let curved: HashMap<usize, Vec<Option<bool>>> = rails.iter().filter(|(g, r)| r.covers(&plan.grids[**g])).map(|(g, r)| (*g, r.fields(&plan.grids[*g]))).collect();
    let ways: Vec<Vec<Way>> = plan.zones.iter().enumerate().map(|(z, zone)| zone.lists()[2].iter().filter_map(|e| Some(Way::parse(e, frames[z], rails.get(&zone.grid))?.0)).collect()).collect();
    let of_script = |i: usize| scripts.hidden(i);
    let hidden = hidden_items(&files.code, plan.zones.len(), index.items.len(), if files.pair == Pair::XY { Some(&of_script) } else { None });
    if hidden.is_empty() {
        out.notes.push("Die Liste der versteckten Items wurde nicht gefunden.".into());
    }
    let empty = Grid::default();

    for (z, zone) in plan.zones.iter().enumerate() {
        let f = frames[z];
        let id = format!("map/{z}");
        let grid_of = plan.grids.get(zone.grid).unwrap_or(&empty);
        let place = |x: i64, y: i64| (x - (f.x * BLOCK) as i64, y - (f.y * BLOCK) as i64);
        let [signs, people, exits, triggers, more] = zone.lists();
        let word = |e: &[u8], at: usize| e.u16_at(at).unwrap_or(0);
        // What is on a line gets the field below it, and its place on the line as well.
        let rail = |v: &mut Value, e: &[u8], flag: usize, at: usize| {
            let Some((on, s)) = rails.get(&zone.grid).and_then(|r| OnRail::parse(e, flag, at, flag == 36).map(|on| (on, r.spot(on)))) else { return };
            // A few name lines that are not there.
            (v["x"], v["y"], v["height"]) = s.map(|s| field_of(&s, f)).map_or_else(Default::default, |(x, y, h)| (json!(x), json!(y), tidy(h)));
            v["on_rail"] = json!({"line": on.line, "along": on.x, "beside": on.y});
            if flag != 36 {
                let size = |k: usize| word(e, at + k).cast_signed().unsigned_abs().max(1);
                (v["width"], v["depth"]) = (json!(size(8)), json!(size(10)));
            }
        };
        let signs: Vec<Value> = signs.iter().enumerate().map(|(i, e)| {
            let (x, y) = place(word(e, 8).into(), word(e, 10).into());
            let mut v = json!({
                "number": i, "x": x, "y": y, "width": word(e, 12), "depth": word(e, 14), "height": tidy(e.i32_at(16).unwrap_or(0) as f32 / UNIT), "kind": word(e, 2),
                "read_facing": word(e, 4), "script": scripts.used(word(e, 0), z, &format!("sign/{i}")),
            });
            rail(&mut v, e, 6, 8);
            v
        }).collect();
        let people: Vec<Value> = people.iter().map(|e| {
            let number = word(e, 0);
            let (x, y) = place(word(e, 40).into(), word(e, 42).into());
            let script = word(e, 10);
            let mut v = json!({
                "number": number, "x": x, "y": y, "height": tidy(e.f32_at(44).unwrap_or(0.0) / UNIT), "facing": facing(word(e, 12)), "movement": format!("movement_{}", word(e, 4)),
                "range": {"x": word(e, 24), "y": word(e, 26)}, "sprite_number": word(e, 2), "event_hides": if word(e, 8) == 0 { Value::Null } else { json!(word(e, 8)) },
                "script": scripts.used(script, z, &format!("person/{number}")),
            });
            rail(&mut v, e, 36, 40);
            if let Some(path) = models.get(&word(e, 2)).map(|m| format!("{}#{m}.0", p.models)).filter(|p| paths.contains(p.as_str())) {
                v["model"] = json!(path);
            }
            if let Some(t) = scripts.trainer(script) {
                v["trainer"] = t;
                v["sight"] = json!(word(e, 14));
            } else if word(e, 14) != 0 {
                v["sight"] = json!(word(e, 14));
            }
            if let Some((item, count)) = scripts.item(script) {
                (v["item"], v["quantity"]) = (item_id(item), json!(count));
            }
            v
        }).collect();
        let exits: Vec<Value> = exits.iter().enumerate().filter_map(|(i, e)| {
            let (w, height, width, depth) = Way::parse(e, f, rails.get(&zone.grid))?;
            let mut v = json!({"number": i, "x": w.x, "y": w.y, "height": tidy(height), "width": width, "depth": depth, "to_warp": w.index, "to_map": Value::Null});
            rail(&mut v, e, 6, 8);
            match ways.get(w.zone) {
                Some(to) => {
                    v["to_map"] = json!(format!("map/{}", w.zone));
                    (v["to_x"], v["to_y"]) = to.get(w.index).map(|t| (json!(t.x), json!(t.y))).unwrap_or_default();
                }
                // Filled in by the program, such as in elevators
                None => (v["set_by_program"], v["to_warp"]) = (json!(true), Value::Null),
            }
            Some(v)
        }).collect();
        let triggers: Vec<Value> = triggers.iter().chain(&more).enumerate().map(|(i, e)| {
            let (x, y) = place(word(e, 12).into(), word(e, 14).into());
            let variable = word(e, 4);
            let mut v = json!({
                "number": i, "x": x, "y": y, "height": tidy(e.i16_at(20).unwrap_or(0) as f32 / UNIT), "width": word(e, 16), "depth": word(e, 18),
                "variable": if variable == 0 { Value::Null } else { json!(format!("VAR_0x{variable:04X}")) }, "value": word(e, 2),
                "script": scripts.used(word(e, 0), z, &format!("trigger/{i}")),
            });
            rail(&mut v, e, 8, 12);
            v
        }).collect();
        let hidden: Vec<Value> = hidden.iter().filter(|h| h.zone == z).map(|h| {
            let (x, y) = place(h.at[0].into(), h.at[2].into());
            let mut v = json!({"x": x, "y": y, "height": tidy(h.at[1] as f32 / UNIT)});
            match h.items[..] {
                [item] => {
                    v["item"] = item_id(item);
                    if let Some(n) = h.quantity {
                        v["quantity"] = json!(n);
                    }
                }
                _ => v["one_of"] = h.items.iter().map(|i| item_id(*i)).collect(),
            }
            v
        }).collect();
        let ways_on = walk(grid_of, z, f, &ground, curved.get(&zone.grid));
        let mut v = json!({
            "number": z, "inner_name": plan.inner[z], "width": f.width * BLOCK, "height": f.height * BLOCK,
            "matrix": {"number": zone.grid, "x": f.x, "y": f.y, "width": f.width, "height": f.height, "fields": BLOCK},
            "place": index.places.get(zone.name).filter(|n| readable(n)), "area": zone.area, "music": scripts.song(zone.song),
            // The other numbers are no weather that one knows from their maps. X and Y
            // have a number for each region instead.
            "weather": match zone.settings & 31 { _ if files.pair == Pair::XY => Value::Null, 0 => json!("clear"), 5 => json!("sandstorm"), _ => Value::Null },
            "signs": signs, "people": people, "warps": exits, "triggers": triggers, "hidden_items": hidden,
            "connections": if grid_of.width > 0 { connections(plan, z, &frames, &ways) } else { Vec::new() },
            "fields": grid(ways_on.rows), "barriers": ways_on.barriers, "heights": ways_on.heights, "setup": scripts.start(z),
        });
        if paths.contains(id.as_str()) {
            v["picture"] = json!(id);
        }
        if !ways_on.stacked.is_empty() {
            v["levels"] = ways_on.stacked.into();
        }
        if zone.parent != z && zone.parent < plan.zones.len() {
            v["part_of"] = json!(format!("map/{}", zone.parent));
        }
        let mut areas = wild::areas(&zone.wild, files.pair);
        if files.pair == Pair::XY && plan.inner[z] == "i02" {
            // It starts with Lillipup, Dunsparce, Teddiursa and Aipom for the first type.
            let start: Vec<u8> = [506u32, 206, 216, 190].iter().flat_map(|v| v.to_le_bytes()).collect();
            match files.find_bytes(&start) {
                Some(d) => areas.extend(wild::safari(d)),
                None => out.notes.push("Die Liste der Kontaktsafari wurde nicht gefunden.".into()),
            }
        }
        if !areas.is_empty() {
            v["encounters"] = json!(format!("encounters/{z}"));
            out.add("encounters", format!("encounters/{z}"), plan.names[z].clone(), json!({"map": id, "areas": areas}));
        }
        // The name shown when one enters
        if let Some(file) = index.places_file {
            texts.used((SYSTEM, file, zone.name), &id, "place");
        }
        out.add("maps", id, plan.names[z].clone(), v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_items_are_two_lists_in_a_row() {
        let once = (1..=25u16).flat_map(|n| [n + 40, n, 10 + n, 2, 30, 3, 128]);
        let again = (26..=27u16).flat_map(|n| [4, n | 0x8000, 7, 0xFFEE, 8, 1, 1, 2, 2, 3, 3]);
        let words: Vec<u16> = [9, 9, 9].into_iter().chain(once).chain(again).chain([999; 11]).collect();
        let code = [("code.bin".to_owned(), words.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>())];
        let l = hidden_items(&code, 5, 100, None);
        assert_eq!((l.len(), l[0].zone, l[0].at, l[0].items.as_slice()), (27, 3, [11, 2, 30], &[41][..]));
        assert_eq!((l[26].zone, l[26].at, l[26].items.as_slice()), (4, [7, -18, 8], &[1, 1, 2, 2, 3, 3][..]));
        // With fewer maps than the rows name, it is another table.
        assert!(hidden_items(&code, 3, 100, None).is_empty());
        // Where a script knows the items, rows are numbered from 0.
        let rows: Vec<u16> = (0..30u16).flat_map(|n| [n, n + 1, 5, 2, 6, 1, 128]).collect();
        let code = [("code.bin".to_owned(), rows.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>())];
        let l = hidden_items(&code, 5, 100, Some(&|i| Some((i as u16 + 1, 3))));
        assert_eq!((l.len(), l[29].items[0], l[29].quantity), (30, 30, Some(3)));
    }
}
