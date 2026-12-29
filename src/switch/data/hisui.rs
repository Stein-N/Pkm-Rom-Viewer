//! Tables and places of Legends: Arceus. The files have no schema, and many
//! names are only stored as checksums.

use super::scripts::Scripts;
use super::tables::{self, Index, ability_id, item_id, move_id, stats, type_id};
use super::texts::Texts;
use super::{Pictures, program};
use crate::bytes::Bytes;
use crate::cast::readable;
use crate::gamedata::{Dataset, Users, used_by};
use crate::switch::flat::{self, Table};
use crate::switch::tree::Tree;
use crate::switch::trpfs::hash_path;
use rayon::prelude::*;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

const RESIDENT: &str = "bin/field/param/placement/";
/// Tables the game always keeps in memory
pub const TABLES: &str = "bin/archive/field/resident_release.gfpak";
/// Names that conditions, triggers and actions have as checksums
const WORDS: &str = include_str!("hisui.txt");
const CATEGORIES: [&str; 3] = ["status", "physical", "special"];
/// The checksum of an empty name
const NOTHING: u64 = 0xCBF2_9CE4_8422_2645;

/// Tables whose names are not known, only the hashes of their paths
const AREAS: u64 = 0x9b7c_eefe_cc80_ee88;
const DOORS: u64 = 0xffd9_498d_d73c_fd55;
pub const PARTS: u64 = 0xb3de_5d7e_8a81_c756;

/// A table by its hash or, in another version, by something that is in it
pub fn table(tree: &Tree, hash: u64, probe: &str) -> Vec<u8> {
    let is = |d: &Vec<u8>| d.windows(probe.len()).any(|w| w == probe.as_bytes());
    tree.read_hash(hash).filter(is).or_else(|| tree.all(TABLES).into_iter().filter(is).max_by_key(Vec::len)).unwrap_or_default()
}

/// Names by their checksums
pub struct Words(HashMap<u64, &'static str>);

impl Words {
    pub fn new() -> Self {
        Self(WORDS.lines().filter(|l| !l.is_empty()).map(|w| (hash_path(w), w)).collect())
    }

    fn get(&self, h: u64) -> String {
        self.0.get(&h).map_or_else(|| format!("{h:016x}"), |w| (*w).to_owned())
    }

    /// "work_condition" of WPHA_STORY 100 -> "work(WPHA_STORY,equal,100)"
    pub fn condition(&self, t: &Table) -> Option<String> {
        let kind = hash(t, 0);
        if kind == 0 || kind == NOTHING {
            return None;
        }
        let op = Some(hash(t, 1)).filter(|h| *h != 0 && *h != NOTHING).map(|h| self.get(h));
        let mut given: Vec<String> = [2, 3, 4].iter().filter_map(|i| t.str(*i)).filter(|s| !s.is_empty()).map(str::to_owned).collect();
        if let Some(op) = op {
            given.insert(1.min(given.len()), op);
        }
        let name = self.get(kind);
        let name = name.trim_end_matches("_condition");
        (name != "force").then(|| if given.is_empty() { name.to_owned() } else { format!("{name}({})", given.join(",")) })
    }

    fn conditions<'a>(&self, list: impl Iterator<Item = Table<'a>>) -> Value {
        let all: Vec<String> = list.filter_map(|t| self.condition(&t)).collect();
        if all.is_empty() { Value::Null } else { json!(all.join(" & ")) }
    }
}

pub fn hash(t: &Table, i: usize) -> u64 {
    t.field(i).and_then(|p| t.buf.u64_at(p).ok()).unwrap_or(0)
}

fn vector(t: &Table, i: usize) -> Option<[f64; 3]> {
    let v = t.table(i)?;
    Some([0, 1, 2].map(|k| (f64::from(v.f32(k, 0.0)) * 100.0).round() / 100.0))
}

fn short(t: &Table, i: usize) -> i64 {
    t.field(i).and_then(|p| t.buf.u16_at(p).ok()).unwrap_or(0).into()
}

/// What all things on the map have: condition, position and turn
fn spots<'a>(t: &Table<'a>, column: usize, words: &Words) -> Vec<Map<String, Value>> {
    t.vec(column).tables().filter_map(|p| {
        let at = vector(&p, 7).filter(|v| *v != [0.0; 3])?;
        let mut m = Map::new();
        m.insert("position".into(), json!(at));
        m.insert("rotation".into(), json!(vector(&p, 8).map_or(0.0, |r| r[1].rem_euclid(360.0))));
        if let Some(c) = words.condition(&p) {
            m.insert("condition".into(), json!(c));
        }
        Some(m)
    }).collect()
}

struct Reader<'a> {
    tree: &'a Tree,
    words: Words,
    /// Items by the checksum that placements have for them
    items: HashMap<u64, i64>,
}

impl Reader<'_> {
    fn file(&self, path: &str) -> Vec<u8> {
        self.tree.data(path)
    }

    fn item(&self, h: u64) -> Value {
        self.items.get(&h).map_or(Value::Null, |i| item_id(*i))
    }
}

pub fn rows(d: &[u8]) -> Vec<Table<'_>> {
    flat::root(d).map(|r| r.vec(0).tables().collect()).unwrap_or_default()
}

/// Values of the items: an index by item, then records of 60 bytes
fn items(r: &Reader, texts: &Texts, pictures: &Pictures, out: &mut Dataset) {
    const LIST: usize = 0x4C;
    const SIZE: usize = 60;
    let data = r.file("bin/pml/item/item.dat");
    let (names, described) = (texts.lines("common/itemname"), texts.lines("common/iteminfo"));
    let start = data.u16_at(LIST - 4).unwrap_or(0) as usize;
    for (i, name) in names.iter().enumerate().filter(|(i, n)| *i > 0 && readable(n)) {
        let at = data.u16_at(LIST + 2 * i).ok().map(|k| start + SIZE * k as usize).filter(|a| LIST + 2 * i < start && *a > start);
        let price = at.and_then(|a| data.u32_at(a).ok());
        let mut v = json!({"number": i, "price": price, "description": described.get(i).filter(|d| crate::cast::readable_lines(d))});
        if let Some(p) = pictures.items.get(&i) {
            v["picture"] = json!(p);
        }
        out.add("items", format!("item/{i}"), *name, v);
    }
}

fn moves(r: &Reader, texts: &Texts, out: &mut Dataset) {
    let (names, described) = (texts.lines("common/wazaname"), texts.lines("common/wazainfo"));
    for (i, name) in names.iter().enumerate().filter(|(i, n)| *i > 0 && readable(n)) {
        let d = r.file(&format!("bin/pml/waza/waza{i:04}.wazabin"));
        let Ok(t) = flat::root(&d) else { continue };
        let byte = |k: usize| i64::from(t.u8(k, 0));
        let accuracy = |k: usize| if byte(k) > 100 { Value::Null } else { json!(byte(k)) };
        let mut v = json!({
            "number": i, "in_game": byte(1) != 0, "type": type_id(t.u8(2, 0)), "category": CATEGORIES.get(byte(4) as usize),
            "power": byte(5), "accuracy": accuracy(6), "pp": byte(7), "priority": byte(8) as i8, "effect_chance": byte(12), "description": described.get(i),
        });
        // The same move done with more force or more quickly
        if byte(79) > 0 {
            v["strong_style"] = json!({"power": byte(79), "accuracy": accuracy(80)});
        }
        if byte(74) > 0 {
            v["agile_style"] = json!({"power": byte(74)});
        }
        out.add("moves", format!("move/{i}"), *name, v);
    }
}

fn pokemon(r: &Reader, texts: &Texts, icon: &dyn Fn(usize, usize) -> Option<String>, out: &mut Dataset) {
    let (personal, evolving, learned) = (r.file("bin/pml/personal/personal_data_total.perbin"), r.file("bin/pml/evolution/evolution_data_total.evobin"), r.file("bin/pml/waza_oboe/waza_oboe_total.wazaoboe"));
    let names = texts.lines("common/monsname");
    // Evolutions have the numbers of the items themselves.
    let mut index = Index::default();
    index.stones = (1..3000).map(|i| (i, i)).collect();
    let key = |t: &Table| (short(t, 0) as usize, short(t, 1) as usize);
    let evolving: HashMap<_, Table> = rows(&evolving).into_iter().map(|t| (key(&t), t)).collect();
    let learned: HashMap<_, Table> = rows(&learned).into_iter().map(|t| (key(&t), t)).collect();
    let mut forms: BTreeMap<usize, Vec<(usize, Table)>> = BTreeMap::new();
    for t in rows(&personal) {
        forms.entry(key(&t).0).or_default().push((key(&t).1, t));
    }
    let one = |species: usize, form: usize, t: &Table| -> Value {
        let byte = |k: usize| i64::from(t.u8(k, 0));
        let types: Vec<Value> = if byte(3) == byte(4) { vec![type_id(t.u8(3, 0))] } else { vec![type_id(t.u8(3, 0)), type_id(t.u8(4, 0))] };
        let steps: Vec<Value> = evolving.get(&(species, form)).into_iter().flat_map(|e| e.vec(2).tables().collect::<Vec<_>>()).map(|e| {
            // The last ones have another meaning than in later games.
            let mut v = match short(&e, 0) {
                // An item, and something else that the number stands for
                n @ 48..=50 => json!({"method": "item", "item": item_id(short(&e, 1)), "number": n}),
                n @ 51.. => json!({"method": "unknown", "number": n, "parameter": short(&e, 1)}),
                n => tables::evolution(n, short(&e, 1), &index),
            };
            if short(&e, 4) > 0 {
                v["level"] = json!(short(&e, 4));
            }
            v["to"] = json!(format!("pokemon/{}", short(&e, 2)));
            if short(&e, 3) > 0 {
                v["to_form"] = json!(short(&e, 3));
            }
            v
        }).collect();
        let list = |column: usize| learned.get(&(species, form)).into_iter().flat_map(|l| l.vec(column).tables().collect::<Vec<_>>()).collect::<Vec<_>>();
        // The list for this game comes second and says when a move is mastered.
        let own = list(3);
        let level_moves: Vec<Value> = if own.is_empty() { list(2) } else { own }.iter().map(|m| json!({"level": short(m, 0), "mastered_at": short(m, 1), "move": move_id(short(m, 2))})).collect();
        // Dex texts
        let label = format!("ZKN_TYPE_{species:03}_{form:03}");
        let mut v = json!({
            "types": types, "stats": stats([8, 9, 10, 11, 12, 13].map(byte), true), "abilities": [ability_id(short(t, 5) as u16), ability_id(short(t, 6) as u16)],
            "hidden_ability": ability_id(short(t, 7) as u16), "hatch_cycles": byte(47), "friendship": byte(48),
            "dex": {"category": texts.name(&label), "height_m": short(t, 20) as f64 / 100.0, "weight_kg": short(t, 21) as f64 / 10.0},
            "level_moves": level_moves, "evolutions": steps, "icon": icon(species, form),
        });
        if short(t, 49) > 0 {
            v["dex_numbers"] = json!({"hisui": short(t, 49)});
        }
        if let Some(l) = v["abilities"].as_array_mut() {
            l.dedup();
        }
        v
    };
    for (species, list) in forms.into_iter().filter(|(s, _)| *s > 0) {
        let Some(name) = names.get(species).filter(|n| readable(n)) else { continue };
        // Pokémon of other regions are only there in their form of Hisui.
        let first = list.iter().position(|f| f.1.u8(2, 0) != 0).unwrap_or(0);
        let mut base = one(species, list[first].0, &list[first].1);
        let mut others = Vec::new();
        for (form, t) in list.iter().filter(|f| f.0 != list[first].0 && f.1.u8(2, 0) != 0) {
            let mut v = one(species, *form, t);
            if let (Some(own), Some(usual)) = (v.as_object_mut(), base.as_object()) {
                own.retain(|k, v| usual.get(k) != Some(v));
            }
            (v["form"], v["in_game"]) = (json!(form), json!(true));
            v["form_name"] = json!(texts.name(&format!("ZKN_FORM_{species:03}_{form:03}")));
            others.push(v);
        }
        (base["number"], base["form_count"]) = (json!(species), json!(others.len() + 1));
        base["in_game"] = json!(list.iter().any(|f| f.1.u8(2, 0) != 0));
        if list[first].0 > 0 {
            base["form"] = json!(list[first].0);
            base["form_name"] = json!(texts.name(&format!("ZKN_FORM_{species:03}_{:03}", list[first].0)));
        }
        if !others.is_empty() {
            base["forms"] = others.into();
        }
        base["german"] = json!(name);
        out.add("pokemon", format!("pokemon/{species}"), *name, base);
    }
}

fn trainers(r: &Reader, texts: &Texts, out: &mut Dataset) {
    for path in &r.tree.files("bin/trainer") {
        let id = path.rsplit('/').next().unwrap_or_default().trim_start_matches("trdata_").trim_end_matches(".bin");
        let d = r.file(path);
        let Ok(t) = flat::root(&d) else { continue };
        let text = |k: usize| texts.by_hash(hash(&t, k)).map(|p| texts.get(p)).filter(|n| readable(n)).map(str::to_owned);
        let party: Vec<Value> = t.vec(22).tables().filter(|p| short(p, 0) > 0).map(|p| {
            let given: Vec<Table> = (2..6).filter_map(|k| p.table(k)).filter(|m| short(m, 0) > 0).collect();
            let mastered: Vec<Value> = given.iter().filter(|m| m.u8(1, 0) != 0).map(|m| move_id(short(m, 0))).collect();
            let mut v = json!({"pokemon": format!("pokemon/{}", short(&p, 0)), "level": short(&p, 6), "moves": given.iter().map(|m| move_id(short(m, 0))).collect::<Vec<_>>()});
            if short(&p, 1) > 0 {
                v["form"] = json!(short(&p, 1));
            }
            if !mastered.is_empty() {
                v["mastered_moves"] = json!(mastered);
            }
            v
        }).collect();
        let name = text(1).unwrap_or_else(|| id.to_owned());
        let mut v = json!({"class": text(2).unwrap_or_default(), "inner_name": id, "party": party, "music_name": t.str(3), "battle": "single"});
        if let Some(at) = vector(&t, 9) {
            v["position"] = json!(at);
        }
        out.add("trainers", format!("trainer/{id}"), name, v);
    }
}

/// A Pokémon of a table of encounters. Factors of -1 mean the usual ones.
fn slot(s: &Table, levels: [i64; 2], words: &Words) -> Value {
    let own = [short(s, 30), short(s, 31)];
    let [low, high] = if own[0] > 0 { own } else { levels };
    let mut v = json!({"pokemon": format!("pokemon/{}", short(s, 0)), "min_level": low, "max_level": high, "chance": null, "weight": short(s, 29)});
    if short(s, 3) > 0 && short(s, 3) < 200 {
        v["form"] = json!(short(s, 3));
    }
    if s.u8(9, 0) == 1 {
        v["alpha"] = json!(true);
    }
    if let Some(c) = s.table(45) {
        let factor = |k: usize| f64::from(c.f32(k, -1.0));
        let (times, weather): (Vec<f64>, Vec<f64>) = ((7..11).map(factor).collect(), (11..19).map(factor).collect());
        if times.iter().any(|f| *f >= 0.0 && *f != 1.0) {
            v["time_factors"] = json!(times);
        }
        if weather.iter().any(|f| *f >= 0.0 && *f != 1.0) {
            v["weather_factors"] = json!(weather);
        }
        if let Some(c) = words.condition(&c) {
            v["condition"] = json!(c);
        }
    }
    v
}

/// Files of an area by the row that lists them
pub struct Area {
    pub name: String,
    /// The large area it belongs to, or itself
    pub part_of: String,
    pub files: Vec<String>,
}

impl Area {
    /// The file in a folder: "npc" -> ".../ha_area01/npc/npc.bin"
    pub fn file(&self, end: &str) -> Option<&String> {
        self.files.iter().find(|f| f.starts_with(RESIDENT) && f.ends_with(&format!("/{end}.bin")))
    }
}

pub fn areas(tree: &Tree) -> Vec<Area> {
    // The table names the files of all areas, among them those of this one.
    let data = table(tree, AREAS, "bin/field/param/placement/ha_area01/npc/npc.bin");
    let mut out: Vec<Area> = rows(&data).iter().filter_map(|t| {
        let files = (0..60).filter_map(|k| t.str(k)).filter(|s| s.starts_with("bin/")).map(str::to_owned).collect();
        Some(Area { name: t.str(0)?.to_owned(), part_of: t.str(1)?.to_owned(), files })
    }).filter(|a| a.name.starts_with("ha_area") && a.file("npc/npc").is_some()).collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub(super) fn read(tree: &Tree, game: &Path, worlds: &dyn Fn(&str) -> bool, pictures: &Pictures, icon: &dyn Fn(usize, usize) -> Option<String>, texts: &mut Texts, out: &mut Dataset) {
    let numbers = tree.data("bin/pml/item/item_hash_to_index.dat");
    let count = numbers.u32_at(0).unwrap_or(0) as usize;
    let item = |i: usize| Some((numbers.u64_at(4 + 16 * i).ok()?, i64::from(numbers.u32_at(12 + 16 * i).ok()?)));
    let r = Reader { tree, words: Words::new(), items: (0..count.min(10_000)).filter_map(item).collect() };
    items(&r, texts, pictures, out);
    tables::types(texts, program::chart_of(game).as_ref(), out);
    moves(&r, texts, out);
    tables::abilities(texts, out);
    tables::natures(texts, out);
    pokemon(&r, texts, icon, out);
    trainers(&r, texts, out);
    shops(&r, texts, out);
    let mut scripts = scripts(tree);
    let mut users = places(&r, worlds, texts, out);
    triggers(&r, &mut scripts, &mut users, texts, out);
    quests(&r, texts, out);
    scripts.finish(texts, out);
}

fn shops(r: &Reader, texts: &Texts, out: &mut Dataset) {
    let data = r.file("bin/appli/shop/bin/ha_shop_data.bin");
    let mut list: BTreeMap<u64, Vec<Value>> = BTreeMap::new();
    for t in rows(&data) {
        let item = format!("item/{}", short(&t, 2));
        if let Some(i) = out.get(&item) {
            list.entry(hash(&t, 0)).or_default().push(json!({"item": item, "price": i.value["price"]}));
        }
    }
    for (h, offers) in list {
        let name = texts.by_hash(h).map(|p| texts.get(p)).filter(|n| readable(n)).map_or_else(|| format!("{h:016x}"), str::to_owned);
        out.add("shops", format!("shop/{h:016x}"), name, json!({"currency": "money", "offers": offers}));
    }
    let data = r.file("bin/appli/wazaremember/bin/wazashop_table.bin");
    let taught: Vec<Value> = rows(&data).iter().map(|t| json!({"move": move_id(short(t, 1)), "price": short(t, 2)})).filter(|o| o["move"].as_str().is_some_and(|m| out.get(m).is_some())).collect();
    if !taught.is_empty() {
        out.add("shops", "shop/moves", "Attacken-Lehrer", json!({"currency": "money", "offers": taught}));
    }
}

/// Every script file has a class of its own next to the library.
fn scripts(tree: &Tree) -> Scripts {
    let files: Vec<String> = tree.files("bin/haxe").into_iter().filter(|p| p.ends_with(".blua")).collect();
    Scripts::read_named(files.par_iter().filter_map(|p| Scripts::own(&tree.data(p))).collect())
}

fn places(r: &Reader, worlds: &dyn Fn(&str) -> bool, texts: &mut Texts, out: &mut Dataset) -> HashMap<String, Users> {
    let mut users: HashMap<String, Users> = HashMap::new();
    let areas = areas(r.tree);
    let mut maps: BTreeMap<String, (String, Value)> = BTreeMap::new();
    let number = |n: &str| n.trim_start_matches("ha_area").split('_').next().and_then(|n| n.parse::<usize>().ok());
    for a in &areas {
        let id = format!("map/{}", a.name);
        let mut v = json!({
            "unit": "meters", "inner_name": a.name, "environment": if a.name == a.part_of { "world" } else { "room" },
            "people": [], "warps": [], "signs": [], "triggers": [], "items": [], "hidden_items": [], "pokemon": [],
        });
        if a.name != a.part_of {
            v["belongs_to"] = json!(format!("map/{}", a.part_of));
        }
        let push = |v: &mut Value, list: &str, m: Map<String, Value>| {
            if let Some(l) = v[list].as_array_mut() {
                let mut m = Value::Object(m);
                m["number"] = json!(l.len());
                l.push(m);
            }
        };
        let with = |mut m: Map<String, Value>, more: &[(&str, Value)]| {
            more.iter().filter(|(_, v)| !v.is_null()).for_each(|(k, v)| _ = m.insert((*k).into(), v.clone()));
            m
        };
        let get = |end: &str| a.file(end).map(|f| r.file(f)).unwrap_or_default();
        for (file, model) in [("npc/npc", true), ("npc_pokemon/npc_pokemon", false)] {
            let d = get(file);
            for t in rows(&d) {
                let Some(name) = t.str(0) else { continue };
                let label = [1, 2, 3].iter().find_map(|k| texts.by_hash(hash(&t, *k))).map(|p| texts.get(p).to_owned()).filter(|n| readable(n));
                for m in spots(&t, 4, &r.words) {
                    let who = format!("person/{}", v["people"].as_array().map_or(0, Vec::len));
                    users.entry(name.to_owned()).or_default().push((id.clone(), who));
                    let kind = if model { Value::Null } else { json!("pokemon") };
                    push(&mut v, "people", with(m, &[("inner_name", json!(name)), ("name", json!(label)), ("kind", kind)]));
                }
            }
        }
        for (file, list) in [("item/item", "items"), ("landmark_item/landmark_item", "items"), ("search_item/search_item", "hidden_items")] {
            let d = get(file);
            for t in rows(&d) {
                let (column, item) = match file {
                    "item/item" => (3, r.item(hash(&t, 2))),
                    "landmark_item/landmark_item" => (3, Value::Null),
                    _ => (2, Value::Null),
                };
                for m in spots(&t, column, &r.words) {
                    push(&mut v, list, with(m, &[("inner_name", json!(t.str(0))), ("item", item.clone()), ("table", json!(t.str(3)))]));
                }
            }
        }
        for (file, column, kind) in [("pos/pos", 2, "point"), ("bg_event/bg_event", 2, "object"), ("unnn/unnn", 2, "unown"), ("mkrg/mkrg", 2, "wisp"), ("wormhole/wormhole", 2, "distortion")] {
            let d = get(file);
            for t in rows(&d) {
                for m in spots(&t, column, &r.words) {
                    if let Some(n) = t.str(0) {
                        users.entry(n.to_owned()).or_default().push((id.clone(), kind.to_owned()));
                    }
                    push(&mut v, "triggers", with(m, &[("inner_name", json!(t.str(0))), ("kind", json!(kind))]));
                }
            }
        }
        if worlds(&format!("area/{}", a.name)) {
            (v["world_view"], v["picture"]) = (json!(format!("area/{}", a.name)), json!(format!("map/{}", a.name)));
        }
        // Names of places in the area
        let d = get("location/location");
        for t in rows(&d) {
            let Some(name) = [8, 7].iter().find_map(|k| texts.place_in("place_name", t.str(*k)?)).map(|p| texts.get(p).to_owned()).filter(|n| readable(n)) else { continue };
            let mut found = spots(&t, 2, &r.words);
            if found.is_empty() {
                found.push(Map::new());
            }
            for m in found {
                if v["locations"].is_null() {
                    v["locations"] = json!([]);
                }
                push(&mut v, "locations", with(m, &[("name", json!(name)), ("inner_name", json!(t.str(0)))]));
            }
        }
        // Wild Pokémon: spawners name a table of the area by its checksum.
        let encounters = a.files.iter().find(|f| f.starts_with("bin/encount/")).map(|f| r.file(f)).unwrap_or_default();
        let list: HashMap<u64, Table> = rows(&encounters).into_iter().map(|t| (hash(&t, 0), t)).collect();
        let mut groups: Vec<Value> = Vec::new();
        let mut seen: Vec<u64> = Vec::new();
        for (file, method) in [("spawner/spawner_data", "overworld"), ("wh_spawner/spawner_data", "distortion")] {
            let d = get(file);
            for t in rows(&d) {
                for choice in t.vec(20).tables() {
                    let h = hash(&choice, 0);
                    let Some(table) = list.get(&h) else { continue };
                    let slots: Vec<Value> = table.vec(3).tables().map(|s| slot(&s, [short(table, 1), short(table, 2)], &r.words)).filter(|s| s["pokemon"].as_str().is_some_and(|p| out.get(p).is_some())).collect();
                    let Some(first) = slots.first().cloned() else { continue };
                    if !seen.contains(&h) {
                        seen.push(h);
                        groups.push(json!({"method": method, "table": format!("{h:016x}"), "rate": null, "time": null, "slots": slots}));
                    }
                    for m in spots(&t, 2, &r.words) {
                        let more = [("pokemon", first["pokemon"].clone()), ("level", first["min_level"].clone()), ("table", json!(format!("{h:016x}"))), ("choices", if slots.len() > 1 { json!(slots.len()) } else { Value::Null }), ("kind", json!(method))];
                        push(&mut v, "pokemon", with(m, &more));
                    }
                }
            }
        }
        let label = number(&a.name).map(|n| format!("PLACENAME_AREA{n:02}"));
        let main = label.as_deref().and_then(|l| texts.place_in("place_name", l)).map(|p| texts.get(p)).filter(|n| readable(n)).unwrap_or(&a.name).to_owned();
        let name = if a.name == a.part_of { main.clone() } else { format!("{main} · {}", a.name) };
        if !groups.is_empty() {
            out.add("encounters", format!("encounters/{}", a.name), name.clone(), json!({"map": id, "areas": groups}));
        }
        maps.insert(a.name.clone(), (name, v));
    }
    doors(r, &mut maps);
    for (id, (name, mut v)) in maps {
        bounds(&mut v);
        out.add("maps", format!("map/{id}"), name, v);
    }
    users
}

/// Files that do not say how large a map is leave it to its contents.
pub(super) fn bounds(v: &mut Value) {
    bounds_inside(v, &Value::Null);
}

/// The same without the things that are parked outside of the area around
pub(super) fn bounds_inside(v: &mut Value, around: &Value) {
    let end = |side: &str, k: usize, other: f64| around[side][k].as_f64().unwrap_or(other);
    let inside = |p: &[f64; 3]| [0, 2].iter().all(|k| p[*k] >= end("min", *k, f64::MIN) - 5.0 && p[*k] <= end("max", *k, f64::MAX) + 5.0);
    let lists = ["people", "warps", "signs", "triggers", "items", "hidden_items", "pokemon", "locations", "raid_dens", "fly_points"];
    let points = lists.iter().flat_map(|l| v[*l].as_array().into_iter().flatten()).filter_map(|e| Some([0, 1, 2].map(|k| e["position"][k].as_f64().unwrap_or(f64::NAN)))).filter(|p| p.iter().all(|x| x.is_finite()) && inside(p));
    let ends = points.fold(None::<([f64; 3], [f64; 3])>, |e, p| Some(e.map_or((p, p), |(a, b)| ([0, 1, 2].map(|k| p[k].min(a[k])), [0, 1, 2].map(|k| p[k].max(b[k]))))));
    if let Some((lo, hi)) = ends {
        v["bounds"] = json!({"min": lo.map(|x| x - 5.0), "max": hi.map(|x| x + 5.0)});
    }
}

/// Doors name the one they lead to.
fn doors(r: &Reader, maps: &mut BTreeMap<String, (String, Value)>) {
    let data = table(r.tree, DOORS, "DOOR_AREA00_S01_1_TO_AREA00");
    let list = rows(&data);
    let at = |t: &Table| spots(t, 23, &r.words).into_iter().next();
    let by: HashMap<&str, &Table> = list.iter().filter_map(|t| Some((t.str(0)?, t))).collect();
    for t in &list {
        let (Some(name), Some(to)) = (t.str(0), t.str(2)) else { continue };
        let Some(mut m) = at(t) else { continue };
        let target = t.str(3).and_then(|n| by.get(n));
        // The door it leads to knows where this one is.
        let Some(here) = target.and_then(|d| d.str(2)).map(str::to_owned) else { continue };
        m.insert("inner_name".into(), json!(name));
        m.insert("kind".into(), json!("door"));
        if maps.contains_key(to) {
            m.insert("to_map".into(), json!(format!("map/{to}")));
            m.insert("to_position".into(), json!(target.and_then(|t| at(t)).and_then(|m| m.get("position").cloned())));
        }
        if let Some(l) = maps.get_mut(&here).and_then(|m| m.1["warps"].as_array_mut()) {
            m.insert("number".into(), json!(l.len()));
            l.push(Value::Object(m));
        }
    }
}

/// Everything that starts events, by the object it belongs to
fn triggers(r: &Reader, scripts: &mut Scripts, users: &mut HashMap<String, Users>, texts: &mut Texts, out: &mut Dataset) {
    let files = r.tree.files("bin/event/event_progress/trigger");
    let mut list: BTreeMap<String, (Vec<String>, Vec<Value>)> = BTreeMap::new();
    let mut unknown = 0;
    for path in &files {
        let d = r.file(path);
        let file = path.rsplit('/').next().unwrap_or_default().trim_end_matches(".bin");
        for t in rows(&d) {
            let Some(start) = t.table(0) else { continue };
            let kind = hash(&start, 0);
            if kind == 0 || t.vec(2).len == 0 {
                continue;
            }
            // Those without an object belong to the file they are in.
            let name = start.str(2).filter(|n| !n.is_empty()).unwrap_or(file).to_owned();
            let id = format!("script/trigger.{name}");
            let e = list.entry(name).or_default();
            let word = r.words.get(kind);
            let mut when = json!({"command": "when", "started_by": word, "condition": r.words.conditions(t.vec(1).tables())});
            if let Some(extra) = start.str(3).filter(|n| !n.is_empty()) {
                when["arguments"] = json!([extra]);
            }
            e.1.push(when);
            if !e.0.contains(&word) {
                e.0.push(word);
            }
            for a in t.vec(2).tables() {
                let h = hash(&a, 0);
                if h == NOTHING || h == 0 {
                    continue;
                }
                let given: Vec<String> = a.vec(1).strs().map(str::to_owned).collect();
                let name = r.words.0.get(&h).copied();
                let mut c = json!({"command": name.map_or_else(|| format!("action_{h:016x}"), str::to_owned)});
                if !given.is_empty() {
                    c["arguments"] = json!(given);
                }
                let one = |i: usize| given.get(i).map(String::as_str).unwrap_or_default();
                match name {
                    Some("call_event") => {
                        scripts.used(one(0), &id, "trigger");
                        c["script"] = json!(scripts.id(one(0)));
                    }
                    Some("simple_message_chara" | "simple_message_system") => {
                        let file = one(1).trim_end_matches(".dat");
                        if let Some(p) = texts.place_in(file, one(0)) {
                            c["text"] = texts.used(p, &id, "script");
                        }
                    }
                    Some("item_add") => c["item"] = json!(Some(format!("item/{}", one(0))).filter(|i| out.get(i).is_some())),
                    Some("call_trainer_battle") => c["trainer"] = json!(Some(format!("trainer/{}", one(0))).filter(|i| out.get(i).is_some())),
                    Some("map_change") => {
                        let to = format!("map/{}", one(0));
                        let at: Vec<f64> = (1..4).filter_map(|i| one(i).parse().ok()).collect();
                        if out.get(&to).is_some() && at.len() == 3 {
                            (c["to_map"], c["to_position"]) = (json!(to), json!(at));
                        }
                    }
                    None => {
                        c["unknown"] = json!("name");
                        unknown += 1;
                    }
                    _ => {}
                }
                if let Some(o) = c.as_object_mut() {
                    o.retain(|_, v| !v.is_null());
                }
                e.1.push(c);
            }
        }
    }
    for (name, (kinds, commands)) in list {
        let who = users.get(&name);
        for (map, by) in who.into_iter().flatten() {
            let Some(n) = by.strip_prefix("person/").and_then(|n| n.parse::<usize>().ok()) else { continue };
            if let Some(p) = out.get_mut(map).and_then(|m| m.value["people"].get_mut(n)) {
                p["script"] = json!(format!("script/trigger.{name}"));
            }
        }
        let v = json!({"language": "table", "translated": true, "started_by": kinds, "commands": commands, "used_by": who.map_or(json!([]), used_by)});
        out.add("scripts", format!("script/trigger.{name}"), format!("{name} · Auslöser"), v);
    }
    if unknown > 0 {
        out.notes.push(format!("{unknown} Aktionen in Auslösern haben keinen bekannten Namen."));
    }
}

fn quests(r: &Reader, texts: &mut Texts, out: &mut Dataset) {
    for (file, kind) in [("main", "main_quest"), ("sub", "side_quest")] {
        let path = r.tree.files("bin/event").into_iter().find(|p| p.ends_with(&format!("/quest_list_{file}.bin")));
        let d = path.map(|p| r.file(&p)).unwrap_or_default();
        for t in rows(&d) {
            let id = format!("quest/{file}.{}", short(&t, 2));
            let mut text = |h: u64| texts.by_hash(h).map_or(Value::Null, |p| texts.used(p, &id, "quest"));
            text(hash(&t, 4));
            text(hash(&t, 5));
            let steps: Vec<Value> = t.vec(9).tables().zip(t.vec(8).bytes().as_chunks::<4>().0).map(|(s, n)| json!({"progress": u32::from_le_bytes(*n), "goal_text": text(hash(&s, 0))})).collect();
            let rewards: Vec<Value> = t.vec(6).tables().filter(|a| hash(a, 0) != NOTHING).map(|a| {
                let given: Vec<&str> = a.vec(1).strs().collect();
                match (r.words.get(hash(&a, 0)).as_str(), given.first()) {
                    ("item_add", Some(i)) if out.get(&format!("item/{i}")).is_some() => json!({"item": format!("item/{i}"), "quantity": given.get(1).and_then(|n| n.parse::<u32>().ok()).unwrap_or(1)}),
                    ("money_add", Some(m)) => json!({"money": m.parse::<u32>().ok()}),
                    (word, _) => json!({"kind": word, "arguments": given}),
                }
            }).collect();
            let name = texts.by_hash(hash(&t, 4)).map(|p| texts.get(p)).filter(|n| readable(n)).map_or_else(|| id.clone(), str::to_owned);
            let client = texts.by_hash(hash(&t, 5)).map(|p| texts.get(p)).filter(|n| readable(n)).map(str::to_owned);
            out.add("quests", id, name, json!({"kind": kind, "client": client, "condition": r.words.conditions(t.vec(7).tables()), "steps": steps, "prizes": rewards}));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::switch::flat::build::{V, file};

    #[test]
    fn names_are_found_by_their_checksums() {
        let words = Words::new();
        let h = |w: &str| V::U64(hash_path(w));
        let d = file(&V::Table(vec![h("work_condition"), h("equal"), V::text("WORK_A"), V::text("5")]));
        assert_eq!(words.condition(&flat::root(&d).unwrap()).as_deref(), Some("work(WORK_A,equal,5)"));
        let d = file(&V::Table(vec![V::U64(1), V::U64(NOTHING), V::text("x")]));
        assert_eq!(words.condition(&flat::root(&d).unwrap()).as_deref(), Some("0000000000000001(x)"));
        let d = file(&V::Table(vec![V::U64(NOTHING)]));
        assert_eq!(words.condition(&flat::root(&d).unwrap()), None);
    }
}
