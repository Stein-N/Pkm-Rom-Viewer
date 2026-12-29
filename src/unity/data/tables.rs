//! Pokémon, moves, items, trainers and the like. All tables have named fields.

use super::super::value::Value as Object;
use super::texts::Texts;
use super::{Game, id_of};
use crate::cast::readable;
use crate::gamedata::Dataset;
use crate::switch::data::tables::{self, Index, ability_id, item_id, move_id, stats, type_id};
use crate::switch::program::Chart;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};

/// Both editions, whose data are in each of them
pub const EDITIONS: [&str; 2] = ["brilliant_diamond", "shining_pearl"];
const POCKETS: [&str; 9] = ["medicine", "balls", "battle_items", "berries", "items", "machines", "treasures", "ingredients", "key_items"];
const CATEGORIES: [&str; 3] = ["status", "physical", "special"];
/// Bits of a move for what it does or allows
const FLAGS: [&str; 17] = [
    "contact", "charge", "recharge", "protect", "magic_coat", "snatch", "mirror_move", "punch", "sound", "gravity", "defrost", "distance", "heal", "ignores_substitute", "", "", "dance",
];
/// The item does not exist in the game.
const INACTIVE: u32 = 0x8000_0000;
/// Machines with a bit of their own in the table of values
const MACHINES: i64 = 100;

/// Values of a row by the ends of their names
fn six(v: &Object, start: &str, names: [&str; 6]) -> [i64; 6] {
    names.map(|n| v.get(&format!("{start}{n}")).int())
}

const SIX: [&str; 6] = ["Hp", "Atk", "Def", "SpAtk", "SpDef", "Agi"];
const BASIC: [&str; 6] = ["hp", "atk", "def", "spatk", "spdef", "agi"];

pub fn abilities(texts: &Texts, out: &mut Dataset) {
    for i in 1..1000 {
        let Some(name) = texts.line("ss_tokusei", i) else { continue };
        out.add("abilities", format!("ability/{i}"), name, json!({"number": i, "description": texts.line("ss_tokuseiinfo", i)}));
    }
}

/// What a nature raises follows from the first digit of its number to the base
/// of five, what it lowers from the second one.
pub fn natures(texts: &Texts, out: &mut Dataset) {
    const ORDER: [&str; 5] = ["attack", "defense", "speed", "special_attack", "special_defense"];
    for i in 0..25usize {
        let Some(name) = texts.line("ss_seikaku", i as i64) else { continue };
        let change = |k: usize| (i / 5 != i % 5).then(|| ORDER[k]);
        out.add("natures", format!("nature/{i}"), name, json!({"number": i, "raises": change(i / 5), "lowers": change(i % 5)}));
    }
}

pub fn types(texts: &Texts, chart: Option<&Chart>, out: &mut Dataset) {
    if chart.is_none() {
        out.notes.push("Die Typentabelle wurde nicht gefunden.".into());
    }
    for t in 0..18 {
        let Some(name) = texts.line("ss_typename", t as i64) else { continue };
        let mut v = json!({"number": t});
        if let Some(c) = chart {
            v["attack_factors"] = c[t].iter().enumerate().map(|(d, f)| (format!("type/{d}"), json!(f))).collect::<Map<_, _>>().into();
        }
        out.add("types", format!("type/{t}"), name, v);
    }
}

pub fn moves(game: &Game, texts: &Texts, out: &mut Dataset) {
    for w in game.table("WazaTable").get("Waza").list().iter().skip(1) {
        let i = w.get("wazaNo").int();
        let Some(name) = texts.line("ss_wazaname", i) else { continue };
        let int = |k: &str| w.get(k).int();
        let (flags, accuracy) = (int("flags"), int("hitPer"));
        let mut v = json!({
            "number": i, "type": type_id(int("type") as u8), "category": CATEGORIES.get(w.get("damageType").size()), "power": int("power"),
            "accuracy": if (1..=100).contains(&accuracy) { json!(accuracy) } else { Value::Null }, "pp": int("basePP"), "priority": int("priority") as i8,
            "target": tables::TARGETS.get(w.get("target").size()), "effect": int("aiSeqNo"), "description": texts.line("ss_wazainfo", i),
            "flags": FLAGS.iter().enumerate().filter(|(k, n)| flags >> k & 1 != 0 && !n.is_empty()).map(|f| f.1).collect::<Vec<_>>(), "in_game": int("isValid") != 0,
        });
        v["stat_changes"] = (1..=3).filter(|k| int(&format!("rankEffType{k}")) != 0).map(|k| {
            let chance = int(&format!("rankEffPer{k}"));
            json!({"stat": tables::CHANGED.get(changed(int(&format!("rankEffType{k}")) as usize)), "stages": int(&format!("rankEffValue{k}")) as i8, "chance": if chance == 0 { 100 } else { chance }})
        }).collect();
        if int("hitCountMax") > 0 {
            v["hits"] = json!([int("hitCountMin"), int("hitCountMax")]);
        }
        let condition = int("sickID") as u16;
        if condition != 0 {
            v["condition"] = tables::CONDITIONS.iter().find(|c| c.0 == condition).map_or(json!(condition), |c| json!(c.1));
            v["effect_chance"] = json!(int("sickPer"));
        }
        for (k, name) in [("criticalRank", "critical_stage"), ("shrinkPer", "flinch_chance"), ("damageRecoverRatio", "drain_percent"), ("hpRecoverRatio", "heal_percent")] {
            if int(k) as i8 != 0 {
                v[name] = json!(int(k) as i8);
            }
        }
        out.add("moves", format!("move/{i}"), name, v);
    }
}

/// Number of a stat in the list of the shared tables, where the critical hits
/// and all stats together follow the evasion
fn changed(n: usize) -> usize {
    match n {
        8 => 9,
        9 => 8,
        n => n,
    }
}

/// What a medicine does to a Pokémon
fn effects(i: &Object, v: &mut Value) {
    const CURES: [&str; 6] = ["sleep", "poison", "burn", "freeze", "paralysis", "confusion"];
    let int = |k: &str| i.get(k).int();
    let flags = int("flags0") as u32;
    if v["pocket"] == "medicine" && flags >> 15 & 0x3F != 0 {
        v["cures"] = CURES.iter().enumerate().filter(|(k, _)| flags >> (15 + k) & 1 != 0).map(|c| json!(c.1)).collect();
    }
    match int("wk_prm_hp_rcv") as u8 {
        0 => {}
        253 => v["restores_hp"] = json!("quarter"),
        254 => v["restores_hp"] = json!("half"),
        255 => v["restores_hp"] = json!("all"),
        n => v["restores_hp"] = json!(n),
    }
    match int("wk_prm_pp_rcv") as u8 {
        0 => {}
        127 => v["restores_pp"] = json!("all"),
        n => v["restores_pp"] = json!(n),
    }
    let effort: Map<String, Value> = [("hp", "hp"), ("attack", "pow"), ("defense", "def"), ("special_attack", "spa"), ("special_defense", "spd"), ("speed", "agi")]
        .iter().map(|(name, k)| ((*name).to_owned(), int(&format!("wk_prm_{k}_exp")) as i8)).filter(|e| e.1 != 0).map(|(n, e)| (n, json!(e))).collect();
    if !effort.is_empty() {
        v["effort"] = effort.into();
    }
    let friends = ["wk_friend1", "wk_friend2", "wk_friend3"].map(|k| int(k) as i8);
    if friends.iter().any(|f| *f != 0) {
        v["friendship_change"] = json!(friends);
    }
}

/// Moves of the machines by the number of the item
pub fn machines(game: &Game) -> BTreeMap<i64, (i64, i64)> {
    let list = game.table("ItemTable");
    list.get("WazaMachine").list().iter().filter(|m| m.get("itemNo").int() > 0).map(|m| (m.get("machineNo").int(), (m.get("itemNo").int(), m.get("wazaNo").int()))).collect()
}

pub fn items(game: &Game, texts: &Texts, machines: &BTreeMap<i64, (i64, i64)>, out: &mut Dataset) {
    let berries = game.table("KinomiData");
    let berries: HashMap<i64, &Object> = berries.get("Data").list().iter().map(|b| (b.get("ItemNo").int(), b)).collect();
    let taught: HashMap<i64, i64> = machines.values().copied().collect();
    for i in game.table("ItemTable").get("Item").list() {
        let number = i.get("no").int();
        let Some(name) = texts.line("ss_itemname", number).filter(|_| number > 0) else { continue };
        let in_game = i.get("flags0").int() as u32 & INACTIVE == 0;
        let mut v = json!({
            "number": number, "price": i.get("price").int(), "pocket": POCKETS.get(i.get("fld_pocket").size()), "description": texts.line("ss_iteminfo", number), "in_game": in_game,
            "held_effect": i.get("eqp").int(), "parameter": i.get("atc").int(), "fling_power": i.get("nage_atc").int(),
            "use_in_field": i.get("field_func").int() != 0, "use_in_battle": i.get("battle_func").int() != 0,
        });
        effects(i, &mut v);
        if i.get("bp_price").int() > 0 {
            v["battle_points"] = json!(i.get("bp_price").int());
        }
        if let Some(m) = taught.get(&number) {
            v["teaches"] = move_id(*m);
        }
        if let Some(b) = berries.get(&number) {
            let int = |k: &str| b.get(k).int();
            v["berry"] = json!({
                "hours_for_each_stage": int("GrowTime"), "harvest": [int("MinHarvests"), int("MaxHarvests")], "smoothness": int("Taste"),
                "flavors": {"spicy": int("Spicy"), "dry": int("Dry"), "sweet": int("Sweet"), "bitter": int("Bitter"), "sour": int("Sour")},
            });
        }
        // Machines and others share a picture.
        let picture = format!("assets/textures_mass/item/item_{:04}.png", i.get("iconid").int());
        if game.has_asset(&picture) {
            v["picture"] = json!(picture);
        }
        out.add("items", format!("item/{number}"), name, v);
    }
}

/// Lists of a table by the number of the Pokémon, which is also the one of a form
fn by_id<'a>(table: &'a Object, list: &str, key: &str) -> HashMap<i64, &'a Object> {
    table.get(list).list().iter().map(|e| (e.get(key).int(), e)).collect()
}

fn numbers(v: &Object) -> Vec<i64> {
    match v {
        Object::Ints(l) => l.iter().map(|n| i64::from(*n)).collect(),
        Object::List(l) => l.iter().map(Object::int).collect(),
        _ => Vec::new(),
    }
}

/// Moves of the tutors by their bit: Frenzy Plant, Blast Burn, Hydro Cannon and
/// Draco Meteor. The scripts of the tutors name the same ones.
const TUTORED: [i64; 4] = [338, 307, 308, 434];

pub fn pokemon(game: &Game, texts: &Texts, machines: &BTreeMap<i64, (i64, i64)>, out: &mut Dataset) {
    let (personal, learned, bred, evolved, info) = (game.table("PersonalTable"), game.table("WazaOboeTable"), game.table("TamagoWazaTable"), game.table("EvolveTable"), game.table("PokemonInfo"));
    let (values, learned, evolved) = (by_id(&personal, "Personal", "id"), by_id(&learned, "WazaOboe", "id"), by_id(&evolved, "Evolve", "id"));
    let bred: HashMap<(i64, i64), Vec<i64>> = bred.get("Data").list().iter().map(|e| ((e.get("no").int(), e.get("formNo").int()), numbers(e.get("wazaNo")))).collect();
    let sinnoh: HashMap<i64, i64> = info.get("Catalog").list().iter().map(|c| (c.get("MonsNo").int(), c.get("SinnohNo").int())).filter(|c| c.1 > 0).collect();
    // Numbers of species and items are used as they are.
    let mut index = Index::default();
    index.stones = (1..3000).map(|i| (i, i)).collect();
    let one = |row: i64, species: i64, form: i64| -> Option<Value> {
        let p = values.get(&row)?;
        let int = |k: &str| p.get(k).int();
        let mut kinds = vec![type_id(int("type1") as u8), type_id(int("type2") as u8)];
        kinds.dedup();
        let mut abilities = vec![ability_id(int("tokusei1") as u16), ability_id(int("tokusei2") as u16)];
        abilities.dedup();
        let level_moves: Vec<Value> = learned.get(&row).map(|l| numbers(l.get("ar"))).unwrap_or_default().as_chunks::<2>().0.iter().map(|[level, m]| match level {
            0 => json!({"level": null, "when": "evolution", "move": move_id(*m)}),
            l => json!({"level": l, "move": move_id(*m)}),
        }).collect();
        let bits: Vec<i64> = (1..=4).map(|k| int(&format!("machine{k}"))).collect();
        let taught: Vec<Value> = machines.iter().filter(|(n, _)| (1..=MACHINES).contains(*n)).filter(|(n, _)| bits[(**n - 1) as usize / 32] >> ((**n - 1) % 32) & 1 != 0)
            .map(|(_, (i, m))| json!({"item": item_id(*i), "move": move_id(*m)})).collect();
        let evolutions: Vec<Value> = evolved.get(&row).map(|e| numbers(e.get("ar"))).unwrap_or_default().as_chunks::<5>().0.iter().filter(|e| e[0] != 0).map(|[method, about, to, form, level]| {
            let mut v = tables::evolution(*method, *about, &index);
            if v.get("with").is_some() {
                v["with"] = json!(id_of("pokemon", *about));
            }
            if *level > 0 {
                v["level"] = json!(level);
            }
            v["to"] = json!(id_of("pokemon", *to));
            if *form > 0 {
                v["to_form"] = json!(form);
            }
            v
        }).collect();
        let held: Vec<Value> = [("item1", 50), ("item2", 5), ("item3", 1)].iter().filter(|(k, _)| int(k) > 0).map(|(k, chance)| json!({"item": item_id(int(k)), "chance": chance})).collect();
        let female = match int("sex") {
            255 => Value::Null,
            254 => json!(100),
            // Shares are compared with 252.
            0 => json!(0),
            n => json!(((n as f64 + 1.0) * 1000.0 / 256.0).round() / 10.0),
        };
        let mut groups: Vec<&str> = ["egg_group1", "egg_group2"].iter().filter_map(|g| tables::EGG_GROUPS.get(p.get(g).size()).copied()).filter(|g| !g.is_empty()).collect();
        groups.dedup();
        let effort = int("exp_value");
        let written: Map<String, Value> = EDITIONS.iter().zip(["diamond", "pearl"]).filter_map(|(e, file)| {
            let t = texts.line(&format!("dp_pokedex_{file}"), species)?;
            Some(((*e).to_owned(), json!(t)))
        }).collect();
        // Males or both, females, and those without a gender
        let icon = (0..3).map(|g| format!("assets/textures_mass/pokemon/pm{species:04}_{form:02}_{g:02}_00.png")).find(|i| game.has_asset(i));
        let mut v = json!({
            "stats": stats(six(p, "basic_", BASIC), true), "types": kinds, "abilities": abilities, "hidden_ability": ability_id(int("tokusei3") as u16),
            "catch_rate": int("get_rate"), "effort": stats(tables::EFFORT.map(|s| effort >> s & 3), false), "female_percent": female, "hatch_cycles": int("egg_birth"),
            "friendship": int("initial_friendship"), "growth": tables::GROWTH.get(p.get("grow").size()), "egg_groups": groups, "base_experience": int("give_exp"),
            "level_moves": level_moves, "machine_moves": taught, "tutor_moves": TUTORED.iter().enumerate().filter(|(b, _)| int("hiden_machine") >> b & 1 != 0).map(|(_, m)| move_id(*m)).collect::<Vec<_>>(), "held_items": held, "evolutions": evolutions, "color": tables::COLORS.get(p.get("color").size()),
            "egg_moves": bred.get(&(species, form)).into_iter().flatten().map(|m| move_id(*m)).collect::<Vec<_>>(),
            "dex": {"category": texts.line("ss_zkn_type", species), "height_m": int("height") as f64 / 100.0, "weight_kg": int("weight") as f64 / 10.0, "texts_by_edition": written},
        });
        if let Some(i) = icon {
            v["icon"] = json!(i);
        }
        if let Some(c) = game.cry(species, form) {
            v["cry"] = json!(c);
        }
        if form > 0 {
            v["form_name"] = json!(form_name(texts, species, form));
        }
        Some(v)
    };
    for p in personal.get("Personal").list() {
        let species = p.get("id").int();
        if species == 0 || p.get("monsno").int() != species {
            continue;
        }
        let Some(name) = texts.line("ss_monsname", species) else { continue };
        let Some(mut base) = one(species, species, 0) else { continue };
        let (first, count) = (p.get("form_index").int(), p.get("form_max").int().max(1));
        let mut others = Vec::new();
        for form in 1..count {
            // Without values of their own they have those of the usual form.
            let row = if first > 0 { first + form - 1 } else { species };
            let Some(mut v) = one(row, species, form) else { continue };
            if let (Some(own), Some(usual)) = (v.as_object_mut(), base.as_object()) {
                own.retain(|k, v| usual.get(k) != Some(v) && !(k == "egg_moves" && v.as_array().is_some_and(Vec::is_empty)));
            }
            v["form"] = json!(form);
            others.push(v);
        }
        (base["number"], base["form_count"], base["german"], base["in_game"]) = (json!(species), json!(count), json!(name), json!(p.get("valid_flag").int() != 0));
        base["dex_numbers"] = sinnoh.get(&species).map_or(json!({}), |n| json!({"sinnoh": n}));
        if !others.is_empty() {
            base["forms"] = others.into();
        }
        out.add("pokemon", id_of("pokemon", species), name, base);
    }
}

pub fn form_name(texts: &Texts, species: i64, form: i64) -> Option<String> {
    const UNOWN: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ!?";
    match species {
        201 => UNOWN.chars().nth(form as usize).map(String::from),
        493 => texts.line("ss_typename", form).map(str::to_owned),
        _ => texts.name(&format!("ZKN_FORM_{species:03}_{form:03}")).map(str::to_owned),
    }
}

/// A Pokémon of a trainer. The names of its values begin with its place.
pub fn member(p: &Object, start: &str) -> Option<Value> {
    let int = |k: &str| p.get(&format!("{start}{k}")).int();
    let species = int("MonsNo");
    if species == 0 {
        return None;
    }
    let mut v = json!({
        "pokemon": id_of("pokemon", species), "level": int("Level"), "item": item_id(int("Item")), "nature": id_of("nature", int("Seikaku")), "ability": ability_id(int("Tokusei") as u16),
        "moves": (1..=4).map(|k| int(&format!("Waza{k}"))).filter(|m| *m > 0).map(move_id).collect::<Vec<_>>(), "iv": stats(six(p, &format!("{start}Talent"), SIX), true),
    });
    let effort = six(p, &format!("{start}Effort"), SIX);
    if effort.iter().any(|e| *e > 0) {
        v["ev"] = stats(effort, false);
    }
    if let Some(g) = ["male", "female"].get(int("Sex") as usize) {
        v["gender"] = json!(g);
    }
    if int("FormNo") > 0 {
        v["form"] = json!(int("FormNo"));
    }
    if int("IsRare") != 0 {
        v["shiny"] = json!(true);
    }
    Some(v)
}

/// When a line is said, by the end of its label and its place in the list
fn when(label: &str, usual: &'static str) -> &'static str {
    // Of two trainers each one has lines.
    let (plain, first, second) = match (label.strip_suffix("_1"), label.strip_suffix("_2")) {
        (Some(l), _) if label.contains("_TRMSG_") => (l, true, false),
        (_, Some(l)) if label.contains("_TRMSG_") => (l, false, true),
        _ => (label, false, false),
    };
    let end = plain.rsplit_once("_TRMSG_").map_or("", |e| e.1);
    match (end, first, second) {
        ("FIGHT_START", true, _) => "first_before",
        ("FIGHT_START", _, true) => "second_before",
        ("FIGHT_AFTER", true, _) => "first_after",
        ("FIGHT_AFTER", _, true) => "second_after",
        ("FIGHT_LOSE", true, _) => "first_beaten",
        ("FIGHT_LOSE", _, true) => "second_beaten",
        ("FIGHT_FIRST_DAMAGE", ..) => "first_damage",
        ("FIGHT_POKE_LAST", ..) => "last_pokemon",
        ("FIGHT_POKE_LAST_HP_HALF", ..) => "last_pokemon_weakened",
        ("FIGHT_POKE_HP_HALF", ..) => "pokemon_weakened",
        ("FIGHT_LOSE", ..) => "beaten",
        _ => usual,
    }
}

/// Lines before, during and after a battle
fn lines(t: &Object, id: &str, texts: &mut Texts) -> Vec<Value> {
    let mut all = vec![("before", "MsgFieldBefore")];
    all.extend([("after", "MsgFieldAfter"), ("needs_two_pokemon", "MsgFieldPokeOne"), ("rematch_before", "MsgFieldRevenge")]);
    let mut out: Vec<(&str, &str)> = all.iter().map(|(w, k)| (*w, t.get(k).text())).collect();
    // Lines and what sounds with them take turns.
    let battle = t.get("MsgBattle").list();
    // In the tower there are only two: after losing and after winning.
    let times: &[&str] = if battle.len() > 4 { &["first_damage", "last_pokemon", "last_pokemon_weakened", "beaten"] } else { &["beaten", "won"] };
    let said = battle.iter().step_by(2).zip(times.iter().copied());
    out.extend(said.map(|(l, w)| (w, l.text())));
    out.iter().filter(|(_, l)| !l.is_empty()).filter_map(|(usual, l)| {
        let place = texts.place(l)?;
        let text = texts.used(place, id, "trainer");
        let w = if *usual == "needs_two_pokemon" || *usual == "rematch_before" { usual } else { when(l, usual) };
        (!text.is_null()).then(|| json!({"when": w, "text": text}))
    }).collect()
}

/// Class and picture of the trainers by the number of their type
struct Kinds<'a>(Vec<&'a Object>);

impl Kinds<'_> {
    fn describe(&self, game: &Game, number: i64, texts: &Texts, v: &mut Value) {
        let Some(k) = self.0.iter().find(|k| k.get("TrainerID").int() == number) else { return };
        v["class"] = json!(texts.name(k.get("LabelTrType").text()).unwrap_or_default());
        v["class_number"] = json!(number);
        let picture = format!("assets/effect/texture/trainer/{}.png", k.get("ModelID").text());
        if game.has_asset(&picture) {
            v["picture"] = json!(picture);
        }
    }
}

/// Trainers with their teams. Returns their ids by their number.
pub fn trainers(game: &Game, texts: &mut Texts, out: &mut Dataset) -> HashMap<i64, String> {
    let table = game.table("TrainerTable");
    let names = game.names("TrainerID");
    let kinds = Kinds(table.get("TrainerType").list().iter().collect());
    let teams = by_id(&table, "TrainerPoke", "ID");
    let mut by = HashMap::new();
    for (i, t) in table.get("TrainerData").list().iter().enumerate().skip(1) {
        let i = i as i64;
        let inner = names.get(&i).map_or(i.to_string(), |n| n.trim_start_matches("TR_").to_owned());
        let id = format!("trainer/{inner}");
        by.insert(i, id.clone());
        let party: Vec<Value> = teams.get(&i).map(|p| (1..=6).filter_map(|k| member(p, &format!("P{k}"))).collect()).unwrap_or_default();
        let items: Vec<Value> = (1..=4).map(|k| t.get(&format!("UseItem{k}")).int()).filter(|i| *i > 0).map(item_id).collect();
        let mut v = json!({
            "number": i, "inner_name": inner, "class": "", "battle": if t.get("FightType").int() == 1 { "double" } else { "single" }, "items": items,
            "behavior": t.get("AIBit").int(), "money_rate": t.get("Gold").int(), "lines": lines(t, &id, texts), "party": party,
        });
        kinds.describe(game, t.get("TypeID").int(), texts, &mut v);
        if t.get("GiftItem").int() > 0 {
            v["prize"] = item_id(t.get("GiftItem").int());
        }
        let name = texts.name(t.get("NameLabel").text()).unwrap_or(&inner).to_owned();
        out.add("trainers", id, name, v);
    }
    by
}

/// Trainers of the Battle Tower with the teams they may have
pub fn tower(game: &Game, texts: &mut Texts, out: &mut Dataset) {
    let (table, types) = (game.table("TowerTrainerTable"), game.table("TrainerTable"));
    let kinds = Kinds(types.get("TrainerType").list().iter().collect());
    let members = by_id(&table, "TrainerPoke", "ID");
    let mut teams: BTreeMap<i64, Vec<Value>> = BTreeMap::new();
    for (battle, name, list) in [("single", "TowerSingleStockTable", "TowerSingleStock"), ("double", "TowerDoubleStockTable", "TowerDoubleStock")] {
        for s in game.table(name).get(list).list() {
            let party: Vec<Value> = numbers(s.get("PokeID")).iter().filter_map(|p| member(members.get(p)?, "")).collect();
            let of = match s.get("TrainerID") {
                Object::Int(n) => vec![*n],
                l => numbers(l),
            };
            // Two trainers may stand together.
            let of: Vec<i64> = of.into_iter().filter(|n| *n >= 0 && *n < i64::from(u32::MAX)).collect();
            for (k, n) in of.iter().enumerate() {
                let mut v = json!({"number": s.get("ID").int(), "battle": battle, "party": party});
                if let Some(other) = of.get(1 - k.min(1)).filter(|_| of.len() > 1) {
                    v["partner"] = json!(format!("trainer/tower.{other}"));
                }
                teams.entry(*n).or_default().push(v);
            }
        }
    }
    for (i, t) in table.get("TrainerData").list().iter().enumerate() {
        let id = format!("trainer/tower.{i}");
        let teams = teams.remove(&(i as i64)).unwrap_or_default();
        let mut v = json!({"number": i, "class": "", "facility": "tower", "items": [], "lines": lines(t, &id, texts), "party": [], "teams": teams});
        kinds.describe(game, t.get("TrainerType").int(), texts, &mut v);
        let name = texts.name(t.get("NameLabel").text()).filter(|n| readable(n)).map_or(format!("Kampfturm {i}"), str::to_owned);
        out.add("trainers", id, name, v);
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::serialized::tests::thing;
    use super::*;
    use Object::Int;

    #[test]
    fn lines_tell_when_they_are_said() {
        assert_eq!(when("9-X_01_TRMSG_FIGHT_POKE_LAST", ""), "last_pokemon");
        assert_eq!((when("9-X_01_TRMSG_FIGHT_START_2", "before"), when("84-msg_leader_07_01", "before")), ("second_before", "before"));
    }

    #[test]
    fn members_have_values_with_their_place() {
        let p = thing(vec![("P2MonsNo", Int(25)), ("P2Level", Int(9)), ("P2TalentAgi", Int(31)), ("P2Sex", Int(3)), ("P2Waza1", Int(33)), ("P2EffortHp", Int(4))]);
        let v = member(&p, "P2").unwrap();
        assert!(member(&p, "P1").is_none() && v["gender"].is_null());
        assert_eq!((&v["pokemon"], &v["iv"]["speed"], &v["ev"], &v["moves"]), (&json!("pokemon/25"), &json!(31), &json!({"hp": 4}), &json!(["move/33"])));
    }
}
