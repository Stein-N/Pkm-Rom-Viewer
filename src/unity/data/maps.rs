//! Zones of the game as maps with fields, like those of the games for the DS:
//! the outside is one large grid, rooms have a grid of their own.

use super::super::files::{Files, Library};
use super::super::model::{self, Door};
use super::super::value::Value as Object;
use super::super::{source, world};
use super::scripts::Scripts;
use super::texts::Texts;
use super::{Game, id_of};
use crate::gamedata::{Dataset, field, grid};
use crate::nds::data::MOVEMENTS;
use crate::switch::data::tables::item_id;
use rayon::prelude::*;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Fields along the edge of a piece
pub const PIECE: i64 = 32;
/// Pieces in a row of the outside
const COLUMNS: i64 = 30;
/// A flag with this number is none.
const NO_FLAG: i64 = 4000;
/// Models of things follow those of people, behind them those of Pokémon.
const GIMMICKS: i64 = 500;
const POKEMON: i64 = 10_000;

/// Numbers of the grids that several zones share. Rooms follow behind them.
pub const OUTSIDE: usize = 0;
pub const SAFARI: usize = 1;

/// One zone and where it is in its grid
pub struct Zone {
    pub name: String,
    pub data: Object,
    /// Number of the grid
    pub matrix: usize,
    /// Corner and size in pieces
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
    /// Kinds of ground of the pieces, none where the zone has no part
    pieces: Vec<Option<Vec<i64>>>,
    /// Which pieces belong to the zone
    cells: Vec<bool>,
}

pub struct Zones {
    pub list: Vec<Zone>,
    /// Numbers of the zones in the pieces of the shared grids, and their width
    grids: HashMap<usize, (Vec<i64>, i64)>,
}

/// Where a zone is, for worlds and pictures
pub struct Spot {
    /// "C01"
    pub zone: String,
    /// Bundle of its models below the ones for places
    pub bundle: String,
    pub matrix: usize,
    /// Corner and size in fields
    pub corner: [i64; 2],
    pub size: [i64; 2],
    /// Label of the name of the place
    pub labels: [String; 2],
}

/// Where a place of a world is that counts from its corner
pub fn corner_of(x: f32) -> i64 {
    // The world runs to the other side than the grid.
    if x < 0.0 { (-x).floor() as i64 } else { x.floor() as i64 }
}

fn numbers(v: &Object) -> Vec<i64> {
    match v {
        Object::Ints(l) => l.iter().map(|n| i64::from(*n)).collect(),
        Object::List(l) => l.iter().map(Object::int).collect(),
        _ => Vec::new(),
    }
}

impl Zones {
    pub fn read(game: &Game) -> Self {
        let info = game.setting("mapInfo");
        let names = game.names("ZoneID");
        let mut matrices: HashMap<i64, Option<(Object, i64)>> = HashMap::new();
        let mut blocks: HashMap<i64, Option<Vec<i64>>> = HashMap::new();
        let mut grids: HashMap<i64, Option<(Vec<i64>, i64)>> = HashMap::new();
        let mut shared: HashMap<usize, (Vec<i64>, i64)> = HashMap::new();
        let mut list: Vec<Zone> = Vec::new();
        // Several zones have the same rooms.
        let mut rooms: HashMap<String, usize> = HashMap::new();
        let mut block = |p: &Object| blocks.entry(p.get("m_PathID").int()).or_insert_with(|| Some(numbers(game.follow(p)?.get("Attributes"))).filter(|l| l.len() == (PIECE * PIECE) as usize)).clone();
        for z in info.get("ZoneData").list() {
            let number = z.get("ZoneID").int();
            let name = names.get(&number).map_or(format!("ZONE_{number}"), |n| (*n).to_owned());
            let kinds = matrices.entry(z.get("Attribute.m_PathID").int()).or_insert_with(|| {
                let m = game.follow(z.get("Attribute"))?;
                let w = m.get("Width").int().max(1);
                Some((m, w))
            });
            let own = grids.entry(z.get("ZoneGrid.m_PathID").int()).or_insert_with(|| {
                let g = game.follow(z.get("ZoneGrid"))?;
                Some((numbers(g.get("ZoneIDs")), g.get("Width").int().max(1)))
            });
            let bundle = z.get("AssetBundleName").text().to_lowercase();
            let room = if bundle.is_empty() { number as usize } else { *rooms.entry(bundle).or_insert(number as usize) };
            let mut zone = Zone { name, data: Object::List(Vec::new()), matrix: room + 2, x: 0, y: 0, width: 0, height: 0, pieces: Vec::new(), cells: Vec::new() };
            let list_of = kinds.as_ref().map_or(&[][..], |k| k.0.get("AttributeBlocks").list());
            let columns = kinds.as_ref().map_or(1, |k| k.1);
            match own {
                Some((ids, wide)) => {
                    // Zones of the outside have some pieces of a common grid.
                    let mine: Vec<(i64, i64)> = ids.iter().enumerate().filter(|(_, id)| **id == number).map(|(i, _)| (i as i64 % *wide, i as i64 / *wide)).collect();
                    zone.matrix = if *wide == COLUMNS { OUTSIDE } else { SAFARI };
                    shared.entry(zone.matrix).or_insert_with(|| (ids.clone(), *wide));
                    if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (mine.iter().map(|c| c.0).min(), mine.iter().map(|c| c.1).min(), mine.iter().map(|c| c.0).max(), mine.iter().map(|c| c.1).max()) {
                        (zone.x, zone.y, zone.width, zone.height) = (x0, y0, x1 - x0 + 1, y1 - y0 + 1);
                        for y in y0..=y1 {
                            for x in x0..=x1 {
                                let has = mine.contains(&(x, y));
                                zone.cells.push(has);
                                zone.pieces.push(if has { list_of.get((y * columns + x) as usize).and_then(&mut block) } else { None });
                            }
                        }
                    }
                }
                None => {
                    (zone.width, zone.height) = (columns, (list_of.len() as i64 + columns - 1) / columns);
                    zone.pieces = list_of.iter().map(&mut block).collect();
                    zone.pieces.resize((zone.width * zone.height) as usize, None);
                    zone.cells = vec![true; zone.pieces.len()];
                    zone.trim();
                }
            }
            zone.data = z.clone();
            list.push(zone);
        }
        Self { list, grids: shared }
    }

    pub fn spots(&self) -> Vec<Spot> {
        self.list.iter().filter(|z| z.width > 0 && !z.data.get("AssetBundleName").text().is_empty()).map(|z| Spot {
            zone: z.name.clone(), bundle: z.data.get("AssetBundleName").text().to_owned(), matrix: z.matrix, corner: [z.x * PIECE, z.y * PIECE], size: [z.width * PIECE, z.height * PIECE],
            labels: ["MSLabel", "PokePlaceName"].map(|k| z.data.get(k).text().to_owned()),
        }).collect()
    }

    /// Number of a zone by the name in the metadata
    pub fn named(&self, name: &str) -> Option<usize> {
        self.list.iter().position(|z| z.name.eq_ignore_ascii_case(name))
    }

    pub fn id(&self, number: i64) -> Option<String> {
        let z = self.list.get(usize::try_from(number).ok()?)?;
        Some(format!("map/{}", z.name))
    }

    /// The zone at a field of a grid that several zones share
    fn at(&self, matrix: usize, x: i64, y: i64) -> Option<usize> {
        let (ids, wide) = self.grids.get(&matrix)?;
        let cell = usize::try_from((y / PIECE) * wide + x / PIECE).ok().filter(|_| x >= 0 && y >= 0 && x < wide * PIECE)?;
        usize::try_from(*ids.get(cell)?).ok().filter(|z| *z < self.list.len())
    }
}

impl Zone {
    /// Leaves out pieces behind the end of a room.
    fn trim(&mut self) {
        let row = |z: &Self, y: i64| (0..z.width).any(|x| z.pieces[(y * z.width + x) as usize].is_some());
        while self.height > 1 && !row(self, self.height - 1) {
            self.height -= 1;
            self.pieces.truncate((self.width * self.height) as usize);
        }
        while self.width > 1 && (0..self.height).all(|y| self.pieces[(y * self.width + self.width - 1) as usize].is_none()) {
            let w = self.width as usize;
            self.pieces = self.pieces.chunks(w).flat_map(|r| r[..w - 1].to_vec()).collect();
            self.width -= 1;
        }
        self.cells = vec![true; self.pieces.len()];
    }

    /// The kind of ground at a field from the corner of the zone
    fn ground(&self, x: i64, y: i64) -> Option<i64> {
        let piece = self.pieces.get(usize::try_from((y / PIECE) * self.width + x / PIECE).ok()?)?.as_ref()?;
        piece.get((y % PIECE * PIECE + x % PIECE) as usize).copied()
    }
}

/// Sign for a kind of ground and the sides one cannot cross. Thousands are the
/// kind, the rest tells whether something is in the way.
fn sign(value: i64, wet: &HashSet<i64>, grass: &HashSet<i64>) -> (char, &'static [&'static str]) {
    let (kind, blocked) = (value / 1000, value % 1000 != 0);
    let sides: &[&str] = match kind {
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
    let sign = match kind {
        0x38 => field::LEDGE_RIGHT,
        0x39 => field::LEDGE_LEFT,
        0x3A => field::LEDGE_UP,
        0x3B => field::LEDGE_DOWN,
        0x4B | 0x4C => field::ROCK_CLIMB,
        0x13 => field::WATERFALL,
        0x80 => field::COUNTER,
        // Doors, stairs and mats that lead somewhere else
        0x5E..=0x6F => field::DOOR,
        _ if blocked => field::BLOCKED,
        // One walks over bridges, whatever is below.
        0x70..=0x7D => field::FREE,
        k if wet.contains(&k) => field::WATER,
        0xA4 | 0xA5 => field::MARSH,
        0xA1..=0xA3 => field::DEEP_SNOW,
        0x20 => field::ICE,
        k if grass.contains(&k) => field::GRASS,
        _ => field::FREE,
    };
    (sign, sides)
}

const WEATHER: [&str; 17] = [
    "clear", "cloudy", "rain", "heavy_rain", "thunderstorm", "snow", "heavy_snow", "blizzard", "", "ash", "sandstorm", "hail", "rising_rocks", "", "fog", "deep_fog", "dark",
];
const KINDS: [&str; 6] = ["town", "route", "cave", "indoor", "pokemon_center", "underground"];

/// First field and number of the fields whose middle is inside of a stretch.
/// The middle of a field is a whole number. Between two fields `after` says
/// which one it is.
fn covered(middle: f32, size: f32, after: bool) -> (i64, i64) {
    let (low, high) = (middle - size / 2.0 + 0.01, middle + size / 2.0 - 0.01);
    let (first, last) = (low.ceil() as i64, high.floor() as i64);
    if last >= first { (first, last - first + 1) } else { (if after { middle.ceil() } else { middle.floor() } as i64, 1) }
}

/// Degrees of a turn as a direction
fn facing(turn: f32) -> &'static str {
    match (turn.rem_euclid(360.0) / 90.0).round() as i64 % 4 {
        0 => "down",
        1 => "left",
        2 => "up",
        _ => "right",
    }
}

fn tidy(v: f32) -> f64 {
    (f64::from(v) * 100.0).round() / 100.0
}

/// Everything that a zone has, by the number of the zone
#[derive(Default)]
struct Things {
    people: Vec<Value>,
    signs: Vec<Value>,
    hidden_items: Vec<Value>,
    triggers: Vec<Value>,
    warps: Vec<Value>,
}

struct Writer<'a, 'b> {
    game: &'a Game<'b>,
    zones: &'a Zones,
    trainers: &'a HashMap<i64, String>,
    flags: HashMap<i64, &'a str>,
    works: HashMap<i64, &'a str>,
    people: Vec<String>,
    gimmicks: Vec<String>,
}

/// "Environments/persons/field/fc0028_00", if there is a model like that
fn model(game: &Game, bundle: &str) -> Option<String> {
    ["Environments/", "Characters/", "Pokemon Database/", ""].iter().map(|d| format!("{d}{bundle}")).find(|p| game.has_asset(p))
}

impl Writer<'_, '_> {
    /// Zone and field of a thing. The outside counts from the corner of the
    /// grid, some things have their place in the world instead.
    fn place(&self, own: Option<usize>, grid: Option<usize>, x: f32, y: f32) -> Option<(usize, i64, i64)> {
        let (x, y) = (corner_of(x), y.floor() as i64);
        let zone = match grid {
            Some(g) => self.zones.at(g, x, y).or(own.filter(|z| self.zones.list[*z].matrix == g))?,
            None => own?,
        };
        let z = &self.zones.list[zone];
        Some((zone, x - z.x * PIECE, y - z.y * PIECE))
    }

    fn flag(&self, number: i64) -> Option<&str> {
        (number != NO_FLAG).then(|| self.flags.get(&number).copied()).flatten()
    }

    fn person(&self, d: &Object, zone: usize, at: (i64, i64), n: usize, scripts: &mut Scripts, near: &str) -> Value {
        let who = format!("person/{n}");
        let map = format!("map/{}", self.zones.list[zone].name);
        let graphic = d.get("ObjectGraphicIndex").int();
        let code = d.get("MoveCode").int();
        let mut v = json!({
            "number": n, "inner_name": d.get("ID").text(), "x": at.0, "y": at.1, "height": d.get("HeightLayer").int(), "facing": facing(d.get("Rotation").float()), "rotation": tidy(d.get("Rotation").float().rem_euclid(360.0)),
            "movement": MOVEMENTS.get(code as usize).map_or_else(|| format!("movement_{code}"), |m| (*m).to_owned()),
            "range": {"x": d.get("MoveLimit.x").int(), "y": d.get("MoveLimit.y").int()}, "event_hides": self.flag(d.get("Work").int()), "script": scripts.used(d.get("TalkLabel").text(), near, &map, &who),
        });
        let bundle = match graphic {
            ..0 => None,
            g if g < self.people.len() as i64 => self.people.get(g as usize).map(|m| format!("persons/field/{m}")),
            g if g >= POKEMON => {
                let id = id_of("pokemon", g / POKEMON);
                v["pokemon"] = json!(id);
                None
            }
            g => g.checked_sub(GIMMICKS).and_then(|g| self.gimmicks.get(g as usize)).cloned(),
        };
        if let Some(m) = bundle.and_then(|b| model(self.game, &b)) {
            v["model"] = json!(m);
        }
        if let Some(l) = Some(scripts.used(d.get("ContactLabel").text(), near, &map, &who)).filter(|l| !l.is_null()) {
            v["contact_script"] = l;
        }
        if let Some(t) = self.trainers.get(&d.get("TrainerID").int()) {
            v["trainer"] = json!(t);
            v["sight"] = json!(d.get("MoveParam0").int());
        }
        if let Some((item, quantity)) = scripts.item(d.get("TalkLabel").text(), near) {
            (v["item"], v["quantity"]) = (item_id(item), json!(quantity));
        }
        v
    }

    fn placed(&self, d: &Object, own: Option<usize>, grid: Option<usize>, scripts: &mut Scripts, all: &mut [Things]) {
        let Some((zone, x, y)) = self.place(own, grid, d.get("Position.x").float(), d.get("Position.y").float()) else { return };
        let near = self.zones.list[zone].name.to_lowercase();
        let map = format!("map/{}", self.zones.list[zone].name);
        let label = d.get("TalkLabel").text();
        let (height, graphic) = (d.get("HeightLayer").int(), d.get("ObjectGraphicIndex").int());
        if graphic < 0 && d.get("Dowsing").int() > 0 {
            if let Some((item, quantity)) = scripts.item(label, &near) {
                let n = all[zone].hidden_items.len();
                let script = scripts.used(label, &near, &map, &format!("hidden_item/{n}"));
                all[zone].hidden_items.push(json!({"number": n, "x": x, "y": y, "height": height, "item": item_id(item), "quantity": quantity, "script": script, "event_hides": self.flag(d.get("Work").int())}));
                return;
            }
        }
        if graphic < 0 {
            let n = all[zone].signs.len();
            let mut v = json!({"number": n, "inner_name": d.get("ID").text(), "x": x, "y": y, "height": height, "script": scripts.used(label, &near, &map, &format!("sign/{n}"))});
            let size = [d.get("Size.x").int(), d.get("Size.y").int()];
            if size.iter().any(|s| *s > 1) {
                (v["width"], v["depth"]) = (json!(size[0]), json!(size[1]));
            }
            all[zone].signs.push(v);
            return;
        }
        let n = all[zone].people.len();
        let v = self.person(d, zone, (x, y), n, scripts, &near);
        all[zone].people.push(v);
    }

    fn trigger(&self, d: &Object, own: Option<usize>, grid: Option<usize>, scripts: &mut Scripts, all: &mut [Things]) {
        let Some((zone, x, y)) = self.place(own, grid, d.get("Position.x").float(), d.get("Position.y").float()) else { return };
        let n = all[zone].triggers.len();
        let map = format!("map/{}", self.zones.list[zone].name);
        let script = scripts.used(d.get("ContactLabel").text(), &self.zones.list[zone].name.to_lowercase(), &map, &format!("trigger/{n}"));
        let work = d.get("Work").int();
        all[zone].triggers.push(json!({
            "number": n, "inner_name": d.get("ID").text(), "x": x, "y": y, "height": d.get("HeightLayer").int(), "width": d.get("Size.x").int(), "depth": d.get("Size.y").int(),
            "variable": self.works.get(&work).map_or_else(|| format!("WORK_{work}"), |w| (*w).to_owned()), "value": d.get("Param").int(), "script": script,
        }));
    }

    fn warp(&self, d: &Object, own: Option<usize>, grid: Option<usize>, all: &mut [Things]) {
        // Which way one has to walk, none if it is enough to stand there
        let way = [None, Some("left"), Some("down"), Some("right"), Some("up")].get(d.get("InputDir").size()).copied().flatten();
        let (first, width) = covered(d.get("Position.x").float().abs(), d.get("Size.x").float(), way == Some("right"));
        let (top, depth) = covered(d.get("Position.z").float(), d.get("Size.y").float(), way == Some("down"));
        let Some((zone, x, y)) = self.place(own, grid, first as f32, top as f32) else { return };
        let n = all[zone].warps.len();
        let (to, place) = (d.get("WarpZone").int(), d.get("WarpIndex").size());
        let target = usize::try_from(to).ok().and_then(|t| self.zones.list.get(t));
        let end = target.and_then(|t| t.data.get("Locators").list().get(place));
        let mut v = json!({"number": n, "x": x, "y": y, "height": tidy(d.get("Position.y").float()), "to_warp": place, "to_map": self.zones.id(to), "to_x": null, "to_y": null});
        if let (Some(t), Some(e)) = (target, end) {
            let (x, y) = (corner_of(e.get("x").float()) - t.x * PIECE, e.get("y").float().floor() as i64 - t.y * PIECE);
            (v["to_x"], v["to_y"]) = (json!(x), json!(y));
        }
        if let Some(w) = way {
            v["enter_facing"] = json!(w);
        }
        if width > 1 || depth > 1 {
            (v["width"], v["depth"]) = (json!(width), json!(depth));
        }
        all[zone].warps.push(v);
    }

    /// The field in front of which a door stands is the nearest one that is a door.
    fn door(&self, d: &Door, (to, place): (i64, usize), zone: usize, wet: &HashSet<i64>, all: &mut [Things]) {
        let grid = Some(self.zones.list[zone].matrix).filter(|m| *m <= SAFARI);
        let (x, z) = (d.at.x, d.at.z - 0.5);
        let Some((zone, ..)) = self.place(Some(zone), grid, x, z) else { return };
        let frame = &self.zones.list[zone];
        let (x, z) = (x - (frame.x * PIECE) as f32, z - (frame.y * PIECE) as f32);
        let is_door = |x: i64, y: i64| frame.ground(x, y).is_some_and(|g| sign(g, wet, &HashSet::new()).0 == field::DOOR);
        let near = (-2..=2).flat_map(|b| (-2..=2).map(move |a| (a, b))).map(|(a, b)| (x.floor() as i64 + a, z.floor() as i64 + b)).filter(|(a, b)| *a >= 0 && *b >= 0 && is_door(*a, *b));
        let away = |c: &(i64, i64)| (c.0 as f32 + 0.5 - x).hypot(c.1 as f32 + 0.5 - z);
        let (fx, fy) = near.min_by(|a, b| away(a).total_cmp(&away(b))).unwrap_or((x.floor() as i64, z.floor() as i64));
        let target = usize::try_from(to).ok().and_then(|t| self.zones.list.get(t));
        // Tables may already have the same one.
        let Some(to) = self.zones.id(to).filter(|_| fx >= 0 && fy >= 0 && fx < frame.width * PIECE && fy < frame.height * PIECE) else { return };
        if all[zone].warps.iter().any(|w| w["to_map"] == json!(to) && w["x"] == json!(fx) && w["y"] == json!(fy)) {
            return;
        }
        let mut v = json!({"number": all[zone].warps.len(), "inner_name": d.name, "kind": "door", "x": fx, "y": fy, "height": tidy(d.at.y), "to_warp": place, "to_map": to, "to_x": null, "to_y": null, "enter_facing": "up"});
        if let (Some(t), Some(e)) = (target, target.and_then(|t| t.data.get("Locators").list().get(place))) {
            (v["to_x"], v["to_y"]) = (json!(corner_of(e.get("x").float()) - t.x * PIECE), json!(e.get("y").float().floor() as i64 - t.y * PIECE));
        }
        if !d.open {
            v["closed"] = json!(true);
        }
        all[zone].warps.push(v);
    }
}

/// Doors of the buildings, which are in the models: zones of the bundle and door
pub fn doors(library: &Library, zones: &Zones) -> Vec<(Vec<usize>, Door)> {
    let mut by: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, z) in zones.list.iter().enumerate() {
        if let Some(b) = source::bundle(library, z.data.get("AssetBundleName").text()) {
            by.entry(b).or_default().push(i);
        }
    }
    let shared = |z: usize| zones.list[z].matrix <= SAFARI;
    let bundles: Vec<String> = by.iter().filter(|(_, z)| shared(z[0])).map(|e| e.0.clone()).collect();
    let owners: Vec<(String, String)> = by.iter().flat_map(|(b, l)| l.iter().map(|z| (zones.list[*z].name.clone(), b.clone()))).filter(|(_, b)| bundles.contains(b)).collect();
    let parts: HashMap<String, HashSet<String>> = world::parts(&bundles, &owners).into_iter().map(|p| (p.bundle, p.others)).collect();
    let read = |(b, list): (&String, &Vec<usize>)| -> Vec<(Vec<usize>, Door)> {
        let mut files = Files::new(library);
        let none = HashSet::new();
        let others = parts.get(b).unwrap_or(&none);
        let found = files.open(b).and_then(|f| source::prefab(&files, f)).and_then(|top| model::doors(&mut files, top, &|n| others.contains(&n.to_uppercase())));
        found.unwrap_or_default().into_iter().map(|d| (list.clone(), d)).collect()
    };
    by.par_iter().flat_map_iter(read).collect()
}

/// The game counts the places one arrives at, which are in a list of their own.
/// This turns them into the number of the exit at that place: one that leads
/// back if there are several, or else the nearest one. In front of doors in a
/// wall one arrives a few steps away, there only the way back counts.
fn pair(ids: &[String], warps: &mut [Vec<Value>]) {
    let index: HashMap<&str, usize> = ids.iter().enumerate().map(|(i, id)| (id.as_str(), i)).collect();
    // Fields between a place and the area of an exit
    let away = |w: &Value, x: i64, y: i64| {
        let part = |at: &str, size: &str, p: i64| {
            let first = w[at].as_i64()?;
            Some((first - p).max(p - (first + w[size].as_i64().unwrap_or(1) - 1)).max(0))
        };
        Some(part("x", "width", x)?.max(part("y", "depth", y)?))
    };
    let find = |from: &str, w: &Value| {
        let target = &warps[*index.get(w["to_map"].as_str()?)?];
        let (x, y) = (w["to_x"].as_i64()?, w["to_y"].as_i64()?);
        let near = target.iter().filter_map(|t| Some((t["to_map"].as_str() != Some(from), away(t, x, y)?, &t["number"])));
        near.filter(|(other, d, _)| *d <= if *other { 1 } else { 3 }).min_by_key(|(other, d, _)| (*other, *d)).map(|(.., n)| n.clone())
    };
    let found: Vec<Vec<Value>> = ids.iter().zip(warps.iter()).map(|(id, l)| l.iter().map(|w| find(id, w).unwrap_or(Value::Null)).collect()).collect();
    for (w, n) in warps.iter_mut().flatten().zip(found.into_iter().flatten()) {
        w["to_warp"] = n;
    }
}

/// Which map of the outside is behind each edge, and by how many fields its
/// corner is shifted
fn connections(zones: &Zones, z: &Zone, number: usize) -> Vec<Value> {
    let mut out: BTreeMap<(usize, usize), Value> = BTreeMap::new();
    if z.matrix != OUTSIDE {
        return Vec::new();
    }
    for (i, _) in z.cells.iter().enumerate().filter(|c| *c.1) {
        let (x, y) = (z.x + i as i64 % z.width, z.y + i as i64 / z.width);
        for (d, (name, dx, dy)) in [("north", 0, -1), ("south", 0, 1), ("west", -1, 0), ("east", 1, 0)].into_iter().enumerate() {
            let Some(other) = zones.at(OUTSIDE, (x + dx) * PIECE, (y + dy) * PIECE).filter(|o| *o != number) else { continue };
            let f = &zones.list[other];
            let offset = if dx == 0 { f.x - z.x } else { f.y - z.y };
            out.entry((d, other)).or_insert_with(|| json!({"direction": name, "map": format!("map/{}", f.name), "offset": offset * PIECE}));
        }
    }
    out.into_values().collect()
}

/// Name of a place by the label of a zone
pub fn title(texts: &Texts, z: &Zone) -> Option<String> {
    ["MSLabel", "PokePlaceName"].iter().find_map(|k| texts.name(z.data.get(k).text()).filter(|n| !n.trim().is_empty()).map(str::to_owned))
}

fn name_of(texts: &Texts, z: &Zone) -> String {
    title(texts, z).map_or(z.name.clone(), |t| format!("{t} · {}", z.name))
}

/// Things of the zones that have tables of their own: where berries grow, and
/// in the Grand Underground where Pokémon and people appear
fn extras(game: &Game, zones: &Zones) -> HashMap<usize, BTreeMap<&'static str, Vec<Value>>> {
    let mut out: HashMap<usize, BTreeMap<&'static str, Vec<Value>>> = HashMap::new();
    let mut add = |zone: &Object, key: &'static str, x: i64, y: i64, v: Value| {
        let Some((n, z)) = usize::try_from(zone.int()).ok().and_then(|n| Some((n, zones.list.get(n)?))) else { return };
        let mut v = v;
        (v["x"], v["y"]) = (json!(x - z.x * PIECE), json!(y - z.y * PIECE));
        out.entry(n).or_default().entry(key).or_default().push(v);
    };
    for k in game.table("KinomiPlaceData").get("Sheet1").list() {
        let at = |c: &str| corner_of(k.get("Position").get(c).float());
        add(k.get("ZoneID"), "berry_soil", at("x"), at("z"), json!({"height": tidy(k.get("Position.y").float()), "item": item_id(k.get("ItemNo").int()), "quantity": k.get("SeedNum").int()}));
    }
    for (table, key) in [("UgPokemonPos", "pokemon_spots"), ("UgNpcPos", "people_spots")] {
        for z in game.table(table).get("Sheet1").list() {
            for l in z.get("Locator").list() {
                // The first number is the height where there are three.
                let deep = l.has("z");
                let (x, y) = if deep { (l.get("y").int(), l.get("z").int()) } else { (l.get("x").int(), l.get("y").int()) };
                if (deep && l.get("x").int() < 0) || (x == 0 && y == 0) {
                    continue;
                }
                add(z.get("ZoneID"), key, x, y, if deep { json!({"height": l.get("x").int()}) } else { json!({}) });
            }
        }
    }
    for t in game.table("UgFatherPos").get("Pos").list() {
        add(t.get("ZoneID"), "traders", t.get("Locator.x").int(), t.get("Locator.y").int(), json!({"category": t.get("ugfatherCategory").int()}));
    }
    out
}

pub fn write(game: &Game, zones: &Zones, doors: &[(Vec<usize>, Door)], trainers: &HashMap<i64, String>, scripts: &mut Scripts, texts: &mut Texts, out: &mut Dataset) {
    if zones.list.is_empty() {
        out.notes.push("Die Karten wurden nicht gefunden.".into());
        return;
    }
    let paths = |table: &str, list: &str, key: &str| -> Vec<String> { game.table(table).get(list).list().iter().map(|g| g.get(key).text().to_owned()).collect() };
    let w = Writer {
        game, zones, trainers, flags: game.names("FLAG_INDEX"), works: game.names("WORK_INDEX"),
        people: paths("CharacterGraphics_data", "Data", "FieldGraphic"), gimmicks: paths("GimmickGraphics", "Data", "AssetPath"),
    };
    let mut all: Vec<Things> = zones.list.iter().map(|_| Things::default()).collect();
    let mut tables: Vec<&String> = game.tables.keys().collect();
    tables.sort();
    for t in tables {
        let Some((kind, name)) = t.split_once('_').filter(|(k, _)| ["placedata", "mapwarp", "stopdata"].contains(k)) else { continue };
        // "a01" are the areas of the outside.
        let grid = if name == "safari" { Some(SAFARI) } else { (name.len() == 3 && name.starts_with('a')).then_some(OUTSIDE) };
        let named = zones.named(name);
        for d in game.table(t).get("Data").list() {
            // Without a zone of that name the thing itself may know one.
            let known = || Some(d.get("zoneID")).filter(|_| d.has("zoneID")).and_then(|z| usize::try_from(z.int()).ok());
            let own = named.or_else(known).filter(|z| *z < zones.list.len());
            match kind {
                "placedata" => w.placed(d, own, grid, scripts, &mut all),
                "stopdata" => w.trigger(d, own, grid, scripts, &mut all),
                _ => w.warp(d, own, grid, &mut all),
            }
        }
    }
    let table = game.setting("mapAttributeTable");
    let kinds = |f: &dyn Fn(&Object) -> bool| -> HashSet<i64> { table.get("Data").list().iter().filter(|k| f(k)).map(|k| k.get("Code").int()).collect() };
    let wet = kinds(&|k| k.get("Water").flag());
    // Grass where Pokémon appear has battles that look like grass.
    let grass = kinds(&|k| k.get("Encount").flag() && k.get("FieldEncount").text().contains("kusa") && !k.get("Water").flag());
    for (of, d) in doors {
        if zones.list[of[0]].matrix <= SAFARI {
            w.door(d, (d.zone, d.place), of[0], &wet, &mut all);
            continue;
        }
        for z in of {
            // Scripts say where the doors of rooms lead that several zones share.
            let by = scripts.doors(&zones.list[*z].name).get(&d.name).and_then(|(to, place)| Some((zones.named(to)? as i64, *place)));
            if let Some(to) = by.or((of.len() == 1).then_some((d.zone, d.place))) {
                w.door(d, to, *z, &wet, &mut all);
            }
        }
    }
    let ids: Vec<String> = zones.list.iter().map(|z| format!("map/{}", z.name)).collect();
    let mut lists: Vec<Vec<Value>> = all.iter_mut().map(|t| std::mem::take(&mut t.warps)).collect();
    pair(&ids, &mut lists);
    all.iter_mut().zip(lists).for_each(|(t, l)| t.warps = l);
    let mut flights: HashMap<usize, Vec<Value>> = HashMap::new();
    let mut fly = |zone: i64, x: i64, y: i64, respawn: bool| {
        let Some(z) = usize::try_from(zone).ok().filter(|z| *z < zones.list.len()) else { return };
        let frame = &zones.list[z];
        let mut v = json!({"x": x - frame.x * PIECE, "y": y - frame.y * PIECE});
        if respawn {
            v["respawn"] = json!(true);
        }
        flights.entry(z).or_default().push(v);
    };
    for t in game.table("TownMapTable").get("Data").list().iter().filter(|t| t.get("FlyingAvailablePlace").flag()) {
        let zone = zones.list.get(t.get("zoneID").size());
        if let Some(l) = zone.and_then(|z| z.data.get("Locators").list().get(t.get("MapInfoLocatorIndex").size())) {
            fly(t.get("zoneID").int(), corner_of(l.get("x").float()), l.get("y").float().floor() as i64, false);
        }
    }
    // Where one wakes up after all Pokémon have fainted
    for d in game.table("ZenmetuZone").get("data").list() {
        fly(d.get("zoneID").int(), d.get("gridX").int(), d.get("gridZ").int(), true);
    }
    let mut more = extras(game, zones);
    let names: Vec<String> = zones.list.iter().map(|z| name_of(texts, z)).collect();
    for (number, ((z, things), name)) in zones.list.iter().zip(all).zip(names).enumerate() {
        let id = format!("map/{}", z.name);
        let int = |k: &str| z.data.get(k).int();
        let (width, height) = (z.width * PIECE, z.height * PIECE);
        let mut barriers = Vec::new();
        let rows: Vec<String> = (0..height).map(|y| (0..width).map(|x| match z.ground(x, y) {
            Some(g) => {
                let (s, sides) = sign(g, &wet, &grass);
                if !sides.is_empty() {
                    barriers.push(json!({"x": x, "y": y, "sides": sides}));
                }
                s
            }
            None if z.cells.get((y / PIECE * z.width + x / PIECE) as usize) == Some(&true) => field::BLOCKED,
            None => field::OUTSIDE,
        }).collect()).collect();
        let songs: Vec<Option<&String>> = z.data.get("BGM").list().iter().map(|b| game.song(b.text())).collect();
        let mut v = json!({
            "number": number, "inner_name": z.name, "width": width, "height": height,
            "matrix": {"number": z.matrix, "x": z.x, "y": z.y, "width": z.width, "height": z.height},
            "place": texts.name(z.data.get("PokePlaceName").text()), "environment": KINDS.get(int("MapType") as usize),
            "weather": WEATHER.get(int("Weather") as usize).filter(|w| !w.is_empty()).map_or_else(|| json!(int("Weather")), |w| json!(w)),
            "music": songs.first().copied().flatten(), "connections": connections(zones, z, number), "fields": grid(rows), "barriers": barriers,
            "can_fly_from": int("Fly") != 0, "can_use_bicycle": int("Bicycle") != 0, "can_escape": int("Escape") != 0,
            "warps": things.warps, "people": things.people, "signs": things.signs, "hidden_items": things.hidden_items, "triggers": things.triggers,
        });
        if songs.iter().any(|s| *s != songs[0]) {
            v["music_by_time"] = ["day", "night"].iter().zip(&songs).map(|(n, s)| ((*n).to_owned(), json!(s))).collect::<Map<_, _>>().into();
        }
        if let Some(events) = Some(z.data.get("BGM").list().iter().map(Object::text).filter(|t| !t.is_empty()).collect::<Vec<_>>()).filter(|l| !l.is_empty() && songs.iter().all(Option::is_none)) {
            v["music_event"] = json!(events[0]);
        }
        if let Some(l) = flights.remove(&number) {
            v["fly_points"] = l.into();
        }
        for (key, list) in more.remove(&number).unwrap_or_default() {
            v[key] = list.into();
        }
        let (callbacks, scenes) = scripts.setup(&z.name, &id, game);
        (v["callbacks"], v["scenes"]) = (callbacks.into(), scenes.into());
        if game.has_asset(&id) {
            v["picture"] = json!(id);
        }
        let encounters = format!("encounters/{}", z.name);
        if out.get(&encounters).is_some() {
            v["encounters"] = json!(encounters);
        }
        if z.data.get("MSLabel").text() != "" {
            if let Some(p) = texts.place(z.data.get("MSLabel").text()) {
                v["shown_name"] = texts.used(p, &id, "title");
            }
        }
        out.add("maps", id, name, v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ground_becomes_signs() {
        let (wet, grass) = (HashSet::from([16, 115]), HashSet::from([2]));
        let s = |v| sign(v, &wet, &grass).0;
        assert_eq!([0, 128, 2000, 16000, 16128, 105_128, 56_128, 115_000, 128_128, 161_000].map(s), ['.', '#', 'g', 'w', '#', 'd', '>', '.', 'c', 's']);
        assert_eq!(sign(52_000, &wet, &grass).1, ["up", "right"]);
    }

    #[test]
    fn stretches_cover_the_fields_in_them() {
        assert_eq!([covered(7.75, 1.5, false), covered(8.5, 2.0, false), covered(6.0, 1.0, true)], [(8, 1), (8, 2), (6, 1)]);
        assert_eq!((covered(3.5, 1.0, false), covered(3.5, 1.0, true), covered(3.0, 3.0, false)), ((3, 1), (4, 1), (2, 3)));
    }

    #[test]
    fn exits_name_the_one_on_the_other_side() {
        let exit = |n: i64, x: i64, y: i64, to: &str, place: i64, (tx, ty): (i64, i64)| json!({"number": n, "x": x, "y": y, "to_warp": place, "to_map": to, "to_x": tx, "to_y": ty});
        let mut wide = exit(1, 4, 9, "map/town", 0, (20, 20));
        wide["width"] = json!(3);
        let mut all = vec![
            // The second one is nearer, but only the third one leads back.
            vec![exit(0, 1, 1, "map/cave", 5, (0, 0)), exit(1, 10, 5, "map/cave", 5, (0, 4)), exit(2, 10, 4, "map/house", 7, (6, 8))],
            vec![exit(0, 0, 0, "map/town", 3, (10, 5)), wide],
            // A way back counts from three fields away, but not from four.
            vec![exit(0, 3, 0, "map/town", 2, (30, 30)), json!({"number": 1, "x": 3, "y": 3, "to_warp": 2, "to_map": null, "to_x": null, "to_y": null})],
        ];
        pair(&["map/town", "map/house", "map/cave"].map(String::from), &mut all);
        let to = |m: usize| all[m].iter().map(|w| w["to_warp"].as_i64()).collect::<Vec<_>>();
        assert_eq!((to(0), to(1), to(2)), (vec![Some(0), None, Some(1)], vec![Some(2), None], vec![None, None]));
    }

    #[test]
    fn places_of_the_world_run_the_other_way() {
        assert_eq!((corner_of(-245.5), corner_of(119.0)), (245, 119));
        assert_eq!([0.0, 90.0, 180.0, 270.0, -90.0].map(facing), ["down", "left", "up", "right", "right"]);
    }
}
