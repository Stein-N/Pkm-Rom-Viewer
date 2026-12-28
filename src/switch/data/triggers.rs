//! What starts events in Legends: Z-A: files without a schema that name
//! objects, conditions and what happens then. Doors and quests are next to them.

use super::scripts::Scripts;
use super::texts::Texts;
use crate::gamedata::{Dataset, Users, used_by};
use crate::switch::flat::{self, Table};
use crate::switch::trpfs::Trpfs;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// Conditions in short. Groups that are joined by "|" are alternatives. The
/// number in brackets is the operator, whose meaning is not in the files.
pub fn join(groups: impl Iterator<Item = Vec<(String, i64, Vec<String>)>>) -> Value {
    let one = |(name, op, given): (String, i64, Vec<String>)| {
        let name = name.trim_end_matches("_condition").to_owned();
        let given = if given.is_empty() { String::new() } else { format!("({})", given.join(",")) };
        // Always true
        (name != "force").then(|| if op == 0 { format!("{name}{given}") } else { format!("{name}{given}[{op}]") })
    };
    let all: Vec<String> = groups.map(|g| g.into_iter().filter_map(one).collect::<Vec<_>>().join(" & ")).filter(|g| !g.is_empty()).collect();
    if all.is_empty() { Value::Null } else { json!(all.join(" | ")) }
}

fn conditions<'a>(list: impl Iterator<Item = Table<'a>>) -> Value {
    let param = |p: Table| (p.str(0).unwrap_or_default().to_owned(), i64::from(p.u8(1, 0)), p.vec(2).strs().map(str::to_owned).collect::<Vec<_>>());
    join(list.map(|g| g.vec(0).tables().map(param).collect()))
}

struct Action {
    code: u8,
    given: Vec<String>,
}

struct Branch {
    condition: Value,
    actions: Vec<Action>,
}

#[derive(Default)]
struct Trigger {
    kinds: Vec<u8>,
    branches: Vec<Branch>,
}

/// A door, the area and the door it leads to
pub struct Door {
    pub name: String,
    pub to_area: String,
    pub to_door: String,
}

#[derive(Default)]
pub struct Triggers {
    /// By the object that starts them
    list: BTreeMap<String, Trigger>,
    pub doors: Vec<Door>,
    quests: Vec<Arc<Vec<u8>>>,
}

/// Names for what an action does, where its arguments leave no doubt
fn name_of(code: u8) -> Option<&'static str> {
    Some(match code {
        3 => "show_message",
        6 | 83 | 136 => "go_to",
        8 => "set_flag",
        9 => "set_variable",
        10 => "give_or_trade_pokemon",
        22 => "start_event",
        23 => "start_trainer_battle",
        25 => "give_item",
        55 => "open_shop",
        _ => return None,
    })
}

impl Triggers {
    pub fn read(fs: &Trpfs) -> Self {
        let packs = (0..fs.packs.len() as u32).filter(|p| fs.packs[*p as usize].name.starts_with("arc/ik_eventbin"));
        let mut files: Vec<(u64, Arc<Vec<u8>>)> = packs.filter_map(|p| fs.unpack(p).ok()).flat_map(|f| f.iter().map(|(h, d)| (*h, d.clone())).collect::<Vec<_>>()).collect();
        files.sort_by_key(|f| f.0);
        let mut out = Self::default();
        files.iter().for_each(|(_, d)| out.add(d));
        out
    }

    fn add(&mut self, d: &Arc<Vec<u8>>) {
        let Ok(root) = flat::root(d) else { return };
        let rows: Vec<Table> = root.vec(0).tables().collect();
        let Some(first) = rows.first() else { return };
        if first.str(6).is_some_and(|t| t.starts_with("msg_") && t.contains("quest_title")) {
            return self.quests.push(d.clone());
        }
        let door = |r: &Table| r.str(0).is_some() && r.vec(1).tables().next().is_some_and(|w| w.str(0).is_some_and(|n| n.starts_with("mj_")) && w.str(2).is_some_and(|n| n.starts_with("mj_")));
        if rows.iter().any(door) {
            for w in rows.iter().flat_map(|r| r.vec(1).tables()) {
                if let (Some(name), Some(to), Some(at)) = (w.str(0), w.str(1), w.str(2)) {
                    self.doors.push(Door { name: name.to_owned(), to_area: to.to_owned(), to_door: at.to_owned() });
                }
            }
            return;
        }
        // Other lists begin with a name. A table read as a text has control characters.
        let named = |r: &Table| r.str(0).is_some_and(|n| !n.is_empty() && n.chars().all(|c| !c.is_control()));
        for t in rows.iter().filter(|r| !named(r)).filter_map(|r| r.table(0)) {
            let kind = t.u8(0, 0);
            let branches: Vec<Branch> = t.vec(2).tables().map(|b| Branch {
                condition: conditions(b.vec(0).tables()),
                actions: b.vec(1).tables().flat_map(|g| g.vec(0).tables().collect::<Vec<_>>()).map(|a| Action { code: a.u8(0, 0), given: a.vec(1).strs().map(str::to_owned).collect() }).collect(),
            }).filter(|b: &Branch| !b.actions.is_empty()).collect();
            // Numbers and words such as "start" are no objects.
            let Some(name) = t.vec(1).strs().find(|n| n.contains('_')).filter(|_| !branches.is_empty()) else { continue };
            let e = self.list.entry(name.to_owned()).or_default();
            if !e.kinds.contains(&kind) {
                e.kinds.push(kind);
            }
            e.branches.extend(branches);
        }
    }

    /// Id of the record for an object, if anything happens with it
    pub fn id(&self, object: &str) -> Option<String> {
        self.list.contains_key(object).then(|| format!("script/trigger.{object}"))
    }

    /// Texts that a person says
    pub fn talks(&self, object: &str, texts: &mut Texts, map: &str, who: &str) -> Vec<Value> {
        let mut out: Vec<Value> = Vec::new();
        for b in self.list.get(object).into_iter().flat_map(|t| &t.branches) {
            for a in b.actions.iter().filter(|a| a.code == 3) {
                let Some(p) = a.given.get(1).zip(a.given.get(2)).and_then(|(f, l)| texts.place_in(f, l)) else { continue };
                let text = texts.used(p, map, who);
                if !text.is_null() && !out.iter().any(|o| o["text"] == text) {
                    out.push(json!({"text": text, "condition": b.condition}));
                }
            }
        }
        out
    }

    /// A record for every object. `users` says who has the name.
    pub fn finish(&self, scripts: &mut Scripts, items: &HashMap<String, String>, users: &HashMap<String, Users>, texts: &mut Texts, out: &mut Dataset) {
        let mut unknown = 0;
        for (name, t) in &self.list {
            let id = format!("script/trigger.{name}");
            let mut commands = Vec::new();
            for b in &t.branches {
                commands.push(json!({"command": "when", "condition": b.condition}));
                for a in &b.actions {
                    let mut c = json!({"command": name_of(a.code).map_or_else(|| format!("action_{}", a.code), str::to_owned)});
                    if !a.given.is_empty() {
                        c["arguments"] = json!(a.given);
                    }
                    let given = |i: usize| a.given.get(i).map(String::as_str).unwrap_or_default();
                    match a.code {
                        3 => {
                            if let Some(p) = texts.place_in(given(1), given(2)) {
                                c["text"] = texts.used(p, &id, "script");
                            }
                        }
                        6 | 83 | 136 => {
                            let at: Vec<f64> = (1..4).filter_map(|i| given(i).parse().ok()).collect();
                            let to = format!("map/{}", given(0));
                            if at.len() == 3 && out.get(&to).is_some() {
                                (c["to_map"], c["to_position"]) = (json!(to), json!(at));
                            }
                        }
                        22 => {
                            scripts.used(given(0), &id, "trigger");
                            c["script"] = json!(scripts.id(given(0)));
                        }
                        25 => c["item"] = json!(items.get(given(0).trim_start_matches("ITEMID_"))),
                        _ if name_of(a.code).is_none() => {
                            c["unknown"] = json!("meaning");
                            unknown += 1;
                        }
                        _ => {}
                    }
                    if let Some(o) = c.as_object_mut() {
                        o.retain(|_, v| !v.is_null());
                    }
                    commands.push(c);
                }
            }
            let mut v = json!({"language": "table", "translated": true, "started_by": t.kinds, "commands": commands});
            v["used_by"] = users.get(name).map_or(json!([]), used_by);
            out.add("scripts", id, format!("{name} · Auslöser"), v);
        }
        if unknown > 0 {
            out.notes.push(format!("{unknown} Aktionen in Auslösern haben keine bekannte Bedeutung."));
        }
    }

    pub fn quests(&self, texts: &mut Texts, out: &mut Dataset) {
        for d in &self.quests {
            for q in flat::root(d).into_iter().flat_map(|r| r.vec(0).tables().collect::<Vec<_>>()) {
                let (Some(id), Some(title)) = (q.str(0), q.str(6)) else { continue };
                let id = format!("quest/{id}");
                let mut text = |label: Option<&str>| label.and_then(|l| texts.place(l)).map_or(Value::Null, |p| texts.used(p, &id, "quest"));
                text(Some(title));
                let steps: Vec<Value> = q.vec(12).tables().map(|s| {
                    let goal = s.table(3);
                    let places = goal.iter().flat_map(|g| g.vec(1).tables().collect::<Vec<_>>()).filter_map(|p| {
                        let map = format!("map/{}", p.str(0)?);
                        Some(json!({"map": out.get(&map).map(|m| &m.id), "inner_name": p.str(1), "condition": conditions(p.vec(2).tables())}))
                    });
                    json!({"description_text": text(s.str(1)), "goal_text": text(goal.as_ref().and_then(|g| g.str(0))), "places": places.collect::<Vec<_>>(), "condition": conditions(s.vec(2).tables())})
                }).collect();
                let rewards: Vec<Value> = q.vec(10).tables().map(|r| {
                    let given: Vec<i64> = r.vec(1).strs().filter_map(|n| n.parse().ok()).collect();
                    match (r.u8(0, 0), given.as_slice()) {
                        (1, [money]) => json!({"money": money}),
                        (2, [item, count]) if out.get(&format!("item/{item}")).is_some() => json!({"item": format!("item/{item}"), "quantity": count}),
                        (kind, _) => json!({"kind": kind, "arguments": given, "unknown": "meaning"}),
                    }
                }).collect();
                let kind = match title.trim_start_matches("msg_").split("quest").next().unwrap_or_default() {
                    "main" => "main_quest",
                    "sub" => "side_quest",
                    // Tasks of a researcher
                    "mj" => "research",
                    other => other,
                };
                let name = texts.name(title).unwrap_or(title).to_owned();
                out.add("quests", id, name, json!({"kind": kind, "condition": conditions(q.vec(11).tables()), "steps": steps, "prizes": rewards}));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::switch::flat::build::{V, file};

    fn list(v: Vec<V>) -> V {
        V::List(v)
    }

    #[test]
    fn conditions_keep_their_operator() {
        let one = |n: &str, op, given: &[&str]| (n.to_owned(), op, given.iter().map(|g| (*g).to_owned()).collect::<Vec<_>>());
        let groups = vec![vec![one("flag_condition", 1, &["flag_a"]), one("time_night_condition", 0, &[])], vec![one("phase_condition", 5, &["100"])]];
        assert_eq!(join(groups.into_iter()), "flag(flag_a)[1] & time_night | phase(100)[5]");
        assert_eq!(join([vec![one("force_condition", 0, &[])]].into_iter()), Value::Null);
    }

    #[test]
    fn triggers_and_doors_are_told_apart() {
        let action = V::Table(vec![V::U8(22), list(vec![V::text("Ev_a")])]);
        let branch = V::Table(vec![list(vec![]), list(vec![V::Table(vec![list(vec![action])])])]);
        let trigger = V::Table(vec![V::Table(vec![V::U8(1), list(vec![V::text("npc_a")]), list(vec![branch])])]);
        let door = V::Table(vec![V::text("city"), list(vec![V::Table(vec![V::text("mj_1"), V::text("room"), V::text("mj_2")])])]);
        let mut t = Triggers::default();
        t.add(&Arc::new(file(&V::Table(vec![list(vec![trigger])]))));
        t.add(&Arc::new(file(&V::Table(vec![list(vec![door])]))));
        assert_eq!((t.id("npc_a").as_deref(), t.id("npc_b")), (Some("script/trigger.npc_a"), None));
        assert_eq!((t.doors[0].name.as_str(), t.doors[0].to_area.as_str(), t.doors[0].to_door.as_str()), ("mj_1", "room", "mj_2"));
        t.add(&Arc::new(vec![1, 2, 3]));
    }
}
