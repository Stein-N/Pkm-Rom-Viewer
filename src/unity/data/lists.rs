//! Wild Pokémon, shops, gifts, rewards and what one digs up in the Grand
//! Underground.

use super::super::value::Value as Object;
use super::maps::Zones;
use super::tables::EDITIONS;
use super::texts::Texts;
use super::{Game, id_of};
use crate::gamedata::Dataset;
use crate::switch::data::tables::{ability_id, item_id, move_id, type_id};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Percent for the places of a list
const GRASS: [u32; 12] = [20, 20, 10, 10, 10, 10, 5, 5, 4, 4, 1, 1];
const WATER: [u32; 5] = [60, 30, 5, 4, 1];
const FISHING: [u32; 5] = [40, 40, 15, 4, 1];
/// Zones without a number
const NOWHERE: i64 = u32::MAX as i64;

fn numbers(v: &Object) -> Vec<i64> {
    match v {
        Object::Ints(l) => l.iter().map(|n| i64::from(*n)).collect(),
        Object::List(l) => l.iter().map(Object::int).collect(),
        _ => Vec::new(),
    }
}

/// Pokémon with its lowest and highest level
type Wild = (i64, i64, i64);

fn wild(m: &Object) -> Wild {
    (m.get("monsNo").int(), m.get("minlv").int(), m.get("maxlv").int())
}

/// The places of a list in both editions. What is the same in both stands
/// there once.
fn slots(lists: &[Vec<Wild>; 2], chances: &[(usize, u32)]) -> Vec<Value> {
    let mut out = Vec::new();
    for (i, chance) in chances {
        let both = [0, 1].map(|e| lists[e].get(*i).copied().unwrap_or_default());
        for (e, (species, low, high)) in both.iter().enumerate() {
            if *species == 0 || (e == 1 && both[0] == both[1]) {
                continue;
            }
            let mut v = json!({"pokemon": id_of("pokemon", *species), "min_level": low.min(high), "max_level": low.max(high), "chance": chance});
            if both[0] != both[1] {
                v["edition"] = json!(EDITIONS[e]);
            }
            out.push(v);
        }
    }
    out
}

fn area(method: &str, time: Option<&str>, rate: i64, slots: Vec<Value>) -> Value {
    json!({"method": method, "time": time, "rate": null, "rate_value": rate, "slots": slots})
}

/// Everything that appears in the grass, in the water and on hooks of a zone
fn areas(tables: [Option<&Object>; 2]) -> Vec<Value> {
    let list = |k: &str| tables.map(|t| t.map(|t| t.get(k).list().iter().map(wild).collect::<Vec<_>>()).unwrap_or_default());
    let rate = |k: &str| tables.iter().flatten().map(|t| t.get(k).int()).max().unwrap_or(0);
    let all: Vec<(usize, u32)> = GRASS.iter().copied().enumerate().collect();
    let mut out = Vec::new();
    let ground = list("ground_mons");
    // Some lists replace places of the common one.
    let with = |other: &[Vec<Wild>; 2], places: &[usize]| -> [Vec<Wild>; 2] {
        std::array::from_fn(|e| {
            let mut l = ground[e].clone();
            for (k, p) in places.iter().enumerate() {
                if let (Some(to), Some(from)) = (l.get_mut(*p), other[e].get(k).filter(|w| w.0 != 0)) {
                    *to = *from;
                }
            }
            l
        })
    };
    if ground.iter().flatten().any(|w| w.0 != 0) {
        let grass = rate("encRate_gr");
        for (time, key) in [("morning", None), ("day", Some("day")), ("night", Some("night"))] {
            let l = key.map_or(ground.clone(), |k| with(&list(k), &[2, 3]));
            out.push(area("grass", Some(time), grass, slots(&l, &all)));
        }
        let pick = |places: &[usize]| places.iter().map(|p| (*p, GRASS[*p])).collect::<Vec<_>>();
        for (key, method, places, mark) in [("tairyo", "grass", &[0, 1][..], ("swarm", json!(true))), ("swayGrass", "poke_radar", &[4, 5, 10, 11], ("replaces_slots", json!([4, 5, 10, 11])))] {
            let other = list(key);
            if other.iter().flatten().any(|w| w.0 != 0) && with(&other, places) != ground {
                let mut a = area(method, None, grass, slots(&with(&other, places), &pick(places)));
                a[mark.0] = mark.1;
                out.push(a);
            }
        }
        // Lists for games in a second slot that this console does not have
        for (key, game) in [("gbaRuby", "ruby"), ("gbaSapp", "sapphire"), ("gbaEme", "emerald"), ("gbaFire", "firered"), ("gbaLeaf", "leafgreen")] {
            let other = list(key);
            if other.iter().flatten().any(|w| w.0 != 0) && with(&other, &[8, 9]) != ground {
                let mut a = area("grass", None, grass, slots(&with(&other, &[8, 9]), &pick(&[8, 9])));
                a["game_in_second_slot"] = json!(game);
                out.push(a);
            }
        }
    }
    for (method, key, k, chances) in [("water", "water_mons", "encRate_wat", WATER), ("old_rod", "boro_mons", "encRate_turi_boro", WATER), ("good_rod", "ii_mons", "encRate_turi_ii", FISHING), ("super_rod", "sugoi_mons", "encRate_sugoi", FISHING)] {
        let l = list(key);
        let slots = slots(&l, &chances.iter().copied().enumerate().collect::<Vec<_>>());
        if !slots.is_empty() && rate(k) > 0 {
            out.push(area(method, None, rate(k), slots));
        }
    }
    out
}

/// A place in a list whose chance and level are not in the tables
fn plain(species: i64) -> Value {
    json!({"pokemon": id_of("pokemon", species), "min_level": null, "max_level": null, "chance": null})
}

pub fn encounters(game: &Game, zones: &Zones, texts: &Texts, out: &mut Dataset) {
    let tables = [game.setting("fieldEncountTable_d"), game.setting("fieldEncountTable_p")];
    let by: [HashMap<i64, &Object>; 2] = std::array::from_fn(|e| tables[e].get("table").list().iter().map(|t| (t.get("zoneID").int(), t)).collect());
    let name = |z: usize| super::maps::title(texts, &zones.list[z]).map_or(zones.list[z].name.clone(), |t| format!("{t} · {}", zones.list[z].name));
    let all: BTreeSet<i64> = by.iter().flat_map(HashMap::keys).copied().collect();
    let mut found: BTreeMap<usize, Vec<Value>> = BTreeMap::new();
    let ruins = tables[0].get("zui").list();
    for z in all {
        let Some(zone) = usize::try_from(z).ok().filter(|z| *z < zones.list.len()) else { continue };
        let t = by.each_ref().map(|b| b.get(&z).copied());
        let mut list = areas(t);
        // Rooms of the ruins have some letters each.
        let room = t[0].map_or(0, |t| numbers(t.get("AnnoonTable")).get(1).copied().unwrap_or(0));
        if room > 0 {
            let letters: Vec<usize> = ruins.get(room as usize - 1).map(|r| forms(r.get("form"))).unwrap_or_default();
            list.iter_mut().for_each(|a| a["unown_forms"] = json!(letters));
        }
        if !list.is_empty() {
            found.entry(zone).or_default().extend(list);
        }
    }
    underground_rooms(game, zones, &mut found);
    for (z, list) in found {
        let id = zones.id(z as i64).unwrap_or_default();
        out.add("encounters", format!("encounters/{}", zones.list[z].name), name(z), json!({"map": id, "areas": list}));
    }
    honey(game, zones, &tables, out);
    // Lists of which one is chosen every day
    for (key, id, title) in [("safari", "great_marsh_daily", "Großmoor: täglich wechselnd"), ("urayama", "trophy_garden_daily", "Garten der Trophäen: täglich wechselnd")] {
        let lists: Vec<Vec<i64>> = tables.iter().map(|t| t.get(key).list().iter().map(|m| if m.has("MonsNo") { m.get("MonsNo").int() } else { m.get("monsNo").int() }).collect()).collect();
        let mut slots: Vec<Value> = Vec::new();
        for (i, species) in lists[0].iter().enumerate().filter(|s| *s.1 > 0) {
            let same = lists[1].get(i) == Some(species);
            for (e, s) in lists.iter().enumerate().filter_map(|(e, l)| Some((e, *l.get(i)?))).take(if same { 1 } else { 2 }) {
                let mut v = plain(s);
                if !same {
                    v["edition"] = json!(EDITIONS[e]);
                }
                slots.push(v);
            }
        }
        if !slots.is_empty() {
            out.add("encounters", format!("encounters/{id}"), title, json!({"map": null, "areas": [area("grass", None, 0, slots)]}));
        }
    }
    // Pokémon that move over the map
    let ways: Vec<Value> = tables[0].get("mvpoke").list().iter().filter_map(|m| {
        let next: Vec<Value> = numbers(m.get("nextZoneID")).into_iter().filter(|z| *z != NOWHERE && *z >= 0).filter_map(|z| Some(json!(zones.id(z)?))).collect();
        Some(json!({"map": zones.id(m.get("zoneID").int())?, "next": next}))
    }).collect();
    if !ways.is_empty() {
        out.add("encounters", "encounters/roaming", "Umherziehende Pokémon", json!({"map": null, "areas": [], "ways": ways}));
    }
}

/// Numbers of the forms that a table marks with one byte each
fn forms(v: &Object) -> Vec<usize> {
    let bytes: Vec<i64> = match v {
        Object::Bytes(b) => b.iter().map(|b| i64::from(*b)).collect(),
        l => numbers(l),
    };
    bytes.iter().enumerate().filter(|(_, b)| **b != 0).map(|(i, _)| i).collect()
}

/// Trees with honey: three lists, and how likely each one is
fn honey(game: &Game, zones: &Zones, tables: &[Object; 2], out: &mut Dataset) {
    let trees: Vec<Value> = game.table("HoneyTree").get("HoneyTreeIndex").list().iter().filter_map(|t| {
        Some(json!({"map": zones.id(t.get("ZoneID").int())?, "x": t.get("HoneyPosXZ.x").int(), "y": t.get("HoneyPosXZ.y").int()}))
    }).collect();
    let areas: Vec<Value> = [("Normal", "normal"), ("Rare", "rare"), ("SuperRare", "super_rare")].iter().map(|(key, group)| {
        let lists: [Vec<Wild>; 2] = std::array::from_fn(|e| tables[e].get("mistu").list().iter().map(|m| (m.get(key).int(), 0, 0)).collect());
        let chances: Vec<(usize, u32)> = tables[0].get("mistu").list().iter().enumerate().map(|(i, m)| (i, m.get("Rate").int() as u32)).collect();
        let mut slots = slots(&lists, &chances);
        slots.iter_mut().for_each(|s| (s["min_level"], s["max_level"]) = (Value::Null, Value::Null));
        json!({"method": "honey_tree", "time": null, "rate": null, "group": group, "slots": slots})
    }).filter(|a| a["slots"].as_array().is_some_and(|s| !s.is_empty())).collect();
    if !areas.is_empty() {
        out.add("encounters", "encounters/honey_trees", "Honigbäume", json!({"map": null, "areas": areas, "trees": trees}));
    }
}

/// Rooms of the Grand Underground: the kind of a room says which list it has.
fn underground_rooms(game: &Game, zones: &Zones, found: &mut BTreeMap<usize, Vec<Value>>) {
    // Kind of the room -> name of its list
    let marks: HashMap<i64, &str> = game.table("UgRandMark").get("table").list().iter().map(|m| (m.get("id").int(), m.get("FileName").text())).collect();
    let levels: Vec<Value> = game.table("UgEncountLevel").get("Data").list().iter().enumerate().map(|(i, l)| json!({"badges": i, "min_level": l.get("MinLv").int(), "max_level": l.get("MaxLv").int()})).collect();
    let mut special: HashMap<i64, Vec<&Object>> = HashMap::new();
    game.table("UgSpecialPokemon").get("Sheet1").list().iter().for_each(|s| special.entry(s.get("id").int()).or_default().push(s));
    for (i, z) in zones.list.iter().enumerate() {
        let kind = z.data.get("LandmarkType").int();
        let Some(file) = marks.get(&kind).filter(|_| kind > 0) else { continue };
        let slots: Vec<Value> = game.table(file).get("table").list().iter().filter(|e| e.get("monsno").int() > 0).map(|e| {
            let mut v = plain(e.get("monsno").int());
            // One for both editions, then one for each
            if let Some(edition) = (e.get("version").int() - 2).try_into().ok().and_then(|k: usize| EDITIONS.get(k)) {
                v["edition"] = json!(edition);
            }
            v["story_step"] = json!(e.get("zukanflag").int());
            v
        }).collect();
        let list = found.entry(i).or_default();
        if !slots.is_empty() {
            list.push(json!({"method": "underground", "time": null, "rate": null, "levels": levels, "slots": slots}));
        }
        let mut rare = Vec::new();
        for s in special.get(&kind).into_iter().flatten() {
            let chances = ["Dspecialrate", "Pspecialrate"].map(|k| s.get(k).int() as f64 / 10.0);
            for (e, c) in chances.iter().enumerate().filter(|(_, c)| **c > 0.0).take(if chances[0] == chances[1] { 1 } else { 2 }) {
                let mut v = plain(s.get("monsno").int());
                v["chance"] = json!(c);
                if chances[0] != chances[1] {
                    v["edition"] = json!(EDITIONS[e]);
                }
                rare.push(v);
            }
        }
        if !rare.is_empty() {
            list.push(json!({"method": "underground_rare", "time": null, "rate": null, "levels": levels, "slots": rare}));
        }
        if list.is_empty() {
            found.remove(&i);
        }
    }
}

/// Trades with people. The table has them once for each language.
pub fn trades(game: &Game, texts: &mut Texts, out: &mut Dataset) {
    /// Number of the language of the texts
    const GERMAN: i64 = 5;
    let table = game.table("LocalKoukanData").get("data").list();
    // The last one speaks another language than the others.
    const EACH: usize = 4;
    let own = table.chunks(EACH).find(|c| c.iter().filter(|t| t.get("language").int() == GERMAN).count() >= EACH - 1).unwrap_or_default();
    for (i, t) in own.iter().enumerate() {
        let int = |k: &str| t.get(k).int();
        let id = format!("gift/trade.{i}");
        let species = id_of("pokemon", int("monsno"));
        let name = out.get(&species).map_or(species.clone(), |p| p.name.clone());
        let ability = out.get(&species).and_then(|p| p.value["abilities"].get(int("tokusei") as usize).or(p.value["abilities"].get(0)).cloned());
        let mut v = json!({
            "kind": "trade", "pokemon": species, "level": int("level"), "item": item_id(int("itemno")), "nature": id_of("nature", int("seikaku")), "ability": ability,
            "wants": id_of("pokemon", int("target")), "trainer_id": int("trainerid"), "moves": numbers(t.get("waza")).into_iter().filter(|m| *m > 0).map(move_id).collect::<Vec<_>>(),
        });
        if let Some(g) = ["male", "female"].get(int("sex") as usize) {
            v["gender"] = json!(g);
        }
        for (key, label) in [("nickname", "nickname_label"), ("original_trainer", "name_label")] {
            if let Some(p) = texts.place(t.get(label).text()) {
                v[key] = json!(texts.get(p));
                texts.used(p, &id, "trainer");
            }
        }
        out.add("gifts", id, name, v);
    }
}

/// Things that only the Grand Underground and the stickers have
pub fn underground(game: &Game, texts: &Texts, out: &mut Dataset) {
    let label = |n: i64, info: bool| texts.line(if info { "dp_underground_info" } else { "dp_underground_name" }, n).map(str::to_owned);
    let by = |table: &str, list: &str, key: &str| -> HashMap<i64, &Object> { game.table(table).get(list).list().iter().map(|e| (e.get(key).int(), e)).collect() };
    let (statues, pedestals) = (by("StatueEffectRawData", "table", "UgItemID"), by("PedestalTable", "Info", "ugItemID"));
    for u in game.table("UgItemTable").get("table").list() {
        let number = u.get("UgItemID").int();
        let Some(name) = label(number, false).filter(|_| number > 0) else { continue };
        let mut v = json!({"number": number, "kind": "treasure", "description": label(number, true)});
        if u.get("TamatableID").int() > 0 {
            v["kind"] = json!("sphere");
        }
        let item = u.get("ItemTableID").int();
        if item > 0 {
            (v["kind"], v["item"]) = (json!("item"), item_id(item));
        }
        if let Some(s) = statues.get(&number) {
            let int = |k: &str| s.get(k).int();
            (v["kind"], v["pokemon"]) = (json!("statue"), json!(id_of("pokemon", int("monsId"))));
            (v["width"], v["depth"], v["rarity"]) = (json!(int("width")), json!(int("height")), json!(int("rarity")));
            let mut effects: Vec<Value> = Vec::new();
            for (k, bonus) in ["type1Id", "type2Id"].iter().zip(numbers(s.get("pokeTypeEffect"))) {
                if bonus > 0 && effects.iter().all(|e| e["type"] != type_id(int(k) as u8)) {
                    effects.push(json!({"type": type_id(int(k) as u8), "points": bonus}));
                }
            }
            v["type_effects"] = effects.into();
            if int("FormNo") > 0 {
                v["form"] = json!(int("FormNo"));
            }
            if int("Rare") > 0 {
                v["shiny"] = json!(true);
            }
            let picture = format!("Pokemon Database/pokemons/statue/{:03}", int("statueId"));
            if game.has_asset(&picture) {
                v["model"] = json!(picture);
            }
        }
        if let Some(p) = pedestals.get(&number) {
            v["kind"] = json!("pedestal");
            (v["width"], v["depth"]) = (json!(p.get("Width").int()), json!(p.get("Height").int()));
        }
        out.add("goods", id_of("underground", number), name, v);
    }
    for s in game.table("SealTable").get("SealData").list() {
        let number = s.get("SealID").int();
        let Some(name) = texts.line("dp_stickers_name", number) else { continue };
        out.add("goods", id_of("sticker", number), name, json!({"number": number, "kind": "sticker", "category": s.get("Category").int(), "description": texts.line("dp_stickers_info", number)}));
    }
    for d in game.table("CharacterDressData").get("Data").list() {
        let number = d.get("Index").int();
        let Some(name) = texts.name(d.get("MSLabel").text()) else { continue };
        out.add("goods", id_of("outfit", number), name, json!({"number": number, "kind": "outfit", "inner_name": d.get("ID").text()}));
    }
}

pub fn shops(game: &Game, out: &mut Dataset) {
    let table = game.table("ShopTable");
    let zones = game.names("ZoneID");
    let price = |out: &Dataset, item: i64| out.get(&id_of("item", item)).map_or(Value::Null, |i| i.value["price"].clone());
    let mut lists: BTreeMap<(u8, String), (String, Value, &str, Vec<Value>)> = BTreeMap::new();
    let mut offer = |order: u8, id: String, name: String, place: Value, currency: &'static str, v: Value| lists.entry((order, id)).or_insert_with(|| (name, place, currency, Vec::new())).3.push(v);
    for o in table.get("FS").list() {
        let (item, badges, zone) = (o.get("ItemNo").int(), o.get("BadgeNum").int(), o.get("ZoneID").int());
        let mut v = json!({"item": item_id(item), "price": price(out, item)});
        if badges > 0 {
            v["badges"] = json!(badges);
        }
        match zones.get(&zone).filter(|_| zone >= 0 && zone != NOWHERE) {
            Some(z) => offer(1, format!("shop/{z}"), format!("Supermarkt · {z}"), json!(format!("map/{z}")), "money", v),
            None => offer(0, "shop/general".into(), "Pokémon-Supermarkt".into(), Value::Null, "money", v),
        }
    }
    for o in table.get("FixedShop").list() {
        let (item, n) = (o.get("ItemNo").int(), o.get("ShopID").int());
        offer(2, format!("shop/fixed.{n:02}"), format!("Laden {n}"), Value::Null, "money", json!({"item": item_id(item), "price": price(out, item)}));
    }
    let points: HashMap<i64, i64> = game.table("ItemTable").get("Item").list().iter().map(|i| (i.get("no").int(), i.get("bp_price").int())).collect();
    for o in table.get("BPShop").list() {
        let (item, n) = (o.get("ItemNo").int(), o.get("NPCID").int());
        offer(3, format!("shop/points.{n}"), format!("Punkteladen {}", n + 1), Value::Null, "battle_points", json!({"item": item_id(item), "price": points.get(&item)}));
    }
    for o in table.get("FlowerShop").list() {
        offer(4, "shop/flowers".into(), "Blumenladen".into(), Value::Null, "goods", json!({"item": item_id(o.get("ItemNo").int()), "price": o.get("Price").int(), "pays_with": id_of("sticker", o.get("SealNo").int())}));
    }
    for o in table.get("OtenkiShop").list() {
        offer(4, "shop/weather_institute".into(), "Tausch gegen Stücke".into(), Value::Null, "goods", json!({"item": item_id(o.get("ItemNo").int()), "price": o.get("Price").int(), "pays_with": item_id(o.get("RequestItem").int())}));
    }
    for o in table.get("PalParkShop").list() {
        // The hundreds of the number are the edition, the rest grows with the story.
        let n = o.get("ShopID").int();
        let edition = usize::try_from(n / 100 - 1).ok().and_then(|e| EDITIONS.get(e));
        let mut v = json!({"item": item_id(o.get("ItemNo").int()), "price": o.get("Price").int(), "pays_with": item_id(o.get("ItemNo2").int())});
        if let Some(e) = edition {
            v["edition"] = json!(e);
        }
        offer(5, format!("shop/ramanas_park.{}", n % 100), format!("Hamanasu-Park {}", n % 100 + 1), Value::Null, "goods", v);
    }
    for (n, o) in table.get("RibonShop").list().iter().enumerate() {
        offer(6, "shop/ribbons".into(), "Bänder".into(), Value::Null, "money", json!({"number": n, "price": o.get("Price").int()}));
    }
    for o in table.get("SealShop").list() {
        let day = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"].get(o.get("Week").size());
        offer(6, "shop/stickers".into(), "Sticker".into(), Value::Null, "money", json!({"goods": id_of("sticker", o.get("SealNo").int()), "price": o.get("Price").int(), "weekday": day}));
    }
    for o in table.get("BoutiqueShop").list() {
        offer(6, "shop/boutique".into(), "Boutique".into(), Value::Null, "money", json!({"goods": id_of("outfit", o.get("DressNo").int()), "price": o.get("Price").int()}));
    }
    for o in table.get("TobariDepartment4FShop").list() {
        let n = o.get("ShopID").int();
        offer(6, format!("shop/department_store.{n}"), format!("Kaufhaus, 4. Stock · {}", n + 1), Value::Null, "money", json!({"goods": id_of("underground", o.get("UgItemID").int()), "price": o.get("price").int()}));
    }
    let traders = game.table("UgFatherShopTable");
    for (key, title) in [("buy01", "Händler im Untergrund: Statuen und Podeste"), ("buy01diz", "Händler im Untergrund: Angebot des Tages"), ("buy02", "Händler im Untergrund: Sphären"), ("buy02diz", "Händler im Untergrund: Angebot des Tages 2"), ("sale01", "Händler im Untergrund: Ankauf"), ("sale02", "Händler im Untergrund: Ankauf 2")] {
        for o in traders.get(key).list() {
            let mut v = json!({"goods": id_of("underground", o.get("UgItemID").int()), "pays_with": id_of("underground", o.get("ExchangeItemID").int())});
            // Prices of both editions, as a range where they change
            let price = |k: &str| match o.get(k) {
                Object::Int(n) => json!(n),
                l => json!(numbers(l)),
            };
            let (d, p) = if o.has("ExchangeItem") { (price("ExchangeItem"), price("ExchangeItem")) } else { (price("DExchangeItem"), price("PExchangeItem")) };
            if d == p {
                v["price"] = d;
            } else {
                v["price_by_edition"] = json!({EDITIONS[0]: d, EDITIONS[1]: p});
            }
            for (k, name) in [("Badge", "badges"), ("unit", "quantity"), ("lotteryrate", "weight"), ("zukanflag", "story_step")] {
                if o.get(k).int() > 0 {
                    v[name] = json!(o.get(k).int());
                }
            }
            if o.has("Monday") {
                let days = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
                v["weekdays"] = days.iter().filter(|d| o.get(d).flag()).map(|d| json!(d.to_lowercase())).collect();
            }
            offer(7, format!("shop/underground.{key}"), title.into(), Value::Null, "goods", v);
        }
    }
    for ((_, id), (name, place, currency, offers)) in lists {
        let mut v = json!({"currency": currency, "offers": offers});
        if !place.is_null() {
            v["place"] = place;
        }
        out.add("shops", id, name, v);
    }
}

/// What Pokémon with the ability Pickup find, and the points of the Battle Tower
pub fn rewards(game: &Game, out: &mut Dataset) {
    let items: Vec<Value> = game.table("MonohiroiTable").get("MonoHiroi").list().iter().map(|m| {
        let chances: Vec<i64> = match m.get("Ratios") {
            Object::Bytes(b) => b.iter().map(|b| i64::from(*b)).collect(),
            l => numbers(l),
        };
        json!({"item": item_id(m.get("ID").int()), "chances": chances})
    }).collect();
    if !items.is_empty() {
        out.add("rewards", "reward/pickup", "Mitnahme", json!({"kind": "pickup", "ability": ability_id(53), "items": items}));
    }
    for (n, p) in game.table("TowerBattlePoint").get("point").list().iter().enumerate() {
        let points = numbers(p.get("BattlePoint"));
        out.add("rewards", format!("reward/battle_tower.{}", n + 1), format!("Kampfturm · Runde {}", n + 1), json!({"kind": "battle_tower", "round": n + 1, "battle_points": points}));
    }
}

/// Pokémon that scripts give or let one fight, with the map where that happens
pub fn from_scripts(out: &mut Dataset) {
    let scripts = out.table("scripts");
    let by: HashMap<&str, &Value> = scripts.iter().map(|s| (s.id.as_str(), &s.value)).collect();
    // Who starts a script also starts those that it calls.
    let mut whose: HashMap<&str, Vec<Value>> = HashMap::new();
    for s in scripts {
        let users: Vec<Value> = s.value["used_by"].as_array().cloned().unwrap_or_default();
        if users.is_empty() {
            continue;
        }
        let (mut open, mut seen) = (vec![s.id.as_str()], BTreeSet::new());
        while let Some(id) = open.pop() {
            if !seen.insert(id) {
                continue;
            }
            let l = whose.entry(id).or_default();
            users.iter().for_each(|u| if !l.contains(u) { l.push(u.clone()) });
            let file = id.split('.').next().unwrap_or_default();
            open.extend(by.get(id).and_then(|v| v["commands"].as_array()).into_iter().flatten().filter_map(|c| c["script"].as_str()).filter(|t| t.split('.').next() == Some(file) && !seen.contains(t)));
        }
    }
    let commands = |v: &Value| v["commands"].as_array().cloned().unwrap_or_default();
    // The first partners are what scripts compare the first Pokémon with.
    let mut partners: BTreeSet<i64> = BTreeSet::new();
    for s in scripts {
        let list = commands(&s.value);
        for (i, c) in list.iter().enumerate().filter(|(_, c)| c["command"] == "_FIRST_POKE_NO_GET") {
            let next = list[i + 1..].iter().take_while(|n| n["command"].as_str().is_some_and(|n| n.starts_with("_IFVAL")));
            partners.extend(next.filter(|n| n["variable"] == c["variable"]).filter_map(|n| n["arguments"][2].as_i64()));
        }
    }
    // Things that are only for sale in one edition open rooms with their Pokémon.
    let mut sold: BTreeMap<String, BTreeSet<Option<String>>> = BTreeMap::new();
    for o in out.table("shops").iter().flat_map(|s| s.value["offers"].as_array().into_iter().flatten()) {
        if let Some(i) = o["item"].as_str() {
            sold.entry(i.to_owned()).or_default().insert(o["edition"].as_str().map(str::to_owned));
        }
    }
    let file_of = |id: &str| id.split('.').next().unwrap_or_default().to_owned();
    let mut rooms: HashMap<String, BTreeSet<String>> = HashMap::new();
    for s in scripts {
        for c in commands(&s.value).iter().filter(|c| c["command"] == "_ITEM_CHK") {
            let only = c["item"].as_str().and_then(|i| sold.get(i)).filter(|e| e.len() == 1).and_then(|e| e.first()?.clone());
            rooms.entry(file_of(&s.id)).or_default().extend(only);
        }
    }
    let mut found: BTreeMap<String, (Value, Vec<Value>, Vec<Value>)> = BTreeMap::new();
    for s in scripts {
        // The Pokémon of each edition, one after the other
        let mut pair: Vec<i64> = Vec::new();
        for c in commands(&s.value) {
            if c["command"] == "_LDVAL_VERSION" {
                pair = c["arguments"].as_array().into_iter().flatten().filter_map(Value::as_i64).collect();
            }
            let (n, level) = (c["arguments"][0].as_i64(), c["arguments"][1].as_i64());
            let mut list: Vec<(String, Value)> = Vec::new();
            match (c["command"].as_str().unwrap_or_default(), n) {
                ("_ADD_POKEMON", None) => list.extend(partners.iter().map(|p| (format!("gift/{p}"), json!({"kind": "gift", "pokemon": id_of("pokemon", *p), "level": level})))),
                ("_ADD_POKEMON", Some(p)) => list.push((format!("gift/{p}"), json!({"kind": "gift", "pokemon": id_of("pokemon", p), "level": level}))),
                ("_ADD_TAMAGO", Some(p)) => list.push((format!("gift/egg.{p}"), json!({"kind": "egg", "pokemon": id_of("pokemon", p)}))),
                ("_SP_WILD_BTL_SET" | "_WILD_BTL_SET", p) => {
                    let all = p.map_or(pair.clone(), |p| vec![p]);
                    for p in all {
                        let mut v = json!({"kind": "battle", "pokemon": id_of("pokemon", p), "level": level});
                        let own = pair.iter().position(|q| *q == p).and_then(|k| EDITIONS.get(k)).map(|e| (*e).to_owned());
                        let room = rooms.get(&file_of(&s.id)).filter(|e| e.len() == 1).and_then(|e| e.first().cloned());
                        if let Some(e) = own.or(room) {
                            v["edition"] = json!(e);
                        }
                        list.push((format!("gift/battle.{p}.{}", level.unwrap_or(0)), v));
                    }
                }
                _ => {}
            }
            for (id, v) in list {
                let e = found.entry(id).or_insert_with(|| (v, Vec::new(), Vec::new()));
                whose.get(s.id.as_str()).into_iter().flatten().for_each(|u| if !e.1.contains(u) { e.1.push(u.clone()) });
                if !e.2.contains(&json!(s.id)) {
                    e.2.push(json!(s.id));
                }
            }
        }
    }
    // Trades and shops that a script opens
    let mut opened: Vec<(String, Vec<Value>)> = Vec::new();
    for s in scripts {
        for c in commands(&s.value) {
            let n = c["arguments"][0].as_i64();
            let id = match (c["command"].as_str().unwrap_or_default(), n) {
                ("_LOCALKOUKAN_APPLY", Some(n)) => format!("gift/trade.{n}"),
                ("_SHOP_OPEN_FIXED", Some(n)) => format!("shop/fixed.{n:02}"),
                ("_SHOP_OPEN_BATTLE", Some(n)) => format!("shop/points.{n}"),
                ("_TOBARI_4F_SHOP_OPEN", Some(n)) => format!("shop/department_store.{n}"),
                ("_SHOP_OPEN_FLOWER", _) => "shop/flowers".into(),
                ("_SHOP_OPEN_OTENKI", _) => "shop/weather_institute".into(),
                ("_SHOP_OPEN_SEAL", _) => "shop/stickers".into(),
                ("_SHOP_OPEN_BOUTIQUE_BUY", _) => "shop/boutique".into(),
                _ => continue,
            };
            opened.push((id, whose.get(s.id.as_str()).cloned().unwrap_or_default()));
        }
    }
    drop((by, whose));
    for (id, (mut v, users, scripts)) in found {
        let species = v["pokemon"].as_str().unwrap_or_default().to_owned();
        let name = out.get(&species).map_or(species.clone(), |p| p.name.clone());
        if let Some(u) = users.first() {
            v["place"] = u["map"].clone();
        }
        (v["used_by"], v["scripts"]) = (users.into(), scripts.into());
        out.add("gifts", id, name, v);
    }
    for (id, users) in opened {
        let Some(r) = out.get_mut(&id) else { continue };
        if !users.is_empty() {
            r.value["place"] = users[0]["map"].clone();
            r.value["used_by"] = users.into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::serialized::tests::thing;
    use super::*;
    use Object::{Int, List};

    #[test]
    fn places_of_both_editions_stand_there_once() {
        let l = slots(&[vec![(1, 5, 3), (2, 4, 4)], vec![(1, 5, 3), (3, 4, 4)]], &[(0, 20), (1, 10)]);
        assert_eq!(l.len(), 3);
        assert_eq!((&l[0]["edition"], &l[0]["min_level"], &l[1]["edition"], &l[2]["pokemon"]), (&json!(null), &json!(3), &json!("brilliant_diamond"), &json!("pokemon/3")));
    }

    #[test]
    fn times_of_day_replace_places() {
        let mon = |n: i64| thing(vec![("monsNo", Int(n)), ("minlv", Int(2)), ("maxlv", Int(2))]);
        let t = thing(vec![("encRate_gr", Int(30)), ("ground_mons", List((1..=12).map(mon).collect())), ("night", List(vec![mon(50), mon(0)])), ("tairyo", List(vec![mon(60), mon(60)]))]);
        let list = areas([Some(&t), Some(&t)]);
        let shown = |a: usize, i: usize| list[a]["slots"][i]["pokemon"].clone();
        assert_eq!((list.len(), shown(0, 2), shown(2, 2), shown(2, 3), shown(3, 0)), (4, json!("pokemon/3"), json!("pokemon/50"), json!("pokemon/4"), json!("pokemon/60")));
        assert_eq!((&list[3]["swarm"], list[3]["slots"].as_array().map(Vec::len)), (&json!(true), Some(2)));
    }

    #[test]
    fn scripts_tell_what_they_give() {
        let mut d = Dataset::default();
        d.add("pokemon", "pokemon/5", "Fünf", json!({}));
        d.add("scripts", "script/a.x", "x", json!({"used_by": [{"map": "map/A", "by": "person/1"}], "commands": [{"command": "_JUMP", "script": "script/a.y"}]}));
        d.add("scripts", "script/a.y", "y", json!({"used_by": [], "commands": [{"command": "_WILD_BTL_SET", "arguments": [5, 30]}]}));
        d.add("scripts", "script/b.x", "z", json!({"used_by": [], "commands": [{"command": "_LDVAL_VERSION", "arguments": [5, 6]}, {"command": "_SP_WILD_BTL_SET", "arguments": ["WORK", 47]}]}));
        from_scripts(&mut d);
        assert_eq!(d.get("gift/battle.6.47").unwrap().value["edition"], "shining_pearl");
        let g = &d.get("gift/battle.5.30").unwrap().value;
        assert_eq!((&g["place"], &g["level"], &g["name"]), (&json!("map/A"), &json!(30), &json!("Fünf")));
    }
}
