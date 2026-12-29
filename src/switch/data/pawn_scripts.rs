//! Scripts of Sword and Shield as records. Functions that
//! many files have in common are listed once.

use super::scripts::Scripts;
use super::texts::Texts;
use crate::gamedata::{Dataset, Users, used_by};
use crate::lua::chunk::Constant;
use crate::lua::flow::{Action, Expr, Step};
use crate::pawn::{self, Script};
use rayon::prelude::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

/// Files that need to have a function for it to count as one of the library
pub(super) const COMMON: usize = 6;

pub struct Source {
    /// Name of the file, without folder and ending
    pub name: String,
    pub data: Vec<u8>,
    /// File with its texts: "script/main_event_0010"
    pub texts: Option<String>,
}

/// Functions by the cell they begin at
pub(super) type Functions = BTreeMap<usize, (usize, u64)>;

/// Same for two functions with the same code, wherever they are. What they
/// call counts by its code as well.
pub(super) fn keys(s: &Script) -> Functions {
    let list = s.functions().unwrap_or_default();
    let own: BTreeMap<usize, (usize, u64)> = list.iter().map(|(a, b)| {
        let mut h = DefaultHasher::new();
        s.shape(*a, *b).hash(&mut h);
        (*a, (*b, h.finish()))
    }).collect();
    // Two rounds are enough to tell functions apart that only differ in what they call.
    let mut now = own.clone();
    for _ in 0..2 {
        let next = own.iter().map(|(a, (b, k))| {
            let mut h = DefaultHasher::new();
            (k, s.calls(*a, *b).iter().map(|c| now.get(c).map(|n| n.1)).collect::<Vec<_>>()).hash(&mut h);
            (*a, (*b, h.finish()))
        }).collect();
        now = next;
    }
    now
}

/// The function of the program that one only hands its arguments on to
fn wraps(steps: &[Step]) -> Option<String> {
    let [call, end] = steps else { return None };
    let (Action::Call { function, arguments, position }, Action::Return(back)) = (&call.action, &end.action) else { return None };
    let given = arguments.iter().enumerate().all(|(i, a)| **a == Expr::Name(format!("a{}", i + 1)));
    let same = back.iter().all(|b| matches!(&**b, Expr::Returned(p, 0) if p == position) || **b == Expr::Constant(Constant::Int(0)));
    let Expr::Name(n) = &**function else { return None };
    (given && same && n.starts_with("native_")).then(|| n.clone())
}

pub fn read(sources: &[Source], names: &(dyn Fn(i64) -> Option<String> + Sync), users: &HashMap<String, Users>, texts: &mut Texts, out: &mut Dataset) {
    let files: Vec<(&Source, Script, Functions)> = sources.par_iter().filter_map(|s| {
        let script = pawn::read(&s.data).ok()?;
        let k = keys(&script);
        Some((s, script, k))
    }).collect();
    let mut count: HashMap<u64, usize> = HashMap::new();
    for (_, _, f) in &files {
        f.values().map(|v| v.1).collect::<BTreeSet<_>>().into_iter().for_each(|k| *count.entry(k).or_default() += 1);
    }
    let native = |h: u32| format!("native_{h:08x}");
    let is_common = |k: u64| count.get(&k).is_some_and(|n| *n >= COMMON);
    // What functions of the library are called: by what they do, if they do nothing else
    let mut seen = BTreeSet::new();
    let common: Vec<(usize, usize, usize, u64)> = files.iter().enumerate().flat_map(|(i, f)| f.2.iter().map(move |(a, (b, k))| (i, *a, *b, *k))).filter(|f| is_common(f.3) && seen.insert(f.3)).collect();
    let plain: HashMap<u64, String> = common.par_iter().filter_map(|(i, a, b, k)| Some((*k, wraps(&files[*i].1.steps(*a, *b, names, &native).ok()?)?))).collect();
    let shared: &Texts = texts;
    let scripts = Scripts::default();
    struct Found {
        id: String,
        name: String,
        value: Value,
        texts: BTreeSet<(usize, usize)>,
        file: Option<String>,
    }
    let one = |i: usize, a: usize, b: usize, id: String, name: String, file: Option<String>| -> Found {
        let (source, script, functions) = &files[i];
        let mut used = BTreeSet::new();
        let value = match script.steps(a, b, names, &native) {
            Ok(steps) => {
                let mut called = BTreeMap::new();
                // Calls lead to the record of the function, or to what it stands for.
                let rename = |n: &str, called: &mut BTreeMap<String, String>| -> Option<String> {
                    let at = n.strip_prefix("function_")?.parse::<usize>().ok()?;
                    let (_, k) = functions.get(&at)?;
                    if let Some(p) = plain.get(k) {
                        return Some(p.clone());
                    }
                    let (word, id) = if is_common(*k) { (format!("library_{k:016x}"), format!("script/library.{k:016x}")) } else { (n.to_owned(), format!("script/{}.{at}", source.name)) };
                    called.insert(word.clone(), id);
                    Some(word)
                };
                let steps: Vec<Step> = steps.into_iter().map(|mut s| {
                    if let Action::Call { function, .. } = &mut s.action
                        && let Expr::Name(n) = &**function
                        && let Some(word) = rename(n, &mut called)
                    {
                        *function = Rc::new(Expr::Name(word));
                    }
                    s
                }).collect();
                let (mut commands, unknown) = scripts.commands(&steps, source.texts.as_deref().unwrap_or(&source.name), shared, &mut used);
                for c in &mut commands {
                    if let Some(id) = c["command"].as_str().and_then(|n| called.get(n)) {
                        c["script"] = json!(id);
                    }
                }
                let mut v = json!({"language": "pawn", "translated": true, "commands": commands});
                if unknown > 0 {
                    v["unknown_commands"] = json!(unknown);
                }
                v
            }
            Err(e) => json!({"language": "pawn", "translated": false, "commands": [], "problem": format!("{e:#}")}),
        };
        Found { id, name, value, texts: used, file }
    };
    let mut list: Vec<(usize, usize, usize, String, String, Option<String>)> = Vec::new();
    for (i, (source, _, functions)) in files.iter().enumerate() {
        // The start of the script comes first and stands for the file.
        let start = files[i].1.functions().ok().and_then(|l| l.first().map(|f| f.0));
        let mut own: Vec<(&usize, &(usize, u64))> = functions.iter().filter(|(a, v)| !is_common(v.1) || Some(**a) == start).collect();
        own.sort_by_key(|(a, _)| (Some(**a) != start, **a));
        for (a, (b, _)) in own {
            let (id, name) = if Some(*a) == start { (format!("script/{}", source.name), source.name.clone()) } else { (format!("script/{}.{a}", source.name), format!("{} · {a}", source.name)) };
            list.push((i, *a, *b, id, name, Some(source.name.clone())));
        }
    }
    for (i, a, b, k) in common.iter().filter(|f| !plain.contains_key(&f.3)) {
        list.push((*i, *a, *b, format!("script/library.{k:016x}"), format!("Bibliothek · {k:016x}"), None));
    }
    let found: Vec<Found> = list.into_par_iter().map(|(i, a, b, id, name, file)| one(i, a, b, id, name, file)).collect();
    let (mut unknown, mut failed) = (0, 0);
    for mut f in found {
        unknown += f.value["unknown_commands"].as_u64().unwrap_or(0);
        failed += u64::from(f.value["translated"] == false);
        let who = f.file.as_ref().and_then(|n| users.get(n));
        for p in &f.texts {
            match who {
                Some(l) => l.iter().for_each(|(map, by)| _ = texts.used(*p, map, by)),
                None => _ = texts.used(*p, &f.id, "script"),
            }
        }
        f.value["used_by"] = who.filter(|_| f.file.as_ref().is_some_and(|n| f.id == format!("script/{n}"))).map_or(json!([]), used_by);
        out.add("scripts", f.id, f.name, f.value);
    }
    if unknown > 0 {
        out.notes.push(format!("{unknown} Befehle in Skripten sind Funktionen des Programms, deren Namen nicht im Spiel stehen."));
    }
    if failed > 0 {
        out.notes.push(format!("{failed} Skripte ließen sich nicht übersetzen."));
    }
}
