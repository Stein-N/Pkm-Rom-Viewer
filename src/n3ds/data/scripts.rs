//! Scripts of the maps as records. Each map has one that sets it up and one
//! with everything that people, signs and triggers start; more are shared.
//!
//! What the functions of the program do is only known from how the scripts use
//! them. What a function hands on to one of them says what its own arguments
//! are, so that a call shows the text, item or trainer it stands for.

use super::files::Files;
use super::tables::{item_id, move_id, pokemon_id};
use super::texts::{STORY, SYSTEM, Texts};
use crate::gamedata::{Dataset, Users, used_by};
use crate::lua::chunk::Constant;
use crate::lua::flow::{self, Action, Expr, Step};
use crate::pawn::{self, Script};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

type E = Rc<Expr>;

/// Files that need to have a function for it to count as one of the library
const COMMON: usize = 6;
/// What the numbers of scripts mean
struct Numbers {
    /// Scripts from this number on are shared.
    shared: u16,
    /// Every trainer has a script, and once more for the second one of a pair.
    trainers: std::ops::Range<u16>,
    partners: std::ops::Range<u16>,
    /// Items lying around
    items: std::ops::Range<u16>,
    /// The script for the hidden ones of X and Y
    hidden: u16,
}
const SIXTH: Numbers = Numbers { shared: 2000, trainers: 3000..5000, partners: 5000..7000, items: 7000..7999, hidden: 8000 };
/// Items have no scripts in the seventh generation.
const SEVENTH: Numbers = Numbers { shared: 1000, trainers: 1000..3000, partners: 3000..5000, items: 0..0, hidden: 0 };
/// The flag of a trainer who was beaten comes this much behind his number.
const TRAINER_FLAGS: i64 = 1740;
/// Bit of the numbers of songs
const SONGS: i64 = 0x1_0000;

/// What an argument is
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Line in the texts of the script
    Line,
    /// Whose texts a line is in: 0 for those of the script
    Source,
    Flag,
    Variable,
    Item,
    Pokemon,
    Move,
    Trainer,
    Song,
    /// Entry in the list of Pokémon that are given or fought
    Gift,
    Battle,
    Shop,
    PointShop,
    TutorShop,
    /// Someone who wants to trade
    Trade,
    /// Number of another script that runs next
    Script,
}

/// Functions of the program by checksum: a name for what they do and what
/// their arguments are
const NATIVES: &[(u32, &str, &[(usize, Kind)])] = &[
    (0x8E50_F765, "get_variable", &[(0, Kind::Variable)]),
    (0x8E55_F629, "set_variable", &[(0, Kind::Variable)]),
    (0x133D_AA6A, "check_flag", &[(0, Kind::Flag)]),
    (0x1341_3496, "set_flag", &[(0, Kind::Flag)]),
    (0xACCB_BBD7, "clear_flag", &[(0, Kind::Flag)]),
    (0x9ADF_1616, "show_message", &[(0, Kind::Line), (1, Kind::Source)]),
    (0x2654_DE74, "set_text_item", &[(1, Kind::Item)]),
    (0x40D8_EDF6, "set_text_move", &[(1, Kind::Move)]),
    (0x8D63_1FFE, "add_item", &[(0, Kind::Item)]),
    (0x8D5E_8E31, "remove_item", &[(0, Kind::Item)]),
    (0xBF3B_FFDD, "count_item", &[(0, Kind::Item)]),
    (0xA513_5FDE, "has_room_for_item", &[(0, Kind::Item)]),
    (0x5DB7_3550, "party_knows_move", &[(1, Kind::Move)]),
    (0x70BE_961C, "play_cry", &[(0, Kind::Pokemon)]),
    (0x6BB7_FC1A, "play_music", &[(0, Kind::Song)]),
    (0xBD51_77E0, "play_music_2", &[(0, Kind::Song)]),
    (0xE9A2_D21E, "change_music", &[(0, Kind::Song)]),
    (0x6393_BE9A, "play_sound", &[]),
    (0x0B14_4EC1, "start_trainer_battle", &[(1, Kind::Trainer), (2, Kind::Trainer)]),
    (0x3B30_943F, "get_trainer_line", &[(0, Kind::Trainer)]),
    (0x5A25_365B, "get_trainer_line_number", &[(0, Kind::Trainer)]),
    (0xC46D_DD1A, "start_fixed_battle", &[(0, Kind::Battle)]),
    (0x1B0B_8B06, "give_pokemon", &[(0, Kind::Gift)]),
    (0xC09A_6C30, "get_map", &[]),
    (0xA8E0_ACAC, "count_badges", &[]),
    (0x6D68_609B, "open_shop", &[(0, Kind::Shop)]),
    (0xE878_AE2A, "open_point_shop", &[(0, Kind::PointShop)]),
    (0x1965_0F1E, "open_move_tutor", &[(2, Kind::TutorShop)]),
    (0xCEED_EC32, "get_trade", &[(0, Kind::Trade)]),
    // The same in X and Y
    (0x9DFD_20EA, "get_trade", &[(0, Kind::Trade)]),
    (0x74D7_8DAD, "run_script", &[(0, Kind::Script)]),
    (0x2BA0_CB46, "set_script_argument", &[]),
    (0x78E0_CF3A, "get_script_argument", &[]),
    // Sun, Moon, Ultra Sun and Ultra Moon
    (0xFD1C_F919, "show_message", &[(2, Kind::Line)]),
    (0x549E_EC84, "start_trainer_battle", &[(1, Kind::Trainer), (2, Kind::Trainer)]),
    (0xBA98_491B, "start_fixed_battle", &[(0, Kind::Battle)]),
    (0xD0AC_C2F8, "give_pokemon", &[(0, Kind::Gift)]),
    (0xFC69_6F0E, "open_shop", &[(0, Kind::Shop)]),
];

/// Scripts with numbers from the first to the last are in one file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub first: u16,
    pub last: u16,
    pub file: usize,
    /// Archive and file of the texts
    pub texts: (usize, usize),
}

/// The ranges of the seventh generation, a file of their own: first and last number, which
/// texts, their file, and the file with the scripts
pub fn listed(d: &[u8]) -> Vec<Range> {
    let rows = d.as_chunks::<10>().0.iter().map(|e| -> [u16; 5] { std::array::from_fn(|k| u16::from_le_bytes([e[2 * k], e[2 * k + 1]])) });
    rows.filter(|r| r[0] <= r[1] && r[2] < 2).map(|r| Range { first: r[0], last: r[1], file: r[4] as usize, texts: (if r[2] == 0 { SYSTEM } else { STORY }, r[3] as usize) }).collect()
}

/// The program lists the ranges, the highest numbers first.
pub fn ranges(files: &Files) -> Vec<Range> {
    if files.pair.seventh() {
        return files.ranges.clone();
    }
    let read = |d: &[u8], at: usize| -> Option<Range> {
        let e = d.get(at..at + 16)?;
        let word = |k: usize| u16::from_le_bytes([e[2 * k], e[2 * k + 1]]);
        let fits = word(0) >= SIXTH.shared && word(0) <= word(1) && word(2) < 400 && word(3) < 2 && word(4) < 2000 && e[10..] == [0; 6];
        fits.then(|| Range { first: word(0), last: word(1), file: word(2) as usize, texts: (if word(3) == 0 { SYSTEM } else { STORY }, word(4) as usize) })
    };
    for (_, d) in &files.code {
        let mut at = 0;
        while at + 16 <= d.len() {
            let mut list: Vec<Range> = Vec::new();
            while let Some(r) = read(d, at + 16 * list.len()).filter(|r| list.last().is_none_or(|l| r.last < l.first)) {
                list.push(r);
            }
            if list.len() > 20 {
                return list;
            }
            at += 4;
        }
    }
    Vec::new()
}

/// Same for two functions with the same code, wherever they are. What they
/// call counts by its code as well.
fn keys(s: &Script) -> BTreeMap<usize, (usize, u64)> {
    let list = s.functions().unwrap_or_default();
    let own: BTreeMap<usize, (usize, u64)> = list.iter().map(|(a, b)| {
        let mut h = DefaultHasher::new();
        s.shape(*a, *b).hash(&mut h);
        (*a, (*b, h.finish()))
    }).collect();
    // Two rounds are enough to tell functions apart that only differ in what they call.
    let mut now = own.clone();
    for _ in 0..2 {
        now = own.iter().map(|(a, (b, k))| {
            let mut h = DefaultHasher::new();
            (k, s.calls(*a, *b).iter().map(|c| now.get(c).map(|n| n.1)).collect::<Vec<_>>()).hash(&mut h);
            (*a, (*b, h.finish()))
        }).collect();
    }
    now
}

struct File {
    /// Start of the ids: "12" for a map, "12.start" for what sets it up,
    /// "common.3" for others
    name: String,
    title: String,
    texts: (usize, usize),
    script: Script,
    /// Function by its place: its node
    nodes: BTreeMap<usize, usize>,
    /// Functions that are scripts, by number
    cases: BTreeMap<i64, usize>,
    /// The function where the script starts
    entry: usize,
    first: Option<u16>,
}

/// A function, once for all files that have it
struct Node {
    file: usize,
    start: usize,
    /// Checksum if it belongs to the library
    common: Option<u64>,
    steps: Result<Vec<Step>, String>,
    /// What its arguments are
    kinds: BTreeMap<usize, Kind>,
}

pub struct Scripts {
    numbers: &'static Numbers,
    ranges: Vec<Range>,
    files: Vec<File>,
    nodes: Vec<Node>,
    /// Files by the name in their ids
    names: HashMap<String, usize>,
    /// Shared files by their number
    shared: HashMap<usize, usize>,
    /// Users of a script by its id
    users: BTreeMap<String, Users>,
    /// Ids of the trainers by number
    trainers: Vec<Option<String>>,
    /// Paths of songs by their number in the scripts
    songs: Vec<Option<String>>,
    /// Item, quantity and flag of everything lying around
    items: Vec<[i64; 3]>,
    hidden: Vec<[i64; 3]>,
}

fn int(e: &Expr) -> Option<i64> {
    if let Expr::Constant(Constant::Int(n)) = e { Some(*n) } else { None }
}

/// Number of an argument: "a3"
fn argument(e: &Expr) -> Option<usize> {
    if let Expr::Name(n) = e { n.strip_prefix('a')?.parse::<usize>().ok()?.checked_sub(1) } else { None }
}

/// Functions that a script is given a number with, by which it gives a Pokémon
const GIVE: &str = "native_1b0b8b06";
const HAND: &str = "native_2ba0cb46";
const HANDED: &str = "native_78e0cf3a";

/// Values of one column of a table whose rows differ in length. The beginning of
/// the table has the distance to each row: "*((*&132[v3] + &132[v3]) + 8)"
fn column(data: &[i64], read: &str) -> Option<Vec<i64>> {
    let (table, rest) = read.strip_prefix("*((*&")?.split_once('[')?;
    let at = rest.rsplit_once(" + ")?.1.strip_suffix(')')?.parse::<usize>().ok()? / 4;
    let first = table.parse::<usize>().ok()? / 4;
    if !rest.contains(&format!("&{table}[")) {
        return None;
    }
    let row = |i: usize| Some(first + i + usize::try_from(*data.get(first + i)?).ok()? / 4);
    let count = row(0)?.checked_sub(first).filter(|n| (1..200).contains(n))?;
    (0..count).map(|i| data.get(row(i)? + at).copied()).collect()
}

fn native(name: &str) -> Option<&'static (u32, &'static str, &'static [(usize, Kind)])> {
    let h = u32::from_str_radix(name.strip_prefix("native_")?, 16).ok()?;
    NATIVES.iter().find(|n| n.0 == h)
}

/// Scripts by number: the start only looks for the number and calls a function.
fn cases(steps: &[Step]) -> BTreeMap<i64, usize> {
    let place: HashMap<usize, usize> = steps.iter().enumerate().rev().map(|(i, s)| (s.at, i)).collect();
    let called = |to: &usize| {
        steps[*place.get(to)?..].iter().take(2).find_map(|s| match &s.action {
            Action::Call { function, .. } => match &**function {
                Expr::Name(n) => n.strip_prefix("function_")?.parse().ok(),
                _ => None,
            },
            _ => None,
        })
    };
    steps.iter().filter_map(|s| match &s.action {
        Action::If { condition, to } => match &**condition {
            Expr::Binary("==", a, b) if matches!(&**a, Expr::Name(n) if n.starts_with('g')) => Some((int(b)?, called(to)?)),
            _ => None,
        },
        _ => None,
    }).collect()
}

/// Scripts of the maps by zone, and the shared ones
pub struct Source {
    pub name: String,
    pub title: String,
    pub data: Vec<u8>,
    pub texts: (usize, usize),
    /// First number, for the shared ones
    pub first: Option<u16>,
    pub number: Option<usize>,
}

impl Scripts {
    pub fn new(seventh: bool, sources: Vec<Source>, ranges: Vec<Range>, trainers: Vec<Option<String>>, songs: Vec<Option<String>>) -> Self {
        let native = |h: u32| format!("native_{h:08x}");
        let numbers = if seventh { &SEVENTH } else { &SIXTH };
        let mut out = Self {
            numbers, ranges, files: Vec::new(), nodes: Vec::new(), names: HashMap::new(), shared: HashMap::new(), users: BTreeMap::new(), trainers, songs, items: Vec::new(), hidden: Vec::new(),
        };
        let mut all = Vec::new();
        for s in sources {
            let Ok(script) = pawn::read(&s.data) else { continue };
            let k = keys(&script);
            all.push((s, script, k));
        }
        let mut count: HashMap<u64, usize> = HashMap::new();
        for (_, _, k) in &all {
            k.values().map(|v| v.1).collect::<BTreeSet<_>>().into_iter().for_each(|k| *count.entry(k).or_default() += 1);
        }
        let mut library: HashMap<u64, usize> = HashMap::new();
        for (source, script, keys) in all {
            let file = out.files.len();
            let entry = script.functions().ok().and_then(|l| l.first().map(|f| f.0)).unwrap_or(0);
            let mut nodes = BTreeMap::new();
            // The same code may show other texts, so a script always belongs to its file.
            let first = keys.get(&entry).and_then(|(end, _)| script.steps(entry, *end, &|_| None, &native).ok());
            let cases = first.map(|s| cases(&s)).unwrap_or_default();
            for (start, (end, key)) in &keys {
                let own = *start == entry || cases.values().any(|c| c == start);
                let common = (count[key] >= COMMON && !own).then_some(*key);
                if let Some(n) = common.and_then(|k| library.get(&k)) {
                    nodes.insert(*start, *n);
                    continue;
                }
                let steps = script.steps(*start, *end, &|_| None, &native).map_err(|e| format!("{e:#}"));
                nodes.insert(*start, out.nodes.len());
                common.into_iter().for_each(|k| _ = library.insert(k, out.nodes.len()));
                out.nodes.push(Node { file, start: *start, common, steps, kinds: BTreeMap::new() });
            }

            out.names.insert(source.name.clone(), file);
            source.number.into_iter().for_each(|n| _ = out.shared.insert(n, file));
            out.files.push(File { name: source.name, title: source.title, texts: source.texts, script, nodes, cases, entry, first: source.first });
        }
        out.find_kinds();
        out.items = out.read_items(numbers.items.start);
        out.hidden = out.read_items(numbers.hidden);
        out
    }

    pub fn has_ranges(&self) -> bool {
        !self.ranges.is_empty()
    }

    /// Function of the scripts that a name in a file stands for
    fn node(&self, file: usize, name: &str) -> Option<usize> {
        self.files[file].nodes.get(&name.strip_prefix("function_")?.parse().ok()?).copied()
    }

    /// Kinds of the arguments of something that is called
    fn kinds_of(&self, file: usize, name: &str) -> BTreeMap<usize, Kind> {
        match native(name) {
            Some(n) => n.2.iter().copied().collect(),
            None => self.node(file, name).map(|n| self.nodes[n].kinds.clone()).unwrap_or_default(),
        }
    }

    /// Whether a call takes its text from somewhere else
    fn elsewhere(kinds: &BTreeMap<usize, Kind>, arguments: &[E]) -> bool {
        kinds.iter().any(|(i, k)| *k == Kind::Source && arguments.get(*i).and_then(|a| int(a)).is_some_and(|n| n != 0))
    }

    /// Hands the kinds of arguments back from the program to those who call it.
    fn find_kinds(&mut self) {
        for _ in 0..12 {
            let mut found: Vec<(usize, usize, Kind)> = Vec::new();
            for (n, node) in self.nodes.iter().enumerate() {
                let Ok(steps) = &node.steps else { continue };
                // Variables that only hold an argument
                let mut same: HashMap<&str, Option<usize>> = HashMap::new();
                for s in steps {
                    if let Action::Set { target, value } = &s.action
                        && let Expr::Name(t) = &**target
                    {
                        let now = argument(value);
                        same.entry(t).and_modify(|o| if *o != now { *o = None }).or_insert(now);
                    }
                }
                let whose = |e: &Expr| match e {
                    Expr::Name(n) if n.starts_with('v') => same.get(n.as_str()).copied().flatten(),
                    e => argument(e),
                };
                for s in steps {
                    let Action::Call { function, arguments, .. } = &s.action else { continue };
                    let Expr::Name(name) = &**function else { continue };
                    let kinds = self.kinds_of(node.file, name);
                    let elsewhere = Self::elsewhere(&kinds, arguments);
                    for (i, k) in kinds {
                        let Some(e) = arguments.get(i) else { continue };
                        if k == Kind::Line && elsewhere {
                            continue;
                        }
                        let (from, k) = match &**e {
                            Expr::Binary("+", a, b) if k == Kind::Flag && int(b) == Some(TRAINER_FLAGS) => (whose(a), Kind::Trainer),
                            e => (whose(e), k),
                        };
                        found.extend(from.filter(|a| !node.kinds.contains_key(a)).map(|a| (n, a, k)));
                    }
                }
            }
            if found.is_empty() {
                break;
            }
            for (n, a, k) in found {
                self.nodes[n].kinds.entry(a).or_insert(k);
            }
        }
    }

    /// The script for items lying around looks them up in a list.
    fn read_items(&self, script: u16) -> Vec<[i64; 3]> {
        let read = || {
            let r = self.ranges.iter().find(|r| r.first <= script && r.last >= script)?;
            let f = self.files.get(*self.shared.get(&r.file)?)?;
            let steps = self.nodes[*f.nodes.get(&f.entry)?].steps.as_ref().ok()?;
            // "*&36[v1 + 0]": the list starts at byte 36.
            let start = steps.iter().find_map(|s| match &s.action {
                Action::Set { value, .. } => value.show(&|n| n.to_owned(), &HashMap::new()).strip_prefix("*&")?.split_once('[')?.0.parse::<usize>().ok(),
                _ => None,
            })?;
            Some(f.script.data.get(start / 4..)?.as_chunks::<3>().0.to_vec())
        };
        read().unwrap_or_default()
    }

    /// Item and quantity behind the number of a script
    pub fn item(&self, number: u16) -> Option<(u16, i64)> {
        let i = self.numbers.items.contains(&number).then(|| (number - self.numbers.items.start) as usize)?;
        self.items.get(i).filter(|e| e[0] > 0).map(|e| (e[0] as u16, e[1]))
    }

    /// Item and quantity of a hidden place by its number
    pub fn hidden(&self, i: usize) -> Option<(u16, i64)> {
        self.hidden.get(i).filter(|e| e[0] > 0).map(|e| (e[0] as u16, e[1]))
    }

    /// Trainer behind the number of a script
    pub fn trainer(&self, number: u16) -> Option<Value> {
        let range = [&self.numbers.trainers, &self.numbers.partners].into_iter().find(|r| r.contains(&number))?;
        Some(json!(self.trainers.get((number - range.start) as usize).cloned().flatten()))
    }

    /// File and function of a script by its number
    fn place(&self, number: u16, zone: usize) -> Option<(usize, usize, String)> {
        if number < self.numbers.shared {
            let file = *self.names.get(&zone.to_string())?;
            let f = &self.files[file];
            return Some((file, *f.cases.get(&number.into())?, format!("script/{zone}.{number}")));
        }
        let r = self.ranges.iter().find(|r| (r.first..=r.last).contains(&number))?;
        let file = *self.shared.get(&r.file)?;
        let f = &self.files[file];
        Some(match f.cases.get(&number.into()) {
            Some(c) => (file, *c, format!("script/{number}")),
            // One script for all numbers, which looks up the rest
            None => (file, f.entry, format!("script/{}", f.first?)),
        })
    }

    /// Notes who uses a script and returns its id.
    pub fn used(&mut self, number: u16, zone: usize, who: &str) -> Value {
        let Some((_, _, id)) = self.place(number, zone).filter(|_| number != 0) else { return Value::Null };
        let users = self.users.entry(id.clone()).or_default();
        let user = (format!("map/{zone}"), who.to_owned());
        // The scripts of all trainers and items would list half the game.
        if users.len() < 200 && !users.contains(&user) {
            users.push(user);
        }
        json!(id)
    }

    /// The script that sets a map up
    pub fn start(&mut self, zone: usize) -> Value {
        let name = format!("{zone}.start");
        if !self.names.contains_key(&name) {
            return Value::Null;
        }
        self.users.entry(format!("script/{name}")).or_default().push((format!("map/{zone}"), "start".into()));
        json!(format!("script/{name}"))
    }

    /// Value of a constant argument by its kind: field and content
    fn resolve(&self, kind: Kind, n: i64, texts: (usize, usize), all: &Texts, out: &Dataset) -> Option<(&'static str, Value)> {
        let word = u16::try_from(n).ok();
        let known = |v: Value| Some(v).filter(|v| v.as_str().is_some_and(|id| out.get(id).is_some()));
        Some(match kind {
            Kind::Line => ("text", Some(all.id((texts.0, texts.1, usize::try_from(n).ok()?))).filter(Value::is_string)?),
            Kind::Flag => ("flag", json!(word.filter(|w| *w > 0)?)),
            Kind::Variable => ("variable", json!(format!("VAR_0x{:04X}", word.filter(|w| *w >= 0x4000)?))),
            Kind::Item => ("item", known(item_id(word?))?),
            Kind::Pokemon => ("pokemon", known(pokemon_id(word? as usize))?),
            Kind::Move => ("move", known(move_id(word?))?),
            Kind::Trainer => ("trainer", json!(self.trainers.get(usize::try_from(n).ok()?)?.as_ref()?)),
            Kind::Song => ("music", json!(self.songs.get(usize::try_from(n - SONGS).ok()?)?.as_ref()?)),
            Kind::Gift => ("gift", known(json!(format!("gift/{n}")))?),
            Kind::Battle => ("gift", known(json!(format!("gift/battle.{n}")))?),
            Kind::Shop => ("shop", known(json!(format!("shop/{n}")))?),
            Kind::PointShop => ("shop", known(json!(format!("shop/points.{n}")))?),
            Kind::TutorShop => ("shop", known(json!(format!("shop/tutor.{n}")))?),
            Kind::Trade => ("gift", known(json!(format!("gift/trade.{n}")))?),
            // Those of a map have lower numbers, which several maps share.
            Kind::Script => ("script", json!(format!("script/{}", self.common(word.filter(|w| *w >= self.numbers.shared)?)?))),
            Kind::Source => return None,
        })
    }

    /// Number of a shared script if it exists
    fn common(&self, n: u16) -> Option<u16> {
        let has = |f: &File| f.first.is_some() && (f.cases.contains_key(&n.into()) || f.first == Some(n) && f.cases.is_empty());
        self.files.iter().any(has).then_some(n)
    }

    /// Numbers that the variable `of` may have: those a function gives it or
    /// compares it with, and those from a table with rows in the data of its file.
    /// 0 may only be there because every variable starts with it.
    fn choices(&self, node: usize, of: &str) -> BTreeSet<i64> {
        let n = &self.nodes[node];
        let mut out = BTreeSet::new();
        for s in n.steps.iter().flatten() {
            match &s.action {
                Action::Set { target, value } if matches!(&**target, Expr::Name(t) if t == of) => match int(value) {
                    Some(v) => _ = out.insert(v),
                    None => out.extend(column(&self.files[n.file].script.data, &value.show(&|w| w.to_owned(), &HashMap::new())).unwrap_or_default()),
                },
                Action::If { condition, .. } => {
                    if let Expr::Binary("==", a, b) = &**condition && matches!(&**a, Expr::Name(t) if t == of) {
                        out.extend(int(b));
                    }
                }
                _ => {}
            }
        }
        out.remove(&0);
        out
    }

    /// Whether a shared script gives the Pokémon whose number it is handed
    fn gives(&self, script: u16) -> bool {
        let Some((file, function, _)) = self.place(script, 0).filter(|_| script >= self.numbers.shared) else { return false };
        let steps = self.files[file].nodes.get(&function).and_then(|n| self.nodes[*n].steps.as_ref().ok());
        let calls = |what: &str| steps.into_iter().flatten().any(|s| matches!(&s.action, Action::Call { function, .. } if matches!(&**function, Expr::Name(n) if n == what)));
        calls(GIVE) && calls(HANDED)
    }

    /// Id of a function that is no script itself
    fn function_id(&self, node: usize) -> String {
        let n = &self.nodes[node];
        match n.common {
            Some(k) => format!("script/library.{k:016x}"),
            None => format!("script/{}.f{}", self.files[n.file].name, n.start),
        }
    }

    /// Steps of a function as commands, with the lines of text and functions in them
    fn commands(&self, node: usize, texts: &Texts, out: &Dataset) -> (Value, BTreeSet<usize>, BTreeSet<usize>) {
        let n = &self.nodes[node];
        let (mut lines, mut calls) = (BTreeSet::new(), BTreeSet::new());
        let steps = match &n.steps {
            Ok(s) => s,
            Err(e) => return (json!({"language": "pawn", "translated": false, "commands": [], "problem": e}), lines, calls),
        };
        let results = flow::results(steps);
        let show = |e: &E| e.show(&|w| w.to_owned(), &results);
        let value = |e: &E| match int(e) {
            Some(n) => json!(n),
            None => json!({"expression": show(e)}),
        };
        let mut unknown = 0;
        let mut list = Vec::new();
        for (nth, s) in steps.iter().enumerate() {
            let mut v = Map::new();
            if s.target {
                v.insert("label".into(), json!(s.at.to_string()));
            }
            let mut set = |k: &str, x: Value| _ = v.insert(k.into(), x);
            match &s.action {
                Action::Call { function, arguments, position } => {
                    let name = show(function);
                    let called = self.node(n.file, &name);
                    let word = match (native(&name), called) {
                        (Some(n), _) => n.1.to_owned(),
                        (_, Some(c)) => self.nodes[c].common.map_or(name.clone(), |k| format!("library_{k:016x}")),
                        _ => name.clone(),
                    };
                    if word.starts_with("native_") {
                        // What the program itself does is not in the scripts.
                        set("unknown", json!("machine_code"));
                        unknown += 1;
                    }
                    set("command", json!(word));
                    if let Some(c) = called {
                        set("script", json!(self.function_id(c)));
                        calls.insert(c);
                    }
                    let kinds = self.kinds_of(n.file, &name);
                    let elsewhere = Self::elsewhere(&kinds, arguments);
                    // Several arguments may be of the same kind, such as two texts to choose from.
                    let mut found: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
                    let mut several = |k: Kind, of: &E| {
                        let Expr::Name(name) = &**of else { return };
                        for c in self.choices(node, name) {
                            if let Some((key, x)) = self.resolve(k, c, self.files[n.file].texts, texts, out) {
                                found.entry(key).or_default().push(x);
                            }
                        }
                    };
                    for (i, k) in &kinds {
                        if let Some(a) = arguments.get(*i).filter(|a| matches!(k, Kind::Gift | Kind::Battle) && int(a).is_none()) {
                            several(*k, a);
                        }
                    }
                    // The number for a script that gives a Pokémon is handed on right before.
                    if word == "run_script" && arguments.first().and_then(|a| u16::try_from(int(a)?).ok()).is_some_and(|s| self.gives(s)) {
                        let handed = steps[nth.saturating_sub(6)..nth].iter().rev().find_map(|s| match &s.action {
                            Action::Call { function, arguments, .. } if matches!(&**function, Expr::Name(n) if n == HAND) && arguments.first().and_then(|a| int(a)) == Some(0) => arguments.get(1),
                            _ => None,
                        });
                        match handed.map(|a| (a, int(a))) {
                            Some((_, Some(i))) => {
                                if let Some((key, x)) = self.resolve(Kind::Gift, i, self.files[n.file].texts, texts, out) {
                                    found.entry(key).or_default().push(x);
                                }
                            }
                            Some((a, None)) => several(Kind::Gift, a),
                            None => {}
                        }
                    }
                    for (i, k) in kinds.into_iter().filter(|(_, k)| *k != Kind::Line || !elsewhere && n.common.is_none()) {
                        let Some(number) = arguments.get(i).and_then(|a| int(a)) else {
                            // The usual shop depends on the number of badges.
                            if k == Kind::Shop && arguments.get(i).is_some_and(|a| argument(a).is_none()) && out.get("shop/general").is_some() {
                                found.insert("shop", vec![json!("shop/general")]);
                            }
                            continue;
                        };
                        let Some((key, x)) = self.resolve(k, number, self.files[n.file].texts, texts, out) else { continue };
                        if k == Kind::Line {
                            lines.insert(number as usize);
                        }
                        let l = found.entry(key).or_default();
                        if !l.contains(&x) {
                            l.push(x);
                        }
                    }
                    for (key, mut l) in found {
                        set(key, if l.len() == 1 { l.remove(0) } else { json!(l) });
                    }
                    if !arguments.is_empty() {
                        set("arguments", arguments.iter().map(value).collect());
                    }
                    if let Some(r) = results.get(position) {
                        set("result", json!(format!("r{r}")));
                    }
                }
                Action::Set { target, value: x } => {
                    set("command", json!("set"));
                    set("target", json!(show(target)));
                    set("value", value(x));
                }
                Action::If { condition, to } => {
                    set("command", json!("if"));
                    set("condition", json!(show(condition)));
                    set("to", json!(to.to_string()));
                }
                Action::Goto(to) => {
                    set("command", json!("goto"));
                    set("to", json!(to.to_string()));
                }
                Action::Return(l) => {
                    set("command", json!("return"));
                    // Nearly all scripts return 0, which nobody uses.
                    if l.iter().any(|e| int(e) != Some(0)) {
                        set("values", l.iter().map(value).collect());
                    }
                }
                Action::For { .. } | Action::Each { .. } => {}
            }
            list.push(Value::Object(v));
        }
        let mut v = json!({"language": "pawn", "translated": true, "commands": list});
        if unknown > 0 {
            v["unknown_commands"] = json!(unknown);
        }
        (v, lines, calls)
    }

    /// Writes a record for each script and function and notes the texts they show.
    pub fn finish(self, texts: &mut Texts, out: &mut Dataset) {
        let done: Vec<(Value, BTreeSet<usize>, BTreeSet<usize>)> = (0..self.nodes.len()).map(|n| self.commands(n, texts, out)).collect();
        // Lines that a script and the functions of its own show
        let reach = |from: usize| {
            let (mut seen, mut open, mut lines) = (BTreeSet::from([from]), vec![from], BTreeSet::new());
            while let Some(n) = open.pop() {
                lines.extend(&done[n].1);
                open.extend(done[n].2.iter().filter(|c| self.nodes[**c].common.is_none() && seen.insert(**c)));
            }
            lines
        };
        let mut written = BTreeSet::new();
        let (mut unknown, mut failed) = (0, 0);
        let mut count = |v: &Value| {
            unknown += v["unknown_commands"].as_u64().unwrap_or(0);
            failed += u64::from(v["translated"] == false);
        };
        for f in &self.files {
            // Scripts by number; a file without numbers is a single one.
            let single = f.cases.is_empty() || f.first.is_some_and(|n| !f.cases.keys().any(|c| *c >= n.into()));
            let mut list: Vec<(String, String, usize)> = Vec::new();
            if single || f.name.ends_with(".start") {
                let id = f.first.map_or_else(|| f.name.clone(), |n| n.to_string());
                list.push((id, f.title.clone(), f.entry));
            }
            for (n, function) in f.cases.iter().filter(|_| !single) {
                let shared = f.first.is_some() && *n >= 0;
                let id = if shared { n.to_string() } else if *n < 0 { format!("{}.init", f.name) } else { format!("{}.{n}", f.name) };
                list.push((id, if *n < 0 { format!("{} · init", f.title) } else { format!("{} · {n}", f.title) }, *function));
            }
            for (id, title, function) in list {
                let (id, Some(&node)) = (format!("script/{id}"), f.nodes.get(&function)) else { continue };
                let mut v = done[node].0.clone();
                count(&v);
                written.insert(node);
                let users = self.users.get(&id);
                for line in reach(node) {
                    let place = (f.texts.0, f.texts.1, line);
                    match users {
                        Some(l) => l.iter().for_each(|(map, who)| _ = texts.used(place, map, who)),
                        None => _ = texts.used(place, &id, "script"),
                    }
                }
                v["used_by"] = users.map_or(json!([]), used_by);
                out.add("scripts", id, title, v);
            }
        }
        // Everything else that is called
        for (n, node) in self.nodes.iter().enumerate() {
            if written.contains(&n) && !done.iter().any(|d| d.2.contains(&n)) {
                continue;
            }
            let mut v = done[n].0.clone();
            count(&v);
            v["used_by"] = json!([]);
            let title = match node.common {
                Some(k) => format!("Bibliothek · {k:016x}"),
                None => format!("{} · Funktion {}", self.files[node.file].title, node.start),
            };
            out.add("scripts", self.function_id(n), title, v);
        }
        if unknown > 0 {
            out.notes.push(format!("{unknown} Befehle in Skripten sind Funktionen des Programms, deren Namen nicht im Spiel stehen."));
        }
        if failed > 0 {
            out.notes.push(format!("{failed} Skripte ließen sich nicht übersetzen."));
        }
    }

    /// Number of the songs in the scripts
    pub fn song(&self, number: usize) -> Value {
        json!(self.songs.get(number).cloned().flatten())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(at: usize, action: Action) -> Step {
        Step { at, target: false, action }
    }

    fn name(n: &str) -> E {
        Rc::new(Expr::Name(n.into()))
    }

    fn number(n: i64) -> E {
        Rc::new(Expr::Constant(Constant::Int(n)))
    }

    #[test]
    fn numbers_lead_to_functions() {
        let when = |n: i64, to| Action::If { condition: Rc::new(Expr::Binary("==", name("g0"), number(n))), to };
        let call = |f: &str, at| Action::Call { function: name(f), arguments: vec![], position: at };
        let steps = [step(1, when(-1, 9)), step(2, when(5, 7)), step(3, Action::Goto(11)), step(7, call("function_40", 7)), step(8, Action::Goto(11)), step(9, call("function_20", 9)), step(11, Action::Return(vec![]))];
        assert_eq!(cases(&steps), BTreeMap::from([(-1, 20), (5, 40)]));
    }

    #[test]
    fn ranges_may_have_a_file() {
        let d: Vec<u8> = [1000u16, 2999, 1, 9, 0, 5000, 5009, 0, 7, 1, 60000, 60099, 2, 40, 500].iter().flat_map(|v| v.to_le_bytes()).collect();
        let l = listed(&d);
        assert_eq!((l.len(), l[0], l[1].texts), (2, Range { first: 1000, last: 2999, file: 0, texts: (STORY, 9) }, (SYSTEM, 7)));
    }

    #[test]
    fn tables_with_rows_have_columns() {
        // Two rows of two cells from byte 8 on; each distance counts from its own place.
        let data = [7, 7, 8, 12, 99, 5, 98, 6];
        assert_eq!(column(&data, "*((*&8[v3] + &8[v3]) + 4)"), Some(vec![5, 6]));
        assert_eq!((column(&data, "v3"), column(&data, "*((*&28[v3] + &28[v3]) + 4)")), (None, None));
    }

    #[test]
    fn arguments_get_their_kind_from_the_program() {
        let call = |f: &str, arguments| step(0, Action::Call { function: name(f), arguments, position: 0 });
        let node = |steps| Node { file: 0, start: 0, common: None, steps: Ok(steps), kinds: BTreeMap::new() };
        let flag = Rc::new(Expr::Binary("+", name("a2"), number(TRAINER_FLAGS)));
        let mut s = Scripts {
            numbers: &SIXTH, ranges: vec![], names: HashMap::new(), shared: HashMap::new(), users: BTreeMap::new(), trainers: vec![], songs: vec![], items: vec![], hidden: vec![],
            files: vec![File { name: "0".into(), title: String::new(), texts: (1, 0), script: Script::default(), nodes: BTreeMap::from([(10, 0), (20, 1), (30, 2)]), cases: BTreeMap::new(), entry: 0, first: None }],
            nodes: vec![
                node(vec![step(0, Action::Set { target: name("v1"), value: name("a3") }), call("native_9adf1616", vec![name("v1"), number(0)]), call("native_133daa6a", vec![flag])]),
                node(vec![call("function_10", vec![number(1), number(2), name("a1")])]),
                // A line of other texts
                node(vec![call("native_9adf1616", vec![name("a1"), number(2)])]),
            ],
        };
        s.find_kinds();
        assert_eq!(s.nodes[0].kinds, BTreeMap::from([(2, Kind::Line), (1, Kind::Trainer)]));
        assert_eq!((&s.nodes[1].kinds, s.nodes[2].kinds.len()), (&BTreeMap::from([(0, Kind::Line)]), 0));
    }
}
