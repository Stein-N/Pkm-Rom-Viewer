//! Translates the scripts of maps, people and signs into readable commands.
//!
//! A script file starts with the positions of its scripts. Each command is a
//! number followed by its arguments. The tables in `commands` name them for
//! each pair of games; how many bytes the arguments take was read from the
//! programs of the games themselves.

use super::code::Code;
use super::files::{Files, Pair, SCRIPT_MARK};
use super::ranges::{self, Range};
use super::tables::{item_id, move_id, pokemon_id};
use super::texts::Texts;
use crate::bytes::Bytes;
use crate::gamedata::{Dataset, Users, title, used_by};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Variables start here; smaller numbers are values.
const VARIABLES: u16 = 0x4000;

struct Command {
    /// "?" for one whose meaning nobody has found out
    name: &'static str,
    /// One letter for each argument: b, h and w are plain numbers of one, two
    /// and four bytes, v is a number or variable and r a variable for a result.
    kinds: &'static str,
    names: Vec<&'static str>,
}

fn commands(pair: Pair) -> Vec<Option<Command>> {
    let list = match pair {
        Pair::DiamondPearl => include_str!("commands/dp.txt"),
        Pair::Platinum => include_str!("commands/pt.txt"),
        Pair::HeartGoldSoulSilver => include_str!("commands/hgss.txt"),
        Pair::BlackWhite => include_str!("commands/bw.txt"),
        Pair::Black2White2 => include_str!("commands/bw2.txt"),
    };
    let read = |line: &'static str| {
        let mut parts = line.split(' ');
        let name = parts.next().filter(|n| *n != "-")?;
        Some(Command { name, kinds: parts.next().unwrap_or(""), names: parts.next().map(|n| n.split(',').collect()).unwrap_or_default() })
    };
    list.lines().map(read).collect()
}

impl Command {
    /// Number of the arguments that follow at `at`
    fn count(&self, d: &[u8], at: usize) -> usize {
        let Some((_, more)) = VARYING.iter().find(|x| x.0 == self.name) else { return self.kinds.len() };
        let first = if self.kinds.starts_with('b') { d.u8_at(at).unwrap_or(0) as usize } else { d.u16_at(at).unwrap_or(0) as usize };
        1 + more.get(first).copied().unwrap_or(0)
    }
}

/// Commands from this number on belong to the area of a zone. Their meaning is
/// unknown, only their arguments are not.
const AREA_COMMANDS: u16 = 1000;

/// Kinds of the arguments for each command of each package
fn area_commands(pair: Pair) -> Vec<Vec<Option<Command>>> {
    let list = if pair == Pair::Black2White2 { include_str!("commands/bw2_areas.txt") } else { "" };
    let read = |c: &'static str| match c {
        "-" => None,
        "_" => Some(Command { name: "?", kinds: "", names: Vec::new() }),
        kinds => Some(Command { name: "?", kinds, names: Vec::new() }),
    };
    list.lines().map(|l| l.split(' ').map(read).collect()).collect()
}

/// Arguments behind the first one by its value, for commands that do
/// different things
const VARYING: [(&str, &[usize]); 7] = [
    ("do_strength_func", &[0, 0, 1]), ("do_flash_func", &[0, 0, 1]), ("do_defog_func", &[0, 0, 1]),
    ("do_group_connection_action", &[2, 2, 2, 2, 1, 1, 0, 1]), ("call_tv_broadcast", &[1, 3, 0, 3, 2, 3, 1]), ("call_tv_interview", &[3, 3]),
    ("mystery_gift", &[0, 1, 1, 1, 0, 2, 2]),
];

/// After these a script does not go on.
const LAST: [&str; 9] = ["end", "return", "go_to", "return_common_script", "vm_halt", "vm_return", "vm_jump", "rt_end_global", "end_script"];

/// A script by its file and place in it
type Key = (usize, usize);

pub struct Scripts<'a> {
    pair: Pair,
    files: Vec<&'a [u8]>,
    commands: Vec<Option<Command>>,
    /// Packages of additional commands, and which one a script file uses
    areas: Vec<Vec<Option<Command>>>,
    area_of: HashMap<usize, usize>,
    /// Package by zone
    packages: HashMap<usize, usize>,
    ranges: Vec<Range>,
    /// Texts by script file
    texts: HashMap<usize, usize>,
    /// Texts of common menus of the fourth generation
    menus: Option<usize>,
    users: BTreeMap<Key, Users>,
    /// Records of the trainers by their number
    trainers: Vec<Option<String>>,
    maps: usize,
}

/// What a translation found out
#[derive(Default)]
struct Translation {
    commands: Vec<Value>,
    /// Commands whose number does not exist: nothing behind them can be read
    broken: bool,
    unknown: usize,
}

impl<'a> Scripts<'a> {
    pub fn new(files: &Files<'a>, texts: &Texts, code: &Code, pair: Pair, trainers: Vec<Option<String>>, maps: usize) -> Self {
        let ranges = ranges::read(code, pair);
        let packages = if pair == Pair::Black2White2 { code.packages() } else { Vec::new() };
        let packages = packages.iter().enumerate().flat_map(|(i, zones)| zones.iter().map(move |z| (*z as usize, i))).collect();
        let short = |l: &[String]| l.len() > 250 && l[..4].iter().all(|t| t.chars().count() == 3);
        Self {
            pair, files: files.scripts.clone(), commands: commands(pair), areas: area_commands(pair), area_of: HashMap::new(), packages,
            texts: ranges.iter().map(|r| (r.file, r.text)).collect(), ranges,
            menus: if pair.fifth() { None } else { texts.find(short) }, users: BTreeMap::new(), trainers, maps,
        }
    }

    /// Record of a trainer
    pub fn trainer(&self, number: usize) -> Value {
        json!(self.trainers.get(number).cloned().flatten())
    }

    pub fn has_ranges(&self) -> bool {
        !self.ranges.is_empty()
    }

    /// Notes which texts the scripts of a map show.
    pub fn map(&mut self, zone: usize, file: usize, text: usize) {
        if let Some(p) = self.packages.get(&zone) {
            self.area_of.insert(file, *p);
        }
        self.texts.entry(file).or_insert(text);
    }

    /// File and place of a script. `own` is the file of the map.
    fn key(&self, number: u16, own: usize) -> Option<Key> {
        if number >= ranges::SHARED {
            let r = self.ranges.iter().find(|r| r.first <= number)?;
            let i = (number - r.first) as usize;
            // Trainers and hidden items share one script, which looks up the rest.
            let count = self.starts(r.file).len();
            return Some((r.file, if i < count { i } else if number < ranges::HIDDEN_ITEMS + 800 { 0 } else { return None }));
        }
        let i = (number as usize).checked_sub(1)?;
        (i < self.starts(own).len()).then_some((own, i))
    }

    /// Notes who uses a script and returns its id.
    pub fn used(&mut self, number: u16, own: usize, map: &str, who: &str) -> Value {
        if number == 0 || number == 0xFFFF {
            return Value::Null;
        }
        let Some(key) = self.key(number, own) else { return Value::Null };
        let users = self.users.entry(key).or_default();
        let user = (map.to_owned(), who.to_owned());
        // The scripts of all trainers and items would list half the game.
        if users.len() < 200 && !users.contains(&user) {
            users.push(user);
        }
        json!(id(key))
    }

    /// Positions of the scripts in a file. Other files have no mark.
    fn starts(&self, file: usize) -> Vec<usize> {
        let d = self.files.get(file).copied().unwrap_or(&[]);
        let mut out: Vec<usize> = Vec::new();
        for i in 0..4096 {
            // The long list of hidden items has no mark and ends where the first script
            // starts. Files without scripts have none either, but are short.
            if i > 100 && out[0] == 4 * i {
                return out;
            }
            match (d.u16_at(4 * i), d.u32_at(4 * i)) {
                (Ok(SCRIPT_MARK), _) => return out,
                (_, Ok(v)) => out.push((4 * i + 4).saturating_add(v as usize)),
                _ => return Vec::new(),
            }
        }
        Vec::new()
    }

    /// What an item lying around or hidden holds. Its script puts item and number
    /// into two variables.
    pub fn item(&self, number: u16) -> Option<(u16, u16)> {
        let key = self.key(number, 0)?;
        let d = self.files.get(key.0)?;
        let mut at = *self.starts(key.0).get(key.1)?;
        let mut found = (None, None);
        for _ in 0..8 {
            let c = self.commands.get(d.u16_at(at).ok()? as usize)?.as_ref()?;
            if matches!(c.name, "set_var_from_value" | "set_var" | "set_var_from_var" | "work_set_const" | "work_set") {
                let (var, value) = (d.u16_at(at + 2).ok()?, d.u16_at(at + 4).ok()?);
                match var {
                    0x8000 | 0x8008 | 0x800C if found.0.is_none() => found.0 = Some(value),
                    0x8001 | 0x8009 | 0x800D if found.1.is_none() => found.1 = Some(value),
                    _ => {}
                }
            }
            if let (Some(item), Some(count)) = found {
                return Some((item, count));
            }
            at += 2 + c.kinds.bytes().map(size).sum::<usize>();
        }
        None
    }

    /// Translates all scripts and writes their records.
    pub fn finish(mut self, texts: &mut Texts, out: &mut Dataset) {
        let mut open: Vec<Key> = (0..self.files.len()).flat_map(|f| (0..self.starts(f).len()).map(move |i| (f, i))).collect();
        open.sort();
        let (mut broken, mut unknown, mut numbers) = (0, 0, HashSet::new());
        let mut done = Vec::new();
        let mut areas: HashMap<usize, Vec<Option<usize>>> = HashMap::new();
        for key in open {
            let list = areas.entry(key.0).or_insert_with(|| self.file_areas(key.0));
            let area = self.area(key, list);
            let t = self.translate(key, area, texts);
            broken += usize::from(t.broken);
            unknown += t.unknown;
            numbers.extend(t.commands.iter().filter(|c| c["command"] == "unknown").filter_map(|c| c["number"].as_u64()));
            done.push((key, t));
        }
        for (key, t) in done {
            let users = self.users.get(&key).cloned().unwrap_or_default();
            let mut v = json!({
                "language": "script", "translated": !t.broken, "commands": t.commands,
                "used_by": used_by(&users),
            });
            if t.unknown > 0 {
                v["unknown_commands"] = json!(t.unknown);
            }
            let title = title(&users, format!("{}.{}", key.0, key.1), out);
            out.add("scripts", id(key), title, v);
        }
        if broken > 0 {
            out.notes.push(format!("{broken} Skripte enthalten Befehle, die es nicht gibt."));
        }
        if unknown > 0 {
            out.notes.push(format!("{unknown} Befehle in Skripten haben keine bekannte Bedeutung ({} verschiedene).", numbers.len()));
        }
    }

    fn command(&self, number: u16, area: Option<usize>) -> Option<&Command> {
        match number.checked_sub(AREA_COMMANDS) {
            Some(n) => self.areas.get(area?)?.get(n as usize)?.as_ref(),
            None => self.commands.get(number as usize)?.as_ref(),
        }
    }

    /// Packages of commands with which all scripts of a file can be read. Shared
    /// files do not say which one they need.
    fn file_areas(&self, file: usize) -> Vec<Option<usize>> {
        if self.areas.is_empty() || self.area_of.contains_key(&file) {
            return vec![self.area_of.get(&file).copied()];
        }
        let fits = |area: Option<usize>| (0..self.starts(file).len()).all(|i| self.readable((file, i), area).is_some());
        let list: Vec<Option<usize>> = (0..self.areas.len()).map(Some).filter(|a| fits(*a)).collect();
        if fits(None) { vec![None] } else { list }
    }

    /// Package for a script out of those for its file, and whether that is
    /// certain. If several divide the script into the same commands, only the
    /// meaning of those stays open.
    fn area(&self, key: Key, list: &[Option<usize>]) -> (Option<usize>, bool) {
        if let [one] = list {
            return (*one, true);
        }
        if self.readable(key, None).is_some() {
            return (None, true);
        }
        let every = || (0..self.areas.len()).map(Some).collect();
        let list: Vec<Option<usize>> = if list.is_empty() { every() } else { list.to_vec() };
        let mut found = list.into_iter().filter_map(|a| Some((a, self.readable(key, a)?)));
        match found.next() {
            Some((first, commands)) if found.all(|f| f.1 == commands) => (first, false),
            _ => (None, true),
        }
    }

    /// Where the commands of a script are, if all of them exist
    fn readable(&self, key: Key, area: Option<usize>) -> Option<HashSet<usize>> {
        let d = self.files.get(key.0).copied().unwrap_or(&[]);
        let mut open: Vec<usize> = self.starts(key.0).get(key.1).copied().into_iter().collect();
        let mut seen = HashSet::new();
        while let Some(mut at) = open.pop() {
            while seen.insert(at) {
                let c = d.u16_at(at).ok().and_then(|n| self.command(n, area))?;
                let mut p = at + 2;
                for (i, kind) in c.kinds.bytes().take(c.count(d, p)).enumerate() {
                    p += size(kind);
                    if kind == b'w' && matches!(c.names.get(i), Some(&("to" | "call"))) {
                        let to = p.wrapping_add_signed(d.i32_at(p - 4).unwrap_or(0) as isize);
                        if to >= d.len() {
                            return None;
                        }
                        open.push(to);
                    }
                }
                if LAST.contains(&c.name) {
                    break;
                }
                at = p;
            }
        }
        Some(seen)
    }

    fn translate(&mut self, key: Key, (area, sure): (Option<usize>, bool), texts: &mut Texts) -> Translation {
        let d = self.files.get(key.0).copied().unwrap_or(&[]);
        let Some(start) = self.starts(key.0).get(key.1).copied() else { return Translation::default() };
        let mut out = Translation::default();
        let mut found: BTreeMap<usize, Value> = BTreeMap::new();
        let mut labels: HashSet<usize> = HashSet::new();
        let mut open = vec![start];
        // Texts to show, and who is meant by the placeholders in them
        let mut shown: Vec<(usize, usize)> = Vec::new();
        let mut buffers: Vec<(u8, &'static str)> = Vec::new();
        let mut common_menu = false;
        while let Some(mut at) = open.pop() {
            while !found.contains_key(&at) && found.len() < 6000 {
                let Ok(number) = d.u16_at(at) else {
                    out.broken = true;
                    break;
                };
                let Some(c) = self.command(number, area) else {
                    found.insert(at, json!({"command": "undecodable", "number": number}));
                    out.broken = true;
                    break;
                };
                let mut v = Map::new();
                let known = c.name != "?" && (sure || number < AREA_COMMANDS);
                v.insert("command".into(), json!(if known { c.name } else { "unknown" }));
                let mut p = at + 2;
                let count = c.count(d, p);
                match c.name {
                    "init_global_text_menu" | "init_global_text_list_menu" | "init_global_menu" => common_menu = true,
                    "init_local_text_menu" | "init_local_text_list_menu" | "init_menu" => common_menu = false,
                    _ => {}
                }
                let mut arguments = Vec::new();
                let mut bank = None;
                for (i, kind) in c.kinds.bytes().take(count).enumerate() {
                    let name = c.names.get(i).copied().unwrap_or("value");
                    let raw = match kind {
                        b'b' => d.u8_at(p).unwrap_or(0) as u32,
                        b'w' => d.u32_at(p).unwrap_or(0),
                        _ => d.u16_at(p).unwrap_or(0) as u32,
                    };
                    p += size(kind);
                    let value = match (kind, name) {
                        (b'w', "to" | "call") => {
                            let to = p.wrapping_add_signed(raw as i32 as isize);
                            if to < d.len() {
                                labels.insert(to);
                                open.push(to);
                            } else {
                                out.broken = true;
                            }
                            json!(label(to))
                        }
                        (b'w', "movement") => {
                            let to = p.wrapping_add_signed(raw as i32 as isize);
                            movement(d, to, self.pair.fifth())
                        }
                        (b'v' | b'r' | b'h', _) if (kind != b'h' || name.starts_with("result")) && raw as u16 >= VARIABLES && raw != 0xFFFF => variable(raw as u16),
                        (_, "bank" | "text_file") => {
                            bank = Some(raw as usize);
                            json!(raw)
                        }
                        (_, _) if name.starts_with("text") && raw != 0xFFFF && raw != 0xFF => {
                            let own = self.texts.get(&key.0).copied();
                            let file = match (name, bank) {
                                ("text_choice" | "text_help", _) if common_menu => self.menus,
                                // This number stands for the texts of the map.
                                (_, Some(b)) if b != 1024 || !self.pair.fifth() => Some(b),
                                _ => own,
                            };
                            let place = file.map(|f| (f, raw as usize));
                            match place.map(|(f, l)| texts.id((texts.story(), f, l))) {
                                Some(id) if !id.is_null() => {
                                    shown.extend(place);
                                    id
                                }
                                _ => json!(raw),
                            }
                        }
                        _ => self.value(name, raw, key.0),
                    };
                    if known { _ = v.insert(name.into(), value) } else { arguments.push(value) }
                }
                if !known {
                    out.unknown += 1;
                    v.insert("number".into(), json!(number));
                    v.insert("arguments".into(), arguments.into());
                }
                let who = match c.name {
                    "buffer_player_name" | "word_set_player_name" => Some("PLAYER"),
                    "buffer_rival_name" | "word_set_rival_name" => Some("RIVAL"),
                    "buffer_counterpart_name" => Some("COUNTERPART"),
                    _ => None,
                };
                if let (Some(who), Some(buffer)) = (who, v.get("buffer").and_then(Value::as_u64)) {
                    buffers.push((buffer as u8, who));
                }
                let last = LAST.contains(&c.name);
                found.insert(at, Value::Object(v));
                if last {
                    break;
                }
                at = p;
            }
        }
        let users = self.users.get(&key).cloned().unwrap_or_default();
        let story = texts.story();
        for (file, line) in shown {
            for (map, who) in users.iter().take(20) {
                texts.used((story, file, line), map, who);
            }
            for (buffer, who) in &buffers {
                texts.fill((story, file, line), *buffer, who);
            }
        }
        out.commands = found
            .into_iter()
            .map(|(at, mut v)| {
                if labels.contains(&at) {
                    v["label"] = json!(label(at));
                }
                v
            })
            .collect();
        out
    }

    /// A number with the meaning its name says
    fn value(&self, name: &str, raw: u32, own: usize) -> Value {
        let short = raw as u16;
        // "pokemon2" is a second one.
        match name.trim_end_matches(|c: char| c.is_ascii_digit()) {
            "item" => item_id(short),
            "pokemon" => match pokemon_id(raw as usize & 0x7FF) {
                Value::Null => json!(raw),
                id => id,
            },
            "move" => move_id(short),
            "trainer" | "partner_trainer" => match self.trainers.get(raw as usize) {
                Some(Some(id)) => json!(id),
                _ => json!(raw),
            },
            "map" if (raw as usize) < self.maps => json!(format!("map/{raw}")),
            "person" if raw == 255 => json!("player"),
            "facing" => facing(raw as u16),
            "script" => match self.key(short, own).filter(|_| short > 0) {
                Some(key) => json!(id(key)),
                None => json!(raw),
            },
            "condition" => match raw {
                0..=5 => json!(["less", "equal", "greater", "less_or_equal", "greater_or_equal", "not_equal"][raw as usize]),
                // The result of the comparisons on the stack
                255 => json!("stack"),
                _ => json!(raw),
            },
            "comparison" => match raw {
                0..=7 => json!(["less", "equal", "greater", "less_or_equal", "greater_or_equal", "not_equal", "or", "and"][raw as usize]),
                _ => json!(raw),
            },
            "ability" if raw > 0 && raw < 200 => json!(format!("ability/{raw}")),
            "type" => json!(format!("type/{raw}")),
            "variable" | "with" if short >= VARIABLES => variable(short),
            _ => json!(raw),
        }
    }
}

pub fn facing(v: u16) -> Value {
    json!(["up", "down", "left", "right"].get(v as usize))
}

fn variable(v: u16) -> Value {
    json!(format!("VAR_0x{v:04X}"))
}

fn size(kind: u8) -> usize {
    match kind {
        b'b' => 1,
        b'w' => 4,
        _ => 2,
    }
}

fn id((file, i): Key) -> String {
    format!("script/{file}.{i}")
}

/// Position in the file
fn label(at: usize) -> String {
    format!("{at:04X}")
}

/// Steps in four directions, by their first number
const STEPS: [(u16, &str); 22] = [
    (0x00, "face"), (0x04, "walk_slower"), (0x08, "walk_slow"), (0x0C, "walk"), (0x10, "walk_fast"), (0x14, "walk_faster"),
    (0x18, "walk_on_spot_slower"), (0x1C, "walk_on_spot_slow"), (0x20, "walk_on_spot"), (0x24, "walk_on_spot_fast"), (0x28, "walk_on_spot_faster"),
    (0x2C, "jump_on_spot_slow"), (0x30, "jump_on_spot_fast"), (0x34, "jump_near"), (0x38, "jump_far"), (0x4C, "walk_slightly_fast"),
    (0x50, "walk_slightly_faster"), (0x54, "walk_fastest"), (0x58, "run"), (0x60, "walk_a_little_faster"), (0x75, "jump_distortion_world"),
    (0xFF, ""),
];
const SINGLE: [(u16, &str); 23] = [
    (0x3C, "wait_1"), (0x3D, "wait_2"), (0x3E, "wait_4"), (0x3F, "wait_8"), (0x40, "wait_15"), (0x41, "wait_16"), (0x42, "wait_32"),
    (0x43, "warp_out"), (0x44, "warp_in"), (0x45, "hide"), (0x46, "show"), (0x47, "lock_direction"), (0x48, "unlock_direction"),
    (0x49, "pause_animation"), (0x4A, "resume_animation"), (0x4B, "emote_exclamation_mark"), (0x5C, "jump_near_slow left"),
    (0x5D, "jump_near_slow right"), (0x5E, "jump_farther left"), (0x5F, "jump_farther right"), (0x64, "nurse_bow"), (0x65, "reveal_trainer"),
    (0x67, "emote_double_exclamation_mark"),
];

/// "walk down 3": a list of steps, each with the number of times
fn movement(d: &[u8], mut at: usize, fifth: bool) -> Value {
    let mut out = Vec::new();
    while let (Ok(step), Ok(count)) = (d.u16_at(at), d.u16_at(at + 2)) {
        at += 4;
        if step == 0xFE || out.len() > 400 {
            break;
        }
        // Later numbers mean something else in the fifth generation.
        let shared = !fifth || step < 0x64;
        let name = SINGLE.iter().find(|s| s.0 == step && shared).map(|s| s.1.to_owned()).or_else(|| {
            let (first, name) = STEPS.iter().find(|s| (s.0..s.0 + 4).contains(&step)).filter(|_| shared)?;
            Some(format!("{name} {}", ["up", "down", "left", "right"][(step - first) as usize]))
        });
        let name = name.unwrap_or_else(|| format!("movement_{step:02x}"));
        out.push(if count == 1 { name } else { format!("{name} {count}") });
    }
    out.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file with one script for each list
    fn file(scripts: &[&[u8]]) -> Vec<u8> {
        let head = 4 * scripts.len() + 2;
        let mut out = Vec::new();
        let mut at = head;
        for (i, s) in scripts.iter().enumerate() {
            out.extend(((at - 4 * i - 4) as u32).to_le_bytes());
            at += s.len();
        }
        out.extend(SCRIPT_MARK.to_le_bytes());
        scripts.iter().for_each(|s| out.extend(*s));
        out
    }

    fn scripts(d: &[u8], pair: Pair) -> Scripts<'_> {
        Scripts {
            pair, files: vec![d], commands: commands(pair), areas: area_commands(pair), area_of: HashMap::new(), packages: HashMap::new(), ranges: Vec::new(), texts: HashMap::new(), menus: None, users: BTreeMap::new(),
            trainers: vec![None, Some("trainer/62/1".into())], maps: 5,
        }
    }

    #[test]
    fn commands_have_names_for_all_arguments() {
        for pair in [Pair::DiamondPearl, Pair::Platinum, Pair::HeartGoldSoulSilver, Pair::BlackWhite, Pair::Black2White2] {
            let list = commands(pair);
            assert!(list.len() > 600);
            for c in list.iter().flatten() {
                assert_eq!((c.kinds.len(), c.kinds.trim_matches(|k| "bhwvr".contains(k))), (c.names.len(), ""), "{}", c.name);
            }
        }
        let named = |pair, n: usize| commands(pair)[n].as_ref().map(|c| c.name);
        assert_eq!([named(Pair::Platinum, 0xE5), named(Pair::HeartGoldSoulSilver, 125)], [Some("start_trainer_battle"), Some("add_item")]);
        assert_eq!([named(Pair::BlackWhite, 0x178), named(Pair::Black2White2, 0x174)], [Some("call_wild_battle"); 2]);
    }

    #[test]
    fn jumps_and_movements_are_followed() {
        // Platinum: check_flag 5; go_to_if equal +2; end; [end]; apply_movement of the player
        let script = [&[0x20u8, 0, 5, 0, 0x1C, 0, 1, 2, 0, 0, 0, 2, 0][..], &[0x5E, 0, 0xFF, 0, 2, 0, 0, 0, 2, 0], &[0x0D, 0, 3, 0, 0xFE, 0, 0, 0]].concat();
        let d = file(&[&script]);
        let mut s = scripts(&d, Pair::Platinum);
        let mut texts = Texts::read(&Files::default(), false);
        s.used(1, 0, "map/1", "person/0");
        assert!(s.readable((0, 0), None).is_some());
        let t = s.translate((0, 0), (None, true), &mut texts);
        assert!(!t.broken && t.unknown == 0);
        assert_eq!(t.commands[0], json!({"command": "check_flag", "flag": 5}));
        assert_eq!((&t.commands[1]["condition"], &t.commands[1]["to"], &t.commands[3]["label"]), (&json!("equal"), &json!("0013"), &json!("0013")));
        assert_eq!((&t.commands[3]["person"], &t.commands[3]["movement"]), (&json!("player"), &json!(["walk down 3"])));
    }

    #[test]
    fn unknown_commands_keep_their_arguments() {
        let list = commands(Pair::Black2White2);
        let n = list.iter().position(|c| c.as_ref().is_some_and(|c| c.name == "?" && c.kinds == "rr")).unwrap() as u16;
        let missing = list.iter().position(Option::is_none).unwrap() as u16;
        let script: Vec<u8> = [n, 0x4001, 0x8002, missing].iter().flat_map(|v| v.to_le_bytes()).collect();
        let d = file(&[&script]);
        let t = scripts(&d, Pair::Black2White2).translate((0, 0), (None, true), &mut Texts::read(&Files::default(), true));
        assert_eq!(t.commands[0], json!({"command": "unknown", "number": n, "arguments": ["VAR_0x4001", "VAR_0x8002"]}));
        assert_eq!((t.broken, t.unknown, &t.commands[1]["command"]), (true, 1, &json!("undecodable")));
    }
}
