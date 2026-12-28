//! Values of Pokémon, moves, items, abilities, types, trainers and wild
//! Pokémon. All tables are found by known values or by what they consist of.

use super::dialog;
use super::gallery::{self, Order};
use super::rom::Rom;
use super::text;
use crate::bytes::Bytes;
use crate::gamedata::Dataset;
use crate::species;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};

/// Places in the tables of Pokémon, including unused ones
const POKEMON: usize = 412;
const MOVES: usize = 355;
const MACHINES: usize = 58;

/// What scripts and maps need to name things
pub struct Index {
    order: Option<Order>,
    pub items: usize,
    /// Ids of the trainers by their number in the cartridge
    pub trainers: Vec<String>,
}

impl Index {
    #[cfg(test)]
    pub fn empty() -> Self {
        Self { order: None, items: 0, trainers: Vec::new() }
    }

    pub fn pokemon(&self, place: usize) -> Value {
        match self.number(place) {
            Some(n) => json!(format!("pokemon/{n}")),
            None => Value::Null,
        }
    }

    /// The other forms of Unown are not in the order.
    pub fn number(&self, place: usize) -> Option<usize> {
        self.order.as_ref()?.number(place).or((413..440).contains(&place).then_some(201))
    }

    pub fn item(&self, n: usize) -> Value {
        if n > 0 && n < self.items { json!(format!("item/{n}")) } else { Value::Null }
    }
}

pub fn move_id(n: usize) -> Value {
    if n > 0 && n < MOVES { json!(format!("move/{n}")) } else { Value::Null }
}

fn ability_id(n: u8) -> Value {
    json!(format!("ability/{n}"))
}

fn type_id(n: u8) -> Value {
    json!(format!("type/{n}"))
}

/// The first place where the bytes occur at a multiple of `step`
fn find(rom: &Rom, bytes: &[u8], step: usize) -> Option<usize> {
    let d = &rom.data;
    (0..d.len().checked_sub(bytes.len())?).step_by(step).find(|&o| d[o] == bytes[0] && d[o..].starts_with(bytes))
}

fn words(list: &[u16]) -> Vec<u8> {
    list.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// Names with a fixed amount of space
fn names(rom: &Rom, size: usize, least: usize, most: usize) -> Option<usize> {
    text::lists(rom, size, least).into_iter().find(|l| l.1 <= most).map(|l| l.0)
}

/// Lists of `count` names with 13 letters, the first of which is only a dash
/// for "none"
fn dashed(rom: &Rom, count: usize) -> Vec<usize> {
    const DASH: u8 = 0xAE;
    let d = &rom.data;
    let end = |o: usize| d.get(o..o + 13).and_then(|e| e.iter().position(|b| *b == 0xFF)).filter(|n| *n > 0);
    let none = |o: &usize| d[*o] == DASH && end(*o).is_some_and(|n| d[*o..o + n].iter().all(|b| *b == DASH));
    let named = |o: usize| end(o).is_some_and(|n| d[o..o + n].iter().all(|b| text::character(*b).is_some()));
    (0x200..d.len()).filter(none).filter(|o| (1..count).all(|k| named(o + 13 * k))).collect()
}

fn name(rom: &Rom, table: Option<usize>, size: usize, k: usize) -> String {
    table.and_then(|t| dialog::read(rom, t + size * k)).unwrap_or_default()
}

fn pointed(rom: &Rom, at: usize) -> Option<String> {
    dialog::read(rom, rom.follow(at).ok()?)
}

pub fn read(rom: &Rom, out: &mut Dataset) -> Index {
    let order = Order::read(rom).ok();
    let mut index = Index { order, items: 0, trainers: Vec::new() };
    let items = items(rom, out, &mut index);
    let machines = machines(rom, items);
    for (item, m) in &machines {
        if let Some(r) = out.get_mut(&format!("item/{item}")) {
            r.value["teaches"] = move_id(*m);
        }
    }
    moves(rom, out);
    types(rom, out);
    abilities(rom, out);
    pokemon(rom, out, &index, &machines);
    trainers(rom, out, &mut index);
    encounters(rom, out, &index);
    index
}

const POCKETS: [&str; 5] = ["items", "balls", "machines", "berries", "key_items"];
const POCKETS_KANTO: [&str; 5] = ["items", "key_items", "balls", "machines", "berries"];

/// Every item knows its own number.
fn items(rom: &Rom, out: &mut Dataset, index: &mut Index) -> Option<usize> {
    const SIZE: usize = 44;
    let d = &rom.data;
    let word = |o: usize| d.u16_at(o).unwrap_or(0) as usize;
    let numbered = |o: usize, k: usize| word(o + SIZE * k + 14) == k && rom.follow(o + SIZE * k + 20).is_ok();
    let table = (0..d.len()).step_by(4).find(|&o| word(o + SIZE + 14) == 1 && (0..40).all(|k| numbered(o, k)))?;
    let count = (0..600).take_while(|k| rom.follow(table + SIZE * k + 20).is_ok()).count();
    index.items = count;
    // The third pocket holds the machines in Hoenn, and the balls in Kanto.
    let kanto = d.get(table + SIZE * 4 + 26) == Some(&3);
    let pictures = gallery::shared_icons(rom);
    for k in 1..count {
        let e = &d[table + SIZE * k..][..SIZE];
        // Unused numbers repeat the entry without a number.
        if word(table + SIZE * k + 14) != k {
            continue;
        }
        let title = dialog::read(rom, table + SIZE * k).unwrap_or_default();
        let address = |i: usize| e.u32_at(i).is_ok_and(|v| v != 0);
        let picture = pictures.get(k).map(|p| format!("item/{p}"));
        out.add("items", format!("item/{k}"), title, json!({
            "number": k, "price": e.u16_at(16).unwrap_or(0), "held_effect": e[18], "parameter": e[19],
            "description": pointed(rom, table + SIZE * k + 20),
            "pocket": (e[26] as usize).checked_sub(1).and_then(|p| if kanto { POCKETS_KANTO } else { POCKETS }.get(p).copied()),
            "use_in_field": address(28), "use_in_battle": address(36), "picture": picture,
        }));
    }
    Some(table)
}

/// Items and moves of the machines; they start with TM01.
fn machines(rom: &Rom, items: Option<usize>) -> Vec<(usize, usize)> {
    let Some(table) = find(rom, &words(&[264, 337, 352, 347]), 2) else { return Vec::new() };
    let first = 289;
    let list = rom.u16s(table, MACHINES).unwrap_or_default();
    if items.is_none() { Vec::new() } else { list.into_iter().enumerate().map(|(i, m)| (first + i, m as usize)).collect() }
}

fn moves(rom: &Rom, out: &mut Dataset) {
    const SIZE: usize = 12;
    let d = &rom.data;
    // Pound and Karate Chop
    let table = (12..d.len().saturating_sub(SIZE * MOVES)).step_by(4).find(|&o| {
        d[o..].starts_with(&[0, 40, 0, 100, 35, 0, 0, 0]) && d[o + SIZE..].starts_with(&[43, 50, 1, 100, 25, 0, 0, 0])
    });
    let Some(table) = table.map(|t| t - SIZE) else { return };
    let titles = dashed(rom, MOVES).first().copied();
    let texts = descriptions(rom, MOVES - 1, 3);
    for k in 1..MOVES {
        let e = &d[table + SIZE * k..][..SIZE];
        let target = match e[6] {
            0 => "selected",
            1 => "depends",
            2 => "user_or_selected",
            4 => "random",
            8 => "both_foes",
            16 => "user",
            32 => "foes_and_ally",
            64 => "foes_field",
            _ => "",
        };
        let flags = ["contact", "protect", "magic_coat", "snatch", "mirror_move", "kings_rock"];
        let flags: Vec<&str> = flags.iter().enumerate().filter(|(i, _)| e[8] >> i & 1 != 0).map(|f| *f.1).collect();
        out.add("moves", format!("move/{k}"), name(rom, titles, 13, k), json!({
            "number": k, "effect": e[0], "power": e[1], "type": type_id(e[2]), "accuracy": e[3], "pp": e[4], "effect_chance": e[5],
            "target": target, "priority": e[7] as i8, "flags": flags, "description": texts.and_then(|t| pointed(rom, t + 4 * (k - 1))),
        }));
    }
}

/// The list of `count` addresses of descriptions. They are longer than names
/// and stand in the order of their addresses.
fn descriptions(rom: &Rom, count: usize, lines: usize) -> Option<usize> {
    let text = |i: usize| rom.place(rom.word(i)).and_then(|a| dialog::read(rom, a));
    let points = |i: usize| rom.place(rom.word(i)).is_some_and(|a| text::character(rom.data[a]).is_some());
    let fits = |t: &(usize, usize)| {
        let first = t.0 / 4;
        let good = |k: usize| text(first + k).is_some_and(|t| t.len() > 12 && t.matches('\n').count() <= lines);
        (0..count).step_by(7).all(good)
    };
    let lists = rom.tables(1, count, |i, _| points(i));
    lists.into_iter().filter(|t| t.1 < count + 40).find(fits).map(|t| t.0)
}

fn types(rom: &Rom, out: &mut Dataset) {
    const COUNT: usize = 18;
    // Seven bytes each: "NORMAL", "FIGHT". The table of factors follows it
    // or not, it starts with normal against rock and steel.
    let titles = names(rom, 7, COUNT, 40);
    let Some(mut at) = find(rom, &[0, 5, 5, 0, 8, 5, 10, 10, 5, 10, 11, 5], 1) else { return };
    let mut factors: HashMap<(u8, u8), f64> = HashMap::new();
    while let Some(&[a, b, f]) = rom.data.get(at..at + 3) {
        // Behind the first end are those that Foresight takes away.
        if a == 0xFF {
            break;
        }
        if a != 0xFE {
            factors.insert((a, b), f as f64 / 10.0);
        }
        at += 3;
    }
    for t in 0..COUNT as u8 {
        let row: Map<String, Value> =
            (0..COUNT as u8).map(|o| (format!("type/{o}"), json!(factors.get(&(t, o)).copied().unwrap_or(1.0)))).collect();
        // Only the type tells the two kinds of damage apart.
        let damage = if t < 9 { "physical" } else { "special" };
        out.add("types", format!("type/{t}"), name(rom, titles, 7, t as usize), json!({"number": t, "damage": damage, "attack_factors": row}));
    }
}

fn abilities(rom: &Rom, out: &mut Dataset) {
    const COUNT: usize = 78;
    // The names stand next to the addresses of the descriptions.
    let near = |t: usize| {
        let points = |o: usize| (0..COUNT).all(|k| rom.follow(o + 4 * k).is_ok_and(|a| dialog::read(rom, a).is_some_and(|t| !t.is_empty())));
        let start = (t + 13 * COUNT).div_ceil(4) * 4;
        (start..start + 64).step_by(4).find(|o| points(*o)).or_else(|| {
            let before = (t.saturating_sub(4 * COUNT + 64)) / 4 * 4;
            (before..t).step_by(4).find(|o| points(*o))
        })
    };
    let Some((titles, texts)) = dashed(rom, COUNT).into_iter().find_map(|t| Some((t, near(t)?))) else { return };
    for k in 1..COUNT {
        out.add("abilities", format!("ability/{k}"), name(rom, Some(titles), 13, k), json!({"number": k, "description": pointed(rom, texts + 4 * k)}));
    }
}

const EGG_GROUPS: [&str; 16] = [
    "", "monster", "water_1", "bug", "flying", "ground", "fairy", "plant", "humanshape", "water_3", "mineral", "indeterminate", "water_2", "ditto",
    "dragon", "none",
];
const GROWTH: [&str; 6] = ["medium_fast", "erratic", "fluctuating", "medium_slow", "fast", "slow"];
const COLORS: [&str; 10] = ["red", "blue", "yellow", "green", "black", "brown", "purple", "gray", "white", "pink"];
const STATS: [&str; 6] = ["hp", "attack", "defense", "speed", "special_attack", "special_defense"];

fn pokemon(rom: &Rom, out: &mut Dataset, index: &Index, machines: &[(usize, usize)]) {
    const SIZE: usize = 28;
    let d = &rom.data;
    // Bulbasaur, who comes second
    let Some(values) = find(rom, &[45, 49, 49, 45, 65, 65, 12, 3, 45, 64], 4).map(|a| a - SIZE) else { return };
    let titles = names(rom, 11, POKEMON, 500);
    let evolutions = evolutions(rom);
    let levels = level_moves(rom);
    let eggs = egg_moves(rom);
    let dex = Pokedex::find(rom);
    // Mew learns all machines.
    let known = (0..d.len().saturating_sub(8 * POKEMON)).step_by(4).find(|&t| {
        d[t..t + 8] == [0; 8] && d[t + 8 * 151..][..8] == [255, 255, 255, 255, 255, 255, 255, 3] && d[t + 80..t + 96] == [0; 16]
    });
    let tutors = Tutors::find(rom);
    for place in 1..POKEMON {
        let Some(n) = index.number(place) else { continue };
        let e = &d[values + SIZE * place..][..SIZE];
        let word = |i: usize| e.u16_at(i).unwrap_or(0) as usize;
        // Unown looks different for each letter.
        let look = if n == 201 { "201/a".to_owned() } else { n.to_string() };
        let mut value = json!({
            "number": n, "internal_number": place, "german": species::GERMAN.get(n - 1),
            "stats": STATS.iter().zip(e).map(|(k, v)| ((*k).to_owned(), json!(v))).collect::<Map<_, _>>(),
            "catch_rate": e[8], "base_experience": e[9], "hatch_cycles": e[17], "friendship": e[18],
            "growth": GROWTH.get(e[19] as usize), "safari_flee_rate": e[24], "color": COLORS.get(e[25] as usize & 127),
            "female_percent": match e[16] { 255 => Value::Null, 254 => json!(100.0), 0 => json!(0.0), v => json!((v as f64 + 1.0) / 2.56) },
            "cry": format!("cry/{n}"), "icon": format!("icon/{look}"), "pictures": [format!("sprite/{look}/front"), format!("sprite/{look}/back")],
        });
        let unique = |list: [u8; 2]| if list[0] == list[1] { vec![list[0]] } else { list.to_vec() };
        value["types"] = unique([e[6], e[7]]).into_iter().map(type_id).collect();
        value["abilities"] = unique([e[22], e[23]]).into_iter().filter(|a| *a != 0).map(ability_id).collect();
        value["egg_groups"] = unique([e[20], e[21]]).into_iter().filter_map(|g| EGG_GROUPS.get(g as usize)).map(|g| json!(g)).collect();
        // Two bits for each value
        let effort = STATS.iter().enumerate().map(|(i, k)| ((*k).to_owned(), word(10) >> (2 * i) & 3)).filter(|v| v.1 > 0);
        value["effort"] = effort.map(|(k, v)| (k, json!(v))).collect::<Map<_, _>>().into();
        value["held_items"] = match (word(12), word(14)) {
            (a, b) if a == b => vec![(a, 100)],
            (a, b) => vec![(a, 50), (b, 5)],
        }
        .into_iter()
        .filter(|i| i.0 != 0)
        .map(|(i, chance)| json!({"item": index.item(i), "chance": chance}))
        .collect();
        value["evolutions"] = evolutions.map_or(json!([]), |t| evolution(rom, t + 40 * place, index));
        value["level_moves"] = levels.and_then(|t| rom.follow(t + 4 * place).ok()).map_or(json!([]), |at| {
            let list = learned(rom, at).unwrap_or_default();
            list.into_iter().map(|(level, m)| json!({"level": level, "move": move_id(m)})).collect()
        });
        let bits = known.and_then(|t| d.get(t + 8 * place..t + 8 * place + 8));
        let learns = |i: usize| bits.is_some_and(|b| b[i / 8] >> (i % 8) & 1 != 0);
        value["machine_moves"] = machines.iter().enumerate().filter(|(i, _)| learns(*i)).map(|(_, (item, m))| json!({"item": index.item(*item), "move": move_id(*m)})).collect();
        value["tutor_moves"] = tutors.as_ref().map_or(Vec::new(), |t| t.list(rom, place)).into_iter().map(move_id).collect();
        value["egg_moves"] = eggs.get(&place).into_iter().flatten().map(|m| move_id(*m)).collect();
        if let Some(p) = &dex {
            value["dex"] = p.entry(rom, n);
        }
        if n == 386 {
            deoxys(rom, &mut value);
        }
        out.add("pokemon", format!("pokemon/{n}"), name(rom, titles, 11, place), value);
    }
}

/// The program replaces the values of Deoxys in all games but Ruby and
/// Sapphire.
fn deoxys(rom: &Rom, value: &mut Value) {
    let forms: [(&str, [u16; 6]); 3] = [
        ("attack", [50, 180, 20, 150, 180, 20]), ("defense", [50, 70, 160, 90, 70, 160]), ("speed", [50, 95, 90, 180, 95, 90]),
    ];
    let own = forms.iter().filter(|f| find(rom, &words(&f.1), 2).is_some());
    let forms: Vec<Value> = own
        .map(|(name, v)| json!({"form": name, "stats": STATS.iter().zip(v).map(|(k, v)| ((*k).to_owned(), json!(v))).collect::<Map<_, _>>()}))
        .collect();
    if !forms.is_empty() {
        value["forms"] = forms.into();
    }
}

/// Five ways for each Pokémon; Bulbasaur has one at level 16.
fn evolutions(rom: &Rom) -> Option<usize> {
    let mut first = words(&[4, 16, 2, 0]);
    first.resize(40, 0);
    first.extend(words(&[4, 32, 3, 0]));
    find(rom, &first, 4).map(|a| a - 40)
}

fn evolution(rom: &Rom, at: usize, index: &Index) -> Value {
    let list = (0..5).filter_map(|i| {
        let v = rom.u16s(at + 8 * i, 3).ok()?;
        let (kind, x, to) = (v[0], v[1], index.pokemon(v[2] as usize));
        let mut e = match kind {
            1 => json!({"method": "friendship"}),
            2 => json!({"method": "friendship", "time": "day"}),
            3 => json!({"method": "friendship", "time": "night"}),
            4 => json!({"method": "level", "level": x}),
            5 => json!({"method": "trade"}),
            6 => json!({"method": "trade", "item": index.item(x as usize)}),
            7 => json!({"method": "item", "item": index.item(x as usize)}),
            8..=14 => {
                let conditions = [
                    "attack_above_defense", "attack_equals_defense", "attack_below_defense", "personality_low", "personality_high", "ninjask",
                    "free_place_in_party",
                ];
                json!({"method": "level", "level": x, "condition": conditions[kind as usize - 8]})
            }
            15 => json!({"method": "beauty", "beauty": x}),
            _ => return None,
        };
        e["to"] = to;
        Some(e)
    });
    list.collect()
}

/// Level and move in one number each, up to 0xFFFF
fn learned(rom: &Rom, at: usize) -> Option<Vec<(u16, usize)>> {
    let mut out: Vec<(u16, usize)> = Vec::new();
    for k in 0..60 {
        let v = rom.data.u16_at(at + 2 * k).ok()?;
        if v == 0xFFFF {
            return Some(out);
        }
        let (level, m) = (v >> 9, (v & 511) as usize);
        if !(1..=100).contains(&level) || !(1..MOVES).contains(&m) || out.last().is_some_and(|l| l.0 > level) {
            return None;
        }
        out.push((level, m));
    }
    None
}

fn level_moves(rom: &Rom) -> Option<usize> {
    let fits = |i: usize, _: usize| rom.place(rom.word(i)).filter(|a| a % 2 == 0).and_then(|a| learned(rom, a)).is_some_and(|l| !l.is_empty());
    rom.tables(1, POKEMON, fits).into_iter().map(|t| t.0).next()
}

/// Lists that start with the number of the Pokémon plus 20000
fn egg_moves(rom: &Rom) -> BTreeMap<usize, Vec<usize>> {
    let mut out: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let word = |o: usize| rom.data.u16_at(o).unwrap_or(0) as usize;
    let good = |o: &usize| (1..=8).all(|k| (1..MOVES).contains(&word(o + 2 * k))) && word(o + 18) == 20004;
    let Some(mut at) = (0..rom.data.len()).step_by(2).filter(|o| word(*o) == 20001).find(good) else { return out };
    let mut who = 0;
    loop {
        match word(at) {
            0xFFFF => return out,
            v if v > 20000 => who = v - 20000,
            v if (1..MOVES).contains(&v) => out.entry(who).or_default().push(v),
            _ => return out,
        }
        at += 2;
    }
}

/// Teachers of moves. FireRed and LeafGreen have the first half of them.
struct Tutors {
    moves: Vec<usize>,
    known: usize,
}

impl Tutors {
    fn find(rom: &Rom) -> Option<Self> {
        let first = [5, 14, 25, 34, 38, 68, 69, 102, 118, 135, 138, 86, 153, 157, 164];
        let at = find(rom, &words(&first), 2)?;
        let count = if rom.data.u16_at(at + 30).ok()? == 223 { 30 } else { 15 };
        let moves = rom.u16s(at, count).ok()?.into_iter().map(usize::from).collect();
        // Who can learn them follows, one bit for each move.
        Some(Self { moves, known: at + 2 * count })
    }

    fn list(&self, rom: &Rom, place: usize) -> Vec<usize> {
        let bits = match self.moves.len() {
            30 => rom.data.u32_at(self.known + 4 * place).unwrap_or(0),
            _ => rom.data.u16_at(self.known + 2 * place).unwrap_or(0) as u32,
        };
        self.moves.iter().enumerate().filter(|(i, _)| bits >> i & 1 != 0).map(|m| *m.1).collect()
    }
}

/// Entries of the Pokédex by national number
struct Pokedex {
    table: usize,
    size: usize,
}

impl Pokedex {
    fn find(rom: &Rom) -> Option<Self> {
        let d = &rom.data;
        // 0.7 m and 6.9 kg, then 1.0 m and 13 kg
        let first = words(&[7, 69]);
        let second = words(&[10, 130]);
        (12..d.len() - 80).step_by(4).filter(|&o| d[o..].starts_with(&first) && rom.follow(o + 4).is_ok()).find_map(|o| {
            let size = [32, 36].into_iter().find(|s| d[o + s..].starts_with(&second))?;
            Some(Self { table: o - 12 - size, size })
        })
    }

    fn entry(&self, rom: &Rom, n: usize) -> Value {
        let at = self.table + self.size * n;
        let word = |o: usize| rom.data.u16_at(at + o).unwrap_or(0) as f64;
        // Ruby and Sapphire have two pages.
        let pages = [16, 20].into_iter().take(if self.size == 36 { 2 } else { 1 });
        let pages: Vec<String> = pages.filter_map(|o| pointed(rom, at + o)).filter(|t| !t.trim().is_empty()).collect();
        json!({
            "category": dialog::read(rom, at), "height_m": word(12) / 10.0, "weight_kg": word(14) / 10.0, "text": pages.join("\n\n"),
        })
    }
}

fn trainers(rom: &Rom, out: &mut Dataset, index: &mut Index) {
    const SIZE: usize = 40;
    let d = &rom.data;
    let fits = |i: usize, k: usize| {
        let head = rom.word(i).to_le_bytes();
        // The first entry stands for nobody and is empty.
        let team = (1..=6).contains(&rom.word(i + 8)) && rom.aligned(rom.word(i + 9)).is_some();
        head[0] < 4 && rom.word(i + 6) <= 1 && (team || k > 0 && rom.word(i + 8) == 0)
    };
    let Some(&(table, count)) = rom.tables(SIZE / 4, 100, fits).iter().max_by_key(|t| t.1) else { return };
    // Trainer 0 is nobody.
    let table = if rom.word(table / 4 - 2) == 0 && rom.word(table / 4 - 1) == 0 { table - SIZE } else { table };
    let count = count + 1;
    let highest = (1..count).map(|k| d[table + SIZE * k + 1]).max().unwrap_or(0) as usize;
    // The first two classes have the same name.
    let same = |o: usize| d.get(o..o + 13).is_some_and(|a| d.get(o + 13..o + 26) == Some(a));
    let classes = text::lists(rom, 13, highest + 1).into_iter().find(|c| c.1 < 200 && same(c.0)).map(|c| c.0);
    let money = money(rom);
    index.trainers = (0..count).map(|k| format!("trainer/{}/{k}", d.get(table + SIZE * k + 1).unwrap_or(&0))).collect();
    for k in 1..count {
        let at = table + SIZE * k;
        let e = &d[at..at + SIZE];
        let Ok(team) = rom.follow(at + 36) else { continue };
        let (own_moves, own_items) = (e[0] & 1 != 0, e[0] & 2 != 0);
        let size = if own_moves { 16 } else { 8 };
        let party: Vec<Value> = (0..e[32] as usize)
            .filter_map(|i| {
                let p = d.get(team + size * i..team + size * (i + 1))?;
                let word = |o: usize| p.u16_at(o).unwrap_or(0) as usize;
                let mut v = json!({"pokemon": index.pokemon(word(4)), "level": p[2], "iv": word(0) * 31 / 255});
                if own_items {
                    v["item"] = index.item(word(6));
                }
                if own_moves {
                    let from = if own_items { 8 } else { 6 };
                    v["moves"] = (0..4).map(|m| word(from + 2 * m)).filter(|m| *m != 0).map(move_id).collect();
                }
                Some(v)
            })
            .collect();
        let double = e.u32_at(24).unwrap_or(0) != 0;
        let level = party.last().and_then(|p| p["level"].as_u64()).unwrap_or(0);
        let reward = money.get(&e[1]).or(money.get(&0xFF)).map(|m| level * 4 * *m as u64 * if double { 2 } else { 1 });
        let class = name(rom, classes, 13, e[1] as usize);
        let who = dialog::read(rom, at + 4).unwrap_or_default();
        out.add("trainers", index.trainers[k].clone(), who, json!({
            "number": k, "class": class, "class_number": e[1], "battle": if double { "double" } else { "single" },
            "items": (0..4).map(|i| e.u16_at(16 + 2 * i).unwrap_or(0) as usize).filter(|i| *i != 0).map(|i| index.item(i)).collect::<Vec<_>>(),
            "reward": reward, "party": party, "picture": format!("trainer/{}", e[3]),
        }));
    }
}

/// Money for each class; the last entry is for all others.
fn money(rom: &Rom) -> HashMap<u8, u8> {
    let fits = |i: usize, _: usize| {
        let [class, money, a, b] = rom.word(i).to_le_bytes();
        a == 0 && b == 0 && class != 0 && (1..=60).contains(&money)
    };
    let lists = rom.tables(1, 30, fits);
    let entry = |t: &(usize, usize), k: usize| (rom.data[t.0 + 4 * k], rom.data[t.0 + 4 * k + 1]);
    let ends = |t: &(usize, usize)| (0..t.1).position(|k| entry(t, k).0 == 0xFF).filter(|k| *k >= 30);
    let unique = |t: &(usize, usize), n: usize| (0..n).map(|k| entry(t, k).0).collect::<std::collections::HashSet<_>>().len() == n;
    let found = lists.iter().find_map(|t| Some((t, ends(t)?)).filter(|(t, n)| unique(t, *n)));
    found.map_or_else(HashMap::new, |(t, n)| (0..=n).map(|k| entry(t, k)).collect())
}

/// How likely the places in the lists of wild Pokémon are
const LAND: [u8; 12] = [20, 20, 10, 10, 10, 10, 5, 5, 4, 4, 1, 1];
const WATER: [u8; 5] = [60, 30, 5, 4, 1];
const RODS: [(&str, usize, &[u8]); 3] = [("old_rod", 0, &[70, 30]), ("good_rod", 2, &[60, 20, 20]), ("super_rod", 5, &[40, 40, 15, 4, 1])];

fn encounters(rom: &Rom, out: &mut Dataset, index: &Index) {
    let info = |v: u32| v == 0 || rom.aligned(v).is_some_and(|a| rom.word(a / 4) < 256 && rom.aligned(rom.word(a / 4 + 1)).is_some());
    let fits = |i: usize, _: usize| {
        let list = [1, 2, 3, 4].map(|k| rom.word(i + k));
        rom.word(i) < 0x10000 && rom.word(i) & 0xFF < 60 && list.iter().any(|v| *v != 0) && list.iter().all(|v| info(*v))
    };
    let Some(&(table, count)) = rom.tables(5, 40, fits).iter().max_by_key(|t| t.1) else { return };
    // The games differ in how they turn the value into a chance.
    let most = if matches!(rom.code.get(..3), Some("BPR" | "BPG")) { 1600.0 } else { 2880.0 };
    let mut seen: HashMap<String, usize> = HashMap::new();
    for k in 0..count {
        let at = table + 20 * k;
        let map = format!("{}.{}", rom.data[at], rom.data[at + 1]);
        let mut areas = Vec::new();
        for (i, method) in ["grass", "water", "rock_smash", "fishing"].into_iter().enumerate() {
            let Ok(info) = rom.follow(at + 4 + 4 * i) else { continue };
            let Ok(list) = rom.follow(info + 4) else { continue };
            let value = rom.data[info];
            let rate = (value as f64 * 16.0 / most * 1000.0).round() / 10.0;
            let slots = |first: usize, chances: &[u8]| -> Vec<Value> {
                let slot = |(n, chance): (usize, &u8)| {
                    let e = rom.data.get(list + 4 * n..list + 4 * n + 4)?;
                    Some(json!({"pokemon": index.pokemon(e.u16_at(2).ok()? as usize), "min_level": e[0], "max_level": e[1], "chance": chance}))
                };
                (first..).zip(chances).filter_map(slot).collect()
            };
            let mut add = |method: &str, rate: Value, slots: Vec<Value>| areas.push(json!({"method": method, "time": null, "rate": rate, "rate_value": value, "slots": slots}));
            match method {
                "fishing" => RODS.iter().for_each(|(rod, first, chances)| add(rod, Value::Null, slots(*first, chances))),
                "grass" => add(method, json!(rate), slots(0, &LAND)),
                _ => add(method, json!(rate), slots(0, &WATER)),
            }
        }
        // One cave has several lists, of which the game chooses one.
        let n = seen.entry(map.clone()).or_default();
        *n += 1;
        let id = if *n == 1 { format!("encounters/{map}") } else { format!("encounters/{map}/{n}") };
        out.add("encounters", id, map.clone(), json!({"map": format!("map/{map}"), "areas": areas}));
    }
}
