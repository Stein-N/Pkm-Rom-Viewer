//! Compiled Pawn scripts (AMX), with cells of 64 bits in Sword, Shield and both
//! Let's Go games and of 32 bits on the Nintendo 3DS. They are turned into the
//! same steps as Lua.
//!
//! The machine has two registers and a stack. Their contents are followed as
//! expressions, so that a call shows what it is given.

use crate::bytes::Bytes;
use crate::lua::chunk::Constant;
use crate::lua::flow::{Action, Expr, Step};
use anyhow::{Context, Result, bail, ensure};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

type E = Rc<Expr>;

/// Mark of a script with its cell size in bytes
const MAGIC: [(u16, i64); 2] = [(0xF1E1, 8), (0xF1E0, 4)];

#[derive(Default)]
pub struct Script {
    /// Size of a cell in bytes
    cell: i64,
    code: Vec<i64>,
    /// Lists and texts of the script, in cells
    pub data: Vec<i64>,
    /// Checksums of the functions of the program that it calls
    pub natives: Vec<u32>,
    /// Cell at which the script starts
    start: usize,
}

/// Numbers with seven bits in each byte, the highest first
fn cells(d: &[u8]) -> Vec<i64> {
    let mut out = Vec::new();
    let mut value = None::<i64>;
    for b in d {
        let part = i64::from(b & 0x7F);
        let v = match value {
            // The first bit of a number is its sign.
            None => part | if part & 0x40 != 0 { !0x7F } else { 0 },
            Some(v) => v << 7 | part,
        };
        value = Some(v).filter(|_| b & 0x80 != 0);
        if value.is_none() {
            out.push(v);
        }
    }
    out
}

pub fn read(d: &[u8]) -> Result<Script> {
    let mark = d.u16_at(4)?;
    let cell = MAGIC.iter().find(|m| m.0 == mark).context("not a script")?.1;
    let word = |at: usize| d.u32_at(at).map(|v| v as usize);
    let (code, data) = (word(12)?, word(16)?);
    ensure!(d.u16_at(8)? & 4 != 0 && code <= data, "script is not packed");
    let mut list = cells(d.get(code..).context("code")?);
    let values = list.split_off(((data - code) / cell as usize).min(list.len()));
    let size = d.u16_at(10)? as usize;
    // An address, then the checksum of the name
    ensure!(size >= cell as usize + 4, "size of an entry");
    let natives = (word(36)?..word(40)?).step_by(size).map(|p| d.u32_at(p + cell as usize)).collect::<Result<_>>()?;
    Ok(Script { cell, code: list, data: values, natives, start: word(28)? / cell as usize })
}

/// An instruction and its operands
struct Code {
    op: i64,
    given: Vec<i64>,
    /// Cells it takes
    len: usize,
}

/// Instructions without operand
fn is_alone(op: i64) -> bool {
    matches!(op, 0 | 9 | 23..=25 | 27 | 33..=37 | 42 | 43 | 46..=48 | 50 | 65..=67 | 72..=86 | 89 | 90 | 93..=104 | 107 | 108 | 111..=113 | 116 | 122 | 128 | 131 | 132 | 134 | 137)
}

impl Script {
    fn at(&self, i: usize) -> Result<Code> {
        let word = *self.code.get(i).context("end of the code")?;
        let op = word & 0xFFFF;
        // The larger ones have the operand in the same cell and mean the same as an older one.
        if op >= 162 {
            let plain = match op - 6 {
                n @ 156..=159 => n - 155,
                n @ 160..=163 => n - 155,
                164 => 10,
                n @ 165..=168 => n - 154,
                n @ 169..=172 => n - 154,
                n @ 173..=176 => n - 154,
                177 => 24,
                n @ 178..=179 => if n == 178 { 26 } else { 28 },
                n @ 180..=181 => n - 151,
                182 => 39,
                183 => 40,
                184 => 41,
                185 => 44,
                186 => 45,
                n @ 187..=190 => n - 119,
                191 => 87,
                192 => 88,
                193 => 91,
                194 => 92,
                195 => 105,
                196 => 106,
                197 => 109,
                198 => 110,
                199 => 114,
                200 => 115,
                n @ 201..=203 => n - 84,
                204 => 120,
                205 => 121,
                206 => 133,
                _ => bail!("instruction {op}"),
            };
            return Ok(Code { op: plain, given: vec![word >> (4 * self.cell)], len: 1 });
        }
        let count = match op {
            130 => 2 + 2 * usize::try_from(*self.code.get(i + 1).context("table")?).ok().filter(|n| *n < 10_000).context("table")?,
            138..=153 => 2 + (op as usize - 138) / 4,
            135 | 154..=157 | 159 => 2,
            o if is_alone(o) => 0,
            _ => 1,
        };
        let given = self.code.get(i + 1..i + 1 + count).context("operands")?.to_vec();
        Ok(Code { op, given, len: 1 + count })
    }

    /// First cell of each function and the one behind its last. The one where
    /// the script starts comes first.
    pub fn functions(&self) -> Result<Vec<(usize, usize)>> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < self.code.len() {
            let c = self.at(i)?;
            if c.op == 46 {
                out.push(i);
            }
            i += c.len;
        }
        let ends = out[1.min(out.len())..].iter().copied().chain([self.code.len()]);
        let mut out: Vec<(usize, usize)> = out.iter().copied().zip(ends).collect();
        out.sort_by_key(|f| (f.0 != self.start, f.0));
        Ok(out)
    }

    /// Code of a function without the distances to others, to compare it
    pub fn shape(&self, start: usize, end: usize) -> Vec<i64> {
        let mut out = Vec::with_capacity(end - start);
        let mut i = start;
        while i < end {
            let Ok(c) = self.at(i) else { break };
            out.push(c.op);
            match c.op {
                49 => {}
                // The number in the list of the script, which differs from file to file
                123 | 135 | 158 | 159 => {
                    out.push(usize::try_from(c.given[0]).ok().and_then(|n| self.natives.get(n)).copied().unwrap_or(0).into());
                    out.extend(c.given.iter().skip(1));
                }
                _ => out.extend(&c.given),
            }
            i += c.len;
        }
        out
    }

    /// Functions that a function calls, in the order of its code
    pub fn calls(&self, start: usize, end: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut i = start;
        while i < end {
            let Ok(c) = self.at(i) else { break };
            if c.op == 49 {
                out.extend(self.target(i, c.given[0]).ok());
            }
            i += c.len;
        }
        out
    }

    /// Number of a function by the place of a call or jump and its distance
    fn target(&self, at: usize, by: i64) -> Result<usize> {
        usize::try_from(at as i64 + by / self.cell).ok().filter(|t| *t < self.code.len()).context("jump out of the code")
    }

    /// Values of a table for a choice: value and place, the default first
    fn table(&self, at: usize) -> Result<Vec<(Option<i64>, usize)>> {
        let c = self.at(at)?;
        ensure!(c.op == 130, "no table");
        // Places are counted from the value in front of them.
        let mut out = vec![(None, self.target(at + 1, c.given[1])?)];
        for (k, pair) in c.given[2..].as_chunks::<2>().0.iter().enumerate() {
            out.push((Some(pair[0]), self.target(at + 3 + 2 * k, pair[1])?));
        }
        Ok(out)
    }

    /// Steps of a function. `name` gives words for checksums among the
    /// numbers, `native` names for functions of the program.
    pub fn steps(&self, start: usize, end: usize, name: &dyn Fn(i64) -> Option<String>, native: &dyn Fn(u32) -> String) -> Result<Vec<Step>> {
        let mut list: BTreeMap<usize, Code> = BTreeMap::new();
        let mut i = start;
        while i < end {
            let c = self.at(i)?;
            let len = c.len;
            // Tables lie between the functions and are no code.
            if c.op != 130 {
                list.insert(i, c);
            }
            i += len;
        }
        let run = Run { script: self, name, native, live: self.live(&list)?, variables: variables(&list), list: &list };
        run.run(start)
    }

    fn next(&self, at: usize, c: &Code) -> Result<Vec<usize>> {
        Ok(match c.op {
            47 | 48 | 120 => Vec::new(),
            51 => vec![self.target(at, c.given[0])?],
            53..=64 => vec![self.target(at, c.given[0])?, at + c.len],
            129 => self.table(self.target(at, c.given[0])?)?.into_iter().map(|t| t.1).collect(),
            _ => vec![at + c.len],
        })
    }

    /// Whether the two registers are read later on, for each instruction
    fn live(&self, list: &BTreeMap<usize, Code>) -> Result<HashMap<usize, [bool; 2]>> {
        let mut live: HashMap<usize, [bool; 2]> = HashMap::new();
        loop {
            let mut changed = false;
            for (at, c) in list.iter().rev() {
                let mut now = [false; 2];
                for t in self.next(*at, c)? {
                    let l = live.get(&t).copied().unwrap_or_default();
                    now = [now[0] | l[0], now[1] | l[1]];
                }
                let (reads, writes) = registers(c.op);
                for k in 0..2 {
                    now[k] = now[k] && !writes[k] || reads[k];
                }
                changed |= live.insert(*at, now) != Some(now);
            }
            if !changed {
                return Ok(live);
            }
        }
    }
}

/// Registers that an instruction reads and writes: the primary one, the other
fn registers(op: i64) -> ([bool; 2], [bool; 2]) {
    const P: [bool; 2] = [true, false];
    const A: [bool; 2] = [false, true];
    const B: [bool; 2] = [true, true];
    const N: [bool; 2] = [false, false];
    match op {
        1 | 3 | 5 | 7 | 11 | 13 | 49 | 123 | 135 | 158 | 159 => (N, P),
        2 | 4 | 6 | 8 | 12 | 14 => (N, A),
        9 | 10 | 27 | 28 | 29 | 68 | 70 | 84..=88 | 93 | 105 | 107 | 112 | 122 => (P, P),
        15 | 17 | 19 | 21 | 36 | 32 => (P, N),
        16 | 18 | 20 | 22 | 37 | 30 => (A, N),
        23 | 24 | 53 | 54 | 129 => (if op < 25 { B } else { P }, N),
        55..=64 | 121 => (if op == 121 { P } else { B }, N),
        25 | 26 | 65..=67 | 72 | 75 | 78..=83 | 95..=104 | 118 => (B, P),
        73 | 74 | 76 | 77 => (B, B),
        31 | 42 | 89 => (N, P),
        43 | 90 => (N, A),
        33 | 106 => (A, P),
        34 => (P, A),
        35 => (B, B),
        69 | 71 | 94 | 108 | 113 => (A, A),
        111 | 116 => (P, N),
        117 => (B, N),
        119 => (B, N),
        131 | 132 => (if op == 131 { P } else { A }, if op == 131 { P } else { A }),
        // The value of the function
        47 | 48 => (P, N),
        120 => (N, N),
        _ => (N, N),
    }
}

/// Places in the frame that an instruction uses
fn places(c: &Code) -> &[i64] {
    match c.op {
        3 | 4 | 7 | 8 | 13 | 14 | 17 | 18 | 21 | 22 | 41 | 92 | 110 | 115 | 133 | 155 => &c.given,
        157 => &c.given[..1],
        138..=153 if (c.op - 138) % 4 >= 2 => &c.given,
        _ => &[],
    }
}

/// Places in the frame that are used as variables and not only as arguments
fn variables(list: &BTreeMap<usize, Code>) -> BTreeSet<i64> {
    list.values().flat_map(|c| places(c).iter().copied().filter(|p| *p < 0)).collect()
}

/// A cell of the stack
#[derive(Clone)]
struct Slot {
    /// How it is shown: a variable, or its value if it is only handed on
    shown: E,
    value: E,
    /// The step that gave the variable its value, until something else uses it
    made: Option<usize>,
}

#[derive(Clone)]
struct State {
    primary: E,
    other: E,
    /// Cells below the frame, from its start on
    stack: Vec<Slot>,
}

/// A step that turned out to be of no use
const GONE: usize = usize::MAX;

struct Run<'a> {
    script: &'a Script,
    name: &'a dyn Fn(i64) -> Option<String>,
    native: &'a dyn Fn(u32) -> String,
    live: HashMap<usize, [bool; 2]>,
    variables: BTreeSet<i64>,
    list: &'a BTreeMap<usize, Code>,
}

fn word(s: impl Into<String>) -> E {
    Rc::new(Expr::Name(s.into()))
}

fn local(place: i64, cell: i64) -> String {
    // Three cells lie between the frame and what the function is given.
    if place >= 3 * cell { format!("a{}", place / cell - 2) } else { format!("v{}", -place / cell) }
}

/// Signs from SHL, ADD and EQ on
fn sign(op: i64) -> Option<&'static str> {
    Some(match op {
        65 => "<<",
        66 | 67 => ">>",
        72 | 75 => "*",
        73 | 74 | 76 | 77 => "/",
        78 => "+",
        79 | 80 => "-",
        81 => "&",
        82 => "|",
        83 => "~",
        95 | 55 => "==",
        96 | 56 => "~=",
        97 | 101 | 57 | 61 => "<",
        98 | 102 | 58 | 62 => "<=",
        99 | 103 | 59 | 63 => ">",
        100 | 104 | 60 | 64 => ">=",
        _ => return None,
    })
}

impl Run<'_> {
    fn number(&self, n: i64) -> E {
        // Small numbers are what they are, checksums use all bits.
        let known = Some(n).filter(|n| n.unsigned_abs() > u64::from(u32::MAX)).and_then(self.name);
        Rc::new(Expr::Constant(known.map_or(Constant::Int(n), |w| Constant::Text(w.into()))))
    }

    fn run(&self, start: usize) -> Result<Vec<Step>> {
        let mut targets = BTreeSet::new();
        for (at, c) in self.list {
            for t in self.script.next(*at, c)? {
                if t != at + c.len || c.op == 129 {
                    targets.insert(t);
                }
            }
        }
        let first = State { primary: self.number(0), other: self.number(0), stack: Vec::new() };
        let mut known: HashMap<usize, State> = HashMap::from([(start, first)]);
        let mut out: Vec<Step> = Vec::new();
        let mut state: Option<State> = None;
        let mut before = start;
        for (&at, c) in self.list {
            let previous = std::mem::replace(&mut before, at);
            if targets.contains(&at) {
                // Both ways into this place have left the registers in variables. Those
                // who jump here have done so already and must not do it again.
                if let Some(s) = &mut state {
                    self.settle(previous, at, s, &mut out);
                    known.entry(at).or_insert_with(|| s.clone());
                }
                state = known.get(&at).cloned().map(|mut s| {
                    let live = self.live.get(&at).copied().unwrap_or_default();
                    if live[0] {
                        s.primary = word("pri");
                    }
                    if live[1] {
                        s.other = word("alt");
                    }
                    s
                });
            } else if state.is_none() {
                state = known.remove(&at);
            }
            // Nothing leads here.
            let Some(mut s) = state.take() else { continue };
            let goes_on = self.step(at, c, &mut s, &mut out, &mut known)?;
            state = goes_on.then_some(s);
        }
        out.retain(|s| s.action != Action::Goto(GONE));
        // Labels are the places that steps jump to.
        let mut wanted: BTreeSet<usize> = out.iter().filter_map(|s| match s.action {
            Action::If { to, .. } | Action::Goto(to) => Some(to),
            _ => None,
        }).collect();
        // A place without a step of its own is the one of the next step.
        let places: BTreeSet<usize> = out.iter().map(|s| s.at).collect();
        let last = self.list.keys().last().copied().unwrap_or(0);
        let moved = |t: usize| places.range(t..).next().copied().unwrap_or(last + 1);
        for s in &mut out {
            if let Action::If { to, .. } | Action::Goto(to) = &mut s.action {
                *to = moved(*to);
            }
        }
        wanted = wanted.into_iter().map(moved).collect();
        let mut seen = BTreeSet::new();
        for s in &mut out {
            s.target = wanted.contains(&s.at) && seen.insert(s.at);
        }
        if wanted.contains(&(last + 1)) {
            out.push(Step { at: last + 1, target: true, action: Action::Return(Vec::new()) });
        }
        Ok(out)
    }

    /// Puts registers that are read at a place into variables.
    fn settle(&self, at: usize, to: usize, s: &mut State, out: &mut Vec<Step>) {
        let live = self.live.get(&to).copied().unwrap_or_default();
        for (is, name, value) in [(live[0], "pri", &mut s.primary), (live[1], "alt", &mut s.other)] {
            if is && **value != Expr::Name(name.into()) {
                out.push(Step { at, target: false, action: Action::Set { target: word(name), value: value.clone() } });
                *value = word(name);
            }
        }
    }

    fn step(&self, at: usize, c: &Code, s: &mut State, out: &mut Vec<Step>, known: &mut HashMap<usize, State>) -> Result<bool> {
        let g = |i: usize| c.given.get(i).copied().unwrap_or(0);
        let cell = self.script.cell;
        let local = |place: i64| local(place, cell);
        let global = |a: i64| word(format!("g{}", a / cell));
        let unary = |sign, e: &E| Rc::new(Expr::Unary(sign, e.clone()));
        let binary = |sign, a: &E, b: &E| Rc::new(Expr::Binary(sign, a.clone(), b.clone()));
        let emit = |out: &mut Vec<Step>, action| out.push(Step { at, target: false, action });
        // Values that were read before a variable changes keep the old one.
        let set = |s: &mut State, out: &mut Vec<Step>, target: E, value: E| {
            let uses = |e: &E| e.any(&mut |p| *p == *target);
            for (name, e) in [("old1", &mut s.primary), ("old2", &mut s.other)] {
                if uses(e) && *e != value && self.live.get(&(at + c.len)).is_some_and(|l| l[usize::from(name == "old2")]) {
                    out.push(Step { at, target: false, action: Action::Set { target: word(name), value: e.clone() } });
                    *e = word(name);
                }
            }
            out.push(Step { at, target: false, action: Action::Set { target, value } });
        };
        let push = |s: &mut State, out: &mut Vec<Step>, e: E| {
            let place = -(s.stack.len() as i64 + 1) * cell;
            if self.variables.contains(&place) {
                out.push(Step { at, target: false, action: Action::Set { target: word(local(place)), value: e.clone() } });
                s.stack.push(Slot { shown: word(local(place)), value: e, made: Some(out.len() - 1) });
            } else {
                s.stack.push(Slot { shown: e.clone(), value: e, made: None });
            }
        };
        // Whatever is used by its place is a variable for good.
        for p in places(c).iter().filter(|p| **p < 0) {
            if let Some(slot) = usize::try_from(-p / cell - 1).ok().and_then(|i| s.stack.get_mut(i)) {
                slot.made = None;
            }
        }
        let field = |s: &State, size: &E| Rc::new(Expr::Field(size.clone(), s.primary.clone()));
        match c.op {
            0 | 46 | 134 | 136 | 137 | 121 | 124..=127 | 29..=31 | 45 => {}
            1 => s.primary = global(g(0)),
            2 => s.other = global(g(0)),
            3 => s.primary = word(local(g(0))),
            4 => s.other = word(local(g(0))),
            5 => s.primary = unary("*", &global(g(0))),
            6 => s.other = unary("*", &global(g(0))),
            7 => s.primary = unary("*", &word(local(g(0)))),
            8 => s.other = unary("*", &word(local(g(0)))),
            9 | 10 => s.primary = unary("*", &s.primary),
            11 => s.primary = self.number(g(0)),
            12 => s.other = self.number(g(0)),
            13 => s.primary = unary("&", &word(local(g(0)))),
            14 => s.other = unary("&", &word(local(g(0)))),
            15 => set(s, out, global(g(0)), s.primary.clone()),
            16 => set(s, out, global(g(0)), s.other.clone()),
            17 => set(s, out, word(local(g(0))), s.primary.clone()),
            18 => set(s, out, word(local(g(0))), s.other.clone()),
            19 | 20 => set(s, out, unary("*", &global(g(0))), if c.op == 19 { s.primary.clone() } else { s.other.clone() }),
            21 | 22 => set(s, out, unary("*", &word(local(g(0)))), if c.op == 21 { s.primary.clone() } else { s.other.clone() }),
            23 | 24 => set(s, out, unary("*", &s.other), s.primary.clone()),
            // The other register is a list, the primary one a place in it.
            25 | 26 => s.primary = field(s, &s.other),
            27 | 28 => s.primary = unary("&", &field(s, &s.other)),
            32 => {}
            33 => s.primary = s.other.clone(),
            34 => s.other = s.primary.clone(),
            35 => std::mem::swap(&mut s.primary, &mut s.other),
            36 => push(s, out, s.primary.clone()),
            37 => push(s, out, s.other.clone()),
            38 => (0..g(0).clamp(0, 64)).for_each(|_| push(s, out, s.primary.clone())),
            39 => push(s, out, self.number(g(0))),
            40 => push(s, out, global(g(0))),
            41 => push(s, out, word(local(g(0)))),
            133 => push(s, out, unary("&", &word(local(g(0))))),
            138..=153 => {
                for v in &c.given {
                    let e = match (c.op - 138) % 4 {
                        0 => self.number(*v),
                        1 => global(*v),
                        2 => word(local(*v)),
                        _ => unary("&", &word(local(*v))),
                    };
                    push(s, out, e);
                }
            }
            42 => s.primary = self.take(s, 1, out)?.remove(0),
            43 => s.other = self.take(s, 1, out)?.remove(0),
            44 => {
                let n = g(0) / cell;
                if n < 0 {
                    for _ in 0..(-n).min(100_000) {
                        let v = word(local(-(s.stack.len() as i64 + 1) * cell));
                        s.stack.push(Slot { shown: v.clone(), value: v, made: None });
                    }
                } else {
                    s.stack.truncate(s.stack.len().saturating_sub(n as usize));
                }
            }
            47 | 48 => {
                emit(out, Action::Return(vec![s.primary.clone()]));
                return Ok(false);
            }
            120 => {
                emit(out, Action::Return(Vec::new()));
                return Ok(false);
            }
            49 => {
                let to = self.script.target(at, g(0))?;
                // The amount of bytes it is given lies on top.
                let count = s.stack.last().and_then(|n| n.value.whole()).context("call without a number")?;
                self.take(s, 1, out)?;
                let arguments = self.take(s, usize::try_from(count / cell).unwrap_or(0), out)?;
                emit(out, Action::Call { function: word(format!("function_{to}")), arguments, position: at });
                s.primary = Rc::new(Expr::Returned(at, 0));
            }
            123 | 135 | 158 | 159 => {
                let id = *self.script.natives.get(usize::try_from(g(0)).unwrap_or(usize::MAX)).context("function of the program")?;
                let arguments = if c.op == 135 || c.op == 159 { self.take(s, usize::try_from(g(1) / cell).unwrap_or(0), out)? } else {
                    // The caller cleans up the stack itself.
                    let count = s.stack.last().and_then(|n| n.value.whole()).context("call without a number")?;
                    s.stack.iter().rev().skip(1).take(usize::try_from(count / cell).unwrap_or(0)).map(|l| l.shown.clone()).collect()
                };
                emit(out, Action::Call { function: word((self.native)(id)), arguments, position: at });
                s.primary = Rc::new(Expr::Returned(at, 0));
            }
            51 => {
                let to = self.script.target(at, g(0))?;
                self.settle(at, to, s, out);
                known.entry(to).or_insert_with(|| s.clone());
                emit(out, Action::Goto(to));
                return Ok(false);
            }
            53..=64 => {
                let to = self.script.target(at, g(0))?;
                let condition = match c.op {
                    53 => binary("==", &s.primary, &self.number(0)),
                    54 => binary("~=", &s.primary, &self.number(0)),
                    o => binary(sign(o).context("sign")?, &s.primary, &s.other),
                };
                self.settle(at, to, s, out);
                known.entry(to).or_insert_with(|| s.clone());
                emit(out, Action::If { condition, to });
            }
            129 => {
                let table = self.script.table(self.script.target(at, g(0))?)?;
                let default = table[0].1;
                for (value, to) in table[1..].iter() {
                    known.entry(*to).or_insert_with(|| s.clone());
                    emit(out, Action::If { condition: binary("==", &s.primary, &self.number(value.unwrap_or(0))), to: *to });
                }
                known.entry(default).or_insert_with(|| s.clone());
                emit(out, Action::Goto(default));
                return Ok(false);
            }
            68..=71 => {
                let e = binary(if c.op < 70 { "<<" } else { ">>" }, if c.op % 2 == 0 { &s.primary } else { &s.other }, &self.number(g(0)));
                if c.op % 2 == 0 { s.primary = e } else { s.other = e }
            }
            // The remainder goes to the other register.
            73 | 76 => (s.primary, s.other) = (binary("/", &s.primary, &s.other), binary("%", &s.primary, &s.other)),
            74 | 77 => (s.primary, s.other) = (binary("/", &s.other, &s.primary), binary("%", &s.other, &s.primary)),
            67 | 65 | 66 | 72 | 75 | 78 | 79 | 81..=83 | 95..=104 => s.primary = binary(sign(c.op).context("sign")?, &s.primary, &s.other),
            80 => s.primary = binary("-", &s.other, &s.primary),
            84 => s.primary = unary("not ", &s.primary),
            85 => s.primary = unary("-", &s.primary),
            86 => s.primary = unary("~", &s.primary),
            87 => s.primary = binary("+", &s.primary, &self.number(g(0))),
            88 => s.primary = binary("*", &s.primary, &self.number(g(0))),
            89 => s.primary = self.number(0),
            90 => s.other = self.number(0),
            91 => set(s, out, global(g(0)), self.number(0)),
            92 => set(s, out, word(local(g(0))), self.number(0)),
            93 | 94 | 131 | 132 => {
                if c.op >= 131 {
                    let top = s.stack.last_mut().context("stack")?;
                    std::mem::swap(&mut top.shown, if c.op == 131 { &mut s.primary } else { &mut s.other });
                }
            }
            105 => s.primary = binary("==", &s.primary, &self.number(g(0))),
            106 => s.primary = binary("==", &s.other, &self.number(g(0))),
            107 | 112 => s.primary = binary(if c.op == 107 { "+" } else { "-" }, &s.primary, &self.number(1)),
            108 | 113 => s.other = binary(if c.op == 108 { "+" } else { "-" }, &s.other, &self.number(1)),
            109 | 110 | 114 | 115 => {
                let v = if c.op == 109 || c.op == 114 { global(g(0)) } else { word(local(g(0))) };
                let value = binary(if c.op < 111 { "+" } else { "-" }, &v, &self.number(1));
                set(s, out, v, value);
            }
            111 | 116 => {
                let v = unary("*", &s.primary);
                let value = binary(if c.op == 111 { "+" } else { "-" }, &v, &self.number(1));
                set(s, out, v, value);
            }
            117..=119 => {
                let (name, arguments) = match c.op {
                    117 => ("copy", vec![s.other.clone(), s.primary.clone(), self.number(g(0))]),
                    118 => ("compare", vec![s.other.clone(), s.primary.clone(), self.number(g(0))]),
                    _ => ("fill", vec![s.other.clone(), s.primary.clone(), self.number(g(0))]),
                };
                emit(out, Action::Call { function: word(name), arguments, position: at });
                if c.op == 118 {
                    s.primary = Rc::new(Expr::Returned(at, 0));
                }
            }
            154 => (s.primary, s.other) = (global(g(0)), global(g(1))),
            155 => (s.primary, s.other) = (word(local(g(0))), word(local(g(1)))),
            156 => set(s, out, global(g(0)), self.number(g(1))),
            157 => set(s, out, word(local(g(0))), self.number(g(1))),
            o => bail!("instruction {o}"),
        }
        Ok(true)
    }

    /// Takes what a function is given off the stack. The first argument lies on top. A script
    /// of Ultra Sun and Ultra Moon gives less than it says. What is not there is a "?".
    fn take(&self, s: &mut State, n: usize, out: &mut [Step]) -> Result<Vec<E>> {
        ensure!(n < 100, "too many values");
        let mut one = |l: Slot| match l.made {
            // It was no variable after all.
            Some(i) => {
                out[i].action = Action::Goto(GONE);
                l.value
            }
            None => l.shown,
        };
        let l = s.stack.split_off(s.stack.len().saturating_sub(n));
        Ok(l.into_iter().rev().map(&mut one).chain(std::iter::repeat_with(|| word("?"))).take(n).collect())
    }
}

impl Expr {
    fn whole(&self) -> Option<i64> {
        if let Expr::Constant(Constant::Int(n)) = self { Some(*n) } else { None }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn packed(n: i64) -> Vec<u8> {
        let mut out = vec![(n & 0x7F) as u8];
        let mut n = n >> 7;
        while !(n == 0 && out[0] & 0x40 == 0 || n == -1 && out[0] & 0x40 != 0) {
            out.insert(0, (n & 0x7F) as u8 | 0x80);
            n >>= 7;
        }
        out
    }

    pub fn file(code: &[i64], natives: &[u32]) -> Vec<u8> {
        let head = 60 + 12 * natives.len();
        let mut d = vec![0; 60];
        d[4..6].copy_from_slice(&MAGIC[0].0.to_le_bytes());
        (d[8], d[10]) = (4, 12);
        for (at, v) in [(12, head), (16, head + 8 * code.len()), (20, head + 8 * code.len()), (28, 8), (36, 60), (40, head)] {
            d[at..at + 4].copy_from_slice(&(v as u32).to_le_bytes());
        }
        natives.iter().for_each(|n| d.extend([&[0; 8][..], &n.to_le_bytes()].concat()));
        code.iter().for_each(|c| d.extend(packed(*c)));
        d
    }

    #[test]
    fn numbers_have_seven_bits_in_a_byte() {
        let all = [0, 1, -1, 63, 64, -64, -65, 0x18_0000_00BE, i64::MIN, i64::MAX];
        assert_eq!(cells(&all.iter().flat_map(|n| packed(*n)).collect::<Vec<_>>()), all);
    }

    #[test]
    fn a_choice_of_two_values_keeps_the_one_it_took() {
        let code = [
            120 + 90, 46,
            // The first argument decides whether the register is 1 or 0,
            3, 24, 53, 6 * 8, 11, 1, 51, 3 * 8, 89,
            // and that whether the other function is called.
            53, 6 * 8, 39, 0, 49, 4 * 8,
            89, 48,
            46, 89, 48,
        ];
        let s = read(&file(&code, &[])).unwrap();
        let steps = s.steps(1, 19, &|_| None, &|_| String::new()).unwrap();
        let shown: Vec<(usize, bool, String)> = steps.iter().map(|s| (s.at, s.target, match &s.action {
            Action::Set { value, .. } => format!("set {}", value.show(&|n| n.to_owned(), &HashMap::new())),
            Action::If { to, .. } => format!("if {to}"),
            Action::Goto(to) => format!("goto {to}"),
            _ => String::new(),
        })).collect();
        let at = |n: usize| (shown[n].0, shown[n].1, shown[n].2.as_str());
        assert_eq!([at(0), at(1), at(2), at(3), at(4)], [(4, false, "if 10"), (8, false, "set 1"), (8, false, "goto 11"), (10, true, "set 0"), (11, true, "if 18")]);
    }

    #[test]
    fn a_value_that_a_call_lacks_is_unknown() {
        // native(7, ?), then the function goes on.
        let s = read(&file(&[46, 39, 7, 135, 0, 16, 89, 48], &[0xABCD])).unwrap();
        let steps = s.steps(0, 8, &|_| None, &|_| "native".into()).unwrap();
        let Action::Call { arguments, .. } = &steps[0].action else { panic!() };
        assert_eq!((arguments.len(), arguments[1].as_ref(), steps.len()), (2, &Expr::Name("?".into()), 2));
    }

    #[test]
    fn calls_and_choices_are_translated() {
        let big = 0x1234_5678_9ABC_DEF0;
        let code = [
            120 + 90, // end of the script
            46,
            // native(checksum, 7), called with the first argument on top
            39, 7, 39, big, 135, 0, 16,
            // if the result is not 0, call the other function
            53, 6 * 8, 39, 0, 49, 4 * 8,
            89, 48,
            46, 89, 48,
        ];
        let d = file(&code, &[0xABCD]);
        let s = read(&d).unwrap();
        assert_eq!(s.functions().unwrap(), [(1, 17), (17, 20)]);
        let name = |n: i64| (n == big).then(|| "door".to_owned());
        let steps = s.steps(1, 17, &name, &|h| format!("native_{h:x}")).unwrap();
        let shown: Vec<String> = steps.iter().map(|s| match &s.action {
            Action::Call { function, arguments, .. } => format!("{}({})", function.show(&|n| n.to_owned(), &HashMap::new()), arguments.len()),
            Action::If { to, .. } => format!("if {to}"),
            Action::Return(l) => format!("return {}", l.len()),
            _ => "other".into(),
        }).collect();
        assert_eq!(shown, ["native_abcd(2)", "if 16", "function_17(0)", "return 1"]);
        assert!(matches!(&steps[0].action, Action::Call { arguments, .. } if arguments[0].as_text().is_some_and(|t| &**t == "door")));
        assert!(steps[3].target);
        // Damaged files give an error and nothing worse.
        for i in 0..d.len() {
            let mut broken = d.clone();
            broken[i] ^= 0xFF;
            if let Ok(s) = read(&broken) {
                s.functions().into_iter().flatten().for_each(|f| _ = s.steps(f.0, f.1, &|_| None, &|_| String::new()));
            }
            _ = read(&d[..i]);
        }
    }
}
