//! Pokémon that are given, traded or fought at a fixed place, and shops. All of
//! this is in the program, where the tables are told by their contents.

use super::files::Files;
use super::tables::{Index, item_id, move_id, pokemon_id};
use super::texts::{SYSTEM, Texts};
use crate::bytes::Bytes;
use crate::cast::readable;
use crate::gamedata::Dataset;
use serde_json::{Value, json};

const STATS: [&str; 6] = ["hp", "attack", "defense", "special_attack", "special_defense", "speed"];
const NONE: u16 = 0xFFFF;

/// The longest run of rows that all fit, in any part of the program
fn table<'a>(files: &'a Files, size: usize, least: usize, fits: &dyn Fn(&[u8]) -> bool) -> Vec<&'a [u8]> {
    let mut best: Vec<&[u8]> = Vec::new();
    for (_, d) in &files.code {
        let mut at = 0;
        while at + size * least <= d.len() {
            let list: Vec<&[u8]> = d[at..].chunks_exact(size).take_while(|r| fits(r)).collect();
            // Rows of a table that starts earlier fit as well.
            at += if list.len() >= least { list.len() * size } else { 4 };
            if list.len() >= least && list.len() > best.len() {
                best = list;
            }
        }
    }
    best
}

fn word(e: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([e[at], e[at + 1]])
}

/// Values from 0 to 31, everything else is up to chance.
fn values(e: &[u8]) -> Value {
    let fixed: serde_json::Map<String, Value> = STATS.iter().zip(e).filter(|(_, v)| **v <= 31).map(|(s, v)| ((*s).to_owned(), json!(v))).collect();
    if fixed.is_empty() { Value::Null } else { fixed.into() }
}

fn add(out: &mut Dataset, id: String, index: &Index, species: usize, mut v: Value) {
    if let Some(m) = v.as_object_mut() {
        m.retain(|_, x| !x.is_null());
    }
    out.add("gifts", id, index.pokemon.get(species).cloned().unwrap_or_default(), v);
}

/// Pokémon that people give away
fn gifts(files: &Files, index: &Index, last: usize, out: &mut Dataset) {
    // X and Y know no eggs and attacks here.
    let (size, own) = if files.pair == super::files::Pair::XY { (24, 17) } else { (36, 22) };
    let small = |v: u8, max: u8| v <= max || v == 0xFF;
    // Species, form, level, shiny or not, ability, nature, item, gender, attack, values
    let fits = |e: &[u8]| {
        let item = e.i32_at(12).unwrap_or(0);
        (1..=last).contains(&(word(e, 0) as usize)) && word(e, 2) == 0 && e[4] < 30 && (1..=100).contains(&e[5]) && e[6] < 4 && small(e[7], 3)
            && small(e[8], 24) && (-1..1000).contains(&item) && small(e[16], 2) && e[own..own + 6].iter().all(|v| small(*v, 31))
    };
    let list = table(files, size, 10, &fits);
    if list.is_empty() {
        out.notes.push("Die Liste der Geschenke wurde nicht gefunden.".into());
    }
    for (i, e) in list.into_iter().enumerate() {
        let (species, form) = (word(e, 0) as usize, e[4] as usize);
        let item = e.i32_at(12).unwrap_or(-1);
        let v = json!({
            "kind": "gift", "pokemon": pokemon_id(species), "form": if form > 0 { json!(form) } else { Value::Null }, "level": e[5],
            // A level of 1 without anyone to give it is an egg.
            "egg": if size > 24 && word(e, 18) == 60004 { json!(true) } else { Value::Null },
            "ability": if e[7] <= 2 { index.ability(species, form, e[7] + 1) } else { Value::Null },
            "nature": if e[8] < 25 { json!(format!("nature/{}", e[8])) } else { Value::Null },
            "item": if item > 0 { item_id(item as u16) } else { Value::Null },
            "gender": (["", "male", "female"].get(e[16] as usize).filter(|g| !g.is_empty())),
            "moves": if size > 24 && word(e, 20) > 0 { json!([move_id(word(e, 20))]) } else { Value::Null },
            "iv": values(&e[own..own + 6]),
        });
        add(out, format!("gift/{i}"), index, species, v);
    }
}

/// Pokémon one fights at a fixed place
fn battles(files: &Files, index: &Index, last: usize, out: &mut Dataset) {
    let xy = files.pair == super::files::Pair::XY;
    let fits = |e: &[u8]| {
        (1..=last).contains(&(word(e, 0) as usize)) && e[2] < 30 && (1..=100).contains(&e[3]) && (word(e, 4) == NONE || (1..900).contains(&word(e, 4)))
            && e[7] < 8 && e[8] == e[9] && e[11] == 0 && if xy { matches!(e[6] & 0x7F, 2 | 0x12) } else { e[8] > 0 }
    };
    let list = table(files, 12, 10, &fits);
    if list.is_empty() {
        out.notes.push("Die Liste der festen Begegnungen wurde nicht gefunden.".into());
    }
    for (i, e) in list.into_iter().enumerate() {
        let species = word(e, 0) as usize;
        let v = json!({
            "kind": "battle", "pokemon": pokemon_id(species), "form": if e[2] > 0 { json!(e[2]) } else { Value::Null }, "level": e[3],
            "item": if word(e, 4) == NONE { Value::Null } else { item_id(word(e, 4)) },
        });
        add(out, format!("gift/battle.{i}"), index, species, v);
    }
}

/// Pokémon people trade for others
fn trades(files: &Files, texts: &Texts, index: &Index, last: usize, out: &mut Dataset) {
    let species = |v: u16| (1..=last).contains(&(v as usize));
    let fits = |e: &[u8]| {
        // Some take any Pokémon.
        species(word(e, 0)) && (word(e, 32) == 0 || species(word(e, 32))) && (1..=100).contains(&e[4]) && e[5..11].iter().all(|v| *v <= 32) && e[11] < 4 && e[12] < 25 && e[13] < 3
            && word(e, 2) < 100 && e[25..32].iter().all(|v| *v == 0xFF)
    };
    let list = table(files, 36, 3, &fits);
    if list.is_empty() {
        out.notes.push("Die Liste der Tausche wurde nicht gefunden.".into());
    }
    // Nicknames and the names of their trainers are lines of the same file. Whoever
    // has the same number has the same name.
    let same = |l: &[String]| list.iter().all(|a| list.iter().all(|b| word(a, 14) != word(b, 14) || l.get(a[18] as usize) == l.get(b[18] as usize)));
    let numbers: Vec<usize> = list.iter().flat_map(|e| [word(e, 2) as usize, e[18] as usize]).collect();
    let name = |l: &[String], n: usize| l.get(n).is_some_and(|t| readable(t) && t.chars().count() <= 12);
    let first = numbers.iter().min().copied().unwrap_or(0);
    let last = numbers.iter().max().copied().unwrap_or(0);
    // They stand between other texts, or the file has nothing else.
    let edges = |l: &[String]| if first > 0 { !name(l, first - 1) } else { l.len() == last + 1 };
    let file = texts.find(|l| !numbers.is_empty() && numbers.iter().all(|n| name(l, *n)) && l.len() < 120 && edges(l) && same(l));
    for (i, e) in list.into_iter().enumerate() {
        let own = word(e, 0) as usize;
        let line = |n: usize| file.and_then(|f| texts.get((SYSTEM, f, n))).map_or(Value::Null, |t| json!(t));
        let v = json!({
            "kind": "trade", "pokemon": pokemon_id(own), "level": e[4], "wants": Some(word(e, 32)).filter(|w| *w > 0).map(|w| pokemon_id(w as usize)), "nickname": line(word(e, 2) as usize),
            "original_trainer": line(e[18] as usize), "trainer_id": e.u16_at(14).unwrap_or(0), "ability": index.ability(own, 0, e[11] + 1),
            "nature": format!("nature/{}", e[12]), "gender": (["male", "female"].get(e[13] as usize)), "item": item_id(word(e, 22)), "iv": values(&e[5..11]),
        });
        add(out, format!("gift/trade.{i}"), index, own, v);
    }
}

/// What the shops of Omega Ruby and Alpha Sapphire sell. A list of places in
/// the program says where each one starts: nine for the usual shop by the number
/// of badges, the special ones, then those of the teachers of moves. The ones
/// for Battle Points stand in front.
fn shops(files: &Files, out: &mut Dataset) {
    const LOADED_AT: usize = 0x10_0000;
    const USUAL: usize = 9;
    let d = files.part("code");
    // What the first shops sell without a badge, then with one. X and Y have no
    // Antidote at first.
    let starts = [&[4u16, 17, 18, 4, 3, 17][..], &[4, 17, 4, 3, 17]].map(|l| l.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>());
    let found = starts.iter().find_map(|s| super::files::find_in(d, s)).and_then(|at| {
        let place = ((at + LOADED_AT) as u32).to_le_bytes();
        Some((at, super::files::find_in(d, &place)?))
    });
    let Some((first, list)) = found else {
        out.notes.push("Die Listen der Händler wurden nicht gefunden.".into());
        return;
    };
    let place = |at: usize| Some((d.u32_at(at).ok()? as usize).checked_sub(LOADED_AT)?).filter(|p| (first..first + 0x1000).contains(p));
    let usual: Vec<usize> = (0..).map_while(|i| place(list + 4 * i)).take(60).collect();
    // A gap separates the lists of the other shops.
    let points: Vec<usize> = (3..12).filter_map(|i| place(list.checked_sub(4 * i)?)).take(4).collect::<Vec<_>>().into_iter().rev().collect();
    let mut all: Vec<usize> = usual.iter().chain(&points).copied().collect();
    all.sort_unstable();
    let end = |p: usize| all.iter().copied().find(|q| *q > p).unwrap_or(p);
    let item = |i: u16, out: &Dataset| out.get(&format!("item/{i}")).map(|r| (r.id.clone(), r.value["price"].clone()));
    // Item numbers alone, up to where pairs with a price begin
    let pairs = points.iter().copied().min().unwrap_or(usize::MAX);
    let plain: Vec<usize> = usual.iter().copied().take_while(|p| *p < pairs).collect();
    let words = |p: usize| d[p..end(p)].as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).filter(|i| *i > 0).collect::<Vec<_>>();
    let mut offers: Vec<Value> = Vec::new();
    for (badges, p) in plain.iter().take(USUAL).enumerate() {
        for i in words(*p) {
            let Some((id, price)) = item(i, out).filter(|i| !offers.iter().any(|o| o["item"] == i.0)) else { continue };
            offers.push(if badges > 0 { json!({"item": id, "price": price, "badges": badges}) } else { json!({"item": id, "price": price}) });
        }
    }
    out.add("shops", "shop/general", "Pokémon-Supermarkt", json!({"currency": "money", "offers": offers}));
    for (n, p) in plain.iter().enumerate().skip(USUAL) {
        let offers: Vec<Value> = words(*p).into_iter().filter_map(|i| item(i, out)).map(|(id, price)| json!({"item": id, "price": price})).collect();
        out.add("shops", format!("shop/{n}"), format!("Laden {n}"), json!({"currency": "money", "offers": offers}));
    }
    let priced = |p: usize| d[p..end(p)].as_chunks::<8>().0.iter().map(|e| (word(e, 0), e.u32_at(4).unwrap_or(0))).collect::<Vec<_>>();
    for (n, p) in points.iter().enumerate() {
        let offers: Vec<Value> = priced(*p).into_iter().filter_map(|(i, price)| Some(json!({"item": item(i, out)?.0, "price": price}))).collect();
        // The third one takes points for steps and trades, the last one shards.
        let currency = ["battle_points", "battle_points", "poke_miles"].get(n);
        out.add("shops", format!("shop/points.{n}"), format!("Punkteladen {}", n + 1), json!({"currency": currency, "offers": offers}));
    }
    for (n, p) in usual.iter().skip(plain.len()).take(4).enumerate() {
        let offers: Vec<Value> = priced(*p).into_iter().filter(|e| out.get(&format!("move/{}", e.0)).is_some()).map(|(m, price)| json!({"move": move_id(m), "price": price})).collect();
        // Other games have other things in their place.
        if offers.is_empty() {
            continue;
        }
        out.add("shops", format!("shop/tutor.{n}"), format!("Attacken-Lehrer {}", n + 1), json!({"currency": "battle_points", "offers": offers}));
    }
}

pub fn read(files: &Files, texts: &Texts, index: &Index, out: &mut Dataset) {
    let last = files.pair.last_pokemon();
    gifts(files, index, last, out);
    battles(files, index, last, out);
    trades(files, texts, index, last, out);
    shops(files, out);
}

/// Adds the maps where people use a shop or give a Pokémon, as their scripts say.
pub fn places(out: &mut Dataset) {
    let mut found: std::collections::BTreeMap<String, Vec<(Value, Value)>> = Default::default();
    let scripts = out.table("scripts");
    let by_id: std::collections::HashMap<&str, &Value> = scripts.iter().map(|s| (s.id.as_str(), &s.value)).collect();
    // The scripts of a map belong to it even if it is unknown what starts them.
    let owner = |id: &str| {
        let map = format!("map/{}", id.strip_prefix("script/")?.split_once('.')?.0);
        out.get(&map).is_some().then_some(map)
    };
    let users_of = |s: &crate::gamedata::Record| -> Vec<(Value, Value)> {
        let l: Vec<_> = s.value["used_by"].as_array().into_iter().flatten().map(|u| (u["map"].clone(), u["by"].clone())).collect();
        if !l.is_empty() { l } else { owner(&s.id).map(|m| (json!(m), json!("script"))).into_iter().collect() }
    };
    for (s, users) in scripts.iter().map(|s| (s, users_of(s))).filter(|s| !s.1.is_empty()) {
        // The functions that a script calls may do it as well.
        let (mut seen, mut open) = (std::collections::BTreeSet::from([s.id.as_str()]), vec![&s.value]);
        while let Some(v) = open.pop() {
            for c in v["commands"].as_array().into_iter().flatten() {
                for key in ["shop", "gift"] {
                    let several = c[key].as_array().into_iter().flatten();
                    for id in several.chain([&c[key]]).filter_map(|x| x.as_str()) {
                        let l = found.entry(id.to_owned()).or_default();
                        users.iter().for_each(|u| if !l.contains(u) { l.push(u.clone()) });
                    }
                }
                let next = c["script"].as_str().filter(|n| !n.contains("library.") && seen.insert(n)).and_then(|n| by_id.get(n));
                open.extend(next);
            }
        }
    }
    for (id, users) in found {
        // Shops have no name in the game, but often stand in one town only.
        let maps: Vec<&str> = users.iter().filter_map(|u| Some(out.get(u.0.as_str()?)?.name.split(" · ").next()?)).collect();
        let town = maps.first().filter(|t| maps.iter().all(|m| m == *t)).map(|t| (*t).to_owned());
        if let Some(r) = out.get_mut(&id) {
            r.value["used_by"] = users.iter().map(|(map, by)| json!({"map": map, "by": by})).collect();
            r.value["place"] = users[0].0.clone();
            if let Some(t) = town.filter(|_| id.starts_with("shop/")) {
                r.name = format!("{} · {t}", r.name);
                r.value["name"] = json!(r.name);
            }
        }
    }
}
