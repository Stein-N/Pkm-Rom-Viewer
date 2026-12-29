//! Places of Let's Go Pikachu and Eevee with everything that stands in them.

use super::galar::{self, Reader, hash, numbers, rows, unwrapped, zone_record};
use super::kanto::Rare;
use super::kanto_scripts;
use super::texts::Texts;
use crate::bytes::Bytes;
use crate::cast::readable;
use crate::gamedata::{Dataset, Users};
use crate::gfpak::world::{Area, shapes};
use crate::library::{Asset, Kind};
use crate::switch::flat::{self, Table};
use crate::switch::trpfs::{extend_hash, hash_path};
use glam::Vec3;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

const PLACES: &str = "bin/archive/field/placement.gfpak";

/// Names of all zones and areas
pub fn zones(r: &Reader) -> Vec<String> {
    let files = ["ZoneNameHashTable", "AreaNameHashTable"].iter().flat_map(|n| galar::hashed(&r.file(&format!("bin/field/param/placement/table/{n}.tbl"))));
    files.map(|n| n.1).filter(|n| !n.is_empty()).collect()
}

/// Models and Pokémon by the checksums that placed objects have
pub struct Models {
    /// Path of the model as the viewer has it
    paths: HashMap<u64, String>,
    pokemon: HashMap<u64, u32>,
    /// Path of the model of a Pokémon by its number
    bodies: HashMap<u32, String>,
    /// Paths of the models of buildings and other objects by their file names
    objects: HashMap<String, String>,
}

impl Models {
    pub fn read(r: &Reader, assets: &[Asset]) -> Self {
        let known: HashSet<&str> = assets.iter().filter(|a| a.kind == Kind::Model).map(|a| a.path.as_str()).collect();
        let mut paths = HashMap::new();
        let list = r.file("bin/chara/table/chara_model_data.bin");
        for t in rows(&list, 2) {
            if let Some(p) = t.table(4).and_then(|m| m.str(0)).filter(|p| known.contains(p)) {
                paths.entry(hash(&t, 1)).or_insert_with(|| p.to_owned());
            }
        }
        let list = r.file("bin/pokelib/personal/monsname_hash_param.bin");
        let pokemon: HashMap<u64, u32> = rows(&list, 0).iter().map(|t| (hash(t, 0), t.u32(1, 0))).collect();
        let bodies = pokemon.values().map(|n| (*n, format!("bin/pokemon/pm{n:04}_00/mdl/pm{n:04}_00.gfbmdl"))).filter(|b| known.contains(b.1.as_str())).collect();
        let objects = known.iter().filter(|p| p.starts_with("bin/field/model/buildmodel/")).map(|p| (galar::stem(p), (*p).to_owned())).collect();
        Self { paths, pokemon, bodies, objects }
    }
}

/// Names of objects that the game only has as checksums, but builds in the same way
fn built_name(zone: &str, what: &[&str], wanted: u64) -> Option<String> {
    what.iter().find_map(|w| {
        let word = format!("{zone}_{w}");
        let h = hash_path(&word);
        if h == wanted {
            return Some(word);
        }
        (0..200).find(|n| extend_hash(h, &format!("_{n}")) == wanted).map(|n| format!("{word}_{n}"))
    })
}

/// A list of a zone
struct List {
    column: usize,
    is_deep: bool,
    /// Where its objects go and as what
    to: &'static str,
    kind: &'static str,
    /// How the names of its objects go on behind the zone
    names: &'static [&'static str],
}

const fn list(column: usize, is_deep: bool, to: &'static str, kind: &'static str, names: &'static [&'static str]) -> List {
    List { column, is_deep, to, kind, names }
}

const LISTS: [List; 13] = [
    list(1, false, "people", "", &[]),
    list(15, true, "people", "", &[]),
    list(4, false, "warps", "door", &["ZoneChange"]),
    list(25, false, "warps", "passage", &["Warp"]),
    list(5, false, "pokemon", "", &[]),
    list(13, false, "items", "", &["Item", "HideItem"]),
    list(17, false, "signs", "", &["BgEvent"]),
    list(14, false, "triggers", "script", &["PosEvent"]),
    list(2, false, "triggers", "object", &[]),
    list(11, false, "triggers", "partner", &["PartnerStop"]),
    list(18, false, "triggers", "unknown", &[]),
    list(23, false, "fly_points", "", &["FlyLanding"]),
    list(24, false, "fly_points", "respawn", &["Respawn"]),
];

/// Word for the entries of a list in the users of scripts and texts
fn who(list: &str) -> &'static str {
    match list {
        "people" => "person",
        "signs" => "sign",
        "warps" => "warp",
        "items" => "item",
        "hidden_items" => "hidden_item",
        _ => "trigger",
    }
}

/// What the partner finds where it stops: items by the checksum of the reaction
fn reactions(r: &Reader) -> HashMap<u64, i64> {
    let d = r.file("bin/script_event_data/reaction_data.bin");
    d.as_chunks::<56>().0.iter().filter_map(|e| Some((e.u64_at(0).ok()?, i64::from(e.u16_at(54).ok()?)))).filter(|e| e.1 > 0).collect()
}

/// Meters with two digits
fn meters(v: f32) -> f64 {
    f64::from(v.round()) / 100.0
}

struct Known<'a> {
    models: &'a Models,
    trainers: &'a HashMap<u64, String>,
    reactions: HashMap<u64, i64>,
    /// Zones with wild Pokémon
    wild: &'a HashSet<String>,
}

/// Fields that only one kind of object has
fn details(r: &Reader, known: &Known, l: &List, zone: &str, o: &Table, at: &Table, out: &Dataset) -> Map<String, Value> {
    let mut v = Map::new();
    let mut set = |k: &str, x: Value| {
        if !x.is_null() {
            v.insert(k.into(), x);
        }
    };
    match l.column {
        1 | 15 => {
            // What a trainer sees and who it is are around the person.
            let person = if l.column == 15 { o.table(0).and_then(|t| t.table(0)) } else { Some(*o) };
            let Some(p) = person else { return v };
            let model = hash(&p, 2);
            let species = known.models.pokemon.get(&model);
            set("model", json!(known.models.paths.get(&model).or_else(|| known.models.bodies.get(species?))));
            if let Some(n) = known.models.pokemon.get(&model).map(|n| format!("pokemon/{n}")).filter(|n| out.get(n).is_some()) {
                set("kind", json!("pokemon"));
                set("pokemon", json!(n));
            }
            if l.column == 15 {
                set("trainer", json!(known.trainers.get(&hash(o, 2)).filter(|t| out.get(t).is_some())));
                set("sight", json!(Some(meters(o.f32(1, 0.0))).filter(|s| *s > 0.0)));
                set("master_of", json!(Some(format!("pokemon/{}", o.i32(3, 0))).filter(|p| out.get(p).is_some())));
            }
        }
        2 => set("object", json!(o.str(1).and_then(|m| known.models.objects.get(&galar::stem(m))))),
        4 | 25 => {
            let (zone, first) = if l.column == 4 { (hash(o, 1), 2) } else { (hash(o, 2), 3) };
            set("to_map", json!(r.name(zone).map(|z| format!("map/{z}"))));
            set("to_position", json!([0, 1, 2].map(|k| meters(o.f32(first + k, 0.0)))));
        }
        5 => {
            let shape = o.str(1).unwrap_or_default();
            set("table", json!(known.wild.contains(zone).then(|| format!("encounters/{zone}"))));
            set("kind", json!(if shape.contains("sky") { "sky" } else if shape.contains("water") || shape.contains("sea") { "water" } else { "grass" }));
            let place = Vec3::new(at.f32(0, 0.0), at.f32(1, 0.0), at.f32(2, 0.0)) / 100.0;
            let points = shapes(&r.file(shape));
            let ends = points.iter().flat_map(|s| s.triangles.iter().flatten()).map(|p| (*p + place, *p + place)).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
            if let Some((lo, hi)) = ends {
                let round = |v: Vec3| v.to_array().map(|x| (f64::from(x) * 100.0).round() / 100.0);
                set("bounds", json!({"min": round(lo), "max": round(hi)}));
            }
        }
        11 => {
            let list: Vec<Value> = (0..4).filter_map(|k| Some(json!({"item": galar_item(*known.reactions.get(&hash(o, 6 + k))?, out)?, "quantity": 1, "weight": o.i32(10 + k, 0)}))).collect();
            if let Some(f) = list.first() {
                set("item", f["item"].clone());
            }
            if list.len() > 1 {
                set("choices", json!(list));
            }
        }
        13 => {
            let (h, amounts, chances) = (o.vec(6), numbers(o, 7), numbers(o, 10));
            let list: Vec<Value> = (0..h.len).filter_map(|i| {
                let item = r.item(h.u64(i));
                out.get(item.as_str()?)?;
                let mut e = json!({"item": item, "quantity": amounts.get(i).copied().unwrap_or(1).max(1)});
                if let Some(c) = chances.get(i).filter(|c| **c > 0) {
                    e["weight"] = json!(c);
                }
                Some(e)
            }).collect();
            if let Some(f) = list.first() {
                set("item", f["item"].clone());
                set("quantity", f["quantity"].clone());
            }
            if list.len() > 1 {
                set("choices", json!(list));
            }
        }
        14 => {
            set("variable", json!(r.name(hash(o, 4))));
            set("value", json!(galar::short(o, 5)));
        }
        _ => {}
    }
    v
}

fn galar_item(n: i64, out: &Dataset) -> Option<Value> {
    let id = format!("item/{n}");
    out.get(&id).is_some().then(|| json!(id))
}

/// Zones with everything in them. Returns who starts which script, and the
/// Pokémon that is seldom seen in a zone.
#[allow(clippy::too_many_arguments)]
pub(super) fn read(r: &Reader, scripts: &kanto_scripts::Reader, trainers: &HashMap<u64, String>, areas: &[Area], wild: &HashSet<String>, models: &Models, music: &dyn Fn(u32) -> Option<String>, texts: &Texts, out: &mut Dataset) -> (HashMap<u64, Users>, Rare) {
    let mut users: HashMap<u64, Users> = HashMap::new();
    let mut rare = Rare::new();
    let mut maps: BTreeMap<String, (String, Value)> = BTreeMap::new();
    let labels = texts.labels();
    let known = Known { models, trainers, reactions: reactions(r), wild };
    let Some(pak) = r.files.pak(PLACES).and_then(|p| p.get()) else { return (users, rare) };
    for d in (0..pak.entries.len()).filter_map(|i| pak.read(i).ok()) {
        let Ok(root) = flat::root(&d) else { continue };
        let Some(area) = r.name(hash(&root, 1)).map(str::to_owned) else { continue };
        let own = areas.iter().find(|a| a.name == area);
        let count = root.vec(0).len;
        if count > 1 && own.is_some() {
            maps.insert(area.clone(), (String::new(), json!({"unit": "meters", "inner_name": area, "environment": "world", "world_view": format!("area/{area}")})));
        }
        for zone in root.vec(0).tables() {
            let Some(head) = zone.table(0) else { continue };
            let Some(name) = r.name(hash(&head, 1)).filter(|n| !n.is_empty()).map(str::to_owned) else { continue };
            // An area with one zone may be called like it.
            let id = format!("map/{name}");
            let mut v = zone_record(&name, &area, own.is_some_and(|a| !a.is_room()));
            // There are no raids in Kanto.
            if let Some(o) = v.as_object_mut() {
                o.remove("raid_dens");
            }
            let label = labels.get(&hash(&head, 9)).and_then(|l| texts.place_in("place_name", l)).map(|p| texts.get(p).to_owned()).filter(|n| readable(n));
            if let Some(parent) = r.name(hash(&head, 13)).filter(|p| *p != name) {
                v["belongs_to"] = json!(format!("map/{parent}"));
            }
            v["music"] = json!(music(head.u32(5, 0)));
            if let Some(s) = scripts.file(&format!("init_{name}")) {
                v["setup"] = json!(s);
            }
            let species = i64::from(head.i32(16, 0));
            if out.get(&format!("pokemon/{species}")).is_some() {
                rare.insert(name.clone(), species);
            }
            if own.is_some() {
                v["world_view"] = json!(format!("area/{area}"));
                if count > 1 && name != area {
                    v["part_of"] = json!(format!("map/{area}"));
                }
            }
            for l in &LISTS {
                for t in zone.vec(l.column).tables() {
                    let Some((o, at)) = unwrapped(t, l.is_deep) else { continue };
                    // Flowers are in this list as well. Only some shapes are for wild Pokémon.
                    if l.column == 5 && !o.str(1).is_some_and(|p| p.contains("enc")) {
                        continue;
                    }
                    let Some(mut s) = r.spot(&at) else { continue };
                    let script = scripts.script(s.script);
                    // Buildings and lamps are only seen, others do something.
                    if l.column == 2 && script.is_none() {
                        continue;
                    }
                    let inner = Some(s.name.clone()).filter(|n| !n.is_empty()).or_else(|| built_name(&name, l.names, hash(&at, 9)));
                    // Items that lie hidden are told by their names.
                    let to = if l.column == 13 && inner.as_ref().is_some_and(|n| n.contains("Hide")) { "hidden_items" } else { l.to };
                    let n = v[to].as_array().map_or(0, Vec::len);
                    s.values.insert("number".into(), json!(n));
                    match inner {
                        Some(i) => _ = s.values.insert("inner_name".into(), json!(i)),
                        None => _ = s.values.remove("inner_name"),
                    }
                    if !l.kind.is_empty() {
                        s.values.insert("kind".into(), json!(l.kind));
                    }
                    s.values.extend(details(r, &known, l, &name, &o, &at, out));
                    if let Some(script) = script {
                        s.values.insert("script".into(), json!(script));
                        let user = (id.clone(), format!("{}/{n}", who(to)));
                        let all = users.entry(s.script).or_default();
                        if !all.contains(&user) {
                            all.push(user);
                        }
                    }
                    if let Some(l) = v[to].as_array_mut() {
                        l.push(Value::Object(s.values));
                    }
                }
            }
            maps.insert(name.clone(), (label.unwrap_or_else(|| name.clone()), v));
        }
    }
    galar::finish(r.files, maps, areas, out);
    (users, rare)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_the_zone() {
        assert_eq!(built_name("road1", &["Item", "HideItem"], hash_path("road1_HideItem_12")).as_deref(), Some("road1_HideItem_12"));
        assert_eq!(built_name("road1", &["Item"], hash_path("road1_Item")).as_deref(), Some("road1_Item"));
        assert_eq!(built_name("road1", &["Item"], hash_path("road2_Item")), None);
    }

    #[test]
    fn meters_have_two_digits() {
        assert_eq!((meters(300.0), meters(-1234.4)), (3.0, -12.34));
    }
}
