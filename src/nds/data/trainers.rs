//! Trainers with their teams and what they say.

use super::files::{Files, Pair};
use super::tables::{Index, item_id, move_id, pokemon_id};
use super::texts::Texts;
use crate::bytes::Bytes;
use crate::gamedata::Dataset;
use serde_json::{Value, json};
use std::collections::HashMap;

/// When a trainer says a line, by its number
const FOURTH_LINES: [(u16, &str); 20] = [
    (0, "before"), (1, "beaten"), (2, "after"), (3, "first_before"), (4, "first_beaten"), (5, "first_after"), (6, "first_needs_two_pokemon"),
    (7, "second_before"), (8, "second_beaten"), (9, "second_after"), (10, "second_needs_two_pokemon"), (15, "last_pokemon"), (16, "last_pokemon_weak"),
    (17, "rematch"), (18, "first_rematch"), (19, "second_rematch"), (20, "player_lost"), (11, "line_11"), (12, "line_12"), (13, "line_13"),
];

/// Reads all trainers and returns their ids by number.
pub fn read(files: &Files, texts: &mut Texts, index: &Index, pair: Pair, out: &mut Dataset) -> Vec<Option<String>> {
    let fifth = pair.fifth();
    let count = files.trainers.len();
    let mut ids = vec![None; count];
    // One line for each trainer
    let names = texts.find(|l| l.len() == count && l[1..].iter().filter(|n| n.chars().count() < 16 && !n.contains('\n')).count() * 10 > count * 9);
    let highest = files.trainers.iter().filter_map(|d| d.get(1)).max().map_or(0, |c| *c as usize);
    // Trainers without a class of their own come first, then the youngster.
    let classes = texts.find(|l| l.len() > highest && l.len() < highest + 60 && l[0] == l[1] && l[2] != l[1] && l[1].contains("PKMN"));
    let names = names.map(|f| texts.file(0, f).to_vec()).unwrap_or_default();
    let classes = classes.map(|f| texts.file(0, f).to_vec()).unwrap_or_default();
    if names.is_empty() || classes.is_empty() {
        out.notes.push("Namen oder Klassen der Trainer wurden nicht gefunden.".into());
    }
    // Lines in the order of the table
    let pairs: Vec<(usize, u16)> = files.trainer_lines.chunks_exact(4).map(|e| (u16::from_le_bytes([e[0], e[1]]) as usize, u16::from_le_bytes([e[2], e[3]]))).collect();
    let spoken = texts.find(|l| !pairs.is_empty() && l.len() == pairs.len() && l.iter().filter(|t| t.chars().count() > 12).count() * 10 > l.len() * 8);
    let mut lines: HashMap<usize, Vec<(u16, usize)>> = HashMap::new();
    for (i, (who, kind)) in pairs.iter().enumerate() {
        lines.entry(*who).or_default().push((*kind, i));
    }
    for i in 1..count {
        let (d, team) = (files.trainers[i], files.parties[i]);
        if d.len() < 20 || d[3] == 0 {
            continue;
        }
        let (kind, class, size) = (d[0], d[1] as usize, d[3] as usize);
        let party = party(team, kind, size, index, pair);
        let items: Vec<Value> = (0..4).filter_map(|k| d.u16_at(4 + 2 * k).ok()).filter(|i| *i != 0).map(item_id).collect();
        let name = names.get(i).cloned().unwrap_or_default();
        let class_name = classes.get(class).cloned().unwrap_or_default();
        let battle = if fifth { ["single", "double", "triple", "rotation"].get(d[2] as usize).copied() } else { Some(if d[16] & 2 != 0 { "double" } else { "single" }) };
        let mut v = json!({
            "class": class_name, "class_number": class, "number": i, "battle": battle, "party": party, "items": items,
            "behavior": u32::from_le_bytes([d[12], d[13], d[14], d[15]]),
        });
        if fifth {
            let last = v["party"].as_array().and_then(|p| p.last()?["level"].as_u64()).unwrap_or(0);
            v["reward"] = json!(d[17] as u64 * last * 4);
            v["heals"] = json!(d[16] != 0);
            let prize = u16::from_le_bytes([d[18], d[19]]);
            if prize != 0 {
                v["prize"] = item_id(prize);
            }
        }
        let id = format!("trainer/{class}/{i}");
        if let Some(file) = spoken {
            let said = lines.get(&i).into_iter().flatten().map(|&(when, line)| {
                let name = if fifth { fifth_line(when) } else { FOURTH_LINES.iter().find(|l| l.0 == when).map(|l| l.1) };
                json!({"when": name.map_or(json!(when), |n| json!(n)), "text": texts.used((0, file, line), &id, "trainer")})
            });
            v["lines"] = said.filter(|l| !l["text"].is_null()).collect();
        }
        ids[i] = Some(id.clone());
        out.add("trainers", id, if name.trim().is_empty() { class_name } else { name }, v);
    }
    ids
}

fn fifth_line(when: u16) -> Option<&'static str> {
    FOURTH_LINES.iter().find(|l| l.0 == when && when < 11).map(|l| l.1)
}

fn party(d: &[u8], kind: u8, size: usize, index: &Index, pair: Pair) -> Vec<Value> {
    let mut at = 0;
    let mut out = Vec::new();
    for _ in 0..size.min(6) {
        let Some(e) = d.get(at..at + if pair == Pair::DiamondPearl { 6 } else { 8 }) else { break };
        let word = |k: usize| u16::from_le_bytes([e[k], e[k + 1]]);
        // Fourth generation: strength, ability, level, Pokémon; its form is in the upper bits.
        let (level, pokemon, form) = if pair.fifth() { (e[2] as u16, word(4) as usize, word(6)) } else { (word(2), (word(4) & 0x3FF) as usize, word(4) >> 10) };
        at += if pair.fifth() { 8 } else { 6 };
        let mut v = json!({"pokemon": pokemon_id(pokemon), "level": level, "iv": e[0] as u32 * 31 / 255});
        if form != 0 {
            v["form"] = json!(form);
        }
        if kind & 2 != 0 {
            v["item"] = item_id(d.u16_at(at).unwrap_or(0));
            at += 2;
        }
        v["moves"] = if kind & 1 != 0 {
            let list = (0..4).filter_map(|k| d.u16_at(at + 2 * k).ok()).filter(|m| *m != 0).map(move_id).collect();
            at += 8;
            list
        } else {
            index.moves_at(pokemon, form as usize, level).into()
        };
        if matches!(pair, Pair::Platinum | Pair::HeartGoldSoulSilver) {
            // Seals on the ball
            let seals = d.u16_at(at).unwrap_or(0);
            if seals != 0 {
                v["ball_seals"] = json!(seals);
            }
            at += 2;
        }
        // The first or second ability, or any. The upper half says which.
        let ability = match pair {
            Pair::DiamondPearl | Pair::Platinum => None,
            _ => Some(e[1] >> 4),
        };
        if let Some(choice) = ability {
            v["ability"] = index.ability(pokemon, form as usize, choice, pair);
        }
        out.push(v);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn teams_have_items_and_attacks() {
        let words = |l: &[u16]| l.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>();
        // Platinum: item and attacks, then the seals
        let d = words(&[50, 14, 74, 155, 88, 446, 0, 0, 0, 50, 12, 95 | 1 << 10, 0, 1, 0, 0, 0, 0]);
        let p = party(&d, 3, 2, &Index::default(), Pair::Platinum);
        assert_eq!(p[0], json!({"pokemon": "pokemon/74", "level": 14, "iv": 6, "item": "item/155", "moves": ["move/88", "move/446"]}));
        assert_eq!((&p[1]["form"], &p[1]["item"], &p[1]["moves"]), (&json!(1), &Value::Null, &json!(["move/1"])));
        let p = party(&words(&[0, 20, 504, 0]), 0, 1, &Index::default(), Pair::BlackWhite);
        assert_eq!((p.len(), &p[0]["pokemon"], &p[0]["level"]), (1, &json!("pokemon/504"), &json!(20)));
    }
}
