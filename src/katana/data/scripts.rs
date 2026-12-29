//! Scripts: steps that wait for conditions and then do something. Conditions
//! and actions are numbers with a fixed count of values, which is written
//! nowhere; it follows from how all lists of a game can be cut into pieces.

use super::super::tables::Tables;
use super::texts::LARGEST;
use crate::bytes::Bytes;
use rayon::prelude::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Numbers in front of the lists of a step
const HEAD: usize = 11;
/// Groups of conditions: how many follow, and how many numbers they take
const ALL: u32 = 99998;
const ANY: u32 = 99999;
/// More values than this has nothing.
const MOST: usize = 11;

pub struct Step {
    pub head: [u32; HEAD],
    conditions: Vec<u32>,
    actions: Vec<u32>,
}

pub struct Script {
    /// Number of the file
    pub number: usize,
    pub steps: Vec<Step>,
}

fn numbers(d: &[u8]) -> Vec<u32> {
    d.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect()
}

/// `None` for files of another kind
fn read(number: usize, d: &[u8]) -> Option<Script> {
    let count = d.u32_at(0).ok()? as usize;
    if count == 0 || count > d.len() / (4 * HEAD) {
        return None;
    }
    let mut starts: Vec<usize> = numbers(d.get(4..4 + 4 * count)?).into_iter().map(|n| n as usize).collect();
    starts.push(d.len());
    if starts[0] < 4 + 4 * count || starts.iter().any(|s| s % 4 != 0) {
        return None;
    }
    let step = |w: &[usize; 2]| {
        let head: [u32; HEAD] = numbers(d.get(w[0]..w[0] + 4 * HEAD)?).try_into().ok()?;
        let (first, second) = (head[7] as usize, head[9] as usize);
        if first != w[0] + 4 * HEAD || second < first || w[1] < second {
            return None;
        }
        Some(Step { head, conditions: numbers(&d[first..second]), actions: numbers(d.get(second..w[1])?) })
    };
    Some(Script { number, steps: starts.array_windows().map(step).collect::<Option<_>>()? })
}

/// How many numbers each command takes, itself included
type Sizes = HashMap<u32, usize>;

/// The one unknown command that makes a list fit with each possible size.
/// `None` where two are unknown.
fn fits(list: &[u32], count: usize, sizes: &Sizes) -> Option<(u32, Vec<usize>)> {
    let walk = |guess: Option<(u32, usize)>| -> Result<bool, u32> {
        let mut at = 0;
        for _ in 0..count {
            let Some(op) = list.get(at) else { return Ok(false) };
            at += match (sizes.get(op), guess) {
                (Some(s), _) => *s,
                (None, Some((g, s))) if g == *op => s,
                _ => return Err(*op),
            };
        }
        Ok(at == list.len())
    };
    let op = walk(None).err()?;
    let list: Vec<usize> = (2..=MOST).filter(|s| walk(Some((op, *s))) == Ok(true)).collect();
    (!list.is_empty()).then_some((op, list))
}

/// Lists that leave only one choice tell the size of a command, the ones most
/// lists agree on first.
fn learn(lists: &[(&[u32], usize)]) -> Sizes {
    let mut sizes = Sizes::new();
    loop {
        let mut votes: BTreeMap<u32, BTreeMap<usize, usize>> = BTreeMap::new();
        for (op, s) in lists.par_iter().filter_map(|(l, n)| fits(l, *n, &sizes)).filter(|f| f.1.len() == 1).map(|f| (f.0, f.1[0])).collect::<Vec<_>>() {
            *votes.entry(op).or_default().entry(s).or_default() += 1;
        }
        let best: Vec<(u32, usize, usize)> = votes.into_iter().filter_map(|(op, v)| v.into_iter().max_by_key(|v| (v.1, std::cmp::Reverse(v.0))).map(|(s, n)| (op, s, n))).collect();
        let Some(most) = best.iter().map(|b| b.2).max() else { return sizes };
        sizes.extend(best.into_iter().filter(|b| b.2 * 3 >= most).map(|b| (b.0, b.1)));
    }
}

/// Cuts a list into its commands; `None` if it does not fit.
fn cut<'a>(list: &'a [u32], count: usize, sizes: &Sizes) -> Option<Vec<&'a [u32]>> {
    let mut at = 0;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let size = *sizes.get(list.get(at)?)?;
        out.push(list.get(at..at + size)?);
        at += size;
    }
    (at == list.len()).then_some(out)
}

#[derive(Default)]
pub struct Scripts {
    pub list: Vec<Script>,
    conditions: Sizes,
    actions: Sizes,
}

/// What a value of a command stands for
#[derive(Clone, Copy, PartialEq)]
enum Of {
    Character,
    Item,
    Quest,
    /// Number of a place, followed by the one of a spot in it
    Place,
}

/// Values that are always the number of something, by the number of the
/// command. Conditions have one more value in front.
const CONDITIONS: [(u32, usize, Of); 11] = [
    (1010, 1, Of::Character), (1130, 1, Of::Item), (1510, 1, Of::Item), (2020, 1, Of::Item), (2160, 1, Of::Character), (2170, 1, Of::Character), (2500, 1, Of::Quest), (3010, 1, Of::Character),
    (3200, 1, Of::Character), (3410, 1, Of::Character), (3410, 2, Of::Place),
];
const ACTIONS: [(u32, usize, Of); 19] = [
    (1000, 0, Of::Character), (1010, 0, Of::Character), (1010, 1, Of::Place), (2010, 0, Of::Character), (3009, 0, Of::Quest), (3050, 0, Of::Item), (3205, 0, Of::Character), (3500, 0, Of::Character),
    (3511, 0, Of::Character), (3520, 0, Of::Character), (3521, 0, Of::Character), (3523, 0, Of::Character), (3523, 1, Of::Place), (3533, 0, Of::Character), (3533, 1, Of::Place), (3540, 0, Of::Character),
    (3565, 0, Of::Character), (3600, 0, Of::Character), (3510, 0, Of::Character),
];

/// Somebody at a spot of a place
#[derive(Clone, Debug, PartialEq)]
pub struct Stand {
    pub character: u32,
    pub place: u32,
    pub spot: u32,
    /// In degrees
    pub rotation: u32,
    pub script: usize,
}

fn signed(n: u32) -> Value {
    json!(n as i32)
}

/// "all(1(0, 427), any(…))"
fn expression(commands: &mut std::slice::Iter<&[u32]>) -> String {
    let Some(c) = commands.next() else { return String::new() };
    let group = |name: &str, commands: &mut std::slice::Iter<&[u32]>| {
        let parts: Vec<String> = (0..c[2]).map(|_| expression(commands)).filter(|p| !p.is_empty()).collect();
        let not = if c[1] == 0 { "" } else { "not " };
        format!("{not}{name}({})", parts.join(", "))
    };
    match c[0] {
        ALL if c.len() == 4 => group("all", commands),
        ANY if c.len() == 4 => group("any", commands),
        op => format!("condition_{op}({})", c[1..].iter().map(|n| (*n as i32).to_string()).collect::<Vec<_>>().join(", ")),
    }
}

impl Scripts {
    pub fn read(tables: &Tables) -> Self {
        let could_be = |i: &usize| tables.size(*i).is_some_and(|s| (48..LARGEST).contains(&s) && s % 4 == 0) && tables.start(*i, 8).is_ok_and(|d| {
            let (n, first) = (d.u32_at(0).unwrap_or(0) as usize, d.u32_at(4).unwrap_or(0) as usize);
            n > 0 && first == 4 + 4 * n
        });
        let mut list: Vec<Script> = (0..tables.count()).into_par_iter().filter(could_be).filter_map(|i| read(i, &tables.read(i).ok()?)).collect();
        // Other files have such steps only by chance.
        let is_group = |s: &Step| matches!(s.conditions.first(), Some(&ALL | &ANY));
        list.retain(|s| s.steps.iter().filter(|t| is_group(t)).count() * 2 > s.steps.len());
        let steps = || list.iter().flat_map(|s| &s.steps);
        let conditions = learn(&steps().filter(|s| s.head[8] > 0).map(|s| (s.conditions.as_slice(), s.head[8] as usize)).collect::<Vec<_>>());
        let actions = learn(&steps().filter(|s| s.head[10] > 0).map(|s| (s.actions.as_slice(), s.head[10] as usize)).collect::<Vec<_>>());
        Self { list, conditions, actions }
    }

    fn conditions<'a>(&self, s: &'a Step) -> Option<Vec<&'a [u32]>> {
        cut(&s.conditions, s.head[8] as usize, &self.conditions)
    }

    fn actions<'a>(&self, s: &'a Step) -> Option<Vec<&'a [u32]>> {
        cut(&s.actions, s.head[10] as usize, &self.actions)
    }

    /// Everybody who a script puts or looks for somewhere
    pub fn stands(&self) -> Vec<Stand> {
        let mut out = Vec::new();
        for s in &self.list {
            for step in &s.steps {
                let mut add = |c: &[u32]| {
                    let stand = Stand { character: c[0], place: c[1], spot: c[2], rotation: c[3], script: s.number };
                    if !out.contains(&stand) {
                        out.push(stand);
                    }
                };
                self.conditions(step).iter().flatten().filter(|c| c[0] == 3410 && c.len() == 6 && c[1] == 0).for_each(|c| add(&[c[2], c[3], c[4], 0]));
                self.actions(step).iter().flatten().filter(|c| matches!(c[0], 1010 | 3523) && c.len() == 6).for_each(|c| add(&[c[1], c[2], c[3], c[4]]));
            }
        }
        out
    }

    /// The commands of a script and how many of its lists cannot be read.
    /// `exists` tells whether there is a record, `place` leads to a map.
    pub fn commands(&self, s: &Script, exists: &dyn Fn(&str) -> bool, place: &dyn Fn(u32, u32) -> Option<String>) -> (Vec<Value>, usize) {
        let mut out = Vec::new();
        let mut unread = 0;
        for (i, step) in s.steps.iter().enumerate() {
            let mut when = json!({"command": "when", "label": i.to_string(), "arguments": step.head[2..7].iter().map(|n| signed(*n)).collect::<Vec<_>>()});
            let refer = |v: &mut Value, list: &[(u32, usize, Of)], c: &[u32], values: &[u32]| {
                for (_, at, of) in list.iter().filter(|l| l.0 == c[0]) {
                    let Some(n) = values.get(*at) else { continue };
                    let (key, id) = match of {
                        Of::Character => ("character", Some(format!("character/{n}"))),
                        Of::Item => ("item", Some(format!("item/{n}"))),
                        Of::Quest => ("quest", Some(format!("quest/{n}"))),
                        Of::Place => ("map", place(*n, values.get(at + 1).copied().unwrap_or(0))),
                    };
                    if let Some(id) = id.filter(|id| exists(id)) {
                        v[key] = json!(id);
                    }
                }
            };
            match self.conditions(step) {
                Some(list) => {
                    when["condition"] = json!(expression(&mut list.iter()));
                    let mut names: BTreeSet<String> = BTreeSet::new();
                    for c in &list {
                        let mut one = json!({});
                        refer(&mut one, &CONDITIONS, c, &c[1..]);
                        names.extend(one.as_object().into_iter().flat_map(|o| o.values()).filter_map(|v| Some(v.as_str()?.to_owned())));
                    }
                    if !names.is_empty() {
                        when["mentions"] = json!(names);
                    }
                }
                None => {
                    unread += 1;
                    when["condition"] = json!(step.conditions.iter().map(|n| (*n as i32).to_string()).collect::<Vec<_>>().join(", "));
                    when["unknown"] = json!("not_cut");
                }
            }
            out.push(when);
            match self.actions(step) {
                Some(list) => out.extend(list.iter().map(|c| {
                    let mut v = json!({"command": format!("action_{}", c[0]), "arguments": c[1..].iter().map(|n| signed(*n)).collect::<Vec<_>>(), "unknown": "meaning"});
                    refer(&mut v, &ACTIONS, c, &c[1..]);
                    v
                })),
                None => {
                    unread += 1;
                    out.push(json!({"command": "actions", "arguments": step.actions.iter().map(|n| signed(*n)).collect::<Vec<_>>(), "unknown": "not_cut"}));
                }
            }
        }
        (out, unread)
    }
}

/// Files of the map pieces by the numbers that scripts have for them, which are
/// some steps away. Nearly all have the same distance; it is the one where the
/// pieces have the spots that scripts name.
pub fn places(stands: &[Stand], spots: &HashMap<usize, BTreeSet<u32>>) -> HashMap<u32, usize> {
    let mut wanted: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    stands.iter().filter(|s| s.spot > 0).for_each(|s| _ = wanted.entry(s.place).or_default().insert(s.spot));
    let fits = |file: usize, list: &BTreeSet<u32>| spots.get(&file).is_some_and(|s| list.is_subset(s));
    let mut out = HashMap::new();
    while !wanted.is_empty() {
        let mut votes: BTreeMap<usize, usize> = BTreeMap::new();
        for (place, list) in &wanted {
            spots.keys().filter(|f| **f >= *place as usize && fits(**f, list)).for_each(|f| *votes.entry(f - *place as usize).or_default() += list.len());
        }
        // One place alone proves nothing.
        let Some((step, _)) = votes.into_iter().max_by_key(|v| (v.1, std::cmp::Reverse(v.0))).filter(|v| v.1 > 2) else { break };
        let found: Vec<u32> = wanted.iter().filter(|(p, l)| fits(**p as usize + step, l)).map(|(p, _)| *p).collect();
        for p in found {
            wanted.remove(&p);
            out.insert(p, p as usize + step);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lists of conditions and actions with how many there are
    pub fn file(steps: &[(u32, &[u32], u32, &[u32])]) -> Vec<u8> {
        let (mut body, mut starts) = (Vec::new(), Vec::new());
        let first = 4 + 4 * steps.len();
        for (n, c, m, a) in steps {
            let at = first + 4 * body.len();
            starts.push(at as u32);
            let list = at + 4 * HEAD;
            body.extend([0, 2000, 1, 0, 0, u32::MAX, 0, list as u32, *n, (list + 4 * c.len()) as u32, *m]);
            body.extend(*c);
            body.extend(*a);
        }
        [vec![steps.len() as u32], starts, body].concat().iter().flat_map(|n| n.to_le_bytes()).collect()
    }

    #[test]
    fn lists_tell_the_size_of_commands() {
        let d = file(&[
            (1, &[ALL, 0, 0, 0], 1, &[2010, 44, 0]),
            (2, &[ALL, 0, 1, 6, 3410, 0, 5, 7, 2, 1], 2, &[2010, 44, 0, 3523, 5, 7, 3, 90, 1]),
            (3, &[ALL, 0, 1, 9, ANY, 1, 1, 6, 3410, 1, 5, 7, 2, 1], 0, &[]),
        ]);
        let s = read(70, &d).unwrap();
        let steps = || s.steps.iter();
        let sizes = learn(&steps().map(|s| (s.conditions.as_slice(), s.head[8] as usize)).collect::<Vec<_>>());
        assert_eq!((sizes[&ALL], sizes[&ANY] + sizes[&3410], sizes.len()), (4, 10, 3));
        let actions = learn(&steps().filter(|s| s.head[10] > 0).map(|s| (s.actions.as_slice(), s.head[10] as usize)).collect::<Vec<_>>());
        assert_eq!((actions[&2010], actions[&3523]), (3, 6));
        let all = Scripts { conditions: sizes, actions, list: vec![s] };
        let one = |character, spot, rotation| Stand { character, place: 7, spot, rotation, script: 70 };
        assert_eq!(all.stands(), [one(5, 2, 0), one(5, 3, 90)]);
        let (c, unread) = all.commands(&all.list[0], &|id| id != "character/44", &|p, _| Some(format!("map/{p}")));
        assert_eq!((c.len(), unread), (6, 0));
        assert_eq!(c[1], json!({"command": "action_2010", "arguments": [44, 0], "unknown": "meaning"}));
        assert_eq!(c[2]["condition"], json!("all(condition_3410(0, 5, 7, 2, 1))"));
        assert_eq!((c[2]["mentions"].clone(), c[4]["map"].clone()), (json!(["character/5", "map/7"]), json!("map/7")));
        assert!(read(1, &d[..d.len() - 60]).is_none() && read(1, &[0; 80]).is_none());
    }

    #[test]
    fn scripts_lead_to_the_pieces() {
        let stand = |place, spot| Stand { character: 1, place, spot, rotation: 0, script: 0 };
        let spots = HashMap::from([(110, BTreeSet::from([1, 2])), (112, BTreeSet::from([5])), (113, BTreeSet::from([1])), (201, BTreeSet::from([9, 8, 7]))]);
        let p = places(&[stand(10, 1), stand(10, 2), stand(12, 5), stand(1, 9), stand(1, 8), stand(1, 7), stand(4, 77)], &spots);
        assert_eq!(p, HashMap::from([(10, 110), (12, 112), (1, 201)]));
    }
}
