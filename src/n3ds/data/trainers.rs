//! Trainers with their teams and what they say, and the ones of the places
//! where one battles in a row.

use super::files::{Files, Members, Pair};
use super::tables::{Index, item_id, move_id, pokemon_id};
use super::texts::{SYSTEM, Texts};
use crate::bytes::Bytes;
use crate::cast::readable;
use crate::gamedata::Dataset;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// When a trainer says a line, by its number
const LINES: [(u16, &str); 10] = [
    (0, "before"), (1, "beaten"), (2, "after"), (3, "first_before"), (4, "second_before"), (5, "first_after"), (6, "second_after"),
    (8, "first_needs_two_pokemon"), (9, "second_needs_two_pokemon"), (18, "gift"),
];

const BATTLES: [&str; 5] = ["single", "double", "triple", "rotation", "horde"];

/// One entry of the table of trainers
struct Head {
    class: usize,
    battle: u8,
    count: usize,
    items: [u16; 4],
    behavior: u32,
    money: u8,
    prize: u16,
    /// Whether the team has own attacks and items
    has: [bool; 2],
}

impl Head {
    fn parse(d: &[u8], pair: Pair) -> Option<Self> {
        // Omega Ruby and Alpha Sapphire have words where the others have bytes.
        let (class, from) = match pair {
            Pair::Oras => (d.u16_at(2).ok()? as usize, 6),
            Pair::SunMoon | Pair::Ultra => return Self::seventh(d),
            _ => (*d.get(1)? as usize, 2),
        };
        let flags = d.u8_at(0).ok()?;
        Some(Self {
            class,
            battle: *d.get(from)?,
            count: *d.get(from + 1)? as usize,
            items: std::array::from_fn(|i| d.u16_at(from + 2 + 2 * i).unwrap_or(0)),
            behavior: d.u32_at(from + 10).ok()?,
            money: *d.get(from + 15)?,
            prize: d.u16_at(from + 16).unwrap_or(0),
            has: [flags & 1 != 0, flags & 2 != 0],
        })
    }
}

impl Head {
    /// Class, kind of battle, size of the team, items, behavior and money, always with a full team
    fn seventh(d: &[u8]) -> Option<Self> {
        Some(Self {
            class: d.u16_at(0).ok()? as usize, battle: *d.get(2)?, count: *d.get(3)? as usize, items: std::array::from_fn(|i| d.u16_at(4 + 2 * i).unwrap_or(0)),
            behavior: d.u32_at(12).ok()?, money: *d.get(17)?, prize: 0, has: [true; 2],
        })
    }
}

/// A team of the seventh generation, with effort values and the values of each Pokémon
fn full_party(d: &[u8], count: usize, index: &Index) -> Vec<Value> {
    const STATS: [&str; 6] = ["hp", "attack", "defense", "special_attack", "special_defense", "speed"];
    const VALUES: [&str; 6] = ["hp", "attack", "defense", "speed", "special_attack", "special_defense"];
    let read = |e: &[u8; 32]| {
        let word = |k: usize| u16::from_le_bytes([e[k], e[k + 1]]);
        let (pokemon, form, level) = (word(16) as usize, word(18) as usize, e[14] as u16);
        let packed = u32::from_le_bytes([e[8], e[9], e[10], e[11]]);
        let own: Vec<u32> = (0..6).map(|k| packed >> (5 * k) & 31).collect();
        let mut v = json!({
            "pokemon": pokemon_id(pokemon), "level": level,
            // One number if all are the same, as in the other games
            "iv": if own.iter().all(|x| *x == own[0]) { json!(own[0]) } else { VALUES.iter().zip(&own).map(|(s, x)| ((*s).to_owned(), json!(x))).collect::<serde_json::Map<_, _>>().into() },
            "ability": index.ability(pokemon, form, e[0] >> 4),
        });
        let ev: serde_json::Map<String, Value> = STATS.iter().zip(&e[2..8]).filter(|(_, x)| **x > 0).map(|(s, x)| ((*s).to_owned(), json!(x))).collect();
        if !ev.is_empty() {
            v["ev"] = ev.into();
        }
        if e[1] < 25 {
            v["nature"] = json!(format!("nature/{}", e[1]));
        }
        if form != 0 {
            v["form"] = json!(form);
        }
        if word(20) != 0 {
            v["item"] = item_id(word(20));
        }
        let moves: Vec<Value> = (0..4).map(|k| word(24 + 2 * k)).filter(|m| *m != 0).map(move_id).collect();
        v["moves"] = if moves.is_empty() { index.moves_at(pokemon, form, level).into() } else { moves.into() };
        if let Some(g) = gender(e[0] & 3) {
            v["gender"] = json!(g);
        }
        if packed >> 30 & 1 != 0 {
            v["shiny"] = json!(true);
        }
        v
    };
    d.as_chunks::<32>().0.iter().take(count).map(read).collect()
}

fn gender(v: u8) -> Option<&'static str> {
    [None, Some("male"), Some("female")].get(v as usize).copied().flatten()
}

fn party(d: &[u8], head: &Head, index: &Index) -> Vec<Value> {
    let size = 8 + if head.has[1] { 2 } else { 0 } + if head.has[0] { 8 } else { 0 };
    let read = |e: &[u8]| {
        let word = |k: usize| u16::from_le_bytes([e[k], e[k + 1]]);
        let (level, pokemon, form) = (word(2), word(4) as usize, word(6) as usize);
        let mut v = json!({"pokemon": pokemon_id(pokemon), "level": level, "iv": e[0] as u32 * 31 / 255});
        if form != 0 {
            v["form"] = json!(form);
        }
        if head.has[1] && word(8) != 0 {
            v["item"] = item_id(word(8));
        }
        v["moves"] = if head.has[0] {
            let at = if head.has[1] { 10 } else { 8 };
            (0..4).map(|k| word(at + 2 * k)).filter(|m| *m != 0).map(move_id).collect()
        } else {
            index.moves_at(pokemon, form, level).into()
        };
        if let Some(g) = gender(e[1] & 15) {
            v["gender"] = json!(g);
        }
        // The first, second or hidden ability, or any of the first two
        v["ability"] = index.ability(pokemon, form, e[1] >> 4);
        v
    };
    d.chunks_exact(size).take(head.count).map(read).collect()
}

/// Lines of each trainer by number. One game has pairs of trainer and kind, the
/// other the place of the first line of each trainer and all kinds.
fn lines(tables: &[Vec<u8>], count: usize, pair: Pair) -> BTreeMap<usize, Vec<(u16, usize)>> {
    let mut out: BTreeMap<usize, Vec<(u16, usize)>> = BTreeMap::new();
    let [starts, kinds] = tables else { return out };
    if pair != Pair::Oras {
        for (line, e) in kinds.as_chunks::<4>().0.iter().enumerate() {
            out.entry(u16::from_le_bytes([e[0], e[1]]) as usize).or_default().push((u16::from_le_bytes([e[2], e[3]]), line));
        }
        return out;
    }
    let first: Vec<usize> = (0..count).map(|i| starts.u16_at(2 * i).unwrap_or(0) as usize / 2).collect();
    let mut ends: Vec<usize> = first.iter().copied().chain([kinds.len() / 2]).collect();
    ends.sort_unstable();
    for (i, start) in first.iter().enumerate().skip(1) {
        let end = ends.iter().copied().find(|e| e > start).unwrap_or(*start);
        // Kinds count from 1 here.
        let own = (*start..end).filter_map(|l| Some((kinds.u16_at(2 * l).ok()?.checked_sub(1)?, l)));
        out.insert(i, own.collect());
    }
    out
}

/// The same for the seventh generation: for each trainer how many lines and the first
/// one, then what every line is for and its number in the texts
fn numbered_lines(small: &[Members], trainers: usize) -> BTreeMap<usize, Vec<(u16, usize)>> {
    let pairs = |m: &Members| -> Option<Vec<(usize, usize)>> { m.iter().map(|d| (d.len() == 4).then(|| (d.u16_at(0).unwrap_or(0) as usize, d.u16_at(2).unwrap_or(0) as usize))).collect() };
    let lists: Vec<Vec<(usize, usize)>> = small.iter().filter(|m| m.len() >= trainers).filter_map(pairs).collect();
    // The first ones follow each other without a gap.
    let follows = |a: &Vec<(usize, usize)>, b: &Vec<(usize, usize)>| b.len() > a.len() && a[1..].windows(2).take(200).all(|w| w[0].1 + w[0].0 == w[1].1) && a[1].1 == 0 && a[1].0 > 0;
    let found = lists.iter().find_map(|a| Some((a, lists.iter().find(|b| follows(a, b))?)));
    let Some((heads, all)) = found else { return BTreeMap::new() };
    heads.iter().enumerate().take(trainers).skip(1).map(|(i, (n, first))| (i, all.iter().skip(*first).take(*n).map(|(kind, line)| (*kind as u16, *line)).collect())).collect()
}

/// The two tables of the lines: together they have as many entries as the text
fn line_tables(all: &[Members], pair: Pair, trainers: usize, lines: usize) -> Members {
    let size = if pair == Pair::Oras { 2 } else { 4 };
    let fits = |m: &&Members| m.len() == 2 && m[0].len() >= 2 * trainers.min(m[0].len() / 2).max(100) && m[1].len().abs_diff(size * lines) <= size;
    all.iter().find(fits).cloned().unwrap_or_default()
}

/// Reads all trainers and returns their ids by number.
pub fn read(files: &Files, small: &[Members], texts: &mut Texts, index: &Index, out: &mut Dataset) -> Vec<Option<String>> {
    let count = files.trainers.len();
    let mut ids = vec![None; count];
    let highest = files.classes.len();
    // Lists with one line for each class and for each trainer
    let short = |l: &[String], n: usize| l.iter().filter(|t| !t.contains('\n') && t.chars().count() < 30).count() * 10 > n * 9;
    let class_file = texts.find(|l| l.len() == highest && short(l, highest) && l.iter().filter(|t| ["Pokémon-Trainer", "Pokémon Trainer", "Dresseur de Pokémon"].contains(&t.as_str())).count() > 1);
    let near = |fits: &dyn Fn(usize) -> bool| {
        class_file.and_then(|f| (f.saturating_sub(2)..f + 3).find(|k| *k != f && fits(texts.file(SYSTEM, *k).len()) && short(texts.file(SYSTEM, *k), count.min(texts.file(SYSTEM, *k).len()))))
    };
    // X and Y have entries behind the last name that belong to nobody.
    let name_file = near(&|n| n.abs_diff(count) < 5).or_else(|| near(&|n| n < count && 4 * n > 3 * count));
    let list = |f: Option<usize>, texts: &Texts| f.map(|f| texts.file(SYSTEM, f).to_vec()).unwrap_or_default();
    let (classes, names) = (list(class_file, texts), list(name_file, texts));
    if names.is_empty() || classes.is_empty() {
        out.notes.push("Namen oder Klassen der Trainer wurden nicht gefunden.".into());
    }
    let seventh = files.pair.seventh();
    let spoken = name_file.map(|f| if seventh { f - 1 } else { f + 1 }).filter(|f| texts.file(SYSTEM, *f).len() > 800);
    let tables = spoken.map(|f| line_tables(small, files.pair, count, texts.file(SYSTEM, f).len())).unwrap_or_default();
    let numbered = if seventh { numbered_lines(small, count) } else { BTreeMap::new() };
    if tables.is_empty() && numbered.is_empty() {
        out.notes.push("Die Zuordnung der Texte im Kampf zu den Trainern wurde nicht gefunden.".into());
    }
    let said = if seventh { numbered } else { lines(&tables, count, files.pair) };
    let mut unused = 0;
    for i in 1..count {
        let Some(head) = Head::parse(&files.trainers[i], files.pair).filter(|h| h.count > 0) else { continue };
        // Entries without a name hold a level 5 Pokémon or so and are not in the game.
        let Some(name) = names.get(i).filter(|n| readable(n)).cloned() else {
            unused += 1;
            continue;
        };
        let class = classes.get(head.class).filter(|c| readable(c)).cloned().unwrap_or_default();
        let team = if seventh { full_party(&files.parties[i], head.count, index) } else { party(&files.parties[i], &head, index) };
        let last = team.last().and_then(|p| p["level"].as_u64()).unwrap_or(0);
        let mut v = json!({
            "class": class, "class_number": head.class, "number": i, "battle": BATTLES.get(head.battle as usize), "party": team,
            "items": head.items.iter().filter(|i| **i != 0).map(|i| item_id(*i)).collect::<Vec<_>>(),
            "behavior": head.behavior, "reward": head.money as u64 * last * 4,
        });
        if head.prize != 0 {
            v["prize"] = item_id(head.prize);
        }
        let id = format!("trainer/{}/{i}", head.class);
        if let Some(file) = spoken {
            let own = said.get(&i).into_iter().flatten().map(|&(when, line)| {
                let name = LINES.iter().find(|l| l.0 == when).map(|l| l.1);
                json!({"when": name.map_or(json!(when), |n| json!(n)), "text": texts.used((SYSTEM, file, line), &id, "trainer")})
            });
            v["lines"] = own.filter(|l| !l["text"].is_null()).collect();
        }
        ids[i] = Some(id.clone());
        out.add("trainers", id, name, v);
    }
    if unused > 0 {
        out.notes.push(format!("{unused} Trainer ohne Namen sind Platzhalter des Spiels und fehlen."));
    }
    ids
}

/// A Pokémon of the Battle Maison: number, four attacks, stats with effort
/// values bit by bit, nature, item, form
fn guest(e: &[u8]) -> Option<Value> {
    let word = |k: usize| u16::from_le_bytes([e[k], e[k + 1]]);
    if e.len() < 16 || word(0) == 0 {
        return None;
    }
    const STATS: [&str; 6] = ["hp", "attack", "defense", "speed", "special_attack", "special_defense"];
    let trained: Vec<&str> = STATS.iter().enumerate().filter(|(i, _)| e[10] >> i & 1 != 0).map(|s| *s.1).collect();
    // 510 points are spread evenly, 252 for a stat at most.
    let points = (510 / trained.len().max(1)).min(252);
    let ev: serde_json::Map<String, Value> = trained.iter().map(|s| ((*s).to_owned(), json!(points))).collect();
    let mut v = json!({
        "pokemon": pokemon_id(word(0) as usize), "moves": (0..4).map(|k| word(2 + 2 * k)).filter(|m| *m != 0).map(move_id).collect::<Vec<_>>(),
        "nature": format!("nature/{}", e[11]), "item": item_id(word(12)), "ev": ev,
    });
    if word(14) != 0 {
        v["form"] = json!(word(14));
    }
    Some(v)
}

/// Whether an archive holds the trainers of a battle facility: class, number of Pokémon, then
/// their numbers
pub fn is_guest_list(m: &Members, classes: usize) -> bool {
    m.len() > 40 && m.iter().all(|d| d.len() >= 4 && d.u16_at(2).is_ok_and(|n| n > 0 && 4 + 2 * n as usize <= d.len() + 2 && d.len() < 8 + 2 * n as usize) && d.u16_at(0).is_ok_and(|c| (c as usize) < classes))
}

/// Trainers of the Battle Maison or Battle Tree. Each brings some of the
/// Pokémon in its list, by chance.
pub fn guests(files: &Files, small: &[Members], all: &[Members], texts: &Texts, out: &mut Dataset) {
    let classes = texts.find(|l| l.len() == files.classes.len() && l.iter().any(|t| t.contains("Trainer") || t.contains("Dresseur"))).unwrap_or(0);
    let lists: Vec<&Members> = small.iter().filter(|m| is_guest_list(m, files.classes.len())).collect();
    let pools: Vec<&Members> = all.iter().filter(|m| m.len() == 999 && m.iter().all(|d| d.len() == 16)).collect();
    for ((list, pool), key) in lists.iter().zip(&pools).zip(if files.pair.seventh() { ["tree", "tree_super"] } else { ["maison", "maison_super"] }) {
        let names = texts.find(|l| l.len() == list.len() && l.iter().all(|t| readable(t) && t.chars().count() < 14)).map_or(&[][..], |f| texts.file(SYSTEM, f));
        for (i, d) in list.iter().enumerate() {
            let class = d.u16_at(0).unwrap_or(0) as usize;
            let numbers = d[4..].as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b) as usize);
            let team: Vec<Value> = numbers.filter_map(|n| guest(pool.get(n)?)).collect();
            let class_name = texts.get((SYSTEM, classes, class)).unwrap_or_default().to_owned();
            let name = names.get(i).cloned().unwrap_or_else(|| class_name.clone());
            let v = json!({"class": class_name, "class_number": class, "number": i, "facility": key, "items": [], "party": [], "party_choices": team});
            out.add("trainers", format!("trainer/{key}/{i}"), name, v);
        }
    }
    if lists.is_empty() || pools.is_empty() {
        out.notes.push("Die Trainer der Kampfanlage wurden nicht gefunden.".into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(l: &[u16]) -> Vec<u8> {
        l.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    #[test]
    fn both_pairs_have_the_same_fields() {
        let old = Head::parse(&[&[3, 4, 0, 2][..], &bytes(&[17, 0, 0, 0]), &[5, 0, 0, 0, 0, 40], &bytes(&[92])].concat(), Pair::XY).unwrap();
        let new = Head::parse(&[&bytes(&[3, 4, 0])[..], &[0, 2], &bytes(&[17, 0, 0, 0]), &[5, 0, 0, 0, 0, 40], &bytes(&[92])].concat(), Pair::Oras).unwrap();
        for h in [&old, &new] {
            assert_eq!((h.class, h.count, h.items[0], h.behavior, h.money, h.prize, h.has), (4, 2, 17, 5, 40, 92, [true, true]));
        }
        let team = party(&bytes(&[0x11FF, 12, 666, 6, 200, 33, 0, 0, 0]), &old, &Index::default());
        assert_eq!(team[0], json!({"pokemon": "pokemon/666", "level": 12, "iv": 31, "form": 6, "item": "item/200", "moves": ["move/33"], "gender": "male", "ability": null}));
    }

    #[test]
    fn teams_of_alola_have_values() {
        let head = Head::parse(&[&bytes(&[109, 0x0500, 23, 0, 0, 0, 391, 0])[..], &[0, 50, 0, 0]].concat(), Pair::SunMoon).unwrap();
        assert_eq!((head.class, head.count, head.items[0], head.money), (109, 5, 23, 50));
        let mut e = vec![0x21, 3, 0, 252, 0, 0, 0, 4];
        e.extend((30u32 | 31 << 5 | 31 << 10 | 31 << 15 | 31 << 20 | 31 << 25).to_le_bytes());
        e.extend([0, 0, 54, 0]);
        e.extend(bytes(&[297, 0, 0, 0, 252, 370, 0, 0]));
        let t = full_party(&e, 1, &Index::default());
        assert_eq!((&t[0]["pokemon"], &t[0]["level"], &t[0]["nature"], &t[0]["gender"]), (&json!("pokemon/297"), &json!(54), &json!("nature/3"), &json!("male")));
        assert_eq!((&t[0]["ev"], &t[0]["iv"]["hp"], &t[0]["moves"]), (&json!({"attack": 252, "speed": 4}), &json!(30), &json!(["move/252", "move/370"])));
    }

    #[test]
    fn heads_name_the_lines_of_a_trainer() {
        let list = |l: &[[u16; 2]]| -> Members { l.iter().map(|e| bytes(e)).collect() };
        let heads = list(&[[0, 0], [2, 0], [1, 2], [0, 3]]);
        let all = list(&[[0, 5], [1, 6], [1, 9], [0, 0], [0, 0]]);
        let l = numbered_lines(&[all, heads], 3);
        assert_eq!((&l[&1], &l[&2]), (&vec![(0, 5), (1, 6)], &vec![(1, 9)]));
    }

    #[test]
    fn lines_belong_to_trainers() {
        let xy = lines(&[vec![], bytes(&[1, 0, 1, 1, 2, 0])], 3, Pair::XY);
        assert_eq!((&xy[&1], &xy[&2]), (&vec![(0, 0), (1, 1)], &vec![(0, 2)]));
        let oras = lines(&[bytes(&[0, 4, 0]), bytes(&[1, 2, 1, 19])], 3, Pair::Oras);
        assert_eq!((&oras[&1], &oras[&2]), (&vec![(0, 2), (18, 3)], &vec![(0, 0), (1, 1)]));
    }

    #[test]
    fn guests_spread_their_points() {
        let g = guest(&bytes(&[545, 474, 0, 0, 0, 0x0806, 150, 0])).unwrap();
        assert_eq!((&g["ev"], &g["nature"]), (&json!({"attack": 252, "defense": 252}), &json!("nature/8")));
        assert!(guest(&[0; 16]).is_none());
    }
}
