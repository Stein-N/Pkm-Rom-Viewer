//! Scripts of Let's Go Pikachu and Eevee. Unlike in the later games, the
//! program still has the names of its functions, and every person and sign has
//! a script of its own: a case at the start of a file that leads to a function.

use super::pawn_scripts::{COMMON, Functions, keys};
use super::scripts::Scripts;
use super::texts::Texts;
use crate::gamedata::{Dataset, Users, used_by};
use crate::lua::chunk::Constant;
use crate::lua::flow::{Action, Expr, Step};
use crate::pawn::{self, Script};
use rayon::prelude::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

type E = Rc<Expr>;

/// Checksum of the name of a function of the program
pub fn native_hash(name: &str) -> u32 {
    name.bytes().fold(0, |h: u32, b| h.wrapping_mul(131) ^ u32::from(b))
}

/// Checksum of the name of a sound event
fn sound_hash(name: &str) -> u32 {
    crate::switch::events::event_id(name)
}

/// What an argument is, where the number alone does not tell
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// Where a text is in the data of the script
    Text,
    Item,
    Pokemon,
    /// Checksum of the name of a sound
    Sound,
}

const KINDS: &[(&str, usize, Kind)] = &[
    ("AddTitleMonsNo", 0, Kind::Pokemon),
    ("ChangeTitleMonsNo", 0, Kind::Pokemon),
    ("DebugPrintFloat4", 0, Kind::Text),
    ("DebugPrintInt4", 0, Kind::Text),
    ("DeleteActionLogScenario", 0, Kind::Text),
    ("ExtraMsgLoad", 0, Kind::Text),
    ("GetAnimationStateBoolParameter_", 1, Kind::Text),
    ("GetFnvHash64", 0, Kind::Text),
    ("GetPocketNumberFromItemNumber_", 0, Kind::Item),
    ("GetWazaNoFromItemNo_", 0, Kind::Item),
    ("IsActiveEventSystemSE_", 0, Kind::Sound),
    ("IsAnimationStateName_", 1, Kind::Text),
    ("IsGetTitleMonsNo", 0, Kind::Pokemon),
    ("ItemAdd", 0, Kind::Item),
    ("ItemAddCheck", 0, Kind::Item),
    ("ItemGetNum", 0, Kind::Item),
    ("ItemIsEventItem", 0, Kind::Item),
    ("ItemIsWazaMachine", 0, Kind::Item),
    ("ItemSub", 0, Kind::Item),
    ("JinglePlay", 0, Kind::Sound),
    ("PlayCutin_", 0, Kind::Text),
    ("PlayDemoScene_", 0, Kind::Text),
    ("PlayParticleVfx_", 2, Kind::Text),
    ("PlayPokemonMotion", 2, Kind::Text),
    ("PokemonVoicePlay", 0, Kind::Pokemon),
    ("PostSoundEventBGM", 0, Kind::Sound),
    ("PostSoundEventSE", 0, Kind::Sound),
    ("SaveActionLogScenario", 0, Kind::Text),
    ("SetAnimationStateBoolParameter_", 1, Kind::Text),
    ("SetAnimationStateFloatParameter_", 1, Kind::Text),
    ("SetAnimationStateIntParameter_", 1, Kind::Text),
    ("SetAnimationStateTrigger_", 1, Kind::Text),
    ("SetupGadget_", 0, Kind::Text),
    ("SoundSetState", 0, Kind::Sound),
    ("SoundSetState", 1, Kind::Sound),
    ("StartPlayMotionDisableLookAt_", 1, Kind::Text),
    ("printf", 0, Kind::Text),
];

pub struct Source {
    /// Name of the file, without folder and ending
    pub name: String,
    pub data: Vec<u8>,
    /// File with its texts: "script/main_event_0010"
    pub texts: Option<String>,
}

/// Names for all kinds of numbers
#[derive(Default)]
pub struct Words {
    /// Names of objects, flags, labels and so on, and ids of records, by checksum
    pub names: HashMap<u64, String>,
    /// Scripts of objects: checksum, name of the script and its file
    pub cases: HashMap<u64, (String, String)>,
    /// All words in the program
    pub program: HashSet<String>,
    pub flags: HashSet<String>,
    pub variables: HashSet<String>,
}

/// Words of the program that may be names
pub fn program_words(code: &[Vec<u8>]) -> HashSet<String> {
    let is_word = |w: &[u8]| (3..64).contains(&w.len()) && !w[0].is_ascii_digit() && w.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_');
    code.iter().skip(1).flat_map(|s| s.split(|b| *b == 0)).filter(|w| is_word(w)).map(|w| String::from_utf8_lossy(w).into_owned()).collect()
}

/// A text in the data of a script, which has one letter in each cell
fn text(s: &Script, at: i64) -> Option<String> {
    let start = usize::try_from(at).ok().filter(|a| a % 8 == 0)? / 8;
    // Something else ends in front of it.
    if start > 0 && *s.data.get(start - 1)? != 0 {
        return None;
    }
    let letters: Vec<u8> = s.data.get(start..)?.iter().take_while(|c| **c != 0).map(|c| u8::try_from(*c).ok().filter(|b| (32..127).contains(b) || *b == b'\n')).collect::<Option<_>>()?;
    (letters.len() > 1).then(|| String::from_utf8_lossy(&letters).into_owned())
}

/// Scripts keep numbers with a point in the same cells as whole ones. Those
/// that somebody wrote down are short, unlike the ones that checksums give.
fn point(n: i64) -> Option<f64> {
    let v = f64::from_bits(n as u64);
    let size = v.abs();
    let written = |v: f64| format!("{v}").bytes().filter(u8::is_ascii_digit).count();
    ((1e-5..1e7).contains(&size) && (written(v) <= 9 || f64::from(v as f32) == v)).then_some(v)
}

/// The same expression with other constants
fn mapped(e: &E, f: &dyn Fn(i64) -> Option<Constant>) -> E {
    let go = |e: &E| mapped(e, f);
    match &**e {
        Expr::Constant(Constant::Int(n)) => f(*n).map_or_else(|| e.clone(), |c| Rc::new(Expr::Constant(c))),
        Expr::Field(a, b) => Rc::new(Expr::Field(go(a), go(b))),
        Expr::Unary(s, a) => Rc::new(Expr::Unary(s, go(a))),
        Expr::Binary(s, a, b) => Rc::new(Expr::Binary(s, go(a), go(b))),
        _ => e.clone(),
    }
}

/// Where lists in the data of a script begin that an expression reads from
fn lists_in(e: &Expr, out: &mut BTreeSet<i64>) {
    e.any(&mut |p| {
        if let Expr::Field(list, _) = p
            && let Some(at) = int(list).filter(|a| *a > 0 && a % 8 == 0)
        {
            out.insert(at);
        }
        false
    });
}

/// Rows of a table in the data of a script: it starts with the distance to each row.
fn table(data: &[i64], at: i64) -> Option<Vec<&[i64]>> {
    let first = usize::try_from(at / 8).ok()?;
    let start = |i: usize| Some(first + i + usize::try_from(*data.get(first + i)?).ok().filter(|d| d % 8 == 0)? / 8);
    let count = start(0)?.checked_sub(first).filter(|n| (1..400).contains(n))?;
    let starts: Vec<usize> = (0..count).map(start).collect::<Option<_>>()?;
    // All rows but the last one end where the next one begins. It is as long as the one before.
    let size = |i: usize| match starts.get(i + 1) {
        Some(next) => next.checked_sub(starts[i]),
        None if i > 0 => starts[i].checked_sub(starts[i - 1]),
        None => None,
    };
    (0..count).map(|i| data.get(starts[i]..starts[i] + size(i).filter(|n| (1..400).contains(n))?)).collect()
}

fn int(e: &Expr) -> Option<i64> {
    if let Expr::Constant(Constant::Int(n)) = e { Some(*n) } else { None }
}

fn name(e: &Expr) -> Option<&str> {
    if let Expr::Name(n) = e { Some(n) } else { None }
}

/// Number of an argument: "a3"
fn argument(e: &Expr) -> Option<usize> {
    name(e)?.strip_prefix('a')?.parse::<usize>().ok()?.checked_sub(1)
}

/// Place of a function of the script itself: "function_1059"
fn place(n: &str) -> Option<usize> {
    n.strip_prefix("function_")?.parse().ok()
}

/// The function of the program that one only hands its arguments on to
fn wraps(steps: &[Step]) -> Option<String> {
    let [call, end] = steps else { return None };
    let (Action::Call { function, arguments, position }, Action::Return(back)) = (&call.action, &end.action) else { return None };
    let given = arguments.iter().enumerate().all(|(i, a)| argument(a) == Some(i));
    let same = back.iter().all(|b| matches!(&**b, Expr::Returned(p, 0) if p == position) || int(b) == Some(0));
    name(function).filter(|n| given && same && place(n).is_none()).map(str::to_owned)
}

struct File {
    name: String,
    texts: String,
    script: Script,
    functions: Functions,
    start: usize,
    /// What the scripts of objects lead to: checksum and function, none if
    /// there is more to it than a call
    cases: HashMap<u64, Option<usize>>,
}

/// Kinds of the arguments of a function
type Kinds = BTreeMap<usize, Kind>;

pub struct Reader<'a> {
    words: &'a Words,
    /// Checksums of the scripts of objects by their names
    called: HashMap<&'a str, u64>,
    natives: HashMap<u32, String>,
    sounds: HashMap<u32, &'a str>,
    files: Vec<File>,
    count: HashMap<u64, usize>,
    /// Functions that only stand for one of the program
    plain: HashMap<u64, String>,
    kinds: HashMap<u64, Kinds>,
}

impl<'a> Reader<'a> {
    pub fn new(sources: Vec<Source>, words: &'a Words) -> Self {
        let files: Vec<File> = sources.into_par_iter().filter_map(|s| {
            let script = pawn::read(&s.data).ok()?;
            let functions = keys(&script);
            let start = script.functions().ok()?.first()?.0;
            Some(File { texts: s.texts.unwrap_or_else(|| s.name.clone()), name: s.name, script, functions, start, cases: HashMap::new() })
        }).collect();
        let mut count: HashMap<u64, usize> = HashMap::new();
        for f in &files {
            f.functions.values().map(|v| v.1).collect::<BTreeSet<_>>().into_iter().for_each(|k| *count.entry(k).or_default() += 1);
        }
        let natives = words.program.iter().map(|w| (native_hash(w), w.clone())).collect();
        let sounds = words.program.iter().map(|w| (sound_hash(w), w.as_str())).collect();
        let called = words.cases.iter().map(|(h, c)| (c.0.as_str(), *h)).collect();
        let mut out = Self { words, called, natives, sounds, files, count, plain: HashMap::new(), kinds: HashMap::new() };
        out.find_cases();
        out.find_kinds();
        out
    }

    fn is_common(&self, key: u64) -> bool {
        self.count.get(&key).is_some_and(|n| *n >= COMMON)
    }

    fn steps(&self, f: &File, start: usize, end: usize, names: &dyn Fn(i64) -> Option<String>) -> anyhow::Result<Vec<Step>> {
        let native = |h: u32| self.natives.get(&h).cloned().unwrap_or_else(|| format!("native_{h:08x}"));
        f.script.steps(start, end, names, &native)
    }

    /// The start of a file compares the number of the script it is to run.
    fn find_cases(&mut self) {
        let found: Vec<HashMap<u64, Option<usize>>> = self.files.par_iter().map(|f| {
            let Some((end, _)) = f.functions.get(&f.start) else { return HashMap::new() };
            let Ok(steps) = self.steps(f, f.start, *end, &|_| None) else { return HashMap::new() };
            let place_of: HashMap<usize, usize> = steps.iter().enumerate().rev().map(|(i, s)| (s.at, i)).collect();
            // A single call without anything else
            let called = |to: usize| match &steps[*place_of.get(&to)?..] {
                [a, b, ..] if matches!(b.action, Action::Goto(_) | Action::Return(_)) => match &a.action {
                    Action::Call { function, arguments, .. } if arguments.is_empty() => place(name(function)?),
                    _ => None,
                },
                _ => None,
            };
            steps.iter().filter_map(|s| match &s.action {
                Action::If { condition, to } => match &**condition {
                    Expr::Binary("==", a, b) if name(a).is_some_and(|n| n.starts_with('g')) => Some((int(b)? as u64, called(*to))),
                    _ => None,
                },
                _ => None,
            }).collect()
        }).collect();
        self.files.iter_mut().zip(found).for_each(|(f, c)| f.cases = c);
    }

    fn native_kinds(name: &str) -> Kinds {
        KINDS.iter().filter(|k| k.0 == name).map(|k| (k.1, k.2)).collect()
    }

    /// Kinds of the arguments of what is called in a file
    fn kinds_of(&self, f: &File, name: &str) -> Kinds {
        match place(name).and_then(|p| f.functions.get(&p)) {
            Some((_, k)) => self.kinds.get(k).cloned().unwrap_or_default(),
            None => Self::native_kinds(name),
        }
    }

    /// A function whose argument goes on to another one has the same kind of argument.
    fn find_kinds(&mut self) {
        /// Function, what it is given, and which argument of the caller that is
        type Call = (String, Vec<(usize, usize)>);
        let mut seen = HashSet::new();
        let list: Vec<(usize, usize, usize, u64)> = self.files.iter().enumerate().flat_map(|(i, f)| f.functions.iter().map(move |(a, (b, k))| (i, *a, *b, *k))).filter(|f| seen.insert(f.3)).collect();
        let read = |&(i, a, b, k): &(usize, usize, usize, u64)| -> Option<(u64, usize, Option<String>, Vec<Call>)> {
            let steps = self.steps(&self.files[i], a, b, &|_| None).ok()?;
            let calls = steps.iter().filter_map(|s| match &s.action {
                Action::Call { function, arguments, .. } => {
                    let own: Vec<(usize, usize)> = arguments.iter().enumerate().filter_map(|(n, e)| Some((n, argument(e)?))).collect();
                    (!own.is_empty()).then(|| Some((name(function)?.to_owned(), own)))?
                }
                _ => None,
            }).collect();
            Some((k, i, wraps(&steps), calls))
        };
        let found: Vec<_> = list.par_iter().filter_map(read).collect();
        self.plain = found.iter().filter(|f| self.is_common(f.0)).filter_map(|f| Some((f.0, f.2.clone()?))).collect();
        loop {
            let mut changed = false;
            for (k, file, _, calls) in &found {
                for (function, own) in calls {
                    let of = self.kinds_of(&self.files[*file], function);
                    for (theirs, mine) in own {
                        if let Some(kind) = of.get(theirs) {
                            changed |= self.kinds.entry(*k).or_default().insert(*mine, *kind).is_none();
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }

    /// Id of the record for a function
    fn id(&self, f: &File, at: usize, key: u64) -> String {
        match () {
            _ if at == f.start => format!("script/{}", f.name),
            _ if self.is_common(key) => format!("script/library.{key:016x}"),
            _ => format!("script/{}.{at}", f.name),
        }
    }

    /// Record that a script of an object leads to
    pub fn script(&self, hash: u64) -> Option<String> {
        let (_, file) = self.words.cases.get(&hash)?;
        let f = self.files.iter().find(|f| f.name == *file)?;
        let at = f.cases.get(&hash).copied().flatten().filter(|a| f.functions.contains_key(a)).unwrap_or(f.start);
        Some(self.id(f, at, f.functions.get(&at)?.1))
    }

    /// The start of a file, if the game has it
    pub fn file(&self, name: &str) -> Option<String> {
        self.files.iter().any(|f| f.name == name).then(|| format!("script/{name}"))
    }

    /// Words for the checksums in a script
    fn word(&self, n: i64) -> Option<String> {
        let h = n as u64;
        self.words.cases.get(&h).map(|c| c.0.clone()).or_else(|| self.words.names.get(&h).cloned())
    }

    /// Puts texts, sounds and numbers with a point where the script only has a cell.
    fn explained(&self, f: &File, e: &E, kind: Option<Kind>) -> E {
        let constant = |n: i64| match kind {
            Some(Kind::Text) => text(&f.script, n).map(|t| Constant::Text(t.into())),
            Some(Kind::Sound) => u32::try_from(n).ok().and_then(|h| self.sounds.get(&h)).map(|w| Constant::Text((*w).into())),
            _ if n.unsigned_abs() <= u64::from(u32::MAX) => None,
            _ => Some(point(n).map_or_else(|| Constant::Text(format!("{:#018x}", n as u64).into()), Constant::Real)),
        };
        mapped(e, &constant)
    }

    /// Writes a record for each function. `users` are those of the scripts by checksum.
    pub fn finish(&self, users: &HashMap<u64, Users>, texts: &mut Texts, out: &mut Dataset) {
        struct Found {
            file: usize,
            at: usize,
            id: String,
            name: String,
            value: Value,
            texts: BTreeSet<(usize, usize)>,
            /// Functions of the same file that it calls
            calls: BTreeSet<usize>,
        }
        let shared: &Texts = texts;
        let known: &Dataset = out;
        let scripts = Scripts::default();
        // Names of functions that are the script of an object
        let named: Vec<HashMap<usize, &str>> = self.files.iter().map(|f| {
            let mut l: Vec<(usize, &str)> = f.cases.iter().filter_map(|(h, a)| Some(((*a)?, self.words.cases.get(h)?.0.as_str()))).collect();
            l.sort();
            l.into_iter().rev().collect()
        }).collect();
        let one = |&(i, a, b, key): &(usize, usize, usize, u64)| -> Found {
            let f = &self.files[i];
            let id = self.id(f, a, key);
            let title = match id.strip_prefix("script/library.") {
                Some(k) => format!("Bibliothek · {k}"),
                None if a == f.start => f.name.clone(),
                None => named[i].get(&a).map_or_else(|| format!("{} · {a}", f.name), |n| format!("{} · {n}", f.name)),
            };
            let (mut used, mut calls) = (BTreeSet::new(), BTreeSet::new());
            let value = match self.steps(f, a, b, &|n| self.word(n)) {
                Ok(steps) => {
                    let mut called: BTreeMap<String, String> = BTreeMap::new();
                    let mut kinds: Vec<Kinds> = Vec::new();
                    let mut lists = BTreeSet::new();
                    for s in &steps {
                        match &s.action {
                            Action::Call { arguments: l, .. } | Action::Return(l) => l.iter().for_each(|e| lists_in(e, &mut lists)),
                            Action::Set { target, value } => [target, value].iter().for_each(|e| lists_in(e, &mut lists)),
                            Action::If { condition, .. } => lists_in(condition, &mut lists),
                            _ => {}
                        }
                    }
                    let steps: Vec<Step> = steps.into_iter().map(|s| {
                        let plain = |e: &E| self.explained(f, e, None);
                        let action = match s.action {
                            Action::Call { function, arguments, position } => {
                                let n = name(&function).unwrap_or_default().to_owned();
                                let of = self.kinds_of(f, &n);
                                let arguments = arguments.iter().enumerate().map(|(k, e)| self.explained(f, e, of.get(&k).copied())).collect();
                                kinds.push(of);
                                let mut word = n.clone();
                                if let Some((at, (_, k))) = place(&n).and_then(|p| Some((p, f.functions.get(&p)?))) {
                                    calls.insert(at);
                                    if let Some(p) = self.plain.get(k) {
                                        word = p.clone();
                                    } else {
                                        let id = self.id(f, at, *k);
                                        if let Some(k) = id.strip_prefix("script/library.") {
                                            word = format!("library_{k}");
                                        }
                                        called.insert(word.clone(), id);
                                    }
                                }
                                Action::Call { function: Rc::new(Expr::Name(word)), arguments, position }
                            }
                            Action::Set { target, value } => Action::Set { target: plain(&target), value: plain(&value) },
                            Action::If { condition, to } => Action::If { condition: plain(&condition), to },
                            Action::Return(l) => Action::Return(l.iter().map(plain).collect()),
                            other => other,
                        };
                        Step { action, ..s }
                    }).collect();
                    let (mut commands, unknown) = scripts.commands(&steps, &f.texts, shared, &mut used);
                    let mut kinds = kinds.into_iter();
                    for (c, s) in commands.iter_mut().zip(&steps) {
                        match s.action {
                            Action::Call { .. } => self.explain(f, c, &kinds.next().unwrap_or_default(), &called, known),
                            Action::Set { .. } if c["value"].as_str().is_some_and(|v| v.starts_with("gift/")) => c["gift"] = c["value"].clone(),
                            _ => {}
                        }
                    }
                    let mut v = json!({"language": "pawn", "translated": true, "commands": commands});
                    let tables: Vec<Value> = lists.iter().filter_map(|a| Some(json!({"address": a, "rows": self.table(f, *a)?}))).collect();
                    if !tables.is_empty() {
                        v["tables"] = tables.into();
                    }
                    if unknown > 0 {
                        v["unknown_commands"] = json!(unknown);
                    }
                    v
                }
                Err(e) => json!({"language": "pawn", "translated": false, "commands": [], "problem": format!("{e:#}")}),
            };
            Found { file: i, at: a, id, name: title, value, texts: used, calls }
        };
        let mut seen = HashSet::new();
        let mut list: Vec<(usize, usize, usize, u64)> = Vec::new();
        for (i, f) in self.files.iter().enumerate() {
            let mut own: Vec<(usize, usize, u64)> = f.functions.iter().map(|(a, (b, k))| (*a, *b, *k)).collect();
            own.sort_by_key(|o| (o.0 != f.start, o.0));
            list.extend(own.into_iter().filter(|(a, _, k)| *a == f.start || !self.is_common(*k)).map(|(a, b, k)| (i, a, b, k)));
        }
        for (i, f) in self.files.iter().enumerate() {
            list.extend(f.functions.iter().filter(|(a, (_, k))| **a != f.start && self.is_common(*k) && !self.plain.contains_key(k) && seen.insert(*k)).map(|(a, (b, k))| (i, *a, *b, *k)));
        }
        let found: Vec<Found> = list.par_iter().map(one).collect();
        // Who starts a script also uses the functions that it calls.
        let index: HashMap<(usize, usize), usize> = found.iter().enumerate().map(|(n, f)| ((f.file, f.at), n)).collect();
        let mut whose: Vec<Users> = found.iter().map(|_| Users::new()).collect();
        let mut starts: Vec<Users> = found.iter().map(|_| Users::new()).collect();
        let mut hashes: Vec<&u64> = users.keys().collect();
        hashes.sort();
        let add = |list: &mut Users, more: &Users| more.iter().for_each(|u| if !list.contains(u) { list.push(u.clone()) });
        for h in hashes {
            let Some((_, file)) = self.words.cases.get(h) else { continue };
            let Some(i) = self.files.iter().position(|f| f.name == *file) else { continue };
            let f = &self.files[i];
            let direct = f.cases.get(h).copied().flatten().filter(|a| f.functions.contains_key(a));
            if let Some(n) = index.get(&(i, f.start)) {
                add(&mut starts[*n], &users[h]);
                // Without a case of its own the whole file may run.
                if direct.is_none() {
                    add(&mut whose[*n], &users[h]);
                }
            }
            let (mut open, mut done) = (direct.into_iter().collect::<Vec<_>>(), BTreeSet::new());
            if let Some(n) = direct.and_then(|a| index.get(&(i, a))) {
                add(&mut starts[*n], &users[h]);
            }
            while let Some(a) = open.pop() {
                if !done.insert(a) {
                    continue;
                }
                if let Some(n) = index.get(&(i, a)) {
                    add(&mut whose[*n], &users[h]);
                    open.extend(found[*n].calls.iter().copied().filter(|c| !done.contains(c)));
                }
            }
        }
        let (mut unknown, mut failed) = (0, 0);
        for ((mut f, whose), mut starts) in found.into_iter().zip(whose).zip(starts) {
            unknown += f.value["unknown_commands"].as_u64().unwrap_or(0);
            failed += u64::from(f.value["translated"] == false);
            for p in &f.texts {
                match whose.is_empty() {
                    true => _ = texts.used(*p, &f.id, "script"),
                    false => whose.iter().for_each(|(map, by)| _ = texts.used(*p, map, by)),
                }
            }
            starts.sort();
            f.value["used_by"] = used_by(&starts);
            out.add("scripts", f.id, f.name, f.value);
        }
        if unknown > 0 {
            out.notes.push(format!("{unknown} Befehle in Skripten sind Funktionen des Programms, deren Namen nicht im Spiel stehen."));
        }
        if failed > 0 {
            out.notes.push(format!("{failed} Skripte ließen sich nicht übersetzen."));
        }
        owners(out);
        battles(out);
        editions(out);
        // Others are only in a list of a file.
        let lonely: Vec<String> = ["gifts", "shops"].iter().flat_map(|t| out.table(t)).filter(|r| r.value["place"].is_null()).map(|r| r.id.clone()).collect();
        for id in lonely {
            let holds = |f: &&File| f.script.data.iter().any(|n| self.words.names.get(&(*n as u64)) == Some(&id));
            let Some(f) = self.files.iter().find(holds) else { continue };
            let list = out.get(&format!("script/{}", f.name)).map(|s| s.value["used_by"].clone());
            if let (Some(list), Some(r)) = (list.filter(|l| l.as_array().is_some_and(|l| !l.is_empty())), out.get_mut(&id)) {
                r.value["place"] = list[0]["map"].clone();
                r.value["used_by"] = list;
            }
        }
    }

    /// A cell of the data
    fn cell(&self, n: i64) -> Value {
        match self.word(n) {
            Some(w) => json!(w),
            None if n.unsigned_abs() <= u64::from(u32::MAX) => json!(n),
            None => point(n).map_or_else(|| json!(format!("{:#018x}", n as u64)), |v| json!(v)),
        }
    }

    /// Values of a list in the data of a script
    fn list(&self, f: &File, at: i64, bytes: i64) -> Option<Vec<Value>> {
        let (start, count) = (usize::try_from(at / 8).ok()?, usize::try_from(bytes / 8).ok().filter(|n| *n <= 400)?);
        Some(f.script.data.get(start..start + count)?.iter().map(|n| self.cell(*n)).collect())
    }

    /// A table in the data. Rows of letters are a text.
    fn table(&self, f: &File, at: i64) -> Option<Value> {
        let row = |r: &[i64]| -> Value {
            let letters: Vec<u8> = r.iter().take_while(|c| **c != 0).filter_map(|c| u8::try_from(*c).ok().filter(|b| (32..127).contains(b))).collect();
            if letters.len() > 2 && r[letters.len()..].iter().all(|c| *c == 0) { json!(String::from_utf8_lossy(&letters)) } else { r.iter().map(|n| self.cell(*n)).collect() }
        };
        Some(table(&f.script.data, at)?.into_iter().map(row).collect())
    }

    /// Adds the records that a command is about.
    fn explain(&self, f: &File, c: &mut Value, kinds: &Kinds, called: &BTreeMap<String, String>, known: &Dataset) {
        if let Some(id) = c["command"].as_str().and_then(|n| called.get(n)) {
            c["script"] = json!(id);
        }
        let arguments = c["arguments"].as_array().cloned().unwrap_or_default();
        // A list goes from the data of the script into variables.
        if let ("copy", [_, from, size]) = (c["command"].as_str().unwrap_or_default(), &arguments[..]) {
            c["values"] = json!(from.as_i64().zip(size.as_i64()).and_then(|(a, n)| self.list(f, a, n)));
        }
        for (k, a) in arguments.iter().enumerate() {
            let number = a.as_i64().filter(|n| *n > 0);
            let of = |table: &str| Some(format!("{table}/{}", number?)).filter(|id| known.get(id).is_some());
            match kinds.get(&k) {
                Some(Kind::Item) => c["item"] = json!(of("item")),
                Some(Kind::Pokemon) => c["pokemon"] = json!(of("pokemon")),
                _ => {}
            }
            let Some(w) = a.as_str() else { continue };
            let id = |table: &str| Some(format!("{table}/{w}")).filter(|id| known.get(id).is_some());
            if w.starts_with("gift/") || w.starts_with("shop/") {
                c[&w[..4]] = json!(w);
            } else if self.words.flags.contains(w) {
                c["flag"] = json!(w);
            } else if self.words.variables.contains(w) {
                c["variable"] = json!(w);
            } else if let Some(t) = id("trainer") {
                c["trainer"] = json!(t);
            } else if let Some(m) = id("map") {
                c["map"] = json!(m);
            } else if let Some(h) = self.called.get(w) {
                c["script"] = json!(self.script(*h));
            }
        }
        if let Some(o) = c.as_object_mut() {
            o.retain(|_, v| !v.is_null());
        }
    }
}

/// What a script gets if it asks for the edition
const VERSIONS: [(&str, &str); 2] = [("42", "pikachu"), ("43", "eevee")];

/// The developers left some places in which they tried things out.
fn is_test(map: &str) -> bool {
    ["map/outdoor", "map/indoor"].contains(&map) || map.starts_with("map/test_")
}

/// Notes at shops and gifts whose scripts name them.
fn owners(out: &mut Dataset) {
    let scripts = out.table("scripts");
    let by_id: HashMap<&str, &Value> = scripts.iter().map(|r| (r.id.as_str(), &r.value)).collect();
    let mut found: BTreeMap<String, Vec<(Value, Value)>> = BTreeMap::new();
    for s in scripts.iter().filter(|s| s.id.contains('.')) {
        let users: Vec<(Value, Value)> = s.value["used_by"].as_array().into_iter().flatten().map(|u| (u["map"].clone(), u["by"].clone())).collect();
        if users.is_empty() {
            continue;
        }
        let (mut seen, mut open) = (BTreeSet::from([s.id.as_str()]), vec![&s.value]);
        while let Some(v) = open.pop() {
            for c in v["commands"].as_array().into_iter().flatten() {
                for id in ["shop", "gift"].iter().filter_map(|k| c[*k].as_str()) {
                    let l = found.entry(id.to_owned()).or_default();
                    users.iter().for_each(|u| if !l.contains(u) { l.push(u.clone()) });
                }
                open.extend(c["script"].as_str().filter(|n| !n.contains("library.") && n.contains('.') && seen.insert(n)).and_then(|n| by_id.get(n)));
            }
        }
    }
    for (id, users) in found {
        if let Some(r) = out.get_mut(&id) {
            let place = users.iter().find(|u| !u.0.as_str().is_some_and(is_test)).unwrap_or(&users[0]).0.clone();
            r.value["used_by"] = users.iter().map(|(map, by)| json!({"map": map, "by": by})).collect();
            r.value["place"] = place;
        }
    }
}

/// Checksums of the flags that the scripts for a new game set. Objects with such
/// a flag are hidden until the story takes it back. Where the editions differ
/// it is the first one, whose branch comes first.
pub fn set_at_start(amx: &[u8]) -> HashSet<u64> {
    let Ok(script) = pawn::read(amx) else { return HashSet::new() };
    let native = |h: u32| if h == native_hash("FlagSet") { "FlagSet".to_owned() } else { format!("native_{h:08x}") };
    let mut out = HashSet::new();
    for (start, end) in script.functions().unwrap_or_default() {
        let Ok(steps) = script.steps(start, end, &|_| None, &native) else { continue };
        let places: HashMap<usize, usize> = steps.iter().enumerate().rev().map(|(i, s)| (s.at, i)).collect();
        let (mut at, mut seen) = (0, HashSet::new());
        while let Some(s) = steps.get(at).filter(|_| seen.insert(at)) {
            at = match &s.action {
                Action::Goto(to) => match places.get(to) {
                    Some(p) => *p,
                    None => break,
                },
                Action::Return(_) => break,
                Action::Call { function, arguments, .. } if name(function) == Some("FlagSet") => {
                    out.extend(arguments.first().and_then(|a| int(a)).map(|n| n as u64));
                    at + 1
                }
                _ => at + 1,
            };
        }
    }
    out
}

/// Which edition may come to each command, by the questions of a script for it
fn reach(commands: &[Value]) -> Vec<[bool; 2]> {
    let labels: HashMap<&str, usize> = commands.iter().enumerate().filter_map(|(i, c)| Some((c["label"].as_str()?, i))).collect();
    let asked: HashSet<&str> = commands.iter().filter(|c| c["command"] == "RomGetVersion").filter_map(|c| c["result"].as_str()).collect();
    // Edition for which a condition holds, if it is about nothing else
    let holds = |c: &str| -> Option<[bool; 2]> {
        let (inner, turned) = c.strip_prefix('(').and_then(|c| c.strip_suffix(") == 0")).map_or((c, false), |i| (i, true));
        let (_, number) = inner.split_once(" == ").filter(|(v, _)| asked.contains(v))?;
        let k = VERSIONS.iter().position(|v| v.0 == number)?;
        Some(std::array::from_fn(|i| (i == k) != turned))
    };
    let mut out = vec![[false; 2]; commands.len()];
    let mut open = vec![(0, [true; 2])];
    while let Some((at, by)) = open.pop() {
        let (Some(c), Some(old)) = (commands.get(at), out.get(at).copied()) else { continue };
        let now = [old[0] || by[0], old[1] || by[1]];
        if now == old {
            continue;
        }
        out[at] = now;
        let to = c["to"].as_str().and_then(|l| labels.get(l)).copied();
        let (jump, on) = match c["command"].as_str() {
            Some("return") => ([false; 2], [false; 2]),
            Some("goto") => (now, [false; 2]),
            Some("if") => match c["condition"].as_str().and_then(holds) {
                Some(h) => (std::array::from_fn(|k| now[k] && h[k]), std::array::from_fn(|k| now[k] && !h[k])),
                None => (now, now),
            },
            _ => ([false; 2], now),
        };
        open.extend(to.map(|t| (t, jump)));
        open.push((at + 1, on));
    }
    out
}

/// Whether anything needs what a command has put into a variable, before it
/// gets another value
fn is_read(commands: &[Value], from: usize) -> bool {
    let labels: HashMap<&str, usize> = commands.iter().enumerate().filter_map(|(i, c)| Some((c["label"].as_str()?, i))).collect();
    let Some(variable) = commands[from]["target"].as_str() else { return true };
    let names = |v: &Value| v.to_string().split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == variable);
    let (mut open, mut seen) = (vec![from + 1], HashSet::new());
    while let Some(i) = open.pop() {
        let Some(c) = commands.get(i).filter(|_| seen.insert(i)) else { continue };
        let is_new = c["command"] == "set" && c["target"] == variable;
        if if is_new { names(&c["value"]) } else { names(c) } {
            return true;
        }
        if is_new || c["command"] == "return" {
            continue;
        }
        open.extend(c["to"].as_str().and_then(|l| labels.get(l)));
        if c["command"] != "goto" {
            open.push(i + 1);
        }
    }
    false
}

/// Names the trainers of battles, which scripts call by their number.
fn battles(out: &mut Dataset) {
    let numbers: HashMap<u64, String> = out.table("trainers").iter().filter_map(|r| Some((r.value["number"].as_u64()?, r.id.clone()))).collect();
    // Functions and those of their arguments that are the number of a trainer
    let mut places: HashMap<String, BTreeSet<usize>> = HashMap::from([("CallTrainerBattleCore".to_owned(), BTreeSet::from([0, 1, 2]))]);
    let of = |c: &Value| c["script"].as_str().or_else(|| c["command"].as_str()).unwrap_or_default().to_owned();
    loop {
        let mut more = Vec::new();
        for s in out.table("scripts") {
            for c in s.value["commands"].as_array().into_iter().flatten() {
                for k in places.get(&of(c)).into_iter().flatten() {
                    if let Some(n) = c["arguments"][*k]["expression"].as_str().and_then(|e| e.strip_prefix('a')?.parse::<usize>().ok()).and_then(|n| n.checked_sub(1)) {
                        more.push((s.id.clone(), n));
                    }
                }
            }
        }
        let before = places.values().map(BTreeSet::len).sum::<usize>();
        more.into_iter().for_each(|(id, n)| _ = places.entry(id).or_default().insert(n));
        if places.values().map(BTreeSet::len).sum::<usize>() == before {
            break;
        }
    }
    let ids: Vec<String> = out.table("scripts").iter().map(|s| s.id.clone()).collect();
    for id in ids {
        let Some(commands) = out.get_mut(&id).and_then(|r| r.value["commands"].as_array_mut()) else { continue };
        let mut found: Vec<(usize, String)> = Vec::new();
        for (i, c) in commands.iter().enumerate() {
            for k in places.get(&of(c)).into_iter().flatten() {
                let a = &c["arguments"][*k];
                let named = |n: u64| numbers.get(&n).cloned();
                found.extend(a.as_u64().and_then(named).map(|t| (i, t)));
                // A variable got its number before.
                if let Some(v) = a["expression"].as_str() {
                    let set = commands.iter().enumerate().take(i).filter(|(_, c)| c["command"] == "set" && c["target"] == v);
                    found.extend(set.filter_map(|(n, c)| Some((n, named(c["value"].as_u64()?)?))));
                }
            }
        }
        for (i, t) in found {
            if commands[i]["trainer"].is_null() {
                commands[i]["trainer"] = json!(t);
            }
        }
    }
}

/// Notes at gifts, trainers and people that only one edition has.
fn editions(out: &mut Dataset) {
    let mut seen: BTreeMap<String, [bool; 2]> = BTreeMap::new();
    // Flags by who sets them, and those that a script takes back
    let (mut set, mut taken): (BTreeMap<String, [bool; 2]>, HashSet<String>) = Default::default();
    let mut note = |id: &str, by: [bool; 2]| {
        let e = seen.entry(id.to_owned()).or_default();
        *e = [e[0] || by[0], e[1] || by[1]];
    };
    for s in out.table("scripts") {
        let commands = s.value["commands"].as_array().map_or(&[][..], Vec::as_slice);
        for (i, (c, by)) in commands.iter().zip(reach(commands)).enumerate() {
            if c["command"] != "set" || is_read(commands, i) {
                ["gift", "trainer"].iter().filter_map(|k| c[*k].as_str()).for_each(|id| note(id, by));
            }
            let Some(flag) = c["flag"].as_str() else { continue };
            if c["command"] == "FlagSet" && s.id.starts_with("script/init_scr.") {
                let e = set.entry(flag.to_owned()).or_default();
                *e = [e[0] || by[0], e[1] || by[1]];
            } else if c["command"] != "FlagGet" {
                taken.insert(flag.to_owned());
            }
        }
    }
    let only = |by: [bool; 2]| VERSIONS.iter().zip(by).filter(|_| by[0] != by[1]).find(|(_, b)| *b).map(|(v, _)| v.1);
    let mut maps = Vec::new();
    for m in out.table("maps") {
        for (i, p) in m.value["people"].as_array().into_iter().flatten().enumerate() {
            if let Some(t) = p["trainer"].as_str() {
                note(t, [true; 2]);
            }
            // Who is hidden from the start of the game and never comes back is not there.
            let flag = p["shown_by_flag"].as_str().or_else(|| p["inner_name"].as_str()).filter(|f| !taken.contains(*f));
            if let Some(e) = flag.and_then(|f| set.get(f)).and_then(|by| only(by.map(|b| !b))) {
                maps.push((m.id.clone(), i, e));
            }
        }
    }
    for (map, i, e) in maps {
        if let Some(p) = out.get_mut(&map).and_then(|r| r.value["people"].get_mut(i)) {
            p["edition"] = json!(e);
        }
    }
    let mut partners: Vec<(Value, Value, &str)> = Vec::new();
    for (id, by) in &seen {
        if let (Some(e), Some(r)) = (only(*by), out.get_mut(id)) {
            r.value["edition"] = json!(e);
            if !r.value["form"].is_null() && r.value["kind"] == "battle" {
                partners.push((r.value["pokemon"].clone(), r.value["form"].clone(), e));
            }
        }
    }
    // The program itself gives the partner, no script does. It is the same one.
    let others: Vec<String> = out.table("gifts").iter().filter(|r| !seen.contains_key(&r.id)).map(|r| r.id.clone()).collect();
    for r in others {
        let Some(r) = out.get_mut(&r) else { continue };
        if let Some(p) = partners.iter().find(|p| p.0 == r.value["pokemon"] && p.1 == r.value["form"]) {
            r.value["edition"] = json!(p.2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_game_hides_some_objects() {
        // A function that sets two flags and jumps over a third one
        let set = |n: i64| [39, n, 135, 0, 8];
        let code = [vec![120 + 90, 46], set(5).to_vec(), vec![51, 7 * 8], set(6).to_vec(), set(7).to_vec(), vec![89, 48]].concat();
        let d = pawn::tests::file(&code, &[native_hash("FlagSet")]);
        let list = set_at_start(&d);
        assert!(list == HashSet::from([5, 7]) && set_at_start(b"no script").is_empty(), "{list:?}");
        let other = pawn::tests::file(&code, &[native_hash("FlagReset")]);
        assert!(set_at_start(&other).is_empty());
    }

    #[test]
    fn what_only_one_edition_reaches_belongs_to_it() {
        let mut d = Dataset::default();
        for (n, id) in ["trainer/a", "trainer/b", "trainer/c"].iter().enumerate() {
            d.add("trainers", (*id).to_owned(), *id, json!({"number": n + 1}));
        }
        for id in ["gift/0", "gift/1", "gift/2"] {
            d.add("gifts", id.to_owned(), id, json!({}));
        }
        d.add("scripts", "script/x.1".to_owned(), "x", json!({"commands": [
            {"command": "set", "target": "v2", "value": "gift/0", "gift": "gift/0"},
            {"command": "RomGetVersion", "result": "r1"},
            {"command": "if", "condition": "(r1 == 42) == 0", "to": "9"},
            {"command": "set", "target": "v1", "value": 1},
            {"command": "set", "target": "v2", "value": "gift/0", "gift": "gift/0"},
            {"command": "goto", "to": "10"},
            {"command": "set", "target": "v1", "value": 2, "label": "9"},
            {"command": "set", "target": "v2", "value": "gift/1", "gift": "gift/1"},
            {"command": "fight", "script": "script/x.2", "arguments": [{"expression": "v1"}], "gift": "gift/2", "label": "10"},
            {"command": "fight", "script": "script/x.2", "arguments": [3, {"expression": "v2"}]},
        ]}));
        d.add("scripts", "script/x.2".to_owned(), "y", json!({"commands": [{"command": "CallTrainerBattleCore", "arguments": [0, {"expression": "a1"}, 0]}]}));
        d.add("scripts", "script/init_scr.1".to_owned(), "z", json!({"commands": [
            {"command": "RomGetVersion", "result": "r1"},
            {"command": "if", "condition": "r1 == 42", "to": "5"},
            {"command": "FlagSet", "flag": "one"},
            {"command": "FlagSet", "flag": "two"},
            {"command": "return", "label": "5"},
        ]}));
        d.add("scripts", "script/x.3".to_owned(), "w", json!({"commands": [{"command": "FlagReset", "flag": "two"}]}));
        d.add("maps", "map/a".to_owned(), "A", json!({"people": [{"inner_name": "one"}, {"shown_by_flag": "two"}, {"inner_name": "three"}]}));
        battles(&mut d);
        editions(&mut d);
        let e = |id: &str| d.get(id).unwrap().value["edition"].clone();
        assert_eq!(["trainer/a", "trainer/b", "trainer/c", "gift/0", "gift/1", "gift/2"].map(e), [json!("pikachu"), json!("eevee"), json!(null), json!("pikachu"), json!("eevee"), json!(null)]);
        assert_eq!(d.get("map/a").unwrap().value["people"].as_array().unwrap().iter().map(|p| p["edition"].clone()).collect::<Vec<_>>(), [json!("pikachu"), json!(null), json!(null)]);
    }

    #[test]
    fn functions_of_the_program_have_a_checksum() {
        assert_eq!((native_hash(""), native_hash("a"), native_hash("ab")), (0, 97, 97 * 131 ^ 98));
    }

    #[test]
    fn texts_have_one_letter_in_each_cell() {
        let cells = |t: &str| t.bytes().map(i64::from).chain([0]).collect::<Vec<_>>();
        let mut s = Script::default();
        s.data = [cells("ab"), cells("msg_1"), vec![5, 200, 0]].concat();
        assert_eq!((text(&s, 0).as_deref(), text(&s, 24).as_deref()), (Some("ab"), Some("msg_1")));
        // Within a word, no whole cell, no letters, behind the end
        assert_eq!([8, 25, 72, 800, -8].map(|a| text(&s, a)), [None, None, None, None, None]);
    }

    #[test]
    fn tables_start_with_the_way_to_their_rows() {
        // Two rows of two cells behind a cell of something else
        let d = [9, 16, 24, 1, 2, 3, 4];
        assert_eq!(table(&d, 8), Some(vec![&[1, 2][..], &[3, 4]]));
        assert_eq!((table(&d, 0), table(&d, 24), table(&d, 800)), (None, None, None));
    }

    #[test]
    fn only_short_numbers_have_a_point() {
        let bits = |v: f64| v.to_bits() as i64;
        assert_eq!((point(bits(-22.35)), point(bits(f64::from(0.1f32))), point(bits(850.0))), (Some(-22.35), Some(f64::from(0.1f32)), Some(850.0)));
        assert_eq!((point(0x4048_1234_5678_9ABC), point(5), point(-1)), (None, None, None));
    }

    #[test]
    fn words_of_the_program_are_names() {
        let found = program_words(&[b"Code\0".to_vec(), b"\x01x\0FlagSet\0a b\09abc\0MsgWin_\0".to_vec()]);
        assert_eq!(found, HashSet::from(["FlagSet".to_owned(), "MsgWin_".to_owned()]));
    }
}
