//! Scripts of Scarlet, Violet and Legends: Z-A: Haxe classes compiled to Lua.
//!
//! A list in the program connects the names of events, which people and
//! triggers use, with classes. Each function of such a class is a record.

use super::texts::Texts;
use crate::gamedata::{Dataset, Users, used_by};
use crate::lua::chunk::{self, Constant, Function};
use crate::lua::flow::{self, Action, Expr, Step};
use crate::lua::names::{Names, is_hash, is_native};
use rayon::prelude::*;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

type E = Rc<Expr>;

/// Functions that run an event, the usual one first
const FIRST: [&str; 5] = ["mainBody", "main", "MainBody", "Main", "Body"];

/// Packages that every script of Legends: Arceus brings along
const LIBRARY: [&str; 6] = ["stock", "system", "lua", "haxe", "gfl", "util"];

/// Class of the program and what belongs to it
#[derive(Default)]
struct Class {
    /// Name of a function, its file and its position there
    functions: Vec<(String, usize, usize)>,
}

#[derive(Default)]
pub struct Scripts {
    /// The events of the story are in a file of their own.
    files: Vec<Function>,
    names: Names,
    classes: HashMap<String, Class>,
    /// Event -> hash of its class
    events: BTreeMap<String, String>,
    users: BTreeMap<String, Users>,
}

/// Text of a chain of fields that starts at the globals: "C12…" and "F34…"
fn path(e: &Expr) -> Option<Vec<String>> {
    match e {
        // Files with plain names keep their classes in tables.
        Expr::Name(_) | Expr::Table(..) => Some(Vec::new()),
        Expr::Field(base, key) => {
            let mut p = path(base)?;
            p.push(key.as_text()?.to_string());
            Some(p)
        }
        _ => None,
    }
}

/// All functions below one, with the way to them
fn visit<'a>(f: &'a Function, out: &mut Vec<&'a Function>) {
    out.push(f);
    f.functions.iter().for_each(|f| visit(f, out));
}

/// "common_0065" from a function that only makes an object of a class:
/// `return Class.new("common_0065", …)`
fn registered(f: &Function) -> Option<(String, String)> {
    if f.code.len() > 14 || !f.constants.iter().any(|c| matches!(c, Constant::Text(t) if &**t == "new")) {
        return None;
    }
    let steps = flow::steps(f, &["_G".to_owned()], false).ok()?;
    steps.iter().find_map(|s| {
        let Action::Call { function, arguments, .. } = &s.action else { return None };
        let way = path(function)?;
        let [class, new] = &way[..] else { return None };
        let event = arguments.first()?.as_text()?;
        (new == "new" && class.starts_with('C') && is_hash(class) && !event.is_empty()).then(|| (event.to_string(), class.clone()))
    })
}

impl Scripts {
    /// The classes of a file of Legends: Arceus that are not part of the
    /// library, which is in every file: names, functions and their code
    pub fn own(d: &[u8]) -> Option<(Vec<(String, Vec<(String, usize)>)>, Function)> {
        let main = chunk::read(d).ok()?;
        // The list of classes is a variable of the file.
        let steps = flow::steps(&main, &["_G".to_owned()], true).ok()?;
        let mut own = BTreeSet::new();
        let mut functions: BTreeMap<String, Vec<(String, usize)>> = BTreeMap::new();
        for s in &steps {
            match &s.action {
                // A list of all classes with their packages
                Action::Set { value, .. } => {
                    value.any(&mut |e| {
                        if let Expr::Table(_, l) = e {
                            let class = |k: &Option<E>| k.as_ref()?.as_text().filter(|t| t.starts_with("Ev_")).map(|t| t.to_string()).or_else(|| Some(k.as_ref()?.as_text()?.split_once('.').filter(|(p, _)| !p.is_empty() && !LIBRARY.contains(p) && !p.starts_with('_'))?.1.rsplit('.').next()?.to_owned()));
                            own.extend(l.iter().filter_map(|(k, _)| class(k)));
                        }
                        false
                    });
                    if let Action::Set { target, value } = &s.action
                        && let (Some(way), Expr::Closure(i)) = (path(target), &**value)
                        && let [class, name] = &way[..]
                    {
                        functions.entry(class.clone()).or_default().push((name.clone(), *i));
                    }
                }
                // The functions of a class: name, function, name, function, "__class__", class
                Action::Call { arguments, .. } => {
                    let pairs = arguments.as_chunks::<2>().0;
                    let Some(class) = pairs.iter().find(|p| p[0].as_text().is_some_and(|t| &**t == "__class__")).and_then(|p| path(&p[1])?.pop()) else { continue };
                    let found = pairs.iter().filter_map(|[n, f]| if let Expr::Closure(i) = &**f { Some((n.as_text()?.to_string(), *i)) } else { None });
                    functions.entry(class).or_default().extend(found);
                }
                _ => {}
            }
        }
        // Only the code that is needed stays in memory.
        let mut rest = Function::default();
        let mut code: Vec<Option<Function>> = main.functions.into_iter().map(Some).collect();
        let mut out = Vec::new();
        for class in own {
            let list = functions.remove(&class).unwrap_or_default().into_iter().filter_map(|(n, i)| {
                rest.functions.push(code.get_mut(i)?.take()?);
                Some((n, rest.functions.len() - 1))
            });
            out.push((class, list.collect()));
        }
        Some((out, rest))
    }

    /// Scripts whose names are not checksums. Each class is an event.
    pub fn read_named(files: Vec<(Vec<(String, Vec<(String, usize)>)>, Function)>) -> Self {
        let mut out = Self::default();
        for (k, (classes, code)) in files.into_iter().enumerate() {
            for (class, functions) in classes {
                out.events.entry(class.clone()).or_insert_with(|| class.clone());
                out.classes.entry(class).or_insert_with(|| Class { functions: functions.into_iter().map(|(n, i)| (n, k, i)).collect() });
            }
            out.files.push(code);
        }
        out
    }

    pub fn read(files: &[&[u8]]) -> Option<Self> {
        let files: Vec<Function> = files.iter().filter_map(|d| chunk::read(d).ok()).collect();
        (!files.is_empty()).then(|| Self::new(files))
    }

    fn new(files: Vec<Function>) -> Self {
        let mut classes: HashMap<String, Class> = HashMap::new();
        // The code of a file itself puts all functions into their classes.
        for (k, main) in files.iter().enumerate() {
            for s in flow::steps(main, &["_G".to_owned()], false).unwrap_or_default() {
                let Action::Set { target, value } = &s.action else { continue };
                let (Some(way), Expr::Closure(i)) = (path(target), &**value) else { continue };
                let (class, name) = match &way[..] {
                    [class, name] => (class, name),
                    [class, kind, name] if kind == "prototype" => (class, name),
                    _ => continue,
                };
                classes.entry(class.clone()).or_default().functions.push((name.clone(), k, *i));
            }
        }
        let mut all = Vec::new();
        files.iter().for_each(|f| visit(f, &mut all));
        let found: Vec<(String, String)> = all.par_iter().filter_map(|f| registered(f)).collect();
        let mut events = BTreeMap::new();
        for (event, class) in found.into_iter().filter(|(_, c)| classes.contains_key(c)) {
            events.entry(event).or_insert(class);
        }
        let names = Names::default();
        // Legends: Z-A has no such list, but names the classes after the events.
        if events.is_empty() {
            let event = |c: &String| Some((names.get(c)?.strip_prefix("Ev_")?.to_owned(), c.clone()));
            events = classes.keys().filter_map(event).collect();
        }
        Self { files, names, classes, events, users: BTreeMap::new() }
    }

    /// Whether the program has an event of this name
    pub fn has(&self, event: &str) -> bool {
        self.events.contains_key(event)
    }

    /// Functions that make up an event, the one that runs it first
    fn functions(&self, event: &str) -> Vec<(String, usize, usize)> {
        let list = self.events.get(event).and_then(|c| self.classes.get(c)).map(|c| c.functions.clone()).unwrap_or_default();
        let mut named: Vec<(String, usize, usize)> = list.into_iter().filter(|f| !["new", "super"].contains(&f.0.as_str())).map(|(n, k, i)| (self.names.get(&n).map_or(n, str::to_owned), k, i)).collect();
        named.sort_by_key(|(n, k, i)| (FIRST.iter().position(|f| f == n).unwrap_or(FIRST.len()), *k, *i));
        named
    }

    /// Id of the record for an event: its main function
    pub fn id(&self, event: &str) -> Option<String> {
        let first = self.functions(event).into_iter().next()?;
        Some(format!("script/{event}.{}", first.0))
    }

    /// Notes who starts an event.
    pub fn used(&mut self, event: &str, map: &str, who: &str) {
        let users = self.users.entry(event.to_owned()).or_default();
        let user = (map.to_owned(), who.to_owned());
        if !users.contains(&user) {
            users.push(user);
        }
    }

    fn show(&self, word: &str) -> String {
        self.names.get(word).map_or_else(|| word.to_owned(), str::to_owned)
    }

    /// Value of an argument: constants as they are, everything else as text
    fn value(&self, e: &E, results: &HashMap<usize, usize>) -> Value {
        match &**e {
            Expr::Constant(Constant::Nil) => Value::Null,
            Expr::Constant(Constant::Bool(b)) => json!(b),
            Expr::Constant(Constant::Int(n)) => json!(n),
            Expr::Constant(Constant::Real(n)) => json!(n),
            Expr::Constant(Constant::Text(t)) => json!(&**t),
            _ => json!({"expression": e.show(&|w| self.show(w), results)}),
        }
    }

    pub(super) fn commands(&self, steps: &[Step], file: &str, texts: &Texts, texts_used: &mut BTreeSet<(usize, usize)>) -> (Vec<Value>, usize) {
        let results = flow::results(steps);
        let mut unknown = 0;
        let show = |e: &E| e.show(&|w| self.show(w), &results);
        let list = |l: &[E]| l.iter().map(|e| self.value(e, &results)).collect::<Vec<_>>();
        let mut out = Vec::new();
        for s in steps {
            let mut v = Map::new();
            if s.target {
                v.insert("label".into(), json!(s.at.to_string()));
            }
            let mut set = |k: &str, x: Value| _ = v.insert(k.into(), x);
            match &s.action {
                Action::Call { function, arguments, position } => {
                    let name = show(function);
                    let name = name.strip_prefix("_G.").unwrap_or(&name).to_owned();
                    let last = name.rsplit('.').next().unwrap_or(&name);
                    // What the program itself does is not in the scripts.
                    let missing = match () {
                        _ if name.split('.').any(is_native) => Some("machine_code"),
                        _ if is_hash(last) => Some("name"),
                        // The function is known, but not what it belongs to.
                        _ if name.split('.').any(is_hash) => Some("class"),
                        _ => None,
                    };
                    if let Some(m) = missing {
                        unknown += usize::from(m != "class");
                        set("unknown", json!(m));
                    }
                    set("command", json!(name));
                    for a in arguments {
                        let Some(word) = a.as_text().filter(|w| !w.is_empty()) else { continue };
                        if let Some(p) = texts.place_in(file, word).filter(|p| texts.id(*p).is_string()) {
                            texts_used.insert(p);
                            set("text", texts.id(p));
                        } else if word.starts_with("FEVT_") || word.starts_with("FSYS_") {
                            set("flag", json!(&**word));
                        } else if word.starts_with("WEVT_") || word.starts_with("WSYS_") {
                            set("variable", json!(&**word));
                        }
                    }
                    if !arguments.is_empty() {
                        set("arguments", json!(list(arguments)));
                    }
                    if let Some(r) = results.get(position) {
                        set("result", json!(format!("r{r}")));
                    }
                }
                Action::Set { target, value } => {
                    set("command", json!("set"));
                    set("target", json!(show(target)));
                    set("value", self.value(value, &results));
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
                    if !l.is_empty() {
                        set("values", json!(list(l)));
                    }
                }
                Action::For { variable, from, to, step, end } => {
                    set("command", json!("for"));
                    set("target", json!(show(variable)));
                    set("from", self.value(from, &results));
                    set("until", self.value(to, &results));
                    set("step", self.value(step, &results));
                    set("to", json!(end.to_string()));
                }
                Action::Each { variables, function, arguments, end } => {
                    set("command", json!("for_each"));
                    set("target", json!(variables.iter().map(show).collect::<Vec<_>>().join(", ")));
                    set("in", json!(format!("{}({})", show(function), arguments.iter().map(show).collect::<Vec<_>>().join(", "))));
                    set("to", json!(end.to_string()));
                }
            }
            out.push(Value::Object(v));
        }
        (out, unknown)
    }

    /// Writes a record for each function of all events and notes the texts they show.
    pub fn finish(self, texts: &mut Texts, out: &mut Dataset) {
        let events: Vec<&String> = self.events.keys().collect();
        struct Found {
            id: String,
            name: String,
            event: String,
            value: Value,
            texts: BTreeSet<(usize, usize)>,
            first: bool,
        }
        let shared: &Texts = texts;
        let read = |event: &&String| -> Vec<Found> {
            let mut seen = BTreeSet::new();
            let functions = self.functions(event);
            functions.into_iter().enumerate().filter(|(_, f)| seen.insert(f.0.clone())).filter_map(|(k, (name, file, i))| {
                let f = self.files.get(file)?.functions.get(i)?;
                let mut used = BTreeSet::new();
                let outer = vec!["_G".to_owned(); f.outer.len()];
                let value = match flow::steps(f, &outer, true) {
                    Ok(steps) => {
                        // Arceus gives names to its functions as checksums it makes on the spot.
                        let steps = flow::unwrapped(steps, |f| path(f).is_some_and(|p| ["FnvHash64.new", "_FnvHash.FnvHash_Impl_._new"].contains(&p.join(".").as_str())));
                        let (commands, unknown) = self.commands(&steps, event, shared, &mut used);
                        let mut v = json!({"language": "lua", "translated": true, "commands": commands});
                        if unknown > 0 {
                            v["unknown_commands"] = json!(unknown);
                        }
                        v
                    }
                    Err(e) => json!({"language": "lua", "translated": false, "commands": [], "problem": format!("{e:#}")}),
                };
                Some(Found { id: format!("script/{event}.{name}"), name: format!("{event} · {name}"), event: (*event).clone(), value, texts: used, first: k == 0 })
            }).collect()
        };
        let found: Vec<Vec<Found>> = events.par_iter().map(read).collect();
        let (mut unknown, mut failed) = (0, 0);
        for mut f in found.into_iter().flatten() {
            unknown += f.value["unknown_commands"].as_u64().unwrap_or(0);
            failed += u64::from(f.value["translated"] == false);
            let users = self.users.get(&f.event);
            for p in &f.texts {
                match users {
                    // Texts belong to whoever starts the event.
                    Some(l) => for (map, who) in l {
                        texts.used(*p, map, who);
                    },
                    None => _ = texts.used(*p, &f.id, "script"),
                }
            }
            f.value["used_by"] = users.filter(|_| f.first).map_or(json!([]), used_by);
            out.add("scripts", f.id, f.name, f.value);
        }
        if unknown > 0 {
            out.notes.push(format!("{unknown} Befehle in Skripten haben keinen bekannten Namen."));
        }
        if failed > 0 {
            out.notes.push(format!("{failed} Skripte ließen sich nicht übersetzen."));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_of_events_do_not_need_checksums() {
        let code = |n: usize| Function { params: 1, code: vec![71; n], ..Function::default() };
        let mut all = Scripts::read_named(vec![
            (vec![("Ev_a".to_owned(), vec![("PreBody".to_owned(), 0), ("Body".to_owned(), 1)])], Function { functions: vec![code(1), code(1)], ..Function::default() }),
            // The same class in another file
            (vec![("Ev_a".to_owned(), vec![("Other".to_owned(), 0)])], Function { functions: vec![code(1)], ..Function::default() }),
        ]);
        assert!(all.has("Ev_a") && !all.has("Ev_b"));
        assert_eq!(all.id("Ev_a").as_deref(), Some("script/Ev_a.Body"));
        all.used("Ev_a", "map/1", "person/2");
        assert!(Scripts::own(b"no script").is_none());
    }
    use crate::switch::trpfs::hash_path;

    fn abc(op: u32, a: u32, b: u32, c: u32, k: bool) -> u32 {
        op | a << 7 | (k as u32) << 15 | b << 16 | c << 24
    }
    fn abx(op: u32, a: u32, bx: u32) -> u32 {
        op | a << 7 | bx << 15
    }
    fn words(l: &[&str]) -> Vec<Constant> {
        l.iter().map(|w| Constant::Text((*w).into())).collect()
    }

    #[test]
    fn events_lead_to_the_functions_of_their_class() {
        let class = format!("C{:016X}", hash_path("a.Event"));
        let main = format!("F{:016X}", hash_path("main"));
        // _G.<class>.prototype.<main> = function 0
        let file = Function {
            code: vec![
                abc(11, 0, 0, 0, false), abc(14, 0, 0, 1, false), abx(79, 1, 0), abc(18, 0, 2, 1, false), abx(79, 1, 1), abc(71, 0, 0, 0, false),
            ],
            constants: words(&[&class, "prototype", &main]),
            functions: vec![
                // self.run("FEVT_X"); _G.c37452BA0.f4BEF3427()
                Function {
                    params: 1,
                    code: vec![
                        abc(14, 1, 0, 0, false), abx(3, 2, 1), abc(68, 1, 2, 1, false), abc(11, 1, 0, 2, false), abc(14, 1, 1, 3, false),
                        abc(68, 1, 1, 1, false), abc(71, 0, 0, 0, false),
                    ],
                    constants: words(&["run", "FEVT_X", "c37452BA0", "f4BEF3427"]),
                    outer: vec![chunk::Outer { in_register: true, index: 0 }],
                    ..Function::default()
                },
                // return _G.<class>.new("event_1")
                Function {
                    code: vec![abc(11, 0, 0, 0, false), abc(14, 0, 0, 1, false), abx(3, 1, 2), abc(69, 0, 2, 0, false), abc(70, 0, 0, 0, false)],
                    constants: words(&[&class, "new", "event_1"]),
                    ..Function::default()
                },
            ],
            ..Function::default()
        };
        let mut s = Scripts::new(vec![file]);
        assert_eq!((s.has("event_1"), s.id("event_1").as_deref()), (true, Some("script/event_1.main")));
        s.used("event_1", "map/1", "person/0");
        struct None;
        impl super::super::texts::Shelf for None {
            fn languages(&self) -> Vec<String> {
                Vec::new()
            }
            fn files(&self, _: &str) -> Vec<String> {
                Vec::new()
            }
            fn read(&self, _: &str, _: &str) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
                Option::None
            }
        }
        let mut out = Dataset::default();
        s.finish(&mut Texts::read(std::sync::Arc::new(None)), &mut out);
        let r = &out.get("script/event_1.main").unwrap().value;
        assert_eq!(r["commands"][0], json!({"command": "self.run", "arguments": ["FEVT_X"], "flag": "FEVT_X"}));
        assert_eq!(r["commands"][1], json!({"command": "c37452BA0.f4BEF3427", "unknown": "machine_code"}));
        assert_eq!((&r["unknown_commands"], &r["used_by"][0]["by"]), (&json!(1), &json!("person/0")));
    }
}
