//! Data of Pokémon Pokopia: numbered tables without names, see `tables` and
//! `texts` for how they are found.

mod maps;
mod scripts;
mod tables;
mod texts;

use super::plans::Plans;
use super::tables::Tables;
use crate::gamedata::Dataset;
use crate::library::{Asset, Kind};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
pub use tables::Liquid;
pub use maps::{Pieces, Seam, group_title, groups, seams, title};
use tables::{Game, character, item, offer, part, recipe, resident, talk, visitor};
use texts::{List, Texts};

const FLAVORS: [&str; 6] = ["", "spicy", "dry", "sweet", "bitter", "sour"];

fn id_of(kind: &str, number: usize) -> String {
    format!("{kind}/{number}")
}

/// Paths of the assets the records name
struct Files<'a> {
    /// All pictures, models and so on
    paths: HashSet<&'a str>,
    /// Portraits and models of a species, in the order of its forms
    portraits: BTreeMap<usize, Vec<&'a str>>,
    models: BTreeMap<usize, Vec<&'a str>>,
    cries: BTreeMap<usize, &'a str>,
    /// Pictures of items by their number
    items: BTreeMap<usize, &'a str>,
}

fn digits(text: &str) -> Option<usize> {
    let end = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
    text[..end].parse().ok()
}

impl<'a> Files<'a> {
    /// `number` tells the species of a portrait, which has numbers of its own.
    fn read(assets: &'a [Asset], number: impl Fn(usize) -> usize) -> Self {
        let mut out = Self { paths: HashSet::new(), portraits: BTreeMap::new(), models: BTreeMap::new(), cries: BTreeMap::new(), items: BTreeMap::new() };
        for a in assets {
            let path = a.path.as_str();
            out.paths.insert(path);
            let part = |start: &str| path.strip_prefix(start).and_then(digits);
            match a.kind {
                Kind::Model => _ = part("PM").map(|n| out.models.entry(n).or_default().push(path)),
                Kind::Sound if a.name.ends_with(" · Ruf") => _ = part("PV_").map(|n| out.cries.entry(n).or_insert(path)),
                Kind::Texture => {
                    if let Some(n) = part("icon_poke_").filter(|n| *n > 0 && !path.contains('#')) {
                        out.portraits.entry(number(n)).or_default().push(path);
                    } else if let Some(n) = part("item_").filter(|_| !path.contains('#')) {
                        // The large picture is the one that every item has.
                        let old = out.items.entry(n).or_insert(path);
                        if path.ends_with("_m") {
                            *old = path;
                        }
                    }
                }
                _ => {}
            }
        }
        // Single characters with a look of their own come last.
        out.portraits.values_mut().for_each(|l| l.sort_by_key(|p| (p.ends_with("_nh"), *p)));
        out.models.values_mut().for_each(|l| l.sort_unstable());
        out
    }

    fn path(&self, path: &str) -> Value {
        if self.paths.contains(path) { json!(path) } else { Value::Null }
    }
}

/// Tables and texts, which the world views need as well
pub struct Basics {
    texts: Texts,
    game: Game,
}

impl Basics {
    pub fn read(tables: &Arc<Tables>) -> Self {
        let texts = Texts::read(tables.clone());
        let game = Game::read(tables, &texts);
        Self { texts, game }
    }

    /// Internal name of the model of an object, "" without one
    pub fn model(&self, object: usize) -> &str {
        self.game.objects.model(object)
    }

    /// Japanese label of a block
    pub fn block(&self, block: usize) -> &str {
        self.game.objects.blocks.get(block).map_or("", String::as_str)
    }

    /// What a block is made of if one can swim in it
    pub fn liquid(&self, block: usize) -> Option<Liquid> {
        self.game.liquid(block)
    }

    /// Pictures of the items that place blocks, by block
    pub fn cubes<'a>(&self, assets: &'a [Asset]) -> HashMap<usize, &'a str> {
        let files = Files::read(assets, |n| n);
        let start = picture_start(&self.game, &files);
        let picture = |item: usize| self.game.items.short(item, item::PICTURE).checked_sub(start).and_then(|n| files.items.get(&n).copied());
        self.game.item_of_block.iter().filter_map(|(b, i)| Some((*b, picture(*i)?))).collect()
    }
}

/// Reads everything. Tables that are missing only cost what they contain.
/// `species` are the German names by their number, `number` turns the number
/// of a portrait into one of them.
pub fn read(basics: &Basics, tables: &Tables, plans: &Plans, seams: &[Seam], assets: &[Asset], species: &[String], number: impl Fn(usize) -> usize) -> Dataset {
    let mut out = Dataset::default();
    let Basics { texts, game } = basics;
    let files = Files::read(assets, number);
    let people = pokemon(game, texts, &files, species, &mut out);
    lists(texts, &mut out);
    items(game, texts, &files, &mut out);
    recipes(game, &mut out);
    shops(game, &mut out);
    habitats(game, texts, &people, &mut out);
    scenes(game, texts, tables, plans, seams, &mut out);
    let line = |file: usize, row: usize| {
        let t = game.talks.get(&file).filter(|t| t.short(row, talk::CONVERSATION) != talk::NOTHING)?;
        let speaker = Some(id_of("character", t.short(row, talk::SPEAKER))).filter(|c| out.get(c).is_some());
        Some(filled(json!({"speaker": speaker, "conversation": t.short(row, talk::CONVERSATION), "line_number": t.short(row, talk::LINE)})))
    };
    let lines: HashMap<(usize, usize), Value> = game.talks.iter().flat_map(|(f, t)| (0..t.rows).map(move |r| (*f, r))).filter_map(|(f, r)| Some(((f, r), line(f, r)?))).collect();
    texts.write(&|file, row| lines.get(&(file, row)).cloned(), &mut out);
    out
}

/// The map pieces, and the scripts that put somebody there
fn scenes(game: &Game, texts: &Texts, tables: &Tables, plans: &Plans, seams: &[Seam], out: &mut Dataset) {
    let (pieces, all) = rayon::join(|| Pieces::read(tables, plans), || scripts::Scripts::read(tables));
    let stands = all.stands();
    let places = scripts::places(&stands, &pieces.spots());
    maps::write(&pieces, &maps::Around { game, texts, stands: &stands, places: &places, seams }, out);
    let mut unread = 0;
    for s in &all.list {
        let (commands, bad) = all.commands(s, &|id| out.get(id).is_some(), &|p, _| places.get(&p).map(|f| id_of("map", *f)));
        unread += bad;
        let mut used: Vec<(String, String)> = Vec::new();
        for v in &commands {
            let who = v["character"].as_str().unwrap_or_default().to_owned();
            if let Some(m) = v["map"].as_str().map(str::to_owned).filter(|m| !used.iter().any(|u| u.0 == *m && u.1 == who)) {
                used.push((m, who));
            }
        }
        let value = json!({"language": "steps", "translated": bad == 0, "used_by": crate::gamedata::used_by(&used), "commands": commands});
        out.add("scripts", id_of("script", s.number), format!("Skript {}", s.number), value);
    }
    if !all.list.is_empty() {
        out.notes.push(format!("Die Befehle der Skripte haben nur Nummern; was sie bedeuten, ist bei den meisten nicht bekannt. {unread} Listen von Befehlen ließen sich nicht zerlegen."));
    }
}

/// "0,7 m"
fn measure(text: Option<String>) -> Value {
    let number = text.and_then(|t| t.split_whitespace().next()?.replace('.', "").replace(',', ".").parse::<f64>().ok());
    number.map_or(Value::Null, |n| json!(n))
}

/// Removes what is null.
fn filled(mut v: Value) -> Value {
    if let Some(m) = v.as_object_mut() {
        m.retain(|_, v| !v.is_null());
    }
    v
}

/// All Pokémon and those who have a name of their own; returns the id of the
/// Pokémon of every character.
fn pokemon(game: &Game, texts: &Texts, files: &Files, species: &[String], out: &mut Dataset) -> HashMap<usize, String> {
    let numbers: HashMap<&str, usize> = species.iter().enumerate().filter(|s| !s.1.is_empty()).map(|(i, s)| (s.as_str(), i)).collect();
    let r = &game.residents;
    // Forms of a species in the order of their portraits
    let mut forms: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
    for row in 0..r.rows {
        if let Some(n) = texts.name(List::Residents, row).and_then(|n| numbers.get(n.as_str()).copied()) {
            forms.entry(n).or_default().push((r.short(row, resident::PORTRAIT), row));
        }
    }
    let mut ids: HashMap<usize, String> = HashMap::new();
    for (n, list) in &mut forms {
        list.sort_unstable();
        ids.extend(list.iter().enumerate().map(|(k, (_, row))| (*row, if k == 0 { id_of("pokemon", *n) } else { format!("pokemon/{n}.{k}") })));
    }
    let c = &game.characters;
    let people: HashMap<usize, String> = (0..c.rows).filter(|row| texts.name(List::Characters, *row).is_some()).filter_map(|row| Some((row, ids.get(&c.short(row, character::RESIDENT))?.clone()))).collect();
    let mut homes: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let v = &game.visitors;
    for row in 0..v.rows {
        let Some(who) = people.get(&v.short(row, visitor::CHARACTER)) else { continue };
        let habitat = v.short(row, visitor::HABITAT);
        if texts.name(List::Habitats, habitat).is_some() {
            let mut place = visit(v, row);
            place["habitat"] = json!(id_of("habitat", habitat));
            homes.entry(who.clone()).or_default().push(place);
        }
    }
    for (n, list) in &forms {
        for (k, (_, row)) in list.iter().enumerate() {
            let (row, id) = (*row, &ids[row]);
            let dex = r.short(row, resident::DEX);
            let of = |list| texts.name(list, dex);
            let name = species[*n].clone();
            let nth = |list: &BTreeMap<usize, Vec<&str>>| list.get(n).and_then(|l| l.get(k).or(l.first())).map_or(Value::Null, |p| json!(p));
            let air = [List::Air, List::Light, List::Warmth].into_iter().enumerate();
            let surroundings: Vec<String> = air.filter_map(|(k, l)| texts.name(l, r.byte(row, resident::AIR + k))).collect();
            let list = |range: std::ops::Range<usize>, make: &dyn Fn(usize) -> Option<Value>| range.map(|at| r.byte(row, at)).filter(|n| *n > 0).filter_map(make).collect::<Vec<_>>();
            let value = json!({
                "number": n, "german": name, "form_name": of(List::DexForms),
                "dex": {"category": of(List::DexCategories), "height_m": measure(of(List::DexHeights)), "weight_kg": measure(of(List::DexWeights)), "text": texts.text(List::DexTexts, dex)},
                "types": list(resident::TYPES, &|t| texts.name(List::Types, t).map(|_| json!(id_of("type", t)))),
                "abilities": list(resident::TALENTS, &|t| Some(json!(id_of("ability", t)))),
                "likes": list(resident::LIKES, &|l| texts.name(List::Likes, l).map(Value::from)),
                "flavor": FLAVORS.get(r.byte(row, resident::FLAVOR)).filter(|f| !f.is_empty()),
                "environment": surroundings.first(),
                "habitats": homes.get(id).cloned().unwrap_or_default(), 
                "icon": nth(&files.portraits), "model": nth(&files.models), "cry": files.cries.get(n),
            });
            let mut value = value;
            if value["form_name"].is_null() {
                value.as_object_mut().map(|m| m.remove("form_name"));
            }
            out.add("pokemon", id.clone(), name, value);
        }
    }
    // Several numbers stand for the same Pokémon without a name of its own.
    for row in 0..c.rows {
        if let Some(name) = texts.name(List::Characters, row) {
            out.add("characters", id_of("character", row), name, json!({"number": row, "pokemon": people.get(&row)}));
        }
    }
    people
}

/// When somebody comes to a habitat
fn visit(v: &tables::Table, row: usize) -> Value {
    let time = match v.byte(row, visitor::TIME) {
        1 => json!("day"),
        4 => json!("night"),
        0 => Value::Null,
        n => json!(n),
    };
    let weather = match v.byte(row, visitor::WEATHER) {
        5 => json!("rain"),
        0 => Value::Null,
        n => json!(n),
    };
    let needs = Some(v.short(row, visitor::NEEDS)).filter(|n| *n > 0).map(|n| id_of("character", n));
    filled(json!({"weight": v.short(row, visitor::WEIGHT), "time": time, "weather": weather, "needs_character": needs}))
}

fn lists(texts: &Texts, out: &mut Dataset) {
    let rows = |list: List| (1..texts.rows(list)).filter_map(move |r| Some((r, texts.name(list, r)?)));
    rows(List::Talents).for_each(|(r, n)| out.add("abilities", id_of("ability", r), n, json!({"number": r})));
    rows(List::Moves).for_each(|(r, n)| out.add("moves", id_of("move", r), n, json!({"number": r, "description": texts.text(List::MoveTexts, r)})));
    rows(List::Types).for_each(|(r, n)| out.add("types", id_of("type", r), n, json!({"number": r})));
    rows(List::Kits).for_each(|(r, n)| out.add("goods", id_of("kit", r), n, json!({"number": r, "kind": "building_kit", "description": texts.text(List::KitTexts, r)})));
    for (r, n) in rows(List::QuestTitles) {
        let value = json!({"number": r, "kind": "request", "goal_text": texts.text(List::QuestGoals, r), "description": texts.text(List::QuestTexts, r)});
        out.add("quests", id_of("quest", r), n, value);
    }
    for (r, n) in rows(List::ChallengeTitles) {
        out.add("quests", id_of("challenge", r), n, json!({"number": r, "kind": "challenge", "goal_text": texts.text(List::ChallengeGoals, r)}));
    }
}

/// The pictures of items count from another number than the table.
fn picture_start(game: &Game, files: &Files) -> usize {
    let mut votes: HashMap<usize, usize> = HashMap::new();
    let numbers: HashSet<usize> = (0..game.items.rows).map(|r| game.items.short(r, item::PICTURE)).filter(|n| *n > 0).collect();
    for n in &numbers {
        files.items.keys().filter(|p| *p <= n).for_each(|p| *votes.entry(n - p).or_default() += 1);
    }
    votes.into_iter().max_by_key(|v| (v.1, std::cmp::Reverse(v.0))).map_or(0, |v| v.0)
}

fn items(game: &Game, texts: &Texts, files: &Files, out: &mut Dataset) {
    let (t, start) = (&game.items, picture_start(game, files));
    for row in 0..t.rows {
        let name = t.short(row, item::NAME);
        let Some(title) = texts.name(List::Items, name).filter(|_| name > 0) else { continue };
        let what = t.short(row, item::PLACES);
        let mut value = json!({
            "number": row, "description": texts.text(List::ItemTexts, name), "category": texts.name(List::Categories, t.byte(row, item::CATEGORY)),
            "value": t.short(row, item::VALUE), "picture": t.short(row, item::PICTURE).checked_sub(start).and_then(|n| files.items.get(&n)),
        });
        match t.byte(row, item::KIND) {
            1 if what > 0 => value["block"] = json!(what),
            2 if what > 0 => {
                value["object"] = json!(what);
                value["model"] = files.path(game.objects.model(what));
            }
            _ => {}
        }
        out.add("items", id_of("item", row), title, value);
    }
}

fn recipes(game: &Game, out: &mut Dataset) {
    let t = &game.recipes;
    for row in 0..t.rows {
        let result = id_of("item", t.short(row, recipe::RESULT));
        let Some(name) = out.get(&result).map(|r| r.name.clone()) else { continue };
        let part = |(k, at): (usize, usize)| {
            let (n, quantity) = (t.short(row, 2 * at), t.byte(row, recipe::COUNTS + k));
            // Some items have no name and never appear.
            let known = out.get(&id_of("item", n)).is_some();
            (n > 0).then(|| if known { json!({"item": id_of("item", n), "quantity": quantity}) } else { json!({"missing_item": n, "quantity": quantity}) })
        };
        let parts: Vec<Value> = recipe::INGREDIENTS.enumerate().filter_map(part).collect();
        out.add("recipes", id_of("recipe", row), name, json!({"number": row, "result": result, "quantity": t.byte(row, recipe::QUANTITY), "ingredients": parts}));
    }
}

/// Lists of offers. Nothing says who has them.
fn shops(game: &Game, out: &mut Dataset) {
    let t = &game.offers;
    let mut lists: BTreeMap<(usize, usize), Vec<Value>> = BTreeMap::new();
    for row in 0..t.rows {
        let item = id_of("item", t.short(row, offer::ITEM));
        if out.get(&item).is_some() {
            let offer = json!({"item": item, "quantity": t.byte(row, offer::QUANTITY), "price": t.short(row, offer::PRICE), "weight": t.short(row, offer::WEIGHT)});
            lists.entry((t.byte(row, offer::LIST), t.byte(row, offer::KIND))).or_default().push(offer);
        }
    }
    for ((n, kind), offers) in lists {
        // So far no two kinds have the same number.
        let id = id_of("shop", n);
        let id = if out.get(&id).is_some() { format!("{id}.{kind}") } else { id };
        out.add("shops", id, format!("Angebot {n}"), json!({"number": n, "offers": offers}));
    }
}

fn habitats(game: &Game, texts: &Texts, people: &HashMap<usize, String>, out: &mut Dataset) {
    let mut parts: BTreeMap<usize, Vec<(Value, usize)>> = BTreeMap::new();
    let t = &game.parts;
    for row in 0..t.rows {
        // Some habitats have more views that show the same.
        if t.byte(row, part::VIEW) == 0 {
            continue;
        }
        let what = t.short(row, part::OBJECT);
        let value = match (t.byte(row, part::IS_GROUP), game.item_of_object.get(&what)) {
            (3, _) => group(texts, what),
            (1, Some(i)) => json!({"item": id_of("item", *i)}),
            _ => json!({"object": what}),
        };
        let list = parts.entry(t.short(row, part::HABITAT)).or_default();
        match list.iter_mut().find(|p| p.0 == value) {
            Some(p) => p.1 += 1,
            None => list.push((value, 1)),
        }
    }
    let mut guests: BTreeMap<usize, Vec<Value>> = BTreeMap::new();
    let v = &game.visitors;
    for row in 0..v.rows {
        let who = v.short(row, visitor::CHARACTER);
        if let Some(p) = people.get(&who) {
            let mut value = visit(v, row);
            (value["pokemon"], value["character"]) = (json!(p), json!(id_of("character", who)));
            guests.entry(v.short(row, visitor::HABITAT)).or_default().push(value);
        }
    }
    for row in 1..texts.rows(List::Habitats) {
        let Some(name) = texts.name(List::Habitats, row) else { continue };
        let with = |(v, n): &(Value, usize)| {
            let mut m: Map<String, Value> = v.as_object().cloned().unwrap_or_default();
            m.insert("quantity".into(), json!(n));
            Value::from(m)
        };
        let list: Vec<Value> = parts.get(&row).into_iter().flatten().map(with).collect();
        let value = json!({"number": row, "description": texts.text(List::HabitatTexts, row), "parts": list, "slots": guests.remove(&row).unwrap_or_default()});
        out.add("habitats", id_of("habitat", row), name, value);
    }
}

/// "Beliebiger Tisch", or the one item that a group stands for
fn group(texts: &Texts, number: usize) -> Value {
    match texts.name(List::Groups, number) {
        Some(name) => json!({"group": name}),
        None => match texts.mentioned(List::Groups, number) {
            Some(id) => json!({"item": id}),
            None => json!({"group": null, "missing_group": number}),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::super::tables::tests::write;
    use super::texts::tests::sheet;
    use super::*;

    /// Rows of bytes with some values of two bytes set
    fn table(width: usize, rows: usize, set: &[(usize, usize, usize)]) -> Vec<u8> {
        let mut d = (rows as u32).to_le_bytes().to_vec();
        d.resize(texts::ROWS + width * rows, 0);
        for (row, at, value) in set {
            let at = texts::ROWS + row * width + at;
            d[at] |= *value as u8;
            if *value > 255 {
                d[at + 1] = (value >> 8) as u8;
            }
        }
        d
    }

    /// A block with the English file and German in all others
    fn block(file: usize, english: &[&str], german: &[&str]) -> Vec<(usize, Vec<u8>)> {
        let make = |list: &[&str]| sheet(&list.iter().map(|t| vec![Ok(*t)]).collect::<Vec<_>>().iter().map(Vec::as_slice).collect::<Vec<_>>());
        (0..9).map(|k| (file + k, make(if k == 1 { english } else { german }))).collect()
    }

    #[test]
    fn tables_are_found_by_what_they_say() {
        let mut files = vec![(1, table(56, 3, &[]))];
        files.extend(block(10, &["", "Bulbasaur’s gift", "Ivysaur’s gift", "grass"], &["", "Dose", "Topf", "Gras"]));
        files.extend(block(19, &["", "Pikachu", "Machop", "Charizard"], &["", "Pikachu", "Machollo", "Glurak"]));
        files.extend(block(28, &["", "", "", "", "Furniture", "", "", "", "Blocks"], &["", "", "", "", "Möbel", "", "", "", "Blöcke"]));
        files.extend(block(37, &["", "tree-shaded tall grass", "", "tall grass"], &["", "Gras am <$iname(7)>Baum", "", "Grünes<br>Gras"]));
        files.extend(block(46, &["", "It carries a seed on its back", "", "", "If Charmander is healthy"], &["", "Es <$iname(5)>", "", "", "Ist Glumanda"]));
        let characters: Vec<&str> = (0..13).map(|i| ["", "", "", "", "", "", "", "", "", "", "Raichu", "", "Charizard"][i]).collect();
        files.extend(block(55, &characters, &(0..13).map(|i| ["", "", "", "", "", "", "", "", "", "", "Machollo", "", "Glurak"][i]).collect::<Vec<_>>()));
        // Item 5 is a can that places object 9, item 6 a pot.
        files.push((70, table(56, 8, &[(5, item::NAME, 1), (5, item::CATEGORY, 4), (5, item::PICTURE, 1005), (5, item::KIND, 2), (5, item::PLACES, 9), (6, item::NAME, 2), (6, item::CATEGORY, 8), (6, item::PICTURE, 1006), (6, item::VALUE, 300)])));
        files.push((71, table(44, 2, &[(1, 4, 5), (1, 8, 7), (1, recipe::RESULT, 6), (1, recipe::COUNTS, 2), (1, recipe::COUNTS + 1, 3), (1, recipe::QUANTITY, 1)])));
        files.push((72, table(44, 2, &[(1, 4, 5), (1, recipe::RESULT, 6), (1, recipe::COUNTS, 4), (1, recipe::QUANTITY, 10)])));
        let offer = |row, item, weight, list, kind| [(row, offer::ITEM, item), (row, offer::WEIGHT, weight), (row, offer::PRICE, 500), (row, offer::LIST, list), (row, offer::KIND, kind), (row, offer::QUANTITY, 10)];
        // List 0 is one like the others; a row without an item is none.
        files.push((77, table(20, 4, &[offer(1, 6, 264, 0, 9), offer(2, 5, 1, 81, 1), offer(3, 6, 1, 81, 2)].concat())));
        files.push((73, table(104, 4, &[(1, resident::DEX, 1), (2, resident::DEX, 4), (3, resident::DEX, 4), (3, resident::FLAVOR, 1)])));
        files.push((74, table(48, 13, &[(10, character::RESIDENT, 2), (12, character::RESIDENT, 3)])));
        files.push((75, table(40, 3, &[(1, visitor::CHARACTER, 12), (1, visitor::HABITAT, 3), (1, visitor::NEEDS, 10), (1, visitor::WEIGHT, 1300), (1, visitor::TIME, 4), (1, visitor::WEATHER, 5)])));
        files.push((76, table(16, 4, &[(0, part::OBJECT, 9), (0, part::HABITAT, 3), (0, part::IS_GROUP, 1), (0, part::VIEW, 2), (1, part::OBJECT, 9), (1, part::HABITAT, 3), (1, part::IS_GROUP, 1), (1, part::VIEW, 2), (2, part::OBJECT, 9), (2, part::HABITAT, 1), (2, part::IS_GROUP, 1)])));
        let dir = std::env::temp_dir().join(format!("pkm-pokopia-data-{}", std::process::id()));
        write(&dir, &files);
        let tables = Arc::new(Tables::open(&dir).unwrap());
        let asset = |kind, path: &str| Asset { kind, group: String::new(), name: String::new(), path: path.into() };
        let assets = [asset(Kind::Texture, "item_0005"), asset(Kind::Texture, "item_0005_m"), asset(Kind::Texture, "item_0006_m"), asset(Kind::Texture, "icon_poke_0106_00"), asset(Kind::Model, "PM00006_X")];
        let mut species = vec![String::new(); 70];
        (species[6], species[66], species[25]) = ("Glurak".into(), "Machollo".into(), "Pikachu".into());
        let plans = Plans::default();
        let d = read(&Basics::read(&tables), &tables, &plans, &[], &assets, &species, |n| if n == 106 { 6 } else { n });
        let get = |id: &str| d.get(id).map(|r| r.value.clone()).unwrap_or_default();
        assert_eq!(get("item/5"), json!({"id": "item/5", "name": "Dose", "number": 5, "description": null, "category": "Möbel", "value": 0, "picture": "item_0005_m", "object": 9, "model": null}));
        assert_eq!((get("item/6")["value"].clone(), get("item/6")["picture"].clone(), d.table("items").len()), (json!(300), json!("item_0006_m"), 2));
        // The table with an item that has no name says less.
        assert_eq!(get("recipe/1"), json!({"id": "recipe/1", "name": "Topf", "number": 1, "result": "item/6", "quantity": 10, "ingredients": [{"item": "item/5", "quantity": 4}]}));
        assert_eq!(get("shop/0")["offers"], json!([{"item": "item/6", "quantity": 10, "price": 500, "weight": 264}]));
        assert_eq!((get("shop/81")["offers"][0]["item"].clone(), get("shop/81.2")["offers"][0]["item"].clone(), d.table("shops").len()), (json!("item/5"), json!("item/6"), 3));
        assert_eq!(get("habitat/3")["slots"], json!([{"weight": 1300, "time": "night", "weather": "rain", "needs_character": "character/10", "pokemon": "pokemon/6", "character": "character/12"}]));
        assert_eq!((get("habitat/3")["parts"].clone(), get("habitat/1")["parts"].clone()), (json!([{"item": "item/5", "quantity": 2}]), json!([])));
        assert_eq!((get("pokemon/6")["icon"].clone(), get("pokemon/6")["model"].clone(), get("pokemon/6")["flavor"].clone()), (json!("icon_poke_0106_00"), json!("PM00006_X"), json!("spicy")));
        assert_eq!((get("pokemon/6")["habitats"][0]["habitat"].clone(), get("character/10")["pokemon"].clone()), (json!("habitat/3"), json!("pokemon/66")));
        assert_eq!((get("text/46/1")["mentions"].clone(), get("text/37/3")["text"].clone(), d.languages.len()), (json!(["item/5"]), json!("Grünes\nGras"), 8));
        assert_eq!(d.languages[0].texts().get("text/10/3").map(String::as_str), Some("grass"));
        assert!(read(&Basics::read(&tables), &tables, &plans, &[], &[], &[], |n| n).table("pokemon").is_empty());
        drop((d, tables));
        let _ = std::fs::remove_dir_all(dir);
    }
}
