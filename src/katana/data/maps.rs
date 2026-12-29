//! Records of the map pieces: what they are made of, what stands in them, who
//! scripts put there and which pieces continue each other.

use super::super::plans::{AIR, KEEP, Plan, Plans};
use super::super::tables::Tables;
use super::scripts::Stand;
use super::tables::Game;
use super::{id_of, texts};
use crate::gamedata::Dataset;
use rayon::prelude::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use texts::{List, Texts};

pub struct Pieces {
    pub list: Vec<(usize, Plan)>,
}

impl Pieces {
    pub fn read(tables: &Tables, plans: &Plans) -> Self {
        Self { list: plans.files().par_iter().filter_map(|f| Some((*f, plans.load(tables, *f).ok()?))).collect() }
    }

    /// Numbers of the spots of every piece
    pub fn spots(&self) -> HashMap<usize, BTreeSet<u32>> {
        self.list.iter().map(|(f, p)| (*f, p.spots.iter().map(|s| s.number).collect())).collect()
    }
}

/// The four edges of a piece as columns of blocks
struct Edges {
    file: usize,
    size: [usize; 3],
    /// West, east, north and south
    sides: [Vec<Vec<u16>>; 4],
}

const EAST: usize = 1;
const SOUTH: usize = 3;
/// At least this many blocks have to be compared,
const LEAST: usize = 250;
/// of which this part has to be equal,
const EQUAL: f32 = 0.55;
/// and this much less when the edges are moved against each other.
const PEAK: f32 = 0.1;

fn edges(file: usize, p: &Plan) -> Edges {
    let [w, _, d] = p.size;
    let column = |x: usize, z: usize| -> Vec<u16> {
        p.column(x, z).iter().flat_map(|r| std::iter::repeat_n(if r.block == KEEP { AIR } else { r.block }, r.height as usize)).collect()
    };
    let along_z = |x: usize| (0..d).map(|z| column(x, z)).collect();
    let along_x = |z: usize| (0..w).map(|x| column(x, z)).collect();
    Edges { file, size: p.size, sides: [along_z(0), along_z(w - 1), along_x(0), along_x(d - 1)] }
}

/// Part of the blocks that are the same on both sides, and how many there are
fn alike(a: &[Vec<u16>], b: &[Vec<u16>], shift: isize) -> (f32, usize) {
    let (mut same, mut all) = (0, 0);
    for (i, c) in a.iter().enumerate() {
        let Some(d) = i.checked_add_signed(shift).and_then(|j| b.get(j)) else { continue };
        for (p, q) in c.iter().zip(d).filter(|(p, q)| **p != AIR || **q != AIR) {
            all += 1;
            same += usize::from(p == q);
        }
    }
    (if all == 0 { 0.0 } else { same as f32 / all as f32 }, all)
}

/// Whether one edge goes on in the other one
fn continues(a: &[Vec<u16>], b: &[Vec<u16>]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let (equal, all) = alike(a, b, 0);
    // Flat walls fit everywhere.
    all >= LEAST && equal >= EQUAL && (2..=8).flat_map(|s| [s, -s]).all(|s| alike(a, b, s).0 + PEAK <= equal)
}

/// Two pieces whose edges continue each other: the first one, whether the
/// second one lies in the south instead of the east, and the second one
pub type Seam = (usize, bool, usize);

pub fn seams(pieces: &Pieces) -> Vec<Seam> {
    let all: Vec<Edges> = pieces.list.par_iter().filter(|(_, p)| p.size[0].max(p.size[2]) * p.size[1] >= LEAST).map(|(f, p)| edges(*f, p)).collect();
    let mut out: Vec<_> = all.par_iter().flat_map_iter(|a| {
        let near = |b: &&Edges| b.file != a.file && b.size[1] == a.size[1];
        all.iter().filter(near).flat_map(move |b| {
            [(EAST, false), (SOUTH, true)].into_iter().filter(move |(k, _)| continues(&a.sides[*k], &b.sides[k - 1])).map(move |(_, south)| (a.file, south, b.file))
        })
    }).collect();
    out.sort_unstable();
    out
}

/// Pieces that belong together, with the corner of each one in blocks. Some
/// places have several versions, of which the first one counts.
pub fn groups(seams: &[Seam], size: impl Fn(usize) -> Option<[usize; 3]>) -> Vec<Vec<(usize, [i32; 2])>> {
    let mut out: Vec<Vec<(usize, [i32; 2])>> = Vec::new();
    let mut seen: BTreeSet<usize> = BTreeSet::new();
    for first in seams.iter().map(|s| s.0.min(s.2)).collect::<BTreeSet<_>>() {
        if seen.contains(&first) {
            continue;
        }
        let mut list = vec![(first, [0, 0])];
        let mut next = 0;
        while let Some((file, [x, z])) = list.get(next).copied() {
            next += 1;
            for (a, south, b) in seams.iter().filter(|s| s.0 == file || s.2 == file) {
                // The second one begins where the first one ends.
                let Some([w, _, d]) = size(*a).map(|s| s.map(|n| n as i32)) else { continue };
                let step = if *south { [0, d] } else { [w, 0] };
                let (other, at) = if *a == file { (*b, [x + step[0], z + step[1]]) } else { (*a, [x - step[0], z - step[1]]) };
                let Some(own) = size(other).map(|s| s.map(|n| n as i32)) else { continue };
                let free = |(f, [px, pz]): &(usize, [i32; 2])| {
                    let s = size(*f).unwrap_or_default().map(|n| n as i32);
                    *f != other && (at[0] >= px + s[0] || at[0] + own[0] <= *px || at[1] >= pz + s[2] || at[1] + own[2] <= *pz)
                };
                if list.iter().all(free) {
                    list.push((other, at));
                }
            }
        }
        seen.extend(list.iter().map(|l| l.0));
        if list.len() > 1 {
            out.push(list);
        }
    }
    out
}

/// "Kartenstücke 11004 bis 11006"
pub fn group_title(group: &[(usize, [i32; 2])]) -> String {
    let mut files: Vec<String> = group.iter().map(|g| g.0).collect::<BTreeSet<_>>().iter().map(usize::to_string).collect();
    let last = files.pop().unwrap_or_default();
    format!("Kartenstücke {} und {last}", files.join(", "))
}

pub struct Around<'a> {
    pub game: &'a Game,
    pub texts: &'a Texts,
    pub stands: &'a [Stand],
    /// Files of the places that scripts name
    pub places: &'a HashMap<u32, usize>,
    pub seams: &'a [Seam],
}

pub fn write(pieces: &Pieces, a: &Around, out: &mut Dataset) {
    let name = |map: &HashMap<usize, usize>, n: u16| map.get(&(n as usize)).map(|i| json!(id_of("item", *i)));
    let mut people: BTreeMap<usize, Vec<&Stand>> = BTreeMap::new();
    a.stands.iter().filter_map(|s| Some((*a.places.get(&s.place)?, s))).for_each(|(f, s)| people.entry(f).or_default().push(s));
    let mut numbers: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
    a.places.iter().for_each(|(p, f)| numbers.entry(*f).or_default().push(*p));
    for (file, plan) in &pieces.list {
        let mut blocks: BTreeMap<u16, usize> = BTreeMap::new();
        for z in 0..plan.size[2] {
            for r in (0..plan.size[0]).flat_map(|x| plan.column(x, z)).filter(|r| r.block != AIR && r.block != KEEP) {
                *blocks.entry(r.block).or_default() += r.height as usize;
            }
        }
        let mut blocks: Vec<_> = blocks.into_iter().collect();
        blocks.sort_by_key(|(b, n)| (std::cmp::Reverse(*n), *b));
        let blocks: Vec<Value> = blocks.into_iter().map(|(b, n)| {
            let mut v = json!({"block": b, "quantity": n});
            match name(&a.game.item_of_block, b) {
                Some(i) => v["item"] = i,
                None => {
                    if let Some(l) = a.game.objects.blocks.get(b as usize).filter(|l| !l.is_empty()) {
                        v["inner_name"] = json!(l);
                    }
                }
            }
            v
        }).collect();
        let middle = |at: [u8; 3]| json!([f32::from(at[0]) + 0.5, at[1], f32::from(at[2]) + 0.5]);
        let objects: Vec<Value> = plan.objects.iter().map(|o| {
            let mut v = json!({"object": o.number, "position": middle(o.at), "rotation": u32::from(o.turn) * 90});
            match name(&a.game.item_of_object, o.number) {
                Some(i) => v["item"] = i,
                None => {
                    if let Some(l) = a.game.objects.labels.get(o.number as usize).filter(|l| !l.is_empty()) {
                        v["inner_name"] = json!(l);
                    }
                }
            }
            v
        }).collect();
        let points: Vec<Value> = plan.spots.iter().map(|s| json!({"number": s.number, "position": middle(s.at), "rotation": u32::from(s.turn) * 90})).collect();
        let mut standing: Vec<Value> = Vec::new();
        for s in people.get(file).into_iter().flatten() {
            let Some(at) = plan.spots.iter().find(|p| p.number == s.spot) else { continue };
            let who = a.texts.name(List::Characters, s.character as usize).map(|_| id_of("character", s.character as usize));
            let value = json!({"number": standing.len(), "character": who, "character_number": s.character, "position": middle(at.at), "rotation": s.rotation, "spot": s.spot, "script": id_of("script", s.script)});
            standing.push(value);
        }
        let ways = |from: bool| a.seams.iter().filter(move |s| if from { s.0 == *file } else { s.2 == *file }).map(move |s| {
            let direction = match (s.1, from) {
                (false, true) => "east",
                (false, false) => "west",
                (true, true) => "south",
                (true, false) => "north",
            };
            json!({"direction": direction, "map": id_of("map", if from { s.2 } else { s.0 }), "offset": 0})
        });
        let [w, h, d] = plan.size;
        let mut value = json!({
            "unit": "meters", "number": file, "bounds": {"min": [0, 0, 0], "max": [w, h, d]}, "picture": format!("map/{file}"), "world_view": format!("maps/{file}"), "place_numbers": numbers.remove(file).unwrap_or_default(),
            "people": standing, "points": points, "connections": ways(true).chain(ways(false)).collect::<Vec<_>>(), "objects": objects, "blocks": blocks,
        });
        for p in value["people"].as_array_mut().into_iter().flatten() {
            if !p["character"].is_null() {
                p.as_object_mut().map(|m| m.remove("character_number"));
            }
        }
        out.add("maps", id_of("map", *file), title(*file, plan.size), value);
    }
}

/// "Kartenstück 10555 · 15 × 35, 15 hoch"
pub fn title(file: usize, [w, h, d]: [usize; 3]) -> String {
    format!("Kartenstück {file} · {w} × {d}, {h} hoch")
}

#[cfg(test)]
mod tests {
    use super::super::super::plans::tests::files;
    use super::*;

    #[test]
    fn edges_find_what_goes_on() {
        // Hills whose blocks differ from column to column
        let height = |z: usize| 9 + (z * 7) % 13;
        let columns: Vec<Vec<(u16, u16)>> = (0..60).map(|i| {
            let h = height(i / 2) as u16;
            vec![(h, 5 + (i / 2) as u16 % 4), (24 - h, 0)]
        }).collect();
        let make = |c: Vec<Vec<(u16, u16)>>| {
            let [h, b] = files([2, 24, 30], &c.iter().map(Vec::as_slice).collect::<Vec<_>>(), &[], &[]);
            Plan::of_files(&h, &b).unwrap()
        };
        let mut other = columns.clone();
        other.rotate_left(6);
        let p = Pieces { list: vec![(7, make(columns.clone())), (8, make(columns)), (9, make(other))] };
        assert_eq!(seams(&p), [(7, false, 8), (8, false, 7)]);
        let size = |f: usize| Some(if f == 7 { [2, 24, 30] } else { [5, 24, 10] });
        // 9 is another version of 8, and 6 lies in the north of 7.
        assert_eq!(groups(&[(6, true, 7), (7, false, 8), (7, false, 9)], size), [vec![(6, [0, 0]), (7, [0, 10]), (8, [2, 10])]]);
        assert_eq!(group_title(&[(6, [0; 2]), (8, [0; 2]), (7, [0; 2])]), "Kartenstücke 6, 7 und 8");
        assert_eq!(alike(&[vec![1, 0], vec![2, 2]], &[vec![1, 0], vec![2, 3]], 0), (2.0 / 3.0, 3));
    }
}
