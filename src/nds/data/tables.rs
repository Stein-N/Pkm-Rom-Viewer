//! Values of Pokémon, moves, items, abilities and types.

use super::code::{Code, words};
use super::files::{Files, Pair};
use super::texts::Texts;
use crate::bytes::Bytes;
use crate::gamedata::Dataset;
use crate::nds::rom::{Rom, narc};
use crate::species;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

/// Files with the names of everything, and lists that several tables need
#[derive(Default)]
pub struct Index {
    pub pokemon: Vec<String>,
    pub moves: Vec<String>,
    pub items: Vec<String>,
    pub abilities: Vec<String>,
    pub types: Vec<String>,
    /// Place names, and their file
    pub places: Vec<String>,
    pub places_file: usize,
    /// Move of each machine, TM01 first
    machines: Vec<u16>,
    /// Abilities by the number in the values: two, and the hidden one
    own_abilities: Vec<[u8; 3]>,
    /// Attacks a Pokémon learns by level, by its number in the values
    learned: Vec<Vec<(u16, u16)>>,
    /// Number in the values of the first form behind the usual one
    forms: HashMap<usize, Vec<usize>>,
    files: HashMap<&'static str, usize>,
}

pub fn move_id(m: u16) -> Value {
    if m == 0 { Value::Null } else { json!(format!("move/{m}")) }
}

pub fn item_id(i: u16) -> Value {
    if i == 0 { Value::Null } else { json!(format!("item/{i}")) }
}

/// The highest number in the Pokédex
pub fn last_pokemon(pair: Pair) -> usize {
    if pair.fifth() { 649 } else { 493 }
}

pub fn pokemon_id(n: usize) -> Value {
    if (1..=649).contains(&n) { json!(format!("pokemon/{n}")) } else { Value::Null }
}

fn ability_id(a: u8) -> Value {
    if a == 0 { Value::Null } else { json!(format!("ability/{a}")) }
}

fn type_id(t: u8) -> Value {
    json!(format!("type/{t}"))
}

/// Forms with own values in the fourth generation, where only the program
/// knows them: Pokémon, first number in the values and how many
const FOURTH_FORMS: [(usize, usize, usize); 5] = [(386, 496, 3), (413, 499, 2), (487, 501, 1), (492, 502, 1), (479, 503, 5)];

/// First words of the lists in the languages of the western games: German,
/// English, French, Italian and Spanish
const POUND: [&str; 5] = ["Pfund", "Pound", "Écras’Face", "Botta", "Destructor"];
const MASTER_BALL: [&str; 2] = ["Meisterball", "Master Ball"];
const STENCH: [&str; 5] = ["Duftnote", "Stench", "Puanteur", "Tanfo", "Hedor"];

impl Index {
    pub fn read(files: &Files, texts: &Texts, code: &Code, pair: Pair) -> Self {
        let mut out = Self::default();
        let last = last_pokemon(pair);
        let named = |l: &[String], n: usize, w: &str| l.get(n).is_some_and(|x| x.to_lowercase() == w);
        // Bulbasaur has two other names in these languages; Mew and Mewtwo have the same in all.
        let pokemon = texts.find(|l| l.len() > last && named(l, 151, "mew") && named(l, 132, if named(l, 132, "ditto") { "ditto" } else { "métamorph" }));
        let types = texts.find(|l| (17..=18).contains(&l.len()) && l[0].to_lowercase().starts_with("normal") && l[1].chars().count() > 2);
        // Places start with the one of Pokémon that were met nowhere else.
        let least = files.items.len();
        let places = texts.find(|l| (100..300).contains(&l.len()) && l.iter().filter(|p| p.starts_with("Route ") || p.starts_with("Percorso ") || p.starts_with("Ruta ")).count() > 15);
        let lists = [
            ("pokemon", pokemon),
            ("moves", texts.list(1, 460, &POUND)),
            ("items", texts.list(1, 440.max(least.min(500)), &MASTER_BALL)),
            ("abilities", texts.list(1, 120, &STENCH)),
            ("types", types),
            ("places", places),
        ];
        out.files = lists.iter().filter_map(|(k, f)| Some((*k, (*f)?))).collect();
        let list = |k: &str| out.files.get(k).map(|f| texts.file(0, *f).to_vec()).unwrap_or_default();
        (out.pokemon, out.moves, out.items) = (list("pokemon"), list("moves"), list("items"));
        (out.abilities, out.types, out.places) = (list("abilities"), list("types"), list("places"));
        out.places_file = places.unwrap_or(0);
        out.machines = if pair.fifth() {
            code.find_words(&[468, 337, 473, 347]).map(|d| words(d, 101)).unwrap_or_default()
        } else {
            code.find_words(&[264, 337, 352, 347]).map(|d| words(d, 100)).unwrap_or_default()
        };
        out.learned = files.learned.iter().map(|d| learned(d, pair.fifth())).collect();
        let ability = |d: &&[u8]| {
            let at = |k: usize| d.get(k).copied().unwrap_or(0);
            if pair.fifth() { [at(24), at(25), at(26)] } else { [at(22), at(23), 0] }
        };
        out.own_abilities = files.personal.iter().map(ability).collect();
        out.forms = if pair.fifth() {
            let own = |i: usize| -> Option<(usize, Vec<usize>)> {
                let d = files.personal.get(i)?;
                let (first, count) = (d.u16_at(28).ok()? as usize, d.u8_at(32).ok()? as usize);
                (first > 0 && count > 1).then(|| (i, (first..first + count - 1).collect()))
            };
            (1..=last).filter_map(own).collect()
        } else {
            FOURTH_FORMS.iter().map(|&(n, first, count)| (n, (first..first + count).filter(|i| *i < files.personal.len()).collect())).collect()
        };
        out
    }

    /// Item of a machine, counted from 0 through TMs and HMs
    fn machine_item(&self, fifth: bool, i: usize) -> u16 {
        // The last three TMs came later.
        (if fifth && i >= 98 { 618 + i - 98 } else { 328 + i }) as u16
    }

    /// Number in the values for a Pokémon in a form
    fn values_of(&self, pokemon: usize, form: usize) -> usize {
        match form {
            0 => pokemon,
            f => self.forms.get(&pokemon).and_then(|l| l.get(f - 1)).copied().unwrap_or(pokemon),
        }
    }

    /// The four attacks a Pokémon has at a level if nothing else is said
    pub fn moves_at(&self, pokemon: usize, form: usize, level: u16) -> Vec<Value> {
        let mut out: Vec<u16> = Vec::new();
        for &(l, m) in self.learned.get(self.values_of(pokemon, form)).into_iter().flatten() {
            if l <= level && !out.contains(&m) {
                if out.len() == 4 {
                    out.remove(0);
                }
                out.push(m);
            }
        }
        out.into_iter().map(move_id).collect()
    }
}

impl Index {
    /// Ability of a trainer's Pokémon. Without a choice it depends on chance.
    pub fn ability(&self, pokemon: usize, form: usize, choice: u8, pair: Pair) -> Value {
        let Some(own) = self.own_abilities.get(self.values_of(pokemon, form)) else { return Value::Null };
        let single = own[1] == 0 || own[1] == own[0];
        match choice {
            1 => ability_id(own[0]),
            2 if own[1] != 0 => ability_id(own[1]),
            3 if pair.fifth() => ability_id(own[2]),
            _ if single => ability_id(own[0]),
            _ => Value::Null,
        }
    }
}

/// Level and attack
fn learned(d: &[u8], fifth: bool) -> Vec<(u16, u16)> {
    if fifth {
        let pairs = d.chunks_exact(4).map(|e| (u16::from_le_bytes([e[2], e[3]]), u16::from_le_bytes([e[0], e[1]])));
        return pairs.take_while(|p| p.1 != 0xFFFF).collect();
    }
    let list = d.chunks_exact(2).map(|e| u16::from_le_bytes([e[0], e[1]])).take_while(|v| *v != 0xFFFF);
    list.map(|v| (v >> 9, v & 0x1FF)).collect()
}

pub fn read(rom: &Rom, files: &Files, texts: &mut Texts, code: &Code, pair: Pair, out: &mut Dataset) -> Index {
    let index = Index::read(files, texts, code, pair);
    types(&index, code, pair, out);
    moves(files, texts, &index, pair, out);
    abilities(texts, &index, out);
    items(rom, files, texts, code, &index, pair, out);
    pokemon(rom, files, texts, code, &index, pair, out);
    index
}

fn types(index: &Index, code: &Code, pair: Pair, out: &mut Dataset) {
    let count = index.types.len();
    let mut against: HashMap<(u8, u8), f64> = HashMap::new();
    if pair.fifth() {
        // One byte for each pair; Normal comes first.
        let Some(d) = code.find(&[4, 4, 4, 4, 4, 2, 4, 0, 2, 4, 4, 4, 4, 4, 4, 4, 4]) else {
            out.notes.push("Die Typentabelle wurde nicht gefunden.".into());
            return;
        };
        for (i, v) in d.iter().take(count * count).enumerate() {
            against.insert(((i / count) as u8, (i % count) as u8), *v as f64 / 4.0);
        }
    } else {
        // Attacker, defender, factor; the last two for ghosts are behind a mark.
        let Some(d) = code.find(&[0, 5, 5, 0, 8, 5]) else {
            out.notes.push("Die Typentabelle wurde nicht gefunden.".into());
            return;
        };
        for e in d.chunks_exact(3).take_while(|e| e[0] != 0xFF).filter(|e| e[0] != 0xFE) {
            against.insert((e[0], e[1]), e[2] as f64 / 10.0);
        }
    }
    for (t, name) in index.types.iter().enumerate() {
        let row: Map<String, Value> =
            (0..count).map(|d| (format!("type/{d}"), json!(against.get(&(t as u8, d as u8)).copied().unwrap_or(1.0)))).collect();
        out.add("types", format!("type/{t}"), name, json!({"number": t, "attack_factors": row}));
    }
}

const FOURTH_TARGETS: [(u16, &str); 12] = [
    (0, "selected"), (1, "depends"), (2, "random"), (4, "both_foes"), (8, "foes_and_ally"), (0x10, "user"), (0x20, "user_field"),
    (0x40, "field"), (0x80, "foes_field"), (0x100, "ally"), (0x200, "user_or_ally"), (0x400, "selected_foe"),
];
const FIFTH_TARGETS: [&str; 14] = [
    "selected", "user_or_ally", "ally", "selected_foe", "foes_and_ally", "both_foes", "user_team", "user", "all", "random",
    "field", "foes_field", "user_field", "depends",
];

/// What a move does or allows, bit by bit
const FOURTH_FLAGS: [&str; 6] = ["contact", "protect", "magic_coat", "snatch", "mirror_move", "kings_rock"];
const FIFTH_FLAGS: [&str; 14] = [
    "contact", "charge", "recharge", "protect", "magic_coat", "snatch", "mirror_move", "punch", "sound", "gravity", "defrost", "distance",
    "heal", "ignores_substitute",
];

fn flags(names: &[&'static str], bits: u32) -> Value {
    names.iter().enumerate().filter(|(i, _)| bits >> i & 1 != 0).map(|(_, n)| *n).collect()
}

/// An accuracy above 100 or of 0 means that the attack cannot miss.
fn accuracy(v: u8) -> Value {
    if (1..=100).contains(&v) { json!(v) } else { Value::Null }
}

fn category(names: [&str; 3], number: u8) -> Value {
    json!(names.get(number as usize))
}

fn moves(files: &Files, texts: &mut Texts, index: &Index, pair: Pair, out: &mut Dataset) {
    let count = index.moves.len().min(files.moves.len());
    let texts_at = index.files.get("moves").and_then(|f| f.checked_sub(1)).filter(|f| texts.file(0, *f).len() == index.moves.len());
    for i in 1..count {
        let d = files.moves[i];
        let at = |k: usize| d.get(k).copied().unwrap_or(0);
        let mut v = if pair.fifth() {
            let stats = ["", "attack", "defense", "special_attack", "special_defense", "speed", "accuracy", "evasion", "all"];
            let changes: Vec<Value> = (0..3)
                .filter(|k| at(21 + k) != 0)
                .map(|k| json!({"stat": stats.get(at(21 + k) as usize), "stages": at(24 + k) as i8, "chance": if at(27 + k) == 0 { 100 } else { at(27 + k) }}))
                .collect();
            let mut v = json!({
                "type": type_id(at(0)), "category": category(["status", "physical", "special"], at(2)), "power": at(3), "accuracy": accuracy(at(4)),
                "pp": at(5), "priority": at(6) as i8, "target": FIFTH_TARGETS.get(at(20) as usize),
                "effect": u16::from_le_bytes([at(16), at(17)]), "stat_changes": changes,
                "flags": flags(&FIFTH_FLAGS, d.u32_at(32).unwrap_or(0)),
            });
            if at(7) != 0 {
                v["hits"] = json!([at(7) & 15, at(7) >> 4]);
            }
            let status = u16::from_le_bytes([at(8), at(9)]);
            if status != 0 {
                v["condition"] = json!(status);
                v["effect_chance"] = json!(at(10));
            }
            for (k, name) in [(14, "critical_stage"), (15, "flinch_chance"), (18, "drain_percent"), (19, "heal_percent")] {
                if at(k) != 0 {
                    v[name] = if k >= 18 { json!(at(k) as i8) } else { json!(at(k)) };
                }
            }
            v
        } else {
            let target = u16::from_le_bytes([at(8), at(9)]);
            json!({
                "type": type_id(at(4)), "category": category(["physical", "special", "status"], at(2)), "power": at(3), "accuracy": accuracy(at(5)),
                "pp": at(6), "priority": at(10) as i8, "target": FOURTH_TARGETS.iter().find(|t| t.0 == target).map(|t| t.1),
                "effect": u16::from_le_bytes([at(0), at(1)]), "effect_chance": at(7), "flags": flags(&FOURTH_FLAGS, at(11) as u32),
            })
        };
        v["number"] = json!(i);
        v["description"] = json!(texts_at.and_then(|f| texts.get((0, f, i))));
        out.add("moves", format!("move/{i}"), index.moves[i].clone(), v);
    }
}

fn abilities(texts: &Texts, index: &Index, out: &mut Dataset) {
    let Some(&file) = index.files.get("abilities") else { return };
    // Behind the names, and in older games behind the same names in capitals
    let count = index.abilities.len();
    let long = |f: &usize| {
        let l = texts.file(0, *f);
        l.len() == count && l[1..].iter().map(|t| t.len()).sum::<usize>() > 20 * count
    };
    let described = (file + 1..file + 4).find(long);
    for (i, name) in index.abilities.iter().enumerate().skip(1) {
        out.add("abilities", format!("ability/{i}"), name, json!({"number": i, "description": described.and_then(|f| texts.get((0, f, i)))}));
    }
}

const POCKETS: [&str; 8] = ["items", "medicine", "balls", "machines", "berries", "mail", "battle_items", "key_items"];

/// Values and graphic of each item in the fourth generation; the program lists them.
fn item_table(rom: &Rom, code: &Code, count: usize) -> Vec<(usize, usize)> {
    let icons = rom.find_role("itemtool/itemdata/item_icon.narc").and_then(|i| narc(rom.data(i)).ok()).unwrap_or_default();
    let is = |i: usize, magic: &[u8]| icons.get(i).is_some_and(|m| m.starts_with(magic) || m.get(5..9) == Some(magic));
    let word = |e: &[u8], k: usize| u16::from_le_bytes([e[2 * k], e[2 * k + 1]]) as usize;
    let valid = |e: &[u8]| word(e, 0) < 1000 && is(word(e, 1), b"RGCN") && is(word(e, 2), b"RLCN");
    let Some((d, n)) = code.table(8, valid).filter(|t| t.1 + 40 > count) else { return Vec::new() };
    d.chunks_exact(8).take(n).map(|e| (word(e, 0), word(e, 1))).collect()
}

fn items(rom: &Rom, files: &Files, texts: &Texts, code: &Code, index: &Index, pair: Pair, out: &mut Dataset) {
    let fifth = pair.fifth();
    let table = if fifth { Vec::new() } else { item_table(rom, code, index.items.len()) };
    if !fifth && table.is_empty() {
        out.notes.push("Die Werte der Items wurden nicht gefunden.".into());
    }
    let described = index.files.get("items").and_then(|f| f.checked_sub(1)).filter(|f| texts.file(0, *f).len() == index.items.len());
    let teaches: HashMap<u16, u16> = index.machines.iter().enumerate().map(|(i, m)| (index.machine_item(fifth, i), *m)).collect();
    for (i, name) in index.items.iter().enumerate().skip(1) {
        // Unused numbers are called "???".
        if name.trim().is_empty() || name.chars().all(|c| matches!(c, '?' | '-' | '―' | ' ')) {
            continue;
        }
        let values = if fifth { Some(i) } else { table.get(i).map(|t| t.0) };
        let mut v = json!({"number": i});
        if let Some(d) = values.and_then(|n| files.items.get(n)).filter(|d| d.len() > 12) {
            let packed = u16::from_le_bytes([d[8], d[9]]);
            // Later games store a tenth of the price.
            let price = u16::from_le_bytes([d[0], d[1]]) as u32 * if fifth { 10 } else { 1 };
            v["price"] = json!(price);
            v["pocket"] = json!(if fifth { fifth_pocket(packed) } else { POCKETS.get((packed >> 7 & 15) as usize).copied().unwrap_or("") });
            v["held_effect"] = json!(d[2]);
            v["parameter"] = json!(d[3]);
            v["fling_power"] = json!(d[6]);
            v["use_in_field"] = json!(d[10] != 0);
            v["use_in_battle"] = json!(d[11] != 0);
        }
        if let Some(m) = teaches.get(&(i as u16)) {
            v["teaches"] = move_id(*m);
        }
        v["description"] = json!(described.and_then(|f| texts.get((0, f, i))));
        out.add("items", format!("item/{i}"), name.clone(), v);
    }
}

fn fifth_pocket(packed: u16) -> &'static str {
    ["items", "medicine", "machines", "berries", "key_items"].get((packed >> 7 & 15) as usize).copied().unwrap_or("")
}

const GROWTH: [&str; 6] = ["medium_fast", "erratic", "fluctuating", "medium_slow", "fast", "slow"];
const EGG_GROUPS: [&str; 16] = [
    "", "monster", "water_1", "bug", "flying", "ground", "fairy", "plant", "humanshape", "water_3", "mineral", "indeterminate", "water_2",
    "ditto", "dragon", "none",
];

/// One evolution. The numbers of the methods moved by one when the fifth
/// generation added a trade for each other.
fn evolution(method: u16, parameter: u16, to: u16, fifth: bool) -> Option<Value> {
    let m = if fifth || method < 7 { method } else { method + 1 };
    let level = |v: Value| {
        let mut v = v;
        v["method"] = json!("level");
        if parameter > 1 && !matches!(m, 19..=22) {
            v["level"] = json!(parameter);
        }
        v
    };
    let item = || item_id(parameter);
    let mut v = match m {
        1 => json!({"method": "friendship"}),
        2 => json!({"method": "friendship", "time": "day"}),
        3 => json!({"method": "friendship", "time": "night"}),
        4 => level(json!({})),
        5 => json!({"method": "trade"}),
        6 => json!({"method": "trade", "item": item()}),
        // Karrablast and Shelmet
        7 => json!({"method": "trade", "with": pokemon_id(if to == 589 { 616 } else { 588 })}),
        8 => json!({"method": "item", "item": item()}),
        9 => level(json!({"condition": "attack_above_defense"})),
        10 => level(json!({"condition": "attack_equals_defense"})),
        11 => level(json!({"condition": "attack_below_defense"})),
        12 | 13 => level(json!({"condition": if m == 12 { "personality_low" } else { "personality_high" }})),
        14 => level(json!({"condition": "ninjask"})),
        15 => level(json!({"condition": "free_place_in_party"})),
        16 => json!({"method": "beauty", "beauty": parameter}),
        17 | 18 => json!({"method": "item", "item": item(), "gender": if m == 17 { "male" } else { "female" }}),
        19 | 20 => level(json!({"held_item": item(), "time": if m == 19 { "day" } else { "night" }})),
        21 => level(json!({"knows_move": move_id(parameter)})),
        22 => level(json!({"with": pokemon_id(parameter as usize)})),
        23 | 24 => level(json!({"gender": if m == 23 { "male" } else { "female" }})),
        25 => level(json!({"condition": "electric_field"})),
        26 => level(json!({"condition": "moss_rock"})),
        27 => level(json!({"condition": "ice_rock"})),
        _ => return None,
    };
    v["to"] = pokemon_id(to as usize);
    Some(v)
}

/// Attacks that people teach: for each group of bits the attacks in order
fn tutors(code: &Code, rom: &Rom, pair: Pair) -> (Vec<Vec<u16>>, Vec<u8>, usize) {
    match pair {
        Pair::DiamondPearl => Default::default(),
        Pair::Platinum => {
            // Attack, costs in four colors, place; the bits of all Pokémon follow.
            let valid = |e: &[u8]| (1..468).contains(&u16::from_le_bytes([e[0], e[1]])) && e[2..6].iter().all(|c| *c <= 8) && e[2..6].iter().map(|c| *c as u32).sum::<u32>() >= 4 && e[6..8] == [0, 0] && e[8] < 3 && e[9..12] == [0, 0, 0];
            let Some((d, n)) = code.table(12, valid).filter(|t| (30..60).contains(&t.1)) else { return Default::default() };
            let moves = d.chunks_exact(12).take(n).map(|e| u16::from_le_bytes([e[0], e[1]])).collect();
            (vec![moves], d[12 * n..].iter().copied().take(5 * 505).collect(), 5)
        }
        Pair::HeartGoldSoulSilver => {
            // Attack, price, place; the bits are a file of their own.
            let moves = code.find(&[0x23, 0x01, 0x28, 0x00, 0xBD, 0x00]).map(|d| d.chunks_exact(4).take(52).map(|e| u16::from_le_bytes([e[0], e[1]])).collect());
            let bits = rom.files.iter().position(|f| f.path.ends_with("waza_oshie.bin")).map(|i| rom.data(i).to_vec());
            (moves.into_iter().collect(), bits.unwrap_or_default(), 8)
        }
        // The values of the Pokémon hold the bits.
        Pair::BlackWhite => (vec![vec![520, 519, 518, 338, 307, 308, 434]], Vec::new(), 0),
        Pair::Black2White2 => {
            let mut lists = vec![vec![520, 519, 518, 338, 307, 308, 434]];
            if let Some(d) = code.find_words(&[450, 0, 2, 0]) {
                let all: Vec<u16> = d.chunks_exact(12).take_while(|e| (1..560).contains(&u16::from_le_bytes([e[0], e[1]])) && e[2..4] == [0, 0]).map(|e| u16::from_le_bytes([e[0], e[1]])).collect();
                let mut from = 0;
                for n in [15, 17, 13, 15] {
                    lists.push(all.get(from..from + n).unwrap_or(&[]).to_vec());
                    from += n;
                }
            }
            (lists, Vec::new(), 0)
        }
    }
}

/// Egg moves of the older games: marks with the number of the Pokémon, each
/// followed by attacks
fn old_eggs(d: &[u8]) -> HashMap<usize, Vec<u16>> {
    const MARK: u16 = 20_000;
    let mut out: HashMap<usize, Vec<u16>> = HashMap::new();
    let mut who = 0;
    for v in d.chunks_exact(2).map(|e| u16::from_le_bytes([e[0], e[1]])).take_while(|v| *v != 0xFFFF).take(8000) {
        if v > MARK {
            who = (v - MARK) as usize;
        } else {
            out.entry(who).or_default().push(v);
        }
    }
    out
}

/// Text files with one line for each Pokémon, the first of each kind in the
/// language of the game
struct Dex {
    texts: Vec<usize>,
    category: Option<usize>,
    height: Option<usize>,
    weight: Option<usize>,
}

impl Dex {
    fn find(texts: &Texts, last: usize) -> Self {
        let many = |f: usize| texts.file(0, f).len() > last;
        let all: Vec<usize> = (0..1000).filter(|f| many(*f)).collect();
        let line = |f: usize, n: usize| texts.file(0, f).get(n).map_or("", |t| t.trim());
        // All Pokémon have an entry of several lines.
        let long = |f: &&usize| (1..=last).all(|n| line(**f, n).matches('\n').count() >= 1) && line(**f, 0).is_empty();
        let unit = |unit: &str| all.iter().copied().find(|f| line(*f, 0).contains('?') && line(*f, 1).ends_with(unit) && line(*f, 1).starts_with(|c: char| c.is_ascii_digit()));
        Self {
            texts: all.iter().filter(long).copied().take(2).collect(),
            category: all.iter().copied().find(|f| line(*f, 0).contains("????") && !line(*f, 1).contains(|c: char| c.is_ascii_digit())),
            height: unit("m").or_else(|| unit("\"")),
            weight: unit("kg").or_else(|| unit("lbs.")),
        }
    }
}

/// "0,7 m" as a number
fn metric(text: &str, unit: &str) -> Option<f64> {
    text.trim().strip_suffix(unit)?.trim().replace(',', ".").parse().ok()
}

fn pokemon(rom: &Rom, files: &Files, texts: &mut Texts, code: &Code, index: &Index, pair: Pair, out: &mut Dataset) {
    let (fifth, last) = (pair.fifth(), last_pokemon(pair));
    let (tutors, tutor_bits, stride) = tutors(code, rom, pair);
    let old = if fifth { HashMap::new() } else { files.eggs.first().copied().or_else(|| code.find(&[0x21, 0x4E, 0x71, 0x00])).map(old_eggs).unwrap_or_default() };
    let eggs = |n: usize| -> Vec<Value> {
        if fifth {
            return files.eggs.get(n).map(|d| words(d.get(2..).unwrap_or(&[]), d.len() / 2)).unwrap_or_default().into_iter().map(move_id).collect();
        }
        old.get(&n).into_iter().flatten().map(|m| move_id(*m)).collect()
    };
    if old.is_empty() && !fifth || fifth && files.eggs.is_empty() {
        out.notes.push("Die Ei-Attacken wurden nicht gefunden.".into());
    }
    if index.machines.is_empty() {
        out.notes.push("Die Liste der TMs und VMs wurde nicht gefunden.".into());
    }
    let dex = Dex::find(texts, last);
    // Two editions share a list of files, in the order of their names.
    let second = matches!(rom.code.get(..3), Some("APA" | "IPG" | "IRA" | "IRD"));
    let entry = dex.texts.get(usize::from(second)).or(dex.texts.first()).copied();
    let bit = |bits: &[u8], i: usize| bits.get(i / 8).is_some_and(|b| b >> (i % 8) & 1 != 0);
    // What the usual form and all others with own values have
    let values = |i: usize| -> Option<Map<String, Value>> {
        let d = *files.personal.get(i)?;
        let at = |k: usize| d.get(k).copied().unwrap_or(0);
        let word = |k: usize| d.u16_at(k).unwrap_or(0);
        let effort: Map<String, Value> = ["hp", "attack", "defense", "speed", "special_attack", "special_defense"]
            .iter()
            .enumerate()
            .filter(|(k, _)| word(10) >> (2 * k) & 3 != 0)
            .map(|(k, s)| (s.to_string(), json!(word(10) >> (2 * k) & 3)))
            .collect();
        let held: &[(usize, u32)] = if fifth { &[(12, 50), (14, 5), (16, 1)] } else { &[(12, 50), (14, 5)] };
        let same = held.iter().all(|h| word(h.0) == word(12)) && word(12) != 0;
        let items: Vec<Value> = if same {
            vec![json!({"item": item_id(word(12)), "chance": 100})]
        } else {
            held.iter().filter(|h| word(h.0) != 0).map(|(k, c)| json!({"item": item_id(word(*k)), "chance": c})).collect()
        };
        // The place of the remaining values
        let (gender, abilities, bits) = if fifth { (18, 24, 40) } else { (16, 22, 28) };
        let mut groups = vec![EGG_GROUPS[at(gender + 4) as usize & 15], EGG_GROUPS[at(gender + 5) as usize & 15]];
        groups.dedup();
        let mut own = vec![ability_id(at(abilities)), ability_id(at(abilities + 1))];
        own.retain(|a| !a.is_null());
        own.dedup();
        let machine_bits = d.get(bits..).unwrap_or(&[]);
        let machines = (0..index.machines.len()).filter(|i| bit(machine_bits, *i));
        let mut taught: Vec<Value> = Vec::new();
        for (g, list) in tutors.iter().enumerate() {
            let bits = if fifth { d.get(56 + 4 * g..).unwrap_or(&[]) } else { tutor_bits.get(tutor_place(i) * stride..(tutor_place(i) + 1) * stride).unwrap_or(&[]) };
            taught.extend(list.iter().enumerate().filter(|(k, _)| bit(bits, *k)).map(|(_, m)| move_id(*m)));
        }
        let mut v = json!({
            "stats": {"hp": at(0), "attack": at(1), "defense": at(2), "speed": at(3), "special_attack": at(4), "special_defense": at(5)},
            "types": if at(6) == at(7) { vec![type_id(at(6))] } else { vec![type_id(at(6)), type_id(at(7))] },
            "abilities": own, "catch_rate": at(8), "base_experience": if fifth { word(34) } else { at(9) as u16 }, "effort": effort, "held_items": items,
            "female_percent": match at(gender) { 0xFF => Value::Null, 0xFE => json!(100.0), 0 => json!(0.0), v => json!(((v as f64 + 1.0) / 256.0 * 1000.0).round() / 10.0) },
            "hatch_cycles": at(gender + 1), "friendship": at(gender + 2), "growth": GROWTH.get(at(gender + 3) as usize), "egg_groups": groups,
            "level_moves": index.learned.get(i).into_iter().flatten().map(|(l, m)| json!({"level": l, "move": move_id(*m)})).collect::<Vec<_>>(),
            "machine_moves": machines.map(|i| json!({"item": item_id(index.machine_item(fifth, i)), "move": move_id(index.machines[i])})).collect::<Vec<_>>(),
        });
        if fifth {
            v["hidden_ability"] = ability_id(at(26));
            v["dex"] = json!({"height_m": word(36) as f64 / 10.0, "weight_kg": word(38) as f64 / 10.0});
        }
        if !tutors.is_empty() {
            v["tutor_moves"] = taught.into();
        }
        let evolutions = files.evolutions.get(i).map_or(&[][..], |d| d).chunks_exact(6).take(7);
        v["evolutions"] = evolutions.filter_map(|e| evolution(u16::from_le_bytes([e[0], e[1]]), u16::from_le_bytes([e[2], e[3]]), u16::from_le_bytes([e[4], e[5]]), fifth)).collect();
        match v {
            Value::Object(m) => Some(m),
            _ => None,
        }
    };
    for n in 1..=last {
        let Some(mut v) = values(n) else { continue };
        v.insert("number".into(), json!(n));
        v.insert("german".into(), json!(species::GERMAN[n - 1]));
        v.insert("egg_moves".into(), eggs(n).into());
        if let Some(forms) = index.forms.get(&n).filter(|f| !f.is_empty()) {
            // Only what differs from the usual form
            let own = |(k, i): (usize, &usize)| {
                let mut f = values(*i)?;
                f.retain(|key, x| v.get(key) != Some(x));
                f.insert("form".into(), json!(k + 1));
                Some(Value::Object(f))
            };
            let list: Vec<Value> = forms.iter().enumerate().filter_map(own).collect();
            v.insert("forms".into(), list.into());
        }
        if fifth && let Some(count) = files.personal[n].get(32).filter(|c| **c > 1) {
            v.insert("form_count".into(), json!(count));
        }
        let line = |f: Option<usize>| f.and_then(|f| texts.get((0, f, n))).map(str::trim).filter(|t| !t.is_empty());
        let mut page = v.remove("dex").unwrap_or_else(|| json!({}));
        (page["category"], page["text"]) = (json!(line(dex.category)), json!(line(entry)));
        if let Some(t) = line(dex.height) {
            page["height"] = json!(t);
            page["height_m"] = json!(metric(t, "m"));
        }
        if let Some(t) = line(dex.weight) {
            page["weight"] = json!(t);
            page["weight_kg"] = json!(metric(t, "kg"));
        }
        v.insert("dex".into(), page);
        out.add("pokemon", format!("pokemon/{n}"), index.pokemon.get(n).cloned().unwrap_or_default(), Value::Object(v));
    }
}

/// Place in the bits of the tutors: the egg and its broken variant are missing.
fn tutor_place(values: usize) -> usize {
    if values > 495 { values - 3 } else { values.saturating_sub(1) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attacks_and_levels_are_split() {
        assert_eq!(learned(&[0x21, 0x02, 0x2D, 0x06, 0xFF, 0xFF, 1, 1], false), [(1, 33), (3, 45)]);
        assert_eq!(learned(&[33, 0, 1, 0, 45, 0, 3, 0, 0xFF, 0xFF, 0xFF, 0xFF], true), [(1, 33), (3, 45)]);
    }

    #[test]
    fn evolutions_have_the_same_form_in_both_generations() {
        assert_eq!(evolution(7, 84, 78, false), Some(json!({"method": "item", "item": "item/84", "to": "pokemon/78"})));
        assert_eq!(evolution(8, 84, 78, true), evolution(7, 84, 78, false));
        assert_eq!(evolution(4, 16, 2, true), Some(json!({"method": "level", "level": 16, "to": "pokemon/2"})));
        assert_eq!(evolution(0, 0, 0, true), None);
    }

    #[test]
    fn egg_moves_follow_their_pokemon() {
        let list = [20_001u16, 113, 130, 20_004, 7, 0xFFFF, 9].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>();
        assert_eq!(old_eggs(&list), HashMap::from([(1, vec![113, 130]), (4, vec![7])]));
        assert_eq!((metric("6,9 kg", "kg"), metric("  0.7m", "m"), metric("2'04\"", "m")), (Some(6.9), Some(0.7), None));
    }
}
