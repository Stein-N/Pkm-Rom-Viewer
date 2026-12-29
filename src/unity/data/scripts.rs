//! Scripts: every label has a list of commands, whose names are in the
//! metadata of the program. Arguments say what they are: a number, a variable,
//! a flag or a text.

use super::super::files::{Files, Library};
use super::super::value::Value as Object;
use super::maps::Zones;
use super::texts::Texts;
use super::{Game, id_of};
use crate::gamedata::{Dataset, Users, used_by};
use crate::switch::data::tables::{item_id, move_id};
use rayon::prelude::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};

const BUNDLE: &str = "Dpr/ev_script";

#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    Command(i64),
    Number(f64),
    Variable(i64),
    Flag(i64),
    SystemFlag(i64),
    Text(String),
    /// Kind and value
    Unknown(i64, i64),
}

struct Script {
    file: usize,
    label: String,
    commands: Vec<Vec<Arg>>,
}

#[derive(Default)]
pub struct Scripts {
    files: Vec<String>,
    list: Vec<Script>,
    by_file: HashMap<(usize, String), usize>,
    by_label: HashMap<String, usize>,
    names: HashMap<String, usize>,
    users: BTreeMap<usize, Users>,
    commands: HashMap<i64, String>,
}

fn argument(a: &Object, texts: &[String]) -> Arg {
    let v = a.get("data").int();
    match a.get("argType").int() {
        0 => Arg::Command(v),
        1 => Arg::Number(f64::from(f32::from_bits(v as u32))),
        2 => Arg::Variable(v),
        3 => Arg::Flag(v),
        4 => Arg::SystemFlag(v),
        5 => Arg::Text(usize::try_from(v).ok().and_then(|i| texts.get(i)).cloned().unwrap_or_default()),
        k => Arg::Unknown(k, v),
    }
}

/// What the number at a place of a command stands for
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Item,
    Pokemon,
    Move,
    UndergroundItem,
}

const KINDS: &[(&str, usize, Kind)] = &[
    ("_ADD_ITEM", 0, Kind::Item), ("_ADD_ITEM_CHK", 0, Kind::Item), ("_SUB_ITEM", 0, Kind::Item), ("_ITEM_CHK", 0, Kind::Item), ("_ITEM_NAME", 1, Kind::Item),
    ("_FLD_ITEM_EVENT", 0, Kind::Item), ("_USE_SPECIAL_ITEM", 0, Kind::Item), ("_GET_ITEM_COUNT", 0, Kind::Item),
    ("_SP_WILD_BTL_SET", 0, Kind::Pokemon), ("_WILD_BTL_SET", 0, Kind::Pokemon), ("_FIRST_BTL_SET", 0, Kind::Pokemon), ("_ADD_POKEMON", 0, Kind::Pokemon), ("_ADD_TAMAGO", 0, Kind::Pokemon),
    ("_TEMOTI_POKE_CHK", 1, Kind::Pokemon), ("_TEMOTI_POKE_CHK_NUM", 1, Kind::Pokemon), ("_TEMOTI_POKE_CHK_GET_POS", 1, Kind::Pokemon), ("_TEMOTI_BOX_POKE_CHK", 1, Kind::Pokemon),
    ("_SEACRET_POKE_RETRY_CHECK", 1, Kind::Pokemon), ("_POKEMON_NAME_EXTRA", 1, Kind::Pokemon), ("_VOICE_PLAY", 0, Kind::Pokemon), ("_POKE_WINDOW_PUT", 0, Kind::Pokemon),
    ("_POKELIST_FORM_CHANGE_SET_PROC", 0, Kind::Pokemon), ("_CHK_POKE_WAZA", 1, Kind::Move), ("_ADD_UG_ITEM", 0, Kind::UndergroundItem), ("_UG_ITEM_NAME", 1, Kind::UndergroundItem),
];

/// Commands with the name of a zone
const ZONES: &[(&str, usize)] = &[("_MAP_CHANGE", 0), ("_MAP_CHANGE_NONE_FADE", 0), ("_DOOR_TRANSITION_ZONE_SET", 1)];

fn whole(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 9e15 { json!(n as i64) } else { json!((n * 1e4).round() / 1e4) }
}

impl Scripts {
    pub fn read(library: &Library) -> Self {
        let mut files = Files::new(library);
        let Ok(list) = files.open(BUNDLE).and_then(|f| files.contained(f)) else { return Self::default() };
        let read = |(path, at): &(String, super::super::files::At)| {
            let v = files.read(*at).ok()?;
            let name = path.rsplit('/').next()?.trim_end_matches(".asset").to_owned();
            // Older games of the library keep the texts as objects.
            let texts: Vec<String> = v.get("StrList").list().iter().map(|t| if t.has("str") { t.get("str") } else { t }.text().to_owned()).collect();
            let commands = |s: &Object| s.get("Commands").list().iter().map(|c| c.get("Arg").list().iter().map(|a| argument(a, &texts)).collect()).collect();
            let scripts: Vec<(String, Vec<Vec<Arg>>)> = v.get("Scripts").list().iter().map(|s| (s.get("Label").text().to_owned(), commands(s))).collect();
            (!scripts.is_empty()).then_some((name, scripts))
        };
        let mut all: Vec<(String, Vec<(String, Vec<Vec<Arg>>)>)> = list.par_iter().filter_map(read).collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        let mut out = Self::default();
        for (file, (name, scripts)) in all.into_iter().enumerate() {
            out.names.insert(name.to_lowercase(), file);
            out.files.push(name);
            for (label, commands) in scripts {
                let i = out.list.len();
                // The first one of a file counts.
                out.by_file.entry((file, label.clone())).or_insert(i);
                out.by_label.entry(label.clone()).or_insert(i);
                out.list.push(Script { file, label, commands });
            }
        }
        out
    }

    /// The script with a label, first in a file, then in all
    fn find(&self, label: &str, near: Option<usize>) -> Option<usize> {
        near.and_then(|f| self.by_file.get(&(f, label.to_owned()))).or_else(|| self.by_label.get(label)).copied()
    }

    fn id(&self, i: usize) -> String {
        let s = &self.list[i];
        let first = self.by_file.get(&(s.file, s.label.clone())) == Some(&i);
        let plain: String = s.label.chars().map(|c| if c.is_whitespace() { '_' } else { c }).collect();
        if first { format!("script/{}.{plain}", self.files[s.file]) } else { format!("script/{}.{plain}.{i}", self.files[s.file]) }
    }

    /// Notes who starts a script and returns its id.
    pub fn used(&mut self, label: &str, near: &str, map: &str, who: &str) -> Value {
        let Some(i) = Some(label).filter(|l| !l.is_empty()).and_then(|l| self.find(l, self.names.get(near).copied())) else { return Value::Null };
        let users = self.users.entry(i).or_default();
        let user = (map.to_owned(), who.to_owned());
        if !users.contains(&user) {
            users.push(user);
        }
        json!(self.id(i))
    }

    fn name(&self, c: &[Arg]) -> Option<&str> {
        match c.first() {
            Some(Arg::Command(n)) => self.commands.get(n).map(String::as_str),
            _ => None,
        }
    }

    /// The item that a script gives and how many of it: either at once, or by
    /// the values that it hands on to the common one for hidden items
    pub fn item(&self, label: &str, near: &str) -> Option<(i64, i64)> {
        let s = &self.list[self.find(label, self.names.get(near).copied()).filter(|_| !label.is_empty())?];
        let number = |a: Option<&Arg>| if let Some(Arg::Number(n)) = a { Some(*n as i64) } else { None };
        if let Some(c) = s.commands.iter().find(|c| self.name(c) == Some("_FLD_ITEM_EVENT")).filter(|_| s.commands.len() < 4) {
            return Some((number(c.get(1))?, number(c.get(2)).unwrap_or(1)));
        }
        let hands_on = s.commands.iter().any(|c| self.name(c) == Some("_JUMP") && matches!(c.get(1), Some(Arg::Text(t)) if t == "ev_hide_item_start"));
        let values: Vec<i64> = s.commands.iter().filter(|c| self.name(c) == Some("_LDVAL")).filter_map(|c| number(c.get(2))).collect();
        (hands_on && values.len() >= 2).then(|| (values[0], values[1]))
    }

    /// Where doors of a zone lead by its scripts: name of the door, zone, place
    pub fn doors(&self, zone: &str) -> HashMap<String, (String, usize)> {
        let files = [format!("sp_{}", zone.to_lowercase()), zone.to_lowercase()].map(|n| self.names.get(&n).copied());
        let of = |c: &Vec<Arg>| match (self.name(c), c.get(1), c.get(2), c.get(3)) {
            (Some("_DOOR_TRANSITION_ZONE_SET"), Some(Arg::Text(door)), Some(Arg::Text(to)), Some(Arg::Number(n))) => Some((door.clone(), (to.clone(), *n as usize))),
            _ => None,
        };
        self.list.iter().filter(|s| files.contains(&Some(s.file))).flat_map(|s| s.commands.iter().filter_map(of)).collect()
    }

    /// Scripts that run by themselves on a map: at the start, or while a
    /// variable has a value
    pub fn setup(&mut self, zone: &str, map: &str, game: &Game) -> (Vec<Value>, Vec<Value>) {
        let works = game.names("WORK_INDEX");
        let near = format!("sp_{}", zone.to_lowercase());
        let (mut callbacks, mut scenes) = (Vec::new(), Vec::new());
        let Some(file) = self.names.get(&near).copied() else { return (callbacks, scenes) };
        let mut found: Vec<(&str, usize)> = Vec::new();
        for (end, when) in [("INIT", "map_load"), ("OBJ", "objects_load"), ("FLAG", "map_change"), ("SCENE", "scene")] {
            let label = format!("SP_{}_{end}", zone.to_uppercase());
            if let Some(i) = self.by_file.iter().find(|(k, _)| k.0 == file && k.1.eq_ignore_ascii_case(&label)).map(|e| *e.1) {
                found.push((when, i));
            }
        }
        let target = |s: &Self, c: &[Arg]| c.iter().skip(1).rev().find_map(|a| if let Arg::Text(t) = a { s.find(t, Some(file)) } else { None });
        for (when, i) in found {
            let steps: Vec<Vec<Arg>> = self.list[i].commands.clone();
            for c in &steps {
                let Some(to) = target(self, c) else { continue };
                if when != "scene" {
                    let label = self.list[to].label.clone();
                    let script = self.used(&label, &near, map, &format!("callback/{}", callbacks.len()));
                    callbacks.push(json!({"when": when, "script": script}));
                    continue;
                }
                for c in self.list[to].commands.clone() {
                    let (Some(Arg::Variable(v)), Some(Arg::Number(n)), Some(t)) = (c.get(1), c.get(2), target(self, &c)) else { continue };
                    let label = self.list[t].label.clone();
                    let script = self.used(&label, &near, map, &format!("scene/{}", scenes.len()));
                    scenes.push(json!({"variable": works.get(v).map_or_else(|| format!("WORK_{v}"), |w| (*w).to_owned()), "value": whole(*n), "script": script}));
                }
            }
        }
        (callbacks, scenes)
    }

    pub fn learn(&mut self, game: &Game) {
        self.commands = game.names("NAME").into_iter().map(|(n, s)| (n, s.to_owned())).collect();
    }

    /// Writes all scripts with what their arguments stand for.
    pub fn finish(self, game: &Game, zones: &Zones, texts: &mut Texts, out: &mut Dataset) {
        struct Done {
            value: Value,
            texts: BTreeSet<super::texts::Place>,
            calls: BTreeSet<usize>,
        }
        let (flags, system, works) = (game.names("FLAG_INDEX"), game.names("SYSFLAG_INDEX"), game.names("WORK_INDEX"));
        let known: &Dataset = out;
        let shared: &Texts = texts;
        let one = |s: &Script| -> Done {
            let mut done = Done { value: Value::Null, texts: BTreeSet::new(), calls: BTreeSet::new() };
            let mut unknown = 0;
            let commands: Vec<Value> = s.commands.iter().filter(|c| !c.is_empty()).map(|c| {
                let name = self.name(c).map(str::to_owned);
                let title = name.clone().unwrap_or_else(|| match &c[0] {
                    Arg::Command(n) => format!("command_{n}"),
                    Arg::Text(t) => t.clone(),
                    _ => "?".to_owned(),
                });
                unknown += usize::from(name.is_none());
                let mut v = json!({"command": title});
                let mut arguments = Vec::new();
                for (k, a) in c.iter().skip(1).enumerate() {
                    let kind = KINDS.iter().find(|e| e.0 == title && e.1 == k).map(|e| e.2);
                    let mut note = |key: &str, id: Value| {
                        if !id.is_null() && v[key].is_null() {
                            v[key] = id;
                        }
                    };
                    let shown = match a {
                        Arg::Number(n) => {
                            let i = *n as i64;
                            let id = match kind {
                                Some(Kind::Item) => Some(("item", item_id(i))),
                                Some(Kind::Pokemon) => Some(("pokemon", json!(id_of("pokemon", i)))),
                                Some(Kind::Move) => Some(("move", move_id(i))),
                                Some(Kind::UndergroundItem) => Some(("underground_item", json!(id_of("underground", i)))),
                                None => None,
                            };
                            if let Some((key, id)) = id.filter(|(_, id)| id.as_str().is_some_and(|i| known.get(i).is_some())) {
                                note(key, id);
                            }
                            whole(*n)
                        }
                        Arg::Variable(n) => {
                            let w = works.get(n).map_or_else(|| format!("WORK_{n}"), |w| (*w).to_owned());
                            note("variable", json!(w));
                            json!(w)
                        }
                        Arg::Flag(n) => {
                            let f = flags.get(n).map_or_else(|| format!("FLAG_{n}"), |f| (*f).to_owned());
                            note("flag", json!(f));
                            json!(f)
                        }
                        Arg::SystemFlag(n) => {
                            let f = system.get(n).map_or_else(|| format!("SYS_FLAG_{n}"), |f| (*f).to_owned());
                            note("flag", json!(f));
                            json!(f)
                        }
                        Arg::Command(n) => json!(self.commands.get(n).cloned().unwrap_or_else(|| format!("command_{n}"))),
                        Arg::Unknown(kind, n) => json!(format!("?{kind}:{n}")),
                        Arg::Text(t) => {
                            let zone = ZONES.iter().any(|z| z.0 == title && z.1 == k).then(|| zones.named(t)).flatten();
                            let trainer = title.starts_with("_TRAINER_").then(|| format!("trainer/{t}")).filter(|i| known.get(i).is_some());
                            let said = (t.contains('%') || ["MSG", "TALK", "LABEL", "KEYWAIT", "BOARD", "WIN"].iter().any(|w| title.contains(w))).then(|| shared.place(t)).flatten();
                            if let Some(z) = zone {
                                note("map", json!(zones.id(z as i64)));
                            } else if let Some(t) = trainer {
                                note("trainer", json!(t));
                            } else if let Some(p) = said {
                                done.texts.insert(p);
                                note("text", shared.id_of(p));
                            } else if let Some(i) = self.find(t, Some(s.file)) {
                                if self.list[i].file == s.file {
                                    done.calls.insert(i);
                                }
                                note("script", json!(self.id(i)));
                            }
                            json!(t)
                        }
                    };
                    arguments.push(shown);
                }
                if !arguments.is_empty() {
                    v["arguments"] = arguments.into();
                }
                v
            }).collect();
            done.value = json!({"language": "script", "translated": true, "commands": commands});
            if unknown > 0 {
                done.value["unknown_commands"] = json!(unknown);
            }
            done
        };
        let done: Vec<Done> = self.list.par_iter().map(one).collect();
        // Who starts a script also uses those of its file that it calls.
        let mut whose: Vec<Users> = done.iter().map(|_| Users::new()).collect();
        for (start, users) in &self.users {
            let (mut open, mut seen) = (vec![*start], BTreeSet::new());
            while let Some(i) = open.pop() {
                if !seen.insert(i) {
                    continue;
                }
                users.iter().for_each(|u| if !whose[i].contains(u) { whose[i].push(u.clone()) });
                open.extend(done[i].calls.iter().filter(|c| !seen.contains(c)));
            }
        }
        let mut unknown = 0;
        for (i, (mut d, whose)) in done.into_iter().zip(whose).enumerate() {
            let id = self.id(i);
            unknown += d.value["unknown_commands"].as_u64().unwrap_or(0);
            for p in &d.texts {
                match whose.is_empty() {
                    true => _ = texts.used(*p, &id, "script"),
                    false => whose.iter().for_each(|(map, by)| _ = texts.used(*p, map, by)),
                }
            }
            d.value["used_by"] = self.users.get(&i).map_or(json!([]), used_by);
            let s = &self.list[i];
            out.add("scripts", id, format!("{} · {}", self.files[s.file], s.label), d.value);
        }
        if unknown > 0 {
            out.notes.push(format!("{unknown} Befehle in Skripten haben keinen Namen."));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::serialized::tests::thing;
    use super::*;
    use Object::Int;

    #[test]
    fn arguments_say_what_they_are() {
        let a = |kind: i64, data: i64| argument(&thing(vec![("argType", Int(kind)), ("data", Int(data))]), &["ev_a".to_owned()]);
        assert_eq!([a(0, 7), a(1, i64::from(1.5f32.to_bits() as i32)), a(5, 0), a(5, 9), a(8, 3)], [Arg::Command(7), Arg::Number(1.5), Arg::Text("ev_a".into()), Arg::Text(String::new()), Arg::Unknown(8, 3)]);
        assert_eq!((whole(3.0), whole(0.25)), (json!(3), json!(0.25)));
    }

    #[test]
    fn items_come_from_the_script() {
        let mut s = Scripts { commands: HashMap::from([(1, "_LDVAL".to_owned()), (2, "_JUMP".to_owned()), (3, "_FLD_ITEM_EVENT".to_owned())]), ..Scripts::default() };
        let set = |n: f64| vec![Arg::Command(1), Arg::Variable(5), Arg::Number(n)];
        for (label, commands) in [("ev_hide_item_1", vec![set(17.0), set(2.0), set(604.0), vec![Arg::Command(2), Arg::Text("ev_hide_item_start".into())]]), ("ev_ball", vec![vec![Arg::Command(3), Arg::Number(4.0), Arg::Number(1.0)]]), ("ev_other", vec![set(1.0), set(2.0)])] {
            s.by_label.insert(label.into(), s.list.len());
            s.by_file.insert((0, label.into()), s.list.len());
            s.list.push(Script { file: 0, label: label.into(), commands });
        }
        s.files.push("fld".into());
        assert_eq!((s.item("ev_hide_item_1", "x"), s.item("ev_ball", "x"), s.item("ev_other", "x"), s.item("", "x")), (Some((17, 2)), Some((4, 1)), None, None));
        assert_eq!(s.used("ev_ball", "x", "map/A", "person/0"), json!("script/fld.ev_ball"));
    }
}
