//! Values of Pokémon, moves, items, abilities, natures and types.

use super::files::{Files, Members, Pair, find_in, words};
use super::texts::{SYSTEM, Texts};
use crate::bytes::Bytes;
use crate::cast::readable;
use crate::gamedata::Dataset;
use crate::n3ds::rom::package;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

/// Names of everything and lists that several tables need
#[derive(Default)]
pub struct Index {
    pub pokemon: Vec<String>,
    pub moves: Vec<String>,
    pub items: Vec<String>,
    pub abilities: Vec<String>,
    pub natures: Vec<String>,
    pub types: Vec<String>,
    pub places: Vec<String>,
    /// Number of the list with the places
    pub places_file: Option<usize>,
    /// Names of the forms by species, starting with the usual one
    forms: Vec<Vec<String>>,
    /// Item and move of each machine, in the order of the bits
    machines: Vec<(u16, u16)>,
    /// Attacks that people teach, one list for each group of bits
    tutors: Vec<(usize, Vec<u16>)>,
    learned: Vec<Vec<(u16, u16)>>,
    values: Vec<Vec<u8>>,
    files: HashMap<&'static str, usize>,
}

pub fn move_id(m: u16) -> Value {
    if m == 0 { Value::Null } else { json!(format!("move/{m}")) }
}

pub fn item_id(i: u16) -> Value {
    if i == 0 { Value::Null } else { json!(format!("item/{i}")) }
}

pub fn pokemon_id(n: usize) -> Value {
    if (1..=807).contains(&n) { json!(format!("pokemon/{n}")) } else { Value::Null }
}

fn ability_id(a: u8) -> Value {
    if a == 0 { Value::Null } else { json!(format!("ability/{a}")) }
}

fn type_id(t: u8) -> Value {
    json!(format!("type/{t}"))
}

/// First words of the lists in the languages of the western games: German,
/// English, French, Italian and Spanish
const BULBASAUR: [&str; 3] = ["Bisasam", "Bulbasaur", "Bulbizarre"];
const POUND: [&str; 5] = ["Pfund", "Pound", "Écras’Face", "Botta", "Destructor"];
const MASTER_BALL: [&str; 2] = ["Meisterball", "Master Ball"];
const STENCH: [&str; 5] = ["Duftnote", "Stench", "Puanteur", "Tanfo", "Hedor"];
const LONELY: [&str; 4] = ["Solo", "Lonely", "Solitaire", "Schiva"];

fn learned(d: &[u8]) -> Vec<(u16, u16)> {
    let pairs = d.as_chunks::<4>().0.iter().map(|e| (u16::from_le_bytes([e[2], e[3]]), u16::from_le_bytes([e[0], e[1]])));
    pairs.take_while(|p| p.1 != 0xFFFF).collect()
}

/// Items of the machines in the order of the bits
fn machine_items(pair: Pair) -> Vec<u16> {
    let first = 328..420; // TM01 to TM92
    let (old, new) = (420..425, (618..621).chain(690..695)); // HM01 to HM05, TM93 to TM100
    match pair {
        Pair::XY => first.chain(old).chain(new).collect(),
        // Rock Smash and Dive came back.
        Pair::Oras => first.chain(old).chain([425]).chain(new).chain([737]).collect(),
        _ => first.chain(new).collect(),
    }
}

/// The special attacks of starters and dragons in the order of their bits
const PLEDGES: [u16; 8] = [520, 519, 518, 338, 307, 308, 434, 620];

/// Attacks that tutors teach in Ultra Sun and Ultra Moon, in the order that Pokémon have
/// them. An older list in the program has marks between its parts.
pub fn ultra_tutors(files: &Files) -> Vec<u16> {
    const START: [u16; 16] = [450, 343, 162, 530, 324, 442, 402, 529, 340, 67, 441, 253, 9, 7, 8, 277];
    files.find_words(&START).map(|d| words(d, 128).into_iter().take_while(|m| *m != u16::MAX).collect()).unwrap_or_default()
}

fn tutors(files: &Files) -> Vec<(usize, Vec<u16>)> {
    let mut out = vec![(0x38, PLEDGES[..if files.pair == Pair::XY { 7 } else { 8 }].to_vec())];
    if files.pair == Pair::Oras && let Some(d) = files.find_words(&[450, 343, 162, 530]) {
        // Four lists, each with a mark behind its end
        const END: u16 = 622;
        let list = words(d, 80);
        out.extend(list.split(|m| *m == END).take(4).enumerate().map(|(i, l)| (0x40 + 4 * i, l.to_vec())));
    }
    if files.pair == Pair::Ultra {
        out.push((0x3C, ultra_tutors(files)));
    }
    out
}

impl Index {
    pub fn read(files: &Files, texts: &Texts) -> Self {
        let mut out = Self::default();
        let routes = |l: &[String]| l.iter().filter(|p| ["Route ", "Percorso ", "Ruta "].iter().any(|r| p.starts_with(r))).count();
        let lists = [
            ("pokemon", texts.list(1, 700, &BULBASAUR)),
            ("moves", texts.list(1, 600, &POUND)),
            ("items", texts.list(1, 700, &MASTER_BALL)),
            ("abilities", texts.list(1, 180, &STENCH)),
            ("natures", texts.list(1, 25, &LONELY)),
            ("types", texts.find(|l| l.len() == 18 && l[0].to_lowercase().starts_with("normal"))),
            ("places", texts.find(|l| (150..700).contains(&l.len()) && routes(l) > 15 && l.iter().all(|t| t.chars().count() < 40))),
        ];
        out.files = lists.iter().filter_map(|(k, f)| Some((*k, (*f)?))).collect();
        let list = |k: &str| out.files.get(k).map(|f| texts.file(SYSTEM, *f).to_vec()).unwrap_or_default();
        (out.pokemon, out.moves, out.items, out.abilities) = (list("pokemon"), list("moves"), list("items"), list("abilities"));
        (out.natures, out.types, out.places) = (list("natures"), list("types"), list("places"));
        out.natures.truncate(25);
        out.places_file = out.files.get("places").copied();
        let items = machine_items(files.pair);
        // Hone Claws, Dragon Claw, Psyshock, Calm Mind, or Work Up in later games
        let moves = [[468, 337, 473, 347], [526, 337, 473, 347]].iter().find_map(|s| files.find_words(s)).map(|d| words(d, items.len())).unwrap_or_default();
        out.machines = items.into_iter().zip(moves).collect();
        out.tutors = tutors(files);
        out.learned = files.learned.iter().map(|d| learned(d)).collect();
        out.values = files.personal.clone();
        let species = files.pair.last_pokemon() + 1;
        out.forms = form_names(texts, &out.values, species).unwrap_or_default();
        out
    }

    /// Row in the values for a Pokémon in a form
    pub fn row(&self, pokemon: usize, form: usize) -> usize {
        let Some(d) = self.values.get(pokemon) else { return pokemon };
        let (first, count) = (d.u16_at(0x1C).unwrap_or(0) as usize, d.u8_at(0x20).unwrap_or(1) as usize);
        if form == 0 || first == 0 || form >= count { pokemon } else { first + form - 1 }
    }

    pub fn form_name(&self, pokemon: usize, form: usize) -> Option<&String> {
        self.forms.get(pokemon)?.get(form).filter(|n| readable(n))
    }

    /// The four attacks a Pokémon has at a level if nothing else is said
    pub fn moves_at(&self, pokemon: usize, form: usize, level: u16) -> Vec<Value> {
        let mut out: Vec<u16> = Vec::new();
        for &(l, m) in self.learned.get(self.row(pokemon, form)).into_iter().flatten() {
            if l <= level && !out.contains(&m) {
                if out.len() == 4 {
                    out.remove(0);
                }
                out.push(m);
            }
        }
        out.into_iter().map(move_id).collect()
    }

    /// The first (1), second (2) or hidden (3) ability of a Pokémon. Without a
    /// choice it depends on chance, unless there is only one.
    pub fn ability(&self, pokemon: usize, form: usize, choice: u8) -> Value {
        let Some(d) = self.values.get(self.row(pokemon, form)) else { return Value::Null };
        let own = [0x18, 0x19, 0x1A].map(|k| d.get(k).copied().unwrap_or(0));
        match choice {
            1..=3 => ability_id(own[choice as usize - 1]),
            _ if own[0] == own[1] || own[1] == 0 => ability_id(own[0]),
            _ => Value::Null,
        }
    }
}

/// The list of forms starts with the usual form of every species. All others
/// follow, as many as the values say.
fn form_names(texts: &Texts, values: &[Vec<u8>], species: usize) -> Option<Vec<Vec<String>>> {
    let counts: Vec<usize> = values.iter().take(species).map(|d| d.u8_at(0x20).map_or(1, |n| n.max(1) as usize)).collect();
    let extra: usize = counts.iter().sum::<usize>() - counts.len();
    // Weights and heights have as many lines, but no gaps.
    let fits = |l: &[String]| l.len() >= species + extra && l.len() < species + extra + 40 && l[1].is_empty() && l[4].is_empty() && l.iter().any(|t| t.starts_with("Mega")) && l.iter().filter(|t| t.is_empty()).count() > 300;
    let list = texts.file(SYSTEM, texts.find(fits)?);
    let mut more = list.get(list.len() - extra..)?.iter().cloned();
    Some(counts.iter().zip(list).map(|(n, usual)| std::iter::once(usual.clone()).chain(more.by_ref().take(n - 1)).collect()).collect())
}

pub fn read(files: &Files, small: &[Members], texts: &Texts, out: &mut Dataset) -> Index {
    let index = Index::read(files, texts);
    types(files, &index, out);
    moves(files, texts, &index, out);
    abilities(texts, &index, out);
    natures(&index, out);
    items(files, texts, &index, out);
    pokemon(files, small, texts, &index, out);
    index
}

fn types(files: &Files, index: &Index, out: &mut Dataset) {
    // One byte for each pair; Normal comes first and is weak against rock and steel.
    const START: [u8; 18] = [4, 4, 4, 4, 4, 2, 4, 0, 2, 4, 4, 4, 4, 4, 4, 4, 4, 4];
    let count = START.len();
    let Some(d) = files.find_bytes(&START).filter(|d| d.len() >= count * count) else {
        out.notes.push("Die Typentabelle wurde nicht gefunden.".into());
        return;
    };
    for (t, name) in index.types.iter().enumerate() {
        let row: Map<String, Value> = (0..count).map(|o| (format!("type/{o}"), json!(d[t * count + o] as f64 / 4.0))).collect();
        out.add("types", format!("type/{t}"), name, json!({"number": t, "attack_factors": row}));
    }
}

const TARGETS: [&str; 14] = [
    "selected", "user_or_ally", "ally", "selected_foe", "foes_and_ally", "both_foes", "user_team", "user", "all", "random",
    "field", "foes_field", "user_field", "depends",
];

/// What a move does or allows, bit by bit
const FLAGS: [&str; 17] = [
    "contact", "charge", "recharge", "protect", "magic_coat", "snatch", "mirror_move", "punch", "sound", "gravity", "defrost", "distance",
    "heal", "ignores_substitute", "no_sky_battle", "ally_animation", "dance",
];

const CONDITIONS: [(u16, &str); 7] =
    [(1, "paralysis"), (2, "sleep"), (3, "freeze"), (4, "burn"), (5, "poison"), (6, "confusion"), (7, "infatuation")];

/// The same list of texts with whole sentences behind the names, or before them
fn described(texts: &Texts, names: usize) -> Option<usize> {
    let count = texts.file(SYSTEM, names).len();
    // Some editions have a line more behind the sentences.
    let long = |f: &usize, more: usize| {
        let l = texts.file(SYSTEM, *f);
        *f != names && l.len() == count + more && l[1..].iter().map(|t| t.chars().count()).sum::<usize>() > 24 * count
    };
    let near = || (names + 1..names + 5).chain(names.saturating_sub(3)..names);
    near().find(|f| long(f, 0)).or_else(|| near().find(|f| long(f, 1)))
}

fn moves(files: &Files, texts: &Texts, index: &Index, out: &mut Dataset) {
    let count = index.moves.len().min(files.moves.len());
    let sentences = index.files.get("moves").and_then(|f| described(texts, *f));
    for i in 1..count {
        let d = &files.moves[i];
        let at = |k: usize| d.get(k).copied().unwrap_or(0);
        let word = |k: usize| u16::from_le_bytes([at(k), at(k + 1)]);
        const STATS: [&str; 9] = ["", "attack", "defense", "special_attack", "special_defense", "speed", "accuracy", "evasion", "all"];
        let changes: Vec<Value> = (0..3)
            .filter(|k| at(21 + k) != 0)
            .map(|k| json!({"stat": STATS.get(at(21 + k) as usize), "stages": at(24 + k) as i8, "chance": if at(27 + k) == 0 { 100 } else { at(27 + k) }}))
            .collect();
        let bits = d.u32_at(if files.pair.seventh() { 36 } else { 32 }).unwrap_or(0);
        let flags: Vec<&str> = FLAGS.iter().enumerate().filter(|(k, _)| bits >> k & 1 != 0).map(|f| *f.1).collect();
        let mut v = json!({
            "number": i, "type": type_id(at(0)), "category": (["status", "physical", "special"].get(at(2) as usize)), "power": at(3),
            // Above 100 means that the attack cannot miss.
            "accuracy": if (1..=100).contains(&at(4)) { json!(at(4)) } else { Value::Null },
            "pp": at(5), "priority": at(6) as i8, "target": TARGETS.get(at(20) as usize), "effect": word(16), "stat_changes": changes, "flags": flags,
        });
        if at(7) != 0 {
            v["hits"] = json!([at(7) & 15, at(7) >> 4]);
        }
        if word(8) != 0 {
            v["condition"] = CONDITIONS.iter().find(|c| c.0 == word(8)).map_or_else(|| json!(word(8)), |c| json!(c.1));
            v["effect_chance"] = json!(at(10));
        }
        for (k, name) in [(14, "critical_stage"), (15, "flinch_chance"), (18, "drain_percent"), (19, "heal_percent")] {
            if at(k) != 0 {
                v[name] = if k >= 18 { json!(at(k) as i8) } else { json!(at(k)) };
            }
        }
        if files.pair.seventh() {
            z_power(d, &mut v);
        }
        v["description"] = json!(sentences.and_then(|f| texts.get((SYSTEM, f, i))));
        out.add("moves", format!("move/{i}"), index.moves[i].clone(), v);
    }
}

/// What an attack becomes with a Z-Crystal: another one, or itself with something more
fn z_power(d: &[u8], v: &mut Value) {
    if let Some(m) = d.u16_at(30).ok().filter(|m| *m > 0) {
        v["z_move"] = move_id(m);
    }
    match (d.get(32), d.get(33)) {
        (Some(power), _) if *power > 0 => v["z_power"] = json!(power),
        (_, Some(effect)) if *effect > 0 => v["z_effect"] = z_effect(*effect),
        _ => {}
    }
}

/// Three numbers for each value: raised by one, two and three stages
fn z_effect(n: u8) -> Value {
    const STATS: [&str; 8] = ["attack", "defense", "special_attack", "special_defense", "speed", "accuracy", "evasion", "all"];
    let change = |stat: &str, stages: u8| json!({"stat_changes": [{"stat": stat, "stages": stages}]});
    match n {
        1..=24 => change(STATS[(n as usize - 1) / 3], (n - 1) % 3 + 1),
        25 => json!({"special": "critical_hits"}),
        26 => json!({"special": "resets_lowered_stats"}),
        27 => json!({"special": "heals_user"}),
        28 => json!({"special": "heals_next_pokemon"}),
        29 => json!({"special": "draws_attention"}),
        30 => json!({"special": "depends_on_type"}),
        n => json!({"number": n}),
    }
}

fn abilities(texts: &Texts, index: &Index, out: &mut Dataset) {
    let sentences = index.files.get("abilities").and_then(|f| described(texts, *f));
    for (i, name) in index.abilities.iter().enumerate().skip(1) {
        out.add("abilities", format!("ability/{i}"), name, json!({"number": i, "description": sentences.and_then(|f| texts.get((SYSTEM, f, i)))}));
    }
}

/// The order of all games: what a nature raises counts in fives, what it lowers in ones.
fn natures(index: &Index, out: &mut Dataset) {
    const STATS: [&str; 5] = ["attack", "defense", "speed", "special_attack", "special_defense"];
    for (i, name) in index.natures.iter().enumerate() {
        let (up, down) = (i / 5, i % 5);
        let of = |k: usize| if up == down { Value::Null } else { json!(STATS.get(k)) };
        out.add("natures", format!("nature/{i}"), name, json!({"number": i, "raises": of(up), "lowers": of(down)}));
    }
}

/// Z-Crystals come twice: one to hold and one that stays in the bag.
/// In Ultra Sun and Ultra Moon the powers of Rotom come between them.
const POCKETS: [&str; 8] = ["items", "medicine", "machines", "berries", "key_items", "z_crystals", "z_crystals", "z_crystals"];

/// What the program knows of berries that grow: by item how long they take,
/// and how many there are at least and at most
fn berries(files: &Files) -> HashMap<u32, [u8; 3]> {
    // Length of a row, and where the time and both amounts are. X and Y also have
    // the colors and what a berry can turn into.
    const ROWS: [(usize, usize); 2] = [(12, 4), (28, 7)];
    let number = |d: &[u8], at: usize| d.u32_at(at).ok();
    let is_berry = |n: u32| files.items.get(n as usize).is_some_and(|d| d.len() >= 36 && d[8] & 31 < 18);
    let row = |d: &[u8], at: usize, from: usize| {
        let v = [*d.get(at + from)?, *d.get(at + from + 1)?, *d.get(at + from + 2)?];
        Some((number(d, at).filter(|n| is_berry(*n))?, v)).filter(|r| r.1[0] > 0 && (1..=r.1[2]).contains(&r.1[1]))
    };
    for ((_, d), (size, from)) in files.code.iter().flat_map(|c| ROWS.map(|r| (c, r))) {
        for at in (0..d.len().saturating_sub(size)).step_by(4) {
            // The first ones have numbers in a row.
            let Some(first) = number(d, at).filter(|n| is_berry(*n)) else { continue };
            if number(d, at + size) != Some(first + 1) || number(d, at + 2 * size) != Some(first + 2) {
                continue;
            }
            let list: HashMap<u32, [u8; 3]> = (0..).map_while(|k| row(d, at + size * k, from)).collect();
            if list.len() > 40 {
                return list;
            }
        }
    }
    HashMap::new()
}

/// What a medicine or berry does to a Pokémon
fn effects(d: &[u8], v: &mut Value) {
    const CURES: [&str; 6] = ["sleep", "poison", "burn", "freeze", "paralysis", "confusion"];
    const STATS: [&str; 6] = ["hp", "attack", "defense", "speed", "special_attack", "special_defense"];
    if matches!(v["pocket"].as_str(), Some("medicine" | "berries")) && d[16] & 0x3F != 0 && d[17] == 0 && (d[16].is_power_of_two() || d[16] == 0x3F) {
        v["cures"] = (0..6).filter(|k| d[16] >> k & 1 != 0).map(|k| CURES[k]).collect();
    }
    if d[29] != 0 {
        v["restores_hp"] = match d[29] {
            253 => json!("quarter"),
            254 => json!("half"),
            255 => json!("all"),
            n => json!(n),
        };
    }
    if d[30] != 0 {
        v["restores_pp"] = if d[30] == 127 { json!("all") } else { json!(d[30]) };
    }
    let effort: serde_json::Map<String, Value> = STATS.iter().zip(&d[23..29]).filter(|(_, e)| **e != 0).map(|(s, e)| ((*s).to_owned(), json!(*e as i8))).collect();
    if !effort.is_empty() {
        v["effort"] = effort.into();
    }
    // Below 100, below 200 and above
    if d[31..34].iter().any(|f| *f != 0) {
        v["friendship_change"] = d[31..34].iter().map(|f| json!(*f as i8)).collect();
    }
}

fn items(files: &Files, texts: &Texts, index: &Index, out: &mut Dataset) {
    let sentences = index.files.get("items").and_then(|f| described(texts, *f));
    let teaches: HashMap<u16, u16> = index.machines.iter().copied().collect();
    let berries = berries(files);
    for (i, name) in index.items.iter().enumerate().skip(1) {
        // Unused numbers are called "???".
        if !readable(name) {
            continue;
        }
        let mut v = json!({"number": i});
        if let Some(d) = files.items.get(i).filter(|d| d.len() >= 36) {
            let packed = u16::from_le_bytes([d[8], d[9]]);
            v["price"] = json!(u16::from_le_bytes([d[0], d[1]]) as u32 * 10);
            let pocket = packed >> 7 & 15;
            v["pocket"] = json!(if files.pair == Pair::Ultra && pocket == 6 { Some(&"rotom_powers") } else { POCKETS.get(pocket as usize) });
            v["held_effect"] = json!(d[2]);
            v["parameter"] = json!(d[3]);
            v["fling_power"] = json!(d[6]);
            v["use_in_field"] = json!(d[10] != 0);
            v["use_in_battle"] = json!(d[11] != 0);
            // Only berries have a type for the attack that uses them up.
            if let Some(t) = Some(packed & 31).filter(|t| *t < 18) {
                (v["natural_gift_type"], v["natural_gift_power"]) = (json!(format!("type/{t}")), json!(d[7]));
            }
            effects(d, &mut v);
            if let Some([time, least, most]) = berries.get(&(i as u32)) {
                v["growth"] = json!({"duration": time, "yield_min": least, "yield_max": most});
            }
        }
        if let Some(m) = teaches.get(&(i as u16)) {
            v["teaches"] = move_id(*m);
        }
        v["description"] = json!(sentences.and_then(|f| texts.get((SYSTEM, f, i))));
        out.add("items", format!("item/{i}"), name.clone(), v);
    }
}

pub const GROWTH: [&str; 6] = ["medium_fast", "erratic", "fluctuating", "medium_slow", "fast", "slow"];
const EGG_GROUPS: [&str; 16] = [
    "", "monster", "water_1", "bug", "flying", "ground", "fairy", "plant", "humanshape", "water_3", "mineral", "indeterminate", "water_2",
    "ditto", "dragon", "none",
];
const COLORS: [&str; 10] = ["red", "blue", "yellow", "green", "black", "brown", "purple", "gray", "white", "pink"];

/// Name of an edition by the number that all games use for it
fn edition(n: u16) -> Value {
    match n {
        30..=33 => json!(["sun", "moon", "ultra_sun", "ultra_moon"][n as usize - 30]),
        n => json!(n),
    }
}

fn evolution(method: u16, parameter: u16) -> Option<Value> {
    let level = |mut v: Value| {
        v["method"] = json!("level");
        if parameter > 1 && matches!(method, 4 | 9..=15 | 23 | 24 | 28 | 30..=34) {
            v["level"] = json!(parameter);
        }
        v
    };
    let item = || item_id(parameter);
    Some(match method {
        1 => json!({"method": "friendship"}),
        2 => json!({"method": "friendship", "time": "day"}),
        3 => json!({"method": "friendship", "time": "night"}),
        4 => level(json!({})),
        5 => json!({"method": "trade"}),
        6 => json!({"method": "trade", "item": item()}),
        7 => json!({"method": "trade", "condition": "for_each_other"}),
        8 => json!({"method": "item", "item": item()}),
        9 => level(json!({"condition": "attack_above_defense"})),
        10 => level(json!({"condition": "attack_equals_defense"})),
        11 => level(json!({"condition": "attack_below_defense"})),
        12 | 13 => level(json!({"condition": if method == 12 { "personality_low" } else { "personality_high" }})),
        14 => level(json!({"condition": "ninjask"})),
        15 => level(json!({"condition": "free_place_in_party"})),
        16 => json!({"method": "beauty", "beauty": parameter}),
        17 | 18 => json!({"method": "item", "item": item(), "gender": if method == 17 { "male" } else { "female" }}),
        19 | 20 => level(json!({"held_item": item(), "time": if method == 19 { "day" } else { "night" }})),
        21 => level(json!({"knows_move": move_id(parameter)})),
        22 => level(json!({"with": pokemon_id(parameter as usize)})),
        23 | 24 => level(json!({"gender": if method == 23 { "male" } else { "female" }})),
        25 => level(json!({"condition": "electric_field"})),
        26 => level(json!({"condition": "moss_rock"})),
        27 => level(json!({"condition": "ice_rock"})),
        28 => level(json!({"condition": "console_upside_down"})),
        // Hearts in the minigame with one's Pokémon
        29 => json!({"method": "affection", "knows_move_of_type": type_id(parameter as u8)}),
        // Pancham needs a dark Pokémon next to it.
        30 => level(json!({"with_type": "type/16"})),
        31 => level(json!({"weather": "rain"})),
        32 => level(json!({"time": "day"})),
        33 => level(json!({"time": "night"})),
        34 => level(json!({"gender": "female"})),
        36 => json!({"method": "level", "edition": edition(parameter)}),
        37 | 38 => json!({"method": "level", "edition": edition(parameter), "time": if method == 37 { "day" } else { "night" }}),
        39 => json!({"method": "level", "condition": "mount_lanakila"}),
        40 => json!({"method": "level", "time": "dusk"}),
        41 | 42 => json!({"method": if method == 41 { "level" } else { "item" }, "condition": "ultra_space", "item": if method == 42 { item() } else { Value::Null }}),
        _ => return None,
    })
}

/// Entries of six bytes, or of eight with form and level behind them
fn evolutions(d: &[u8], seventh: bool, notes: &mut Vec<String>) -> Vec<Value> {
    let read = |e: &[u8]| {
        let word = |k: usize| u16::from_le_bytes([e[k], e[k + 1]]);
        if word(0) == 0 {
            return None;
        }
        let mut v = evolution(word(0), word(2)).unwrap_or_else(|| {
            notes.push(format!("Unbekannte Entwicklungsmethode {}", word(0)));
            json!({"method": "unknown", "number": word(0), "parameter": word(2)})
        });
        v["to"] = pokemon_id(word(4) as usize);
        if seventh {
            if e[7] > 0 {
                v["level"] = json!(e[7]);
            }
            if e[6] as i8 > 0 {
                v["to_form"] = json!(e[6]);
            }
        }
        Some(v)
    };
    d.chunks_exact(if seventh { 8 } else { 6 }).filter_map(read).collect()
}

/// Text files with one line for each Pokémon
struct Dex {
    texts: Vec<usize>,
    category: Option<usize>,
}

impl Dex {
    fn find(texts: &Texts, last: usize, names: usize) -> Self {
        let line = |f: usize, n: usize| texts.get((SYSTEM, f, n)).map_or("", str::trim);
        let fits = |f: &usize| *f != names && (last + 1..last + if last > 802 { 330 } else { 300 }).contains(&texts.file(SYSTEM, *f).len());
        let all: Vec<usize> = (0..400).filter(fits).collect();
        // Nearly all Pokémon have an entry of several lines. In the seventh generation it
        // is only those of Alola.
        let most = if last > 721 { 280 } else { last - 20 };
        // Texts for forms follow behind an empty line. A list of items may be as long.
        let long = |f: &&usize| (last <= 721 || line(**f, last + 1).is_empty()) && (1..=last).filter(|n| line(**f, *n).contains('\n')).count() > most;
        let seed = ["Samen", "Seed", "Graine", "Seme", "Semilla"];
        Self { texts: all.iter().filter(long).copied().collect(), category: all.iter().copied().find(|f| seed.iter().any(|s| line(*f, 1).contains(s)) && line(*f, 1).chars().count() < 20) }
    }
}

/// Numbers of the Pokémon in the Pokédexes of the region
fn regional(files: &Files, small: &[Members]) -> Vec<(&'static str, HashMap<usize, usize>)> {
    let list = |d: &[u8], count: usize| -> HashMap<usize, usize> { words(d, count).into_iter().enumerate().map(|(i, p)| (p as usize, i + 1)).collect() };
    match files.pair {
        // The starters and what one meets on the first routes; Deoxys is the last one.
        Pair::Oras => files.find_words(&[252, 253, 254, 255, 256, 257, 258, 259, 260, 261, 262, 263]).and_then(|_| {
            let d = files.part("DllSangoZukan");
            let start: Vec<u8> = [282u16, 475, 283].iter().flat_map(|v| v.to_le_bytes()).collect();
            let at = find_in(d, &start)?.checked_sub(2 * 30)?;
            Some(vec![("hoenn", list(&d[at..], 211))])
        }).unwrap_or_default(),
        // Two lists by Pokémon next to each other: the number, and which of the three it is in
        Pair::XY => small.iter().flatten().find_map(|m| {
            let (_, parts) = package(m)?;
            let l: Vec<Vec<u16>> = parts.iter().map(|p| words(p, files.pair.last_pokemon() + 1)).collect();
            let at = l.windows(2).position(|w| w[0].len() == w[1].len() && w[0].len() > 700 && w[0][0] == 0xFFFF && w[1][1..].iter().all(|v| *v < 4) && w[1].contains(&3))?;
            let of = |which: u16| l[at].iter().zip(&l[at + 1]).enumerate().filter(|(i, e)| *i > 0 && *e.1 == which && *e.0 != 0xFFFF).map(|(i, e)| (i, *e.0 as usize)).collect();
            Some(vec![("kalos_central", of(1)), ("kalos_coastal", of(2)), ("kalos_mountain", of(3))])
        }).unwrap_or_default(),
        // Five lists by Pokémon with the number in each, behind two others: all of Alola
        // and its islands, the first of which starts with the same ones
        _ => small.iter().flatten().find_map(|m| {
            let l: Vec<Vec<u16>> = package(m)?.1.iter().map(|p| words(p, files.pair.last_pokemon() + 1)).collect();
            let first = l.iter().position(|w| w.len() > files.pair.last_pokemon() && w[722] == 1 && w[725] == 4 && w[728] == 7)?;
            let names = ["alola", "melemele", "akala", "ulaula", "poni"];
            Some(names.iter().zip(l.get(first..first + 5)?).map(|(n, w)| (*n, w.iter().enumerate().filter(|(_, v)| **v > 0 && **v < 0xFFFF).map(|(i, v)| (i, *v as usize)).collect())).collect())
        }).unwrap_or_default(),
    }
}

/// The attack that only one Pokémon has, with the crystal and the attack it needs
fn own_z_move(d: &[u8]) -> Option<Value> {
    let word = |at: usize| d.u16_at(at).unwrap_or(0);
    (word(0x4C) > 0).then(|| json!({"item": item_id(word(0x4C)), "knows_move": move_id(word(0x4E)), "z_move": move_id(word(0x50))}))
}

fn pokemon(files: &Files, small: &[Members], texts: &Texts, index: &Index, out: &mut Dataset) {
    let (pair, last) = (files.pair, files.pair.last_pokemon());
    if index.machines.is_empty() {
        out.notes.push("Die Liste der TMs und VMs wurde nicht gefunden.".into());
    }
    let dex = Dex::find(texts, last, index.files.get("pokemon").copied().unwrap_or(0));
    let regions = regional(files, small);
    let bit = |d: &[u8], at: usize, i: usize| d.get(at + i / 8).is_some_and(|b| b >> (i % 8) & 1 != 0);
    let mut notes = Vec::new();
    // What the usual form and all others with own values have
    let mut values = |row: usize, species: usize, form: usize| -> Option<Map<String, Value>> {
        let d = index.values.get(row)?;
        let at = |k: usize| d.get(k).copied().unwrap_or(0);
        let word = |k: usize| d.u16_at(k).unwrap_or(0);
        let effort: Map<String, Value> = ["hp", "attack", "defense", "speed", "special_attack", "special_defense"]
            .iter()
            .enumerate()
            .filter(|(k, _)| word(10) >> (2 * k) & 3 != 0)
            .map(|(k, s)| (s.to_string(), json!(word(10) >> (2 * k) & 3)))
            .collect();
        let held = [(12, 50), (14, 5), (16, 1)];
        let same = word(12) != 0 && word(12) == word(14);
        let items: Vec<Value> = if same {
            vec![json!({"item": item_id(word(12)), "chance": 100})]
        } else {
            held.iter().filter(|h| word(h.0) != 0).map(|(k, c)| json!({"item": item_id(word(*k)), "chance": c})).collect()
        };
        let mut groups: Vec<&str> = [at(22), at(23)].iter().filter_map(|g| EGG_GROUPS.get(*g as usize).copied()).filter(|g| !g.is_empty()).collect();
        groups.dedup();
        let mut own = vec![ability_id(at(24)), ability_id(at(25))];
        own.retain(|a| !a.is_null());
        own.dedup();
        let taught: Vec<Value> = index.tutors.iter().flat_map(|(from, l)| l.iter().enumerate().filter(|(k, _)| bit(d, *from, *k)).map(|(_, m)| move_id(*m))).collect();
        let machines: Vec<Value> = index.machines.iter().enumerate().filter(|(k, _)| bit(d, 0x28, *k)).map(|(_, (i, m))| json!({"item": item_id(*i), "move": move_id(*m)})).collect();
        let mut v = json!({
            "stats": {"hp": at(0), "attack": at(1), "defense": at(2), "speed": at(3), "special_attack": at(4), "special_defense": at(5)},
            "types": if at(6) == at(7) { vec![type_id(at(6))] } else { vec![type_id(at(6)), type_id(at(7))] },
            "abilities": own, "hidden_ability": ability_id(at(26)), "catch_rate": at(8), "base_experience": word(0x22), "effort": effort, "held_items": items,
            "female_percent": match at(18) { 0xFF => Value::Null, 0xFE => json!(100.0), 0 => json!(0.0), v => json!(((v as f64 + 1.0) / 256.0 * 1000.0).round() / 10.0) },
            "hatch_cycles": at(19), "friendship": at(20), "growth": GROWTH.get(at(21) as usize), "egg_groups": groups, "color": COLORS.get((at(0x21) & 0x3F) as usize),
            "level_moves": index.learned.get(row).into_iter().flatten().map(|(l, m)| if *l == 0 { json!({"level": null, "when": "evolution", "move": move_id(*m)}) } else { json!({"level": l, "move": move_id(*m)}) }).collect::<Vec<_>>(),
            "machine_moves": machines, "tutor_moves": taught,
            "dex": {"height_m": word(0x24) as f64 / 100.0, "weight_kg": word(0x26) as f64 / 10.0},
            "evolutions": files.evolutions.get(row).map(|d| evolutions(d, pair.seventh(), &mut notes)).unwrap_or_default(),
        });
        if let Some(z) = own_z_move(d).filter(|_| pair.seventh()) {
            v["own_z_move"] = z;
        }
        if let Some(n) = index.form_name(species, form).filter(|n| Some(*n) != index.pokemon.get(species)) {
            v["form_name"] = json!(n);
        }
        match v {
            Value::Object(m) => Some(m),
            _ => None,
        }
    };
    for n in 1..=last {
        let Some(mut v) = values(n, n, 0) else { continue };
        let name = index.pokemon.get(n).cloned().unwrap_or_default();
        v.insert("number".into(), json!(n));
        v.insert("german".into(), json!(name));
        let numbers: Map<String, Value> = regions.iter().filter_map(|(r, l)| Some(((*r).to_owned(), json!(l.get(&n)?)))).collect();
        v.insert("dex_numbers".into(), numbers.into());
        v.insert("egg_moves".into(), egg_moves(files, n).into());
        let count = files.personal[n].get(0x20).copied().unwrap_or(1).max(1) as usize;
        let mut forms = Vec::new();
        for form in 1..count {
            let row = index.row(n, form);
            // Others only look different and share all values.
            let mut f = if row == n { Map::new() } else { values(row, n, form).unwrap_or_default() };
            f.retain(|key, x| v.get(key) != Some(x));
            if row == n && let Some(name) = index.form_name(n, form) {
                f.insert("form_name".into(), json!(name));
            }
            f.insert("form".into(), json!(form));
            if pair.seventh() {
                form_extras(files, texts, &dex, (n, form), &mut f);
            }
            forms.push(Value::Object(f));
        }
        if count > 1 {
            v.insert("form_count".into(), json!(count));
            v.insert("forms".into(), forms.into());
        }
        megas(files, n, &mut v);
        let line = |f: Option<usize>| f.and_then(|f| texts.get((SYSTEM, f, n))).map(str::trim).filter(|t| !t.is_empty());
        if let Some(page) = v.get_mut("dex") {
            page["category"] = json!(line(dex.category));
            // One text for each edition, in the order of their numbers
            page["text"] = json!(line(dex.texts.get(super::files::edition(&files.game)).or(dex.texts.first()).copied()));
        }
        out.add("pokemon", format!("pokemon/{n}"), name, Value::Object(v));
    }
    notes.dedup();
    out.notes.extend(notes);
}

/// Egg moves and the text in the Pokédex of a form. Both follow those of all Pokémon.
fn form_extras(files: &Files, texts: &Texts, dex: &Dex, (n, form): (usize, usize), f: &mut Map<String, Value>) {
    let first = files.eggs.get(n).and_then(|d| d.u16_at(0).ok()).map_or(0, usize::from);
    let own = egg_moves(files, first + form - 1);
    if first > n && !own.is_empty() {
        f.insert("egg_moves".into(), own.into());
    }
    let last = files.pair.last_pokemon();
    let before: usize = files.personal[..n].iter().map(|d| d.get(0x20).map_or(0, |c| c.saturating_sub(1) as usize)).sum();
    let list = dex.texts.get(super::files::edition(&files.game)).or(dex.texts.first());
    if let Some(t) = list.and_then(|l| texts.get((SYSTEM, *l, last + 1 + before + form))).map(str::trim).filter(|t| !t.is_empty()) {
        // Height and weight are there if the form has values of its own.
        let page = f.entry("dex").or_insert_with(|| json!({}));
        page["text"] = json!(t);
    }
}

fn egg_moves(files: &Files, n: usize) -> Vec<Value> {
    let Some(d) = files.eggs.get(n) else { return Vec::new() };
    let at = if files.pair.seventh() { 2 } else { 0 };
    let count = d.u16_at(at).unwrap_or(0) as usize;
    words(d.get(at + 2..).unwrap_or(&[]), count).into_iter().map(move_id).collect()
}

/// What makes a Pokémon change its form in battle: a mega stone or an attack.
/// The two that change back into their old form are not in the table.
fn megas(files: &Files, n: usize, v: &mut Map<String, Value>) {
    const PRIMAL: [(usize, u16); 2] = [(382, 535), (383, 534)];
    let row = files.megas.get(n).map_or(&[][..], |d| d);
    let mut list = Vec::new();
    for e in row.as_chunks::<8>().0 {
        let word = |k: usize| u16::from_le_bytes([e[k], e[k + 1]]);
        let mut m = json!({"to_form": word(0)});
        match word(2) {
            1 => m["item"] = item_id(word(4)),
            // Rayquaza needs its own attack.
            2 => m["knows_move"] = move_id(620),
            _ => continue,
        }
        list.push(m);
    }
    if !list.is_empty() {
        v.insert("mega_evolutions".into(), list.into());
    }
    if let Some((_, orb)) = PRIMAL.iter().find(|p| p.0 == n).filter(|_| files.pair != Pair::XY) {
        v.insert("primal_reversion".into(), json!({"to_form": 1, "item": item_id(*orb)}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attacks_follow_their_level() {
        let d = [33u16, 1, 45, 3, 0xFFFF, 0xFFFF].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>();
        assert_eq!(learned(&d), [(1, 33), (3, 45)]);
        let index = Index { learned: vec![vec![], (1..7).map(|i| (i, i + 100)).collect()], ..Index::default() };
        assert_eq!(index.moves_at(1, 0, 5), ["move/102", "move/103", "move/104", "move/105"]);
    }

    #[test]
    fn evolutions_have_conditions() {
        let words = |l: &[u16]| l.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>();
        let mut notes = Vec::new();
        let list = evolutions(&words(&[4, 16, 2, 29, 17, 700, 0, 0, 0, 99, 1, 3]), false, &mut notes);
        assert_eq!(list[0], json!({"method": "level", "level": 16, "to": "pokemon/2"}));
        assert_eq!(list[1], json!({"method": "affection", "knows_move_of_type": "type/17", "to": "pokemon/700"}));
        assert_eq!((list.len(), list[2]["number"].as_u64(), notes.len()), (3, Some(99), 1));
        let list = evolutions(&[30, 0, 16, 0, 675u16 as u8, 2, 255, 32], true, &mut notes);
        assert_eq!(list, [json!({"method": "level", "with_type": "type/16", "level": 32, "to": "pokemon/675"})]);
    }

    #[test]
    fn crystals_change_attacks() {
        let mut d = [0u8; 40];
        d[30..32].copy_from_slice(&622u16.to_le_bytes());
        d[32] = 100;
        let of = |d: &[u8]| { let mut v = json!({}); z_power(d, &mut v); v };
        assert_eq!(of(&d), json!({"z_move": "move/622", "z_power": 100}));
        (d[30], d[31], d[32], d[33]) = (0, 0, 0, 14);
        assert_eq!(of(&d), json!({"z_effect": {"stat_changes": [{"stat": "speed", "stages": 2}]}}));
        assert_eq!((z_effect(1), z_effect(22)["stat_changes"][0]["stat"].clone(), z_effect(27)), (json!({"stat_changes": [{"stat": "attack", "stages": 1}]}), json!("all"), json!({"special": "heals_user"})));
        let mut own = vec![0u8; 84];
        own[0x4C..0x52].copy_from_slice(&[26, 3, 88, 1, 146, 2]);
        assert_eq!(own_z_move(&own), Some(json!({"item": "item/794", "knows_move": "move/344", "z_move": "move/658"})));
        let list = evolutions(&[37, 0, 30, 0, 233, 2, 0, 25, 39, 0, 0, 0, 228, 2, 255, 0], true, &mut Vec::new());
        assert_eq!(list[0], json!({"method": "level", "edition": "sun", "time": "day", "level": 25, "to": "pokemon/745"}));
        assert_eq!(list[1]["condition"], "mount_lanakila");
    }

    #[test]
    fn items_do_something() {
        let mut d = [0u8; 36];
        (d[16], d[21], d[23], d[27], d[29], d[30]) = (0x11, 8, 10, 246, 254, 127);
        d[31..34].copy_from_slice(&[251, 0, 2]);
        let of = |d: &[u8], pocket| {
            let mut v = json!({"pocket": pocket});
            effects(d, &mut v);
            v
        };
        let v = of(&d, "medicine");
        assert_eq!((&v["effort"], &v["friendship_change"]), (&json!({"hp": 10, "special_attack": -10}), &json!([-5, 0, 2])));
        assert_eq!((&v["restores_hp"], &v["restores_pp"], &v["cures"]), (&json!("half"), &json!("all"), &Value::Null));
        // One ailment or all of them, other numbers mean something else.
        d[16] = 0x10;
        assert_eq!((&of(&d, "berries")["cures"], &of(&d, "items")["cures"]), (&json!(["paralysis"]), &Value::Null));
    }

    #[test]
    fn machines_have_items() {
        let of = |p| machine_items(p);
        assert_eq!((of(Pair::XY).len(), of(Pair::Oras).len(), of(Pair::SunMoon).len()), (105, 107, 100));
        assert_eq!((of(Pair::Oras)[97], of(Pair::Oras)[98], of(Pair::Oras)[106]), (425, 618, 737));
    }
}
