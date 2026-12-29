//! Values of Pokémon, moves, abilities, natures and types, which Scarlet,
//! Violet and Legends: Z-A store without a schema.

use super::texts::Texts;
use crate::bytes::Bytes;
use crate::cast::readable;
use crate::gamedata::Dataset;
use crate::switch::flat::{self, Table};
use crate::switch::program::Chart;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

/// Columns of the table of Pokémon that moved between the games
#[derive(Clone, Copy)]
pub struct Layout {
    /// Columns with numbers in regional Pokédexes
    pub dex: &'static [(usize, &'static str)],
    /// First of the types; abilities, growth and so on follow.
    types: usize,
    /// Moves have a column more in front of the target.
    target: usize,
}

pub const SCARLET: Layout = Layout { dex: &[(2, "paldea"), (3, "kitakami"), (4, "blueberry")], types: 5, target: 17 };
pub const LUMIOSE: Layout = Layout { dex: &[(2, "lumiose")], types: 3, target: 18 };

/// Names and numbers that several tables need
#[derive(Default)]
pub struct Index {
    /// Number in the National Pokédex by the number the game uses
    national: HashMap<usize, usize>,
    /// Species and form -> row in the table of Pokémon
    rows: HashMap<(usize, usize), usize>,
    learned: Vec<Vec<(u16, i8)>>,
    /// Two abilities and the hidden one
    abilities: Vec<[u16; 3]>,
    types: Vec<[u8; 2]>,
    /// Item by the number that evolutions use
    pub stones: HashMap<i64, i64>,
    /// Item that teaches a move
    pub machines: HashMap<u16, i64>,
}

pub fn move_id(m: i64) -> Value {
    if m <= 0 { Value::Null } else { json!(format!("move/{m}")) }
}

pub fn item_id(i: i64) -> Value {
    if i <= 0 { Value::Null } else { json!(format!("item/{i}")) }
}

pub fn ability_id(a: u16) -> Value {
    if a == 0 { Value::Null } else { json!(format!("ability/{a}")) }
}

pub fn type_id(t: u8) -> Value {
    json!(format!("type/{t}"))
}

fn short(t: &Table, i: usize, k: usize) -> u16 {
    t.field(i).and_then(|p| t.buf.u16_at(p + 2 * k).ok()).unwrap_or(0)
}

fn bytes<const N: usize>(t: &Table, i: usize) -> [u8; N] {
    std::array::from_fn(|k| t.field(i).and_then(|p| t.buf.u8_at(p + k).ok()).unwrap_or(0))
}

fn shorts(t: &Table, i: usize) -> Vec<u16> {
    let v = t.vec(i);
    (0..v.len).map(|k| v.u16(k)).collect()
}

/// Bits of the values a beaten Pokémon gives, in the order of `stats`. Speed
/// comes before the special ones in the games.
pub(crate) const EFFORT: [u32; 6] = [0, 2, 4, 8, 10, 6];
pub(crate) const GROWTH: [&str; 6] = ["medium_fast", "erratic", "fluctuating", "medium_slow", "fast", "slow"];
pub(crate) const EGG_GROUPS: [&str; 16] = [
    "", "monster", "water_1", "bug", "flying", "ground", "fairy", "plant", "humanshape", "water_3", "mineral", "indeterminate", "water_2",
    "ditto", "dragon", "none",
];
pub(crate) const COLORS: [&str; 10] = ["red", "blue", "yellow", "green", "black", "brown", "purple", "gray", "white", "pink"];
/// In the order of the values: the special ones come before speed here
pub(super) const STATS: [&str; 6] = ["hp", "attack", "defense", "special_attack", "special_defense", "speed"];

pub fn stats(v: impl IntoIterator<Item = i64>, all: bool) -> Value {
    STATS.iter().zip(v).filter(|(_, v)| all || *v != 0).map(|(n, v)| ((*n).to_owned(), json!(v))).collect::<Map<_, _>>().into()
}

impl Index {
    pub fn read(personal: &[u8], layout: Layout) -> Self {
        let mut out = Self::default();
        for (row, t) in flat::root(personal).into_iter().flat_map(|r| r.vec(0).tables()).enumerate() {
            let (species, form, number) = (short(&t, 0, 0) as usize, short(&t, 0, 1) as usize, short(&t, 0, 2) as usize);
            if number > 0 {
                out.national.insert(species, number);
            }
            out.rows.entry((species, form)).or_insert(row);
            let a = layout.types;
            out.types.push([t.u8(a, 0), t.u8(a + 1, 0)]);
            out.abilities.push([short(&t, a + 2, 0), short(&t, a + 3, 0), short(&t, a + 4, 0)]);
            out.learned.push(learned(&t, a + 22));
        }
        out
    }

    pub fn number(&self, species: usize) -> usize {
        self.national.get(&species).copied().unwrap_or(species)
    }

    /// Id of a species by the number the game uses
    pub fn pokemon(&self, species: i64) -> Value {
        match usize::try_from(species) {
            Ok(s) if self.rows.contains_key(&(s, 0)) && s > 0 => json!(format!("pokemon/{}", self.number(s))),
            _ => Value::Null,
        }
    }

    fn row(&self, species: usize, form: usize) -> Option<usize> {
        self.rows.get(&(species, form)).or_else(|| self.rows.get(&(species, 0))).copied()
    }

    /// The four attacks a Pokémon has at a level if nothing else is said
    pub fn moves_at(&self, species: usize, form: usize, level: i64) -> Vec<Value> {
        let mut out: Vec<u16> = Vec::new();
        for &(m, l) in self.row(species, form).and_then(|r| self.learned.get(r)).into_iter().flatten() {
            if (1..=level).contains(&(l as i64)) && !out.contains(&m) {
                if out.len() == 4 {
                    out.remove(0);
                }
                out.push(m);
            }
        }
        out.into_iter().map(|m| move_id(m.into())).collect()
    }

    /// Ability by its place: first, second or hidden
    pub fn ability(&self, species: usize, form: usize, place: usize) -> Value {
        let own = self.row(species, form).and_then(|r| self.abilities.get(r));
        own.and_then(|a| a.get(place)).map_or(Value::Null, |a| ability_id(*a))
    }

    /// Whether the two usual abilities are the same one
    pub fn single_ability(&self, species: usize, form: usize) -> bool {
        self.row(species, form).and_then(|r| self.abilities.get(r)).is_some_and(|a| a[0] == a[1] || a[1] == 0)
    }

    pub fn types(&self, species: usize, form: usize) -> [u8; 2] {
        self.row(species, form).and_then(|r| self.types.get(r)).copied().unwrap_or_default()
    }
}

/// Move and level. Level -3 stands for the evolution.
fn learned(t: &Table, column: usize) -> Vec<(u16, i8)> {
    let v = t.vec(column);
    (0..v.len).map(|i| (v.u16(2 * i), v.u8(4 * i + 2) as i8)).collect()
}

/// Everything that a later part needs to show pictures and sounds
pub type Pictures<'a> = &'a dyn Fn(usize, usize) -> Option<String>;

/// Reads the Pokémon with all their forms.
pub fn pokemon(personal: &[u8], layout: Layout, index: &Index, texts: &Texts, edition: Option<usize>, icon: Pictures, out: &mut Dataset) {
    let mut forms: HashMap<usize, Vec<(usize, Table)>> = HashMap::new();
    let mut order = Vec::new();
    let Ok(root) = flat::root(personal) else { return };
    for t in root.vec(0).tables() {
        let (species, form) = (short(&t, 0, 0) as usize, short(&t, 0, 1) as usize);
        let list = forms.entry(species).or_default();
        if list.is_empty() {
            order.push(species);
        }
        list.push((form, t));
    }
    let names = texts.lines("common/monsname");
    order.sort_by_key(|s| index.number(*s));
    for species in order.into_iter().filter(|s| *s > 0) {
        let Some(list) = forms.get_mut(&species) else { continue };
        list.sort_by_key(|f| f.0);
        let Some(name) = names.get(species).filter(|n| readable(n)) else { continue };
        let number = index.number(species);
        let values = |(form, t): &(usize, Table)| one(t, species, number, *form, layout, index, texts, edition, icon);
        let mut base = values(&list[0]);
        let mut others = Vec::new();
        for f in &list[1..] {
            let mut v = values(f);
            // Only what differs from the usual form
            if let (Some(own), Some(usual)) = (v.as_object_mut(), base.as_object()) {
                own.retain(|k, v| usual.get(k) != Some(v));
                for k in usual.keys().filter(|k| ["hidden_ability", "forms"].contains(&k.as_str())) {
                    own.entry(k.clone()).or_insert(usual[k].clone());
                }
                own.retain(|k, v| usual.get(k) != Some(v));
            }
            v["form"] = json!(f.0);
            v["in_game"] = json!(f.1.u8(1, 0) != 0);
            others.push(v);
        }
        base["form_count"] = json!(list.len());
        base["in_game"] = json!(list.iter().any(|f| f.1.u8(1, 0) != 0));
        if !others.is_empty() {
            base["forms"] = others.into();
        }
        base["number"] = json!(number);
        if number != species {
            base["internal_number"] = json!(species);
        }
        base["german"] = json!(name);
        out.add("pokemon", format!("pokemon/{number}"), *name, base);
    }
}

/// "0,4 m" or "6,0 kg" as a number
fn measure(text: &str) -> Option<f64> {
    let digits: String = text.chars().take_while(|c| c.is_ascii_digit() || matches!(c, ',' | '.')).collect();
    digits.replace(',', ".").parse().ok()
}

#[allow(clippy::too_many_arguments)]
fn one(t: &Table, species: usize, number: usize, form: usize, layout: Layout, index: &Index, texts: &Texts, edition: Option<usize>, icon: Pictures) -> Value {
    let a = layout.types;
    let types = [t.u8(a, 0), t.u8(a + 1, 0)];
    let abilities = [short(t, a + 2, 0), short(t, a + 3, 0)];
    let unique = |list: &[Value]| {
        let mut l: Vec<Value> = list.iter().filter(|v| !v.is_null()).cloned().collect();
        l.dedup();
        l
    };
    let [ratio_kind, ratio] = bytes::<2>(t, a + 7);
    let female = match ratio_kind {
        0 => json!(ratio),
        1 => json!(0),
        2 => json!(100),
        _ => Value::Null,
    };
    let mut groups: Vec<&str> = [a + 8, a + 9].iter().filter_map(|i| EGG_GROUPS.get(t.u8(*i, 0) as usize)).filter(|g| !g.is_empty()).copied().collect();
    groups.dedup();
    let dex: Map<String, Value> = layout.dex.iter().filter(|(i, _)| short(t, *i, 0) > 0).map(|(i, n)| ((*n).to_owned(), json!(short(t, *i, 0)))).collect();
    // Texts have numbers with three digits at least.
    let text = |kind: &str| texts.name(&format!("{kind}_{number:03}_{form:03}"));
    // Only Scarlet and Violet are two editions, others have two texts for all.
    let editions = if edition.is_some() { [("A", "scarlet"), ("B", "violet")] } else { [("A", "a"), ("B", "b")] };
    let entries: Map<String, Value> = editions.iter()
        .filter_map(|(k, e)| Some(((*e).to_owned(), json!(texts.place(&format!("ZKN_COMMENT_{k}_{number:03}_{form:03}")).map(|p| texts.get(p)).filter(|t| !t.trim().is_empty())?))))
        .collect();
    let (height, weight) = (text("ZKN_HEIGHT"), text("ZKN_WEIGHT"));
    let kind = texts.name(&format!("ZKN_TYPE_{number:03}_{form:03}")).or_else(|| texts.name(&format!("ZKN_TYPE_{number:03}")));
    let own = edition.and_then(|e| entries.values().nth(e)).or(entries.values().next()).cloned();
    let mut v = json!({
        "types": unique(&types.map(type_id)),
        "abilities": unique(&abilities.map(ability_id)),
        "hidden_ability": ability_id(short(t, a + 4, 0)),
        "growth": GROWTH.get(t.u8(a + 5, 0) as usize),
        "catch_rate": t.u8(a + 6, 0),
        "female_percent": female,
        "egg_groups": groups,
        "hatch_cycles": t.u8(a + 11, 0),
        "friendship": t.u8(a + 12, 0),
        "color": COLORS.get(bytes::<8>(t, 0)[6] as usize),
        "effort": stats(bytes::<6>(t, a + 16).map(i64::from), false),
        "stats": stats(bytes::<6>(t, a + 17).map(i64::from), true),
        "evolutions": evolutions(t, a + 18, index),
        "level_moves": level_moves(t, a + 22),
        "machine_moves": shorts(t, a + 19).iter().map(|m| json!({"item": index.machines.get(m).map_or(Value::Null, |i| item_id(*i)), "move": move_id((*m).into())})).collect::<Vec<_>>(),
        "egg_moves": shorts(t, a + 20).iter().map(|m| move_id((*m).into())).collect::<Vec<_>>(),
        "reminder_moves": shorts(t, a + 21).iter().map(|m| move_id((*m).into())).collect::<Vec<_>>(),
        "dex": {
            "category": kind, "height": height, "height_m": height.and_then(measure), "weight": weight, "weight_kg": weight.and_then(measure), "text": own,
        },
        "dex_numbers": dex,
        "icon": icon(species, form),
    });
    if entries.len() > 1 {
        v["dex"]["texts_by_edition"] = entries.into();
    }
    let egg = (short(t, a + 10, 0), short(t, a + 10, 1));
    v["hatches_as"] = json!({"pokemon": index.pokemon(egg.0.into()), "form": egg.1});
    if let Some(n) = texts.name(&format!("ZKN_FORM_{number:03}_{form:03}")) {
        v["form_name"] = json!(n);
    }
    v
}

fn level_moves(t: &Table, column: usize) -> Vec<Value> {
    let v = t.vec(column);
    (0..v.len)
        .map(|i| {
            let (id, level, second) = (move_id(v.u16(2 * i).into()), v.u8(4 * i + 2) as i8, v.u8(4 * i + 3) as i8);
            let mut m = match level {
                -3 => json!({"level": null, "when": "evolution", "move": id}),
                // Known by other means
                l if l < 1 => json!({"level": null, "when": "start", "move": id}),
                l => json!({"level": l, "move": id}),
            };
            // Legends: Z-A has a second level, from which on a move is stronger.
            if second > 0 && level > 0 {
                m["plus_level"] = json!(second);
            }
            m
        })
        .collect()
}

/// Entries of 16 bytes: level, method, parameter, three more, species, form
fn evolutions(t: &Table, column: usize, index: &Index) -> Vec<Value> {
    let v = t.vec(column);
    (0..v.len)
        .map(|i| {
            let at = |k: usize| v.u16(8 * i + k) as i64;
            let mut e = evolution(at(1), at(2), index);
            if at(0) > 0 {
                e["level"] = json!(at(0));
            }
            e["to"] = index.pokemon(at(6));
            if at(7) > 0 {
                e["to_form"] = json!(at(7));
            }
            e
        })
        .collect()
}

/// Method and condition by the numbers of the games
pub fn evolution(method: i64, parameter: i64, index: &Index) -> Value {
    let stone = || index.stones.get(&parameter).map_or(Value::Null, |i| item_id(*i));
    let level = |mut v: Value| {
        v["method"] = json!("level");
        v
    };
    match method {
        1 => json!({"method": "friendship"}),
        2 => json!({"method": "friendship", "time": "day"}),
        3 => json!({"method": "friendship", "time": "night"}),
        4 => level(json!({})),
        5 => json!({"method": "trade"}),
        6 => json!({"method": "trade", "item": item_id(parameter)}),
        7 => json!({"method": "trade", "condition": "for_each_other"}),
        8 => json!({"method": "item", "item": stone()}),
        9 => level(json!({"condition": "attack_above_defense"})),
        10 => level(json!({"condition": "attack_equals_defense"})),
        11 => level(json!({"condition": "attack_below_defense"})),
        12 => level(json!({"condition": "personality_low"})),
        13 => level(json!({"condition": "personality_high"})),
        14 => level(json!({"condition": "ninjask"})),
        15 => level(json!({"condition": "free_place_in_party"})),
        16 => json!({"method": "beauty", "beauty": parameter}),
        17 | 18 => json!({"method": "item", "item": stone(), "gender": if method == 17 { "male" } else { "female" }}),
        19 | 20 => level(json!({"held_item": stone(), "time": if method == 19 { "day" } else { "night" }})),
        21 => level(json!({"knows_move": move_id(parameter)})),
        22 => level(json!({"with": index.pokemon(parameter)})),
        23 | 24 => level(json!({"gender": if method == 23 { "male" } else { "female" }})),
        25 => level(json!({"condition": "electric_field"})),
        26 => level(json!({"condition": "moss_rock"})),
        27 => level(json!({"condition": "ice_rock"})),
        28 => level(json!({"condition": "console_upside_down"})),
        29 => json!({"method": "friendship", "knows_move_of_type": type_id(parameter as u8)}),
        30 => level(json!({"with_type": type_id(parameter as u8)})),
        31 => level(json!({"weather": "rain"})),
        32 => level(json!({"time": "day"})),
        33 => level(json!({"time": "night"})),
        34 => level(json!({"gender": "female"})),
        // What the number of the edition stands for is not known here.
        36 => level(json!({"edition": parameter})),
        40 => level(json!({"time": "dusk"})),
        43 => json!({"method": "critical_hits_in_a_battle", "count": parameter}),
        44 => json!({"method": "lost_hp", "hp": parameter}),
        45 => json!({"method": "spin_with_item"}),
        46 | 47 => level(json!({"condition": if method == 46 { "lively_nature" } else { "calm_nature" }})),
        50 => json!({"method": "steps_together", "count": parameter}),
        51 => level(json!({"condition": "union_circle"})),
        54 => json!({"method": "collected_coins", "count": parameter}),
        55 => json!({"method": "defeated_leaders", "count": parameter}),
        56 => json!({"method": "used_move", "count": parameter}),
        n => json!({"method": "unknown", "number": n, "parameter": parameter}),
    }
}

/// Values that a move changes, by their number
pub(crate) const CHANGED: [&str; 10] = ["", "attack", "defense", "special_attack", "special_defense", "speed", "accuracy", "evasion", "critical_stage", "all"];

pub(crate) const TARGETS: [&str; 14] = [
    "selected", "user_or_ally", "ally", "selected_foe", "foes_and_ally", "both_foes", "user_team", "user", "all", "random",
    "field", "foes_field", "user_field", "depends",
];

/// What a move does or allows, one column each from behind the changes of stats on
const FLAGS: [(usize, &str); 20] = [
    (0, "contact"), (1, "charge"), (2, "recharge"), (3, "protect"), (4, "magic_coat"), (5, "snatch"), (6, "mirror_move"), (7, "punch"), (8, "sound"),
    (9, "dance"), (10, "gravity"), (11, "defrost"), (12, "distance"), (13, "heal"), (14, "ignores_substitute"), (28, "powder"), (29, "bite"),
    (30, "bullet"), (34, "cut"), (35, "wind"),
];

pub(crate) const CONDITIONS: [(u16, &str); 7] =
    [(1, "paralysis"), (2, "sleep"), (3, "freeze"), (4, "burn"), (5, "poison"), (6, "confusion"), (7, "infatuation")];

/// Three changes with the value, the stages and the chance each
fn stat_changes(d: [u8; 9]) -> Vec<Value> {
    d.as_chunks::<3>().0.iter().filter(|c| c[0] != 0).map(|[stat, stages, chance]| {
        json!({"stat": CHANGED.get(*stat as usize), "stages": *stages as i8, "chance": if *chance == 0 { 100 } else { *chance }})
    }).collect()
}

/// Reads the moves. `more` adds what only one of the games has.
pub fn moves(data: &[u8], layout: Layout, texts: &Texts, more: impl Fn(i64, &mut Value), out: &mut Dataset) {
    let names = texts.lines("common/wazaname");
    let described = texts.lines("common/wazainfo");
    let (extra, target) = (layout.target - 17, layout.target);
    let at = |t: &Table, i: usize| t.u8(i, 0);
    for t in flat::root(data).into_iter().flat_map(|r| r.vec(0).tables()) {
        let i = short(&t, 0, 0) as usize;
        let Some(name) = names.get(i).filter(|n| i > 0 && readable(n)) else { continue };
        let changes = stat_changes(bytes(&t, target + 1));
        let first = target + 3;
        let flags: Vec<&str> = FLAGS.iter().filter(|(k, _)| at(&t, first + k) != 0).map(|f| f.1).collect();
        let accuracy = at(&t, 6);
        let category = ["status", "physical", "special"].get(at(&t, 4) as usize);
        let mut v = json!({
            "number": i, "type": type_id(at(&t, 2)), "category": category, "power": at(&t, 5),
            "accuracy": if (1..=100).contains(&accuracy) { json!(accuracy) } else { Value::Null }, "pp": at(&t, 7), "priority": at(&t, 8) as i8,
            "target": TARGETS.get(at(&t, target) as usize), "effect": short(&t, 14, 0), "stat_changes": changes, "flags": flags, "in_game": at(&t, 1) != 0,
            "description": described.get(i),
        });
        let (most, least) = (at(&t, 9), at(&t, 10));
        if most > 0 {
            v["hits"] = json!([least, most]);
        }
        let [low, high, chance, ..] = bytes::<7>(&t, 11);
        let condition = u16::from_le_bytes([low, high]);
        if condition != 0 {
            v["condition"] = CONDITIONS.iter().find(|c| c.0 == condition).map_or(json!(condition), |c| json!(c.1));
            v["effect_chance"] = json!(chance);
        }
        // Damage to the user moved to a column of its own in Legends: Z-A.
        let drain = [15, 17].into_iter().take(1 + extra).map(|c| at(&t, c) as i8).find(|v| *v != 0).unwrap_or(0);
        for (n, name) in [(at(&t, 12) as i8, "critical_stage"), (at(&t, 13) as i8, "flinch_chance"), (drain, "drain_percent"), (at(&t, 16) as i8, "heal_percent")] {
            if n != 0 {
                v[name] = json!(n);
            }
        }
        more(i as i64, &mut v);
        out.add("moves", format!("move/{i}"), *name, v);
    }
}

pub fn abilities(texts: &Texts, out: &mut Dataset) {
    let described = texts.lines("common/tokuseiinfo");
    for (i, name) in texts.lines("common/tokusei").iter().enumerate().filter(|(i, n)| *i > 0 && readable(n)) {
        out.add("abilities", format!("ability/{i}"), *name, json!({"number": i, "description": described.get(i)}));
    }
}

/// All 25 natures: what they raise follows from the first digit of their
/// number to the base of five, what they lower from the second one.
pub fn natures(texts: &Texts, out: &mut Dataset) {
    const ORDER: [&str; 5] = ["attack", "defense", "speed", "special_attack", "special_defense"];
    for (i, name) in texts.lines("common/seikaku").iter().take(25).enumerate().filter(|(_, n)| readable(n)) {
        let (up, down) = (i / 5, i % 5);
        let change = |k: usize| (up != down).then(|| ORDER[k]);
        out.add("natures", format!("nature/{i}"), *name, json!({"number": i, "raises": change(up), "lowers": change(down)}));
    }
}

pub fn types(texts: &Texts, chart: Option<&Chart>, out: &mut Dataset) {
    let Some(chart) = chart else {
        out.notes.push("Die Typentabelle wurde nicht gefunden.".into());
        return;
    };
    for (t, name) in texts.lines("common/typename").iter().take(18).enumerate() {
        let row: Map<String, Value> = chart[t].iter().enumerate().map(|(d, f)| (format!("type/{d}"), json!(f))).collect();
        out.add("types", format!("type/{t}"), *name, json!({"number": t, "attack_factors": row}));
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::flat::build::{V, file};
    use super::*;

    fn structure(v: &[u16]) -> V {
        V::Struct(v.iter().flat_map(|v| v.to_le_bytes()).collect())
    }

    /// Columns up to the last one, with the given ones filled
    fn row(count: usize, filled: Vec<(usize, V)>) -> V {
        let mut all = vec![V::None; count];
        filled.into_iter().for_each(|(i, v)| all[i] = v);
        V::Table(all)
    }

    #[test]
    fn values_of_pokemon_are_found_in_both_layouts() {
        for (layout, shift) in [(SCARLET, 0), (LUMIOSE, 2)] {
            let c = |i: usize| i - shift;
            let mine = |species: u16, number: u16| row(c(27) + 1, vec![
                (0, structure(&[species, 0, number, 4])), (1, V::U8(1)), (2, structure(&[68, 0])), (c(5), V::U8(7)), (c(6), V::U8(3)),
                (c(7), V::U16(26)), (c(8), V::U16(26)), (c(9), V::U16(5)), (c(12), V::Struct(vec![0, 50])),
                (c(22), V::Struct(vec![30, 35, 30, 100, 35, 80])), (c(23), V::List(vec![structure(&[25, 4, 0, 0, 0, 0, 2, 1])])),
                (c(24), V::List(vec![V::U16(50)])), (c(27), V::List(vec![structure(&[9, 0xFF01]), structure(&[7, 0xFFFD]), structure(&[8, 20])])),
            ]);
            let d = file(&V::Table(vec![V::List(vec![mine(1, 917), mine(2, 918)])]));
            let index = Index { machines: HashMap::from([(50, 328)]), ..Index::read(&d, layout) };
            assert_eq!((index.pokemon(1), index.pokemon(9), index.pokemon(0)), (json!("pokemon/917"), Value::Null, Value::Null));
            assert_eq!((index.ability(1, 3, 2), index.single_ability(1, 0), index.types(2, 0)), (json!("ability/5"), true, [7, 3]));
            assert_eq!((index.moves_at(1, 0, 10), index.moves_at(1, 0, 20)), (vec![json!("move/9")], vec![json!("move/9"), json!("move/8")]));
            let t = flat::root(&d).unwrap().vec(0).table(0).unwrap();
            let a = layout.types;
            assert_eq!(evolutions(&t, a + 18, &index), [json!({"method": "level", "level": 25, "to": "pokemon/918", "to_form": 1})]);
            assert_eq!(level_moves(&t, a + 22)[1], json!({"level": null, "when": "evolution", "move": "move/7"}));
            assert_eq!(stats(bytes::<6>(&t, a + 17).map(i64::from), true)["special_attack"], 100);
        }
    }

    #[test]
    fn effort_has_speed_in_the_middle() {
        assert_eq!(stats(EFFORT.map(|s| 0b10_01_11_00_00_01 >> s & 3), false), json!({"hp": 1, "special_attack": 1, "special_defense": 2, "speed": 3}));
    }

    #[test]
    fn stat_changes_are_triples() {
        assert_eq!(stat_changes([9, 1, 10, 8, 1, 0, 0, 0, 0]), [json!({"stat": "all", "stages": 1, "chance": 10}), json!({"stat": "critical_stage", "stages": 1, "chance": 100})]);
        assert_eq!(stat_changes([1, 2, 0, 5, 255, 30, 0, 0, 0]), [json!({"stat": "attack", "stages": 2, "chance": 100}), json!({"stat": "speed", "stages": -1, "chance": 30})]);
    }

    #[test]
    fn evolutions_say_what_they_need() {
        let index = Index { stones: HashMap::from([(4, 83)]), ..Index::default() };
        assert_eq!(evolution(8, 4, &index), json!({"method": "item", "item": "item/83"}));
        assert_eq!(evolution(6, 233, &index), json!({"method": "trade", "item": "item/233"}));
        assert_eq!(evolution(26, 0, &index), json!({"method": "level", "condition": "moss_rock"}));
        assert_eq!(evolution(44, 49, &index), json!({"method": "lost_hp", "hp": 49}));
        assert_eq!(evolution(61, 0, &index), json!({"method": "unknown", "number": 61, "parameter": 0}));
        assert_eq!((measure("0,4 m"), measure("60.5 kg"), measure("???")), (Some(0.4), Some(60.5), None));
    }
}
