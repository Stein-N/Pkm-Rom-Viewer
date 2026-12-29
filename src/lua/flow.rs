//! Turns the code of a compiled function into steps one can read: calls,
//! assignments, conditional jumps and returns.
//!
//! The values of the registers are followed as expressions from block to
//! block. Where paths with different values meet, the register becomes a
//! variable `v<number>` that is assigned before the paths meet.

use super::chunk::{Constant, Function};
use anyhow::{Result, bail};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

type E = Rc<Expr>;

#[derive(Debug, PartialEq)]
pub enum Expr {
    Constant(Constant),
    /// Parameter, variable or something the function takes from around it
    Name(String),
    /// What the call at this position returned, and which of the values
    Returned(usize, u8),
    /// All remaining arguments of the function
    Rest,
    Field(E, E),
    Unary(&'static str, E),
    Binary(&'static str, E, E),
    /// Several texts put together
    Joined(Vec<E>),
    /// Position of its creation and the entries: key, value
    Table(usize, Vec<(Option<E>, E)>),
    /// Function by its place in this one
    Closure(usize),
}

#[derive(Debug, PartialEq)]
pub enum Action {
    Call { function: E, arguments: Vec<E>, position: usize },
    Set { target: E, value: E },
    /// Goes on somewhere else if the condition is met
    If { condition: E, to: usize },
    Goto(usize),
    Return(Vec<E>),
    /// Counts from a value to another one and goes to `end` after the last.
    For { variable: E, from: E, to: E, step: E, end: usize },
    /// Calls the function for the next values and goes to `end` if there are none.
    Each { variables: Vec<E>, function: E, arguments: Vec<E>, end: usize },
}

#[derive(Debug)]
pub struct Step {
    /// Position in the code
    pub at: usize,
    /// Whether another step jumps here
    pub target: bool,
    pub action: Action,
}

/// Larger expressions get a variable of their own.
const LARGE: usize = 60;

impl Expr {
    pub fn text(s: &str) -> E {
        Rc::new(Expr::Constant(Constant::Text(s.into())))
    }

    fn int(n: i64) -> E {
        Rc::new(Expr::Constant(Constant::Int(n)))
    }

    fn name(s: impl Into<String>) -> E {
        Rc::new(Expr::Name(s.into()))
    }

    pub fn as_text(&self) -> Option<&Arc<str>> {
        match self {
            Expr::Constant(Constant::Text(s)) => Some(s),
            _ => None,
        }
    }

    /// Whether `f` holds for one of the parts, in their order
    fn any_part(&self, f: &mut impl FnMut(&E) -> bool) -> bool {
        match self {
            Expr::Field(a, b) | Expr::Binary(_, a, b) => f(a) || f(b),
            Expr::Unary(_, a) => f(a),
            Expr::Joined(l) => l.iter().any(f),
            Expr::Table(_, l) => l.iter().any(|(k, v)| k.iter().any(&mut *f) || f(v)),
            _ => false,
        }
    }

    pub fn any(&self, f: &mut impl FnMut(&Expr) -> bool) -> bool {
        f(self) || self.any_part(&mut |p| p.any(f))
    }

    /// Amount of its parts, as far as `limit`
    fn size(&self, limit: usize) -> usize {
        let mut n = 1;
        self.any_part(&mut |p| {
            if n < limit {
                n += p.size(limit - n);
            }
            n >= limit
        });
        n
    }

    /// Text like in a script. `names` shows what a name of the file stands for.
    pub fn show(&self, names: &dyn Fn(&str) -> String, results: &HashMap<usize, usize>) -> String {
        let show = |e: &E| e.show(names, results);
        // Operations inside of others get brackets.
        let inner = |e: &E| if matches!(**e, Expr::Binary(..) | Expr::Joined(_)) { format!("({})", show(e)) } else { show(e) };
        match self {
            Expr::Constant(Constant::Nil) => "nil".into(),
            Expr::Constant(Constant::Bool(b)) => b.to_string(),
            Expr::Constant(Constant::Int(n)) => n.to_string(),
            Expr::Constant(Constant::Real(n)) => n.to_string(),
            Expr::Constant(Constant::Text(s)) => format!("{s:?}"),
            Expr::Name(n) => names(n),
            Expr::Returned(at, n) => {
                let call = results.get(at).copied().unwrap_or(0);
                if *n == 0 { format!("r{call}") } else { format!("r{call}_{}", n + 1) }
            }
            Expr::Rest => "...".into(),
            Expr::Field(a, k) => match k.as_text() {
                Some(k) if !k.is_empty() && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') => format!("{}.{}", inner(a), names(k)),
                _ => format!("{}[{}]", inner(a), show(k)),
            },
            Expr::Unary(op, a) => format!("{op}{}", inner(a)),
            Expr::Binary(op, a, b) => format!("{} {op} {}", inner(a), inner(b)),
            Expr::Joined(l) => l.iter().map(inner).collect::<Vec<_>>().join(" .. "),
            Expr::Table(_, l) => {
                let entry = |(k, v): &(Option<E>, E)| match k {
                    Some(k) => match k.as_text() {
                        Some(k) => format!("{}: {}", names(k), show(v)),
                        None => format!("[{}]: {}", show(k), show(v)),
                    },
                    None => show(v),
                };
                format!("{{{}}}", l.iter().map(entry).collect::<Vec<_>>().join(", "))
            }
            Expr::Closure(i) => format!("function {i}"),
        }
    }
}

/// Fields of an instruction
#[derive(Clone, Copy)]
struct Code(u32);

impl Code {
    fn op(self) -> u32 {
        self.0 & 0x7F
    }
    fn a(self) -> usize {
        (self.0 >> 7 & 0xFF) as usize
    }
    fn k(self) -> bool {
        self.0 >> 15 & 1 != 0
    }
    fn b(self) -> usize {
        (self.0 >> 16 & 0xFF) as usize
    }
    fn c(self) -> usize {
        (self.0 >> 24) as usize
    }
    fn bx(self) -> usize {
        (self.0 >> 15) as usize
    }
    fn sbx(self) -> i64 {
        self.bx() as i64 - 0xFFFF
    }
    fn ax(self) -> usize {
        (self.0 >> 7) as usize
    }
    fn sj(self) -> i64 {
        self.ax() as i64 - 0xFF_FFFF
    }
    /// Small whole numbers in place of a register
    fn sb(self) -> i64 {
        self.b() as i64 - 127
    }
    fn sc(self) -> i64 {
        self.c() as i64 - 127
    }
}

/// Instructions of Lua 5.4 by their numbers
#[allow(dead_code)]
pub(super) mod op {
    pub const MOVE: u32 = 0;
    pub const LOADI: u32 = 1;
    pub const LOADF: u32 = 2;
    pub const LOADK: u32 = 3;
    pub const LOADKX: u32 = 4;
    pub const LOADFALSE: u32 = 5;
    pub const LFALSESKIP: u32 = 6;
    pub const LOADTRUE: u32 = 7;
    pub const LOADNIL: u32 = 8;
    pub const GETUPVAL: u32 = 9;
    pub const SETUPVAL: u32 = 10;
    pub const GETTABUP: u32 = 11;
    pub const GETTABLE: u32 = 12;
    pub const GETI: u32 = 13;
    pub const GETFIELD: u32 = 14;
    pub const SETTABUP: u32 = 15;
    pub const SETTABLE: u32 = 16;
    pub const SETI: u32 = 17;
    pub const SETFIELD: u32 = 18;
    pub const NEWTABLE: u32 = 19;
    pub const SELF: u32 = 20;
    pub const ADDI: u32 = 21;
    pub const ADDK: u32 = 22;
    pub const BXORK: u32 = 31;
    pub const SHRI: u32 = 32;
    pub const SHLI: u32 = 33;
    pub const ADD: u32 = 34;
    pub const SHR: u32 = 45;
    pub const MMBIN: u32 = 46;
    pub const MMBINK: u32 = 48;
    pub const UNM: u32 = 49;
    pub const LEN: u32 = 52;
    pub const CONCAT: u32 = 53;
    pub const CLOSE: u32 = 54;
    pub const TBC: u32 = 55;
    pub const JMP: u32 = 56;
    pub const EQ: u32 = 57;
    pub const LT: u32 = 58;
    pub const LE: u32 = 59;
    pub const EQK: u32 = 60;
    pub const EQI: u32 = 61;
    pub const LTI: u32 = 62;
    pub const LEI: u32 = 63;
    pub const GTI: u32 = 64;
    pub const GEI: u32 = 65;
    pub const TEST: u32 = 66;
    pub const TESTSET: u32 = 67;
    pub const CALL: u32 = 68;
    pub const TAILCALL: u32 = 69;
    pub const RETURN: u32 = 70;
    pub const RETURN0: u32 = 71;
    pub const RETURN1: u32 = 72;
    pub const FORLOOP: u32 = 73;
    pub const FORPREP: u32 = 74;
    pub const TFORPREP: u32 = 75;
    pub const TFORCALL: u32 = 76;
    pub const TFORLOOP: u32 = 77;
    pub const SETLIST: u32 = 78;
    pub const CLOSURE: u32 = 79;
    pub const VARARG: u32 = 80;
    pub const VARARGPREP: u32 = 81;
    pub const EXTRAARG: u32 = 82;
}

/// Signs from ADDK, ADD and UNM on, in the order of the instructions
const MATH: [&str; 12] = ["+", "-", "*", "%", "^", "/", "//", "&", "|", "~", "<<", ">>"];
const SINGLE: [&str; 4] = ["-", "~", "not ", "#"];

/// Registers that are read later on
#[derive(Clone, Copy, Default, PartialEq)]
struct Live([u64; 4]);

impl Live {
    fn set(&mut self, r: usize) {
        self.0[r >> 6 & 3] |= 1 << (r & 63);
    }
    fn clear(&mut self, r: usize) {
        self.0[r >> 6 & 3] &= !(1 << (r & 63));
    }
    fn has(&self, r: usize) -> bool {
        self.0[r >> 6 & 3] >> (r & 63) & 1 != 0
    }
    fn join(&mut self, o: &Live) {
        self.0.iter_mut().zip(o.0).for_each(|(a, b)| *a |= b);
    }
}

#[derive(Clone)]
struct State {
    registers: Vec<Option<E>>,
    /// First register behind a list of unknown length
    top: usize,
}

struct Flow<'a> {
    f: &'a Function,
    outer: &'a [String],
    /// First instructions of the blocks
    starts: BTreeSet<usize>,
    /// Registers read from each position on
    live: Vec<Live>,
}

/// The steps of a function. `outer` are the names of what it takes from around
/// it, `own` the name of its first parameter if it belongs to an object.
pub fn steps(f: &Function, outer: &[String], own: bool) -> Result<Vec<Step>> {
    let n = f.code.len();
    let mut starts = BTreeSet::from([0]);
    for at in 0..n {
        for t in next(f, at)?.iter().filter(|t| **t != at + 1) {
            starts.insert(*t);
            starts.insert(at + 1);
        }
    }
    starts.retain(|s| *s < n);
    let mut flow = Flow { f, outer, starts, live: Vec::new() };
    flow.live = flow.liveness()?;
    let mut registers: Vec<Option<E>> = vec![None; 256];
    for (i, r) in registers.iter_mut().enumerate().take(f.params as usize) {
        *r = Some(Expr::name(match i {
            0 if own => "self".to_owned(),
            i => format!("a{}", if own { i } else { i + 1 }),
        }));
    }
    let entries = flow.entries(State { registers, top: 0 })?;
    let mut out = Vec::new();
    for (&start, state) in &entries {
        let mut run = Run { flow: &flow, state: state.clone(), out: Some(&mut out), entries: &entries };
        run.block(start)?;
    }
    let targets: HashSet<usize> = out.iter().filter_map(|s| match &s.action {
        Action::If { to, .. } | Action::Goto(to) => Some(*to),
        Action::For { end, .. } | Action::Each { end, .. } => Some(*end),
        _ => None,
    }).collect();
    // Labels go to the first step that is left of a block.
    let mut open: BTreeSet<usize> = targets.iter().copied().collect();
    let mut moved = HashMap::new();
    for s in &mut out {
        let here: Vec<usize> = open.range(..=s.at).copied().collect();
        for t in here {
            open.remove(&t);
            moved.insert(t, s.at);
            s.target = true;
        }
    }
    for s in &mut out {
        match &mut s.action {
            Action::If { to, .. } | Action::Goto(to) => *to = moved.get(to).copied().unwrap_or(n),
            Action::For { end, .. } | Action::Each { end, .. } => *end = moved.get(end).copied().unwrap_or(n),
            _ => {}
        }
    }
    // Two steps of the same instruction: only the first one has the label.
    let mut seen = HashSet::new();
    out.iter_mut().for_each(|s| s.target &= seen.insert(s.at));
    if !open.is_empty() {
        out.push(Step { at: n, target: true, action: Action::Return(Vec::new()) });
    }
    Ok(out)
}

/// Where the code may go on after an instruction
fn next(f: &Function, at: usize) -> Result<Vec<usize>> {
    let c = Code(f.code[at]);
    let jump = |from: usize, by: i64| -> Result<usize> {
        match usize::try_from(from as i64 + by) {
            Ok(t) if t < f.code.len() => Ok(t),
            _ => bail!("jump out of the function"),
        }
    };
    Ok(match c.op() {
        op::JMP => vec![jump(at + 1, c.sj())?],
        op::LFALSESKIP => vec![jump(at, 2)?],
        // The jump behind a comparison belongs to it.
        op::EQ..=op::TESTSET => match f.code.get(at + 1).map(|j| Code(*j)) {
            Some(j) if j.op() == op::JMP => vec![jump(at + 2, j.sj())?, jump(at, 2)?],
            _ => bail!("comparison without a jump"),
        },
        op::RETURN..=op::RETURN1 => Vec::new(),
        op::FORPREP => vec![jump(at + 1, c.bx() as i64 + 1)?, jump(at, 1)?],
        op::FORLOOP => vec![jump(at + 1, -(c.bx() as i64))?, jump(at, 1)?],
        op::TFORPREP => vec![jump(at + 1, c.bx() as i64)?],
        op::TFORLOOP => vec![jump(at + 1, -(c.bx() as i64))?, jump(at, 1)?],
        0..=op::EXTRAARG if at + 1 < f.code.len() => vec![at + 1],
        0..=op::EXTRAARG => Vec::new(),
        _ => bail!("unknown instruction"),
    })
}

impl Flow<'_> {
    /// Registers an instruction reads and writes. Lists up to the top end with
    /// the last register, which is more than enough.
    fn uses(&self, at: usize) -> (Vec<usize>, Vec<usize>) {
        let c = Code(self.f.code[at]);
        let (a, b, cc) = (c.a(), c.b(), c.c());
        let range = |from: usize, count: usize| (from..(from + count).min(256)).collect::<Vec<_>>();
        let until = |from: usize, count: usize| if count == 0 { range(from, self.open_length(at, from)) } else { range(from, count - 1) };
        match c.op() {
            op::MOVE | op::UNM..=op::LEN => (vec![b], vec![a]),
            op::LOADI..=op::LOADTRUE | op::GETUPVAL | op::GETTABUP | op::NEWTABLE | op::CLOSURE => (vec![], vec![a]),
            op::LOADNIL => (vec![], range(a, b + 1)),
            op::SETUPVAL | op::TEST | op::EQK..=op::GEI | op::RETURN1 => (vec![a], vec![]),
            op::GETTABLE => (vec![b, cc], vec![a]),
            op::GETI | op::GETFIELD | op::ADDI..=op::SHLI => (vec![b], vec![a]),
            op::SETTABUP => (if c.k() { vec![] } else { vec![cc] }, vec![]),
            op::SETTABLE => (if c.k() { vec![a, b] } else { vec![a, b, cc] }, vec![]),
            op::SETI | op::SETFIELD => (if c.k() { vec![a] } else { vec![a, cc] }, vec![]),
            op::SELF => (if c.k() { vec![b] } else { vec![b, cc] }, vec![a, a + 1]),
            op::ADD..=op::SHR => (vec![b, cc], vec![a]),
            op::CONCAT => (range(a, b), vec![a]),
            op::EQ..=op::LE => (vec![a, b], vec![]),
            op::TESTSET => (vec![b], vec![a]),
            op::CALL => ([vec![a], until(a + 1, b)].concat(), if cc == 0 { range(a, 256) } else { range(a, cc - 1) }),
            op::TAILCALL => ([vec![a], until(a + 1, b)].concat(), range(a, 256)),
            op::RETURN => (until(a, b), vec![]),
            op::FORPREP => (range(a, 3), vec![a + 3]),
            op::FORLOOP => (range(a, 3), vec![a + 3]),
            op::TFORCALL => (range(a, 3), range(a + self.f.first_of_loop(), cc)),
            op::TFORLOOP => (vec![a + self.f.first_of_loop()], vec![a + 2]),
            op::SETLIST => ([vec![a], if b == 0 { range(a + 1, self.open_length(at, a + 1)) } else { range(a + 1, b) }].concat(), vec![]),
            op::VARARG => (vec![], if cc == 0 { range(a, 256) } else { range(a, cc - 1) }),
            _ => (vec![], vec![]),
        }
    }

    /// Length of a list that ends with whatever the instruction before left
    fn open_length(&self, at: usize, from: usize) -> usize {
        let before = (0..at).rev().map(|i| Code(self.f.code[i])).find(|c| {
            matches!(c.op(), op::CALL | op::VARARG) && c.c() == 0 || c.op() == op::TAILCALL
        });
        before.map_or(0, |c| (c.a() + 1).saturating_sub(from))
    }

    fn liveness(&self) -> Result<Vec<Live>> {
        let n = self.f.code.len();
        let mut live = vec![Live::default(); n + 1];
        let uses: Vec<(Vec<usize>, Vec<usize>)> = (0..n).map(|at| self.uses(at)).collect();
        loop {
            let mut changed = false;
            for at in (0..n).rev() {
                let mut now = Live::default();
                next(self.f, at)?.into_iter().for_each(|t| now.join(&live[t]));
                let c = Code(self.f.code[at]);
                // Only written on one of the two ways
                if c.op() != op::TESTSET {
                    uses[at].1.iter().filter(|r| **r < 256).for_each(|r| now.clear(*r));
                }
                uses[at].0.iter().filter(|r| **r < 256).for_each(|r| now.set(*r));
                if now != live[at] {
                    live[at] = now;
                    changed = true;
                }
            }
            if !changed {
                return Ok(live);
            }
        }
    }

    /// Values of the registers at the beginning of each block that is reached
    fn entries(&self, first: State) -> Result<BTreeMap<usize, State>> {
        let mut found = BTreeMap::from([(0, first)]);
        let mut open = BTreeSet::from([0]);
        while let Some(start) = open.pop_first() {
            let Some(state) = found.get(&start).cloned() else { continue };
            let none = BTreeMap::new();
            let mut run = Run { flow: self, state, out: None, entries: &none };
            for (to, state) in run.block(start)? {
                match found.get_mut(&to) {
                    None => {
                        found.insert(to, state);
                        open.insert(to);
                    }
                    Some(known) => {
                        let mut changed = false;
                        for (r, old) in known.registers.iter_mut().enumerate().filter(|(r, _)| self.live[to].has(*r)) {
                            let new = state.registers.get(r).cloned().flatten();
                            if *old != new && !is_variable(old, r) {
                                *old = Some(variable(r));
                                changed = true;
                            }
                        }
                        if changed {
                            open.insert(to);
                        }
                    }
                }
            }
        }
        Ok(found)
    }
}

fn variable(r: usize) -> E {
    Expr::name(format!("v{r}"))
}

fn is_variable(e: &Option<E>, r: usize) -> bool {
    matches!(e.as_deref(), Some(Expr::Name(n)) if n.strip_prefix('v').is_some_and(|n| n.parse() == Ok(r)))
}

struct Run<'a, 'b> {
    flow: &'a Flow<'a>,
    state: State,
    /// Steps are only wanted in the second round.
    out: Option<&'b mut Vec<Step>>,
    entries: &'a BTreeMap<usize, State>,
}

impl Run<'_, '_> {
    fn emit(&mut self, at: usize, action: Action) {
        if let Some(out) = &mut self.out {
            out.push(Step { at, target: false, action });
        }
    }

    fn get(&self, r: usize) -> E {
        self.state.registers.get(r).cloned().flatten().unwrap_or_else(|| variable(r))
    }

    fn put(&mut self, at: usize, r: usize, e: E) {
        if r >= 256 {
            return;
        }
        let e = if e.size(LARGE) >= LARGE && !matches!(*e, Expr::Table(..)) {
            self.emit(at, Action::Set { target: variable(r), value: e });
            variable(r)
        } else {
            e
        };
        self.state.registers[r] = Some(e);
    }

    fn constant(&self, i: usize) -> Result<E> {
        match self.flow.f.constants.get(i) {
            Some(c) => Ok(Rc::new(Expr::Constant(c.clone()))),
            None => bail!("missing constant"),
        }
    }

    fn outer(&self, i: usize) -> E {
        Expr::name(self.flow.outer.get(i).cloned().unwrap_or_else(|| format!("outer{i}")))
    }

    fn list(&self, from: usize, count: Option<usize>) -> Vec<E> {
        let end = count.map_or(self.state.top, |n| from + n).min(256);
        (from..end).map(|r| self.get(r)).collect()
    }

    /// Something was changed, so registers that still show an old value of it
    /// have to keep it: those that read the field `name`, or any field.
    fn keep(&mut self, at: usize, name: Option<&E>) {
        let live = self.flow.live.get(at + 1).copied().unwrap_or_default();
        for r in (0..256).filter(|r| live.has(*r)) {
            let Some(e) = self.state.registers[r].clone() else { continue };
            let mut old = |e: &Expr| match (e, name) {
                (Expr::Field(_, k), Some(n)) => k == n || k.as_text().is_none() || n.as_text().is_none(),
                (Expr::Field(base, k), None) => !is_static(base) || k.as_text().is_none(),
                _ => false,
            };
            if e.any(&mut old) && !matches!(*e, Expr::Table(..)) {
                self.emit(at, Action::Set { target: variable(r), value: e });
                self.state.registers[r] = Some(variable(r));
            }
        }
    }

    fn assign(&mut self, at: usize, table: usize, key: E, value: E) {
        let object = self.get(table);
        // A table that was just made and that nobody else knows
        if let Expr::Table(made, entries) = &*object
            && entries.len() < 5000
            && !entries.iter().any(|(k, _)| k.as_ref() == Some(&key))
        {
            let mut entries = entries.iter().map(|(k, v)| (k.clone(), v.clone())).collect::<Vec<_>>();
            entries.push((Some(key), value));
            self.replace(*made, Rc::new(Expr::Table(*made, entries)));
            return;
        }
        self.keep(at, Some(&key));
        self.emit(at, Action::Set { target: Rc::new(Expr::Field(self.get(table), key)), value });
    }

    /// Puts the new contents of a table wherever it is.
    fn replace(&mut self, made: usize, new: E) {
        for r in self.state.registers.iter_mut().flatten() {
            if matches!(&**r, Expr::Table(m, _) if *m == made) {
                *r = new.clone();
            }
        }
    }

    /// Tables that others know now are no longer built up in place.
    fn share(&mut self, at: usize, given: &[E]) {
        let live = self.flow.live.get(at + 1).copied().unwrap_or_default();
        for e in given {
            let Expr::Table(made, _) = &**e else { continue };
            for r in (0..256).filter(|r| live.has(*r)) {
                if matches!(self.state.registers[r].as_deref(), Some(Expr::Table(m, _)) if m == made) {
                    self.state.registers[r] = Some(variable(r));
                }
            }
        }
    }

    /// Names a table that is still used after others know it.
    fn name_tables(&mut self, at: usize, given: &mut [E]) {
        let live = self.flow.live.get(at + 1).copied().unwrap_or_default();
        for g in given.iter_mut() {
            let Expr::Table(made, _) = &**g else { continue };
            let same = |e: &Option<E>| matches!(e.as_deref(), Some(Expr::Table(m, _)) if m == made);
            if let Some(r) = (0..256).find(|r| live.has(*r) && same(&self.state.registers[*r])) {
                self.emit(at, Action::Set { target: variable(r), value: g.clone() });
                let old = g.clone();
                *g = variable(r);
                self.share(at, &[old]);
            }
        }
    }

    fn call(&mut self, at: usize, function: E, mut arguments: Vec<E>) {
        self.name_tables(at, &mut arguments);
        self.keep(at, None);
        self.emit(at, Action::Call { function, arguments, position: at });
    }

    /// Assigns the variables another block expects. Returns whether the
    /// condition of a jump used one of them.
    fn leave(&mut self, at: usize, to: usize, condition: Option<&E>) -> bool {
        let Some(entry) = self.entries.get(&to) else { return false };
        let live = self.flow.live.get(to).copied().unwrap_or_default();
        let mut sets: Vec<(usize, E)> = Vec::new();
        for r in (0..256).filter(|r| live.has(*r) && is_variable(&entry.registers[*r], *r)) {
            if let Some(e) = self.state.registers[r].clone().filter(|e| !is_variable(&Some(e.clone()), r)) {
                sets.push((r, e));
            }
        }
        let used = |e: &Expr, r: usize| e.any(&mut |e| matches!(e, Expr::Name(n) if *n == format!("v{r}")));
        let clash = condition.is_some_and(|c| sets.iter().any(|s| used(c, s.0)));
        // A value that still needs an old variable goes before its change.
        while !sets.is_empty() {
            let free = (0..sets.len()).find(|i| !sets.iter().enumerate().any(|(k, s)| k != *i && used(&s.1, sets[*i].0)));
            let (r, value) = sets.remove(free.unwrap_or(0));
            if free.is_none() {
                // Two variables trade places.
                let other = Expr::name(format!("old_v{r}"));
                self.emit(at, Action::Set { target: other.clone(), value: variable(r) });
                sets.iter_mut().for_each(|s| s.1 = rename(&s.1, &format!("v{r}"), &other));
            }
            self.emit(at, Action::Set { target: variable(r), value });
        }
        clash
    }

    /// Goes to `to` if the condition is met, otherwise to `other`.
    fn branch(&mut self, at: usize, condition: E, to: usize, other: usize) {
        let mut condition = condition;
        let needs = |entries: &BTreeMap<usize, State>, live: &[Live], state: &State, to: usize| {
            entries.get(&to).is_some_and(|e| (0..256).any(|r| {
                live[to].has(r) && is_variable(&e.registers[r], r) && !is_variable(&state.registers[r], r)
                    && condition.any(&mut |c| matches!(c, Expr::Name(n) if *n == format!("v{r}")))
            }))
        };
        if [to, other].iter().any(|t| needs(self.entries, &self.flow.live, &self.state, *t)) {
            let kept = Expr::name("condition");
            self.emit(at, Action::Set { target: kept.clone(), value: condition });
            condition = kept;
        }
        self.leave(at, to, Some(&condition));
        self.emit(at, Action::If { condition, to });
        self.leave(at, other, None);
    }

    /// Runs a block and returns the blocks after it with the registers there.
    fn block(&mut self, start: usize) -> Result<Vec<(usize, State)>> {
        let f = self.flow.f;
        let mut at = start;
        loop {
            let c = Code(f.code[at]);
            let (a, b, cc) = (c.a(), c.b(), c.c());
            let targets = next(f, at)?;
            match c.op() {
                op::MOVE => {
                    let e = self.get(b);
                    self.put(at, a, e);
                }
                op::LOADI => self.put(at, a, Expr::int(c.sbx())),
                op::LOADF => self.put(at, a, Rc::new(Expr::Constant(Constant::Real(c.sbx() as f64)))),
                op::LOADK => {
                    let e = self.constant(c.bx())?;
                    self.put(at, a, e);
                }
                op::LOADKX => {
                    let extra = f.code.get(at + 1).map_or(0, |e| Code(*e).ax());
                    let e = self.constant(extra)?;
                    self.put(at, a, e);
                }
                op::LOADFALSE | op::LFALSESKIP => self.put(at, a, Rc::new(Expr::Constant(Constant::Bool(false)))),
                op::LOADTRUE => self.put(at, a, Rc::new(Expr::Constant(Constant::Bool(true)))),
                op::LOADNIL => (a..=a + b).for_each(|r| self.put(at, r, Rc::new(Expr::Constant(Constant::Nil)))),
                op::GETUPVAL => {
                    let e = self.outer(b);
                    self.put(at, a, e);
                }
                op::SETUPVAL => {
                    let value = self.get(a);
                    let target = self.outer(b);
                    self.emit(at, Action::Set { target, value });
                }
                op::GETTABUP => {
                    let e = Rc::new(Expr::Field(self.outer(b), self.constant(cc)?));
                    self.put(at, a, e);
                }
                op::GETTABLE => {
                    let e = Rc::new(Expr::Field(self.get(b), self.get(cc)));
                    self.put(at, a, e);
                }
                op::GETI => {
                    let e = Rc::new(Expr::Field(self.get(b), Expr::int(cc as i64)));
                    self.put(at, a, e);
                }
                op::GETFIELD => {
                    let e = Rc::new(Expr::Field(self.get(b), self.constant(cc)?));
                    self.put(at, a, e);
                }
                op::SETTABUP | op::SETTABLE | op::SETI | op::SETFIELD => {
                    let value = if c.k() { self.constant(cc)? } else { self.get(cc) };
                    let mut value = [value];
                    self.name_tables(at, &mut value);
                    let [value] = value;
                    match c.op() {
                        op::SETTABUP => {
                            let key = self.constant(b)?;
                            self.keep(at, Some(&key));
                            let target = Rc::new(Expr::Field(self.outer(a), key));
                            self.emit(at, Action::Set { target, value });
                        }
                        op::SETTABLE => self.assign(at, a, self.get(b), value),
                        op::SETI => self.assign(at, a, Expr::int(b as i64), value),
                        _ => self.assign(at, a, self.constant(b)?, value),
                    }
                }
                op::NEWTABLE => self.put(at, a, Rc::new(Expr::Table(at, Vec::new()))),
                op::SELF => {
                    let object = self.get(b);
                    let key = if c.k() { self.constant(cc)? } else { self.get(cc) };
                    self.put(at, a + 1, object.clone());
                    self.put(at, a, Rc::new(Expr::Field(object, key)));
                }
                op::ADDI => {
                    let n = c.sc();
                    let e = Expr::Binary(if n < 0 { "-" } else { "+" }, self.get(b), Expr::int(n.abs()));
                    self.put(at, a, Rc::new(e));
                }
                o @ op::ADDK..=op::BXORK => {
                    let e = Expr::Binary(MATH[(o - op::ADDK) as usize], self.get(b), self.constant(cc)?);
                    self.put(at, a, Rc::new(e));
                }
                op::SHRI => self.put(at, a, Rc::new(Expr::Binary(">>", self.get(b), Expr::int(c.sc())))),
                op::SHLI => self.put(at, a, Rc::new(Expr::Binary("<<", Expr::int(c.sc()), self.get(b)))),
                o @ op::ADD..=op::SHR => {
                    let e = Expr::Binary(MATH[(o - op::ADD) as usize], self.get(b), self.get(cc));
                    self.put(at, a, Rc::new(e));
                }
                // These only serve objects that define their own operations.
                op::MMBIN..=op::MMBINK | op::CLOSE | op::TBC | op::VARARGPREP | op::EXTRAARG | op::JMP | op::TFORPREP => {}
                o @ op::UNM..=op::LEN => self.put(at, a, Rc::new(Expr::Unary(SINGLE[(o - op::UNM) as usize], self.get(b)))),
                op::CONCAT => {
                    let list = self.list(a, Some(b));
                    self.put(at, a, Rc::new(Expr::Joined(list)));
                }
                o @ op::EQ..=op::TESTSET => {
                    let binary = |sign, x, y| Rc::new(Expr::Binary(sign, x, y));
                    let e = match o {
                        op::EQ => binary("==", self.get(a), self.get(b)),
                        op::LT => binary("<", self.get(a), self.get(b)),
                        op::LE => binary("<=", self.get(a), self.get(b)),
                        op::EQK => binary("==", self.get(a), self.constant(b)?),
                        op::EQI => binary("==", self.get(a), Expr::int(c.sb())),
                        op::LTI => binary("<", self.get(a), Expr::int(c.sb())),
                        op::LEI => binary("<=", self.get(a), Expr::int(c.sb())),
                        op::GTI => binary(">", self.get(a), Expr::int(c.sb())),
                        op::GEI => binary(">=", self.get(a), Expr::int(c.sb())),
                        op::TEST => self.get(a),
                        _ => self.get(b),
                    };
                    let condition = if c.k() { e } else { negated(&e) };
                    let before = self.state.clone();
                    if o == op::TESTSET {
                        let e = self.get(b);
                        self.state.registers[a] = Some(e);
                    }
                    self.branch(at, condition, targets[0], targets[1]);
                    let jumped = std::mem::replace(&mut self.state, before.clone());
                    return Ok(vec![(targets[0], jumped), (targets[1], before)]);
                }
                op::CALL | op::TAILCALL => {
                    let function = self.get(a);
                    let arguments = self.list(a + 1, (b > 0).then(|| b.max(1) - 1));
                    self.call(at, function, arguments);
                    let open = cc == 0 || c.op() == op::TAILCALL;
                    let count = if open { 1 } else { cc - 1 };
                    for i in 0..count {
                        self.put(at, a + i, Rc::new(Expr::Returned(at, i as u8)));
                    }
                    if open {
                        self.state.top = a + 1;
                    }
                }
                op::RETURN | op::RETURN0 | op::RETURN1 => {
                    let list = match c.op() {
                        op::RETURN0 => Vec::new(),
                        op::RETURN1 => vec![self.get(a)],
                        _ => self.list(a, (b > 0).then(|| b.max(1) - 1)),
                    };
                    self.emit(at, Action::Return(list));
                    return Ok(Vec::new());
                }
                op::FORPREP => {
                    let (from, to, step) = (self.get(a), self.get(a + 1), self.get(a + 2));
                    // The numbers the loop keeps for itself are of no interest.
                    (a..(a + 4).min(256)).for_each(|r| self.state.registers[r] = Some(variable(r)));
                    self.leave(at, targets[0], None);
                    self.leave(at, targets[1], None);
                    self.emit(at, Action::For { variable: variable(a + 3), from, to, step, end: targets[0] });
                    return Ok(targets.iter().map(|t| (*t, self.state.clone())).collect());
                }
                op::FORLOOP => {
                    self.state.registers[a + 3] = Some(variable(a + 3));
                    self.leave(at, targets[0], None);
                    let head = targets[0].saturating_sub(1);
                    self.emit(at, Action::Goto(head));
                    return Ok(targets.iter().map(|t| (*t, self.state.clone())).collect());
                }
                op::TFORCALL => {
                    let (function, arguments) = (self.get(a), vec![self.get(a + 1), self.get(a + 2)]);
                    let first = a + f.first_of_loop();
                    let variables: Vec<E> = (0..cc).map(|i| variable(first + i)).collect();
                    let loops = f.code.get(at + 1).map(|c| Code(*c)).filter(|c| c.op() == op::TFORLOOP);
                    let Some(_) = loops else { bail!("loop without an end") };
                    self.keep(at, None);
                    self.emit(at, Action::Each { variables, function, arguments, end: at + 2 });
                    (0..cc).map(|i| first + i).filter(|r| *r < 256).for_each(|r| self.state.registers[r] = Some(variable(r)));
                }
                op::TFORLOOP => {
                    self.state.registers[a + 2] = Some(self.get(a + f.first_of_loop()));
                    self.leave(at, targets[0], None);
                    self.emit(at, Action::Goto(targets[0]));
                    return Ok(targets.iter().map(|t| (*t, self.state.clone())).collect());
                }
                op::SETLIST => {
                    let mut values = self.list(a + 1, (b > 0).then_some(b));
                    self.name_tables(at, &mut values);
                    let extra = if c.k() { f.code.get(at + 1).map_or(0, |e| Code(*e).ax()) * 256 } else { 0 };
                    let first = (cc + extra) as i64;
                    match &*self.get(a) {
                        Expr::Table(made, entries) if entries.iter().filter(|e| e.0.is_none()).count() as i64 == first => {
                            let mut entries: Vec<_> = entries.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                            entries.extend(values.into_iter().map(|v| (None, v)));
                            self.replace(*made, Rc::new(Expr::Table(*made, entries)));
                        }
                        _ => {
                            for (i, v) in values.into_iter().enumerate() {
                                self.assign(at, a, Expr::int(first + 1 + i as i64), v);
                            }
                        }
                    }
                }
                op::CLOSURE => self.put(at, a, Rc::new(Expr::Closure(c.bx()))),
                op::VARARG => {
                    self.put(at, a, Rc::new(Expr::Rest));
                    (1..cc.saturating_sub(1)).for_each(|i| self.put(at, a + i, Rc::new(Expr::Field(Rc::new(Expr::Rest), Expr::int(i as i64 + 1)))));
                    if cc == 0 {
                        self.state.top = a + 1;
                    }
                }
                _ => bail!("unknown instruction"),
            }
            match targets[..] {
                [] => return Ok(Vec::new()),
                [to] if to == at + 1 && !self.flow.starts.contains(&to) => at = to,
                [to] => {
                    self.leave(at, to, None);
                    if to != at + 1 {
                        self.emit(at, Action::Goto(to));
                    }
                    return Ok(vec![(to, self.state.clone())]);
                }
                _ => bail!("unexpected jump"),
            }
        }
    }
}

/// Names from around the function and what lies directly in them do not
/// change while it runs, such as other functions.
fn is_static(e: &Expr) -> bool {
    match e {
        Expr::Name(n) => n != "self" && !n.starts_with(['a', 'v']) || n.contains('.'),
        Expr::Field(base, k) => k.as_text().is_some() && is_static(base),
        _ => false,
    }
}

fn negated(e: &E) -> E {
    let opposite = |s: &str| [("==", "~="), ("<", ">="), ("<=", ">"), (">", "<="), (">=", "<")].iter().find(|o| o.0 == s).map(|o| o.1);
    match &**e {
        Expr::Unary("not ", a) => a.clone(),
        Expr::Binary(s, a, b) => match opposite(s) {
            Some(o) => Rc::new(Expr::Binary(o, a.clone(), b.clone())),
            None => Rc::new(Expr::Unary("not ", e.clone())),
        },
        _ => Rc::new(Expr::Unary("not ", e.clone())),
    }
}

fn rename(e: &E, old: &str, new: &E) -> E {
    replaced(e, &|e| matches!(e, Expr::Name(n) if n == old).then(|| new.clone()))
}

/// The same expression with other parts
fn replaced(e: &E, by: &dyn Fn(&Expr) -> Option<E>) -> E {
    let go = |e: &E| replaced(e, by);
    if let Some(new) = by(e) {
        return new;
    }
    match &**e {
        Expr::Field(a, b) => Rc::new(Expr::Field(go(a), go(b))),
        Expr::Binary(s, a, b) => Rc::new(Expr::Binary(s, go(a), go(b))),
        Expr::Unary(s, a) => Rc::new(Expr::Unary(s, go(a))),
        Expr::Joined(l) => Rc::new(Expr::Joined(l.iter().map(go).collect())),
        Expr::Table(n, l) => Rc::new(Expr::Table(*n, l.iter().map(|(k, v)| (k.as_ref().map(go), go(v))).collect())),
        _ => e.clone(),
    }
}

/// Leaves out calls that only wrap their first argument, which takes the
/// place of what they return. `wraps` gets the function.
pub fn unwrapped(steps: Vec<Step>, wraps: impl Fn(&Expr) -> bool) -> Vec<Step> {
    let mut plain: HashMap<usize, E> = HashMap::new();
    let mut out: Vec<Step> = Vec::new();
    let mut target = false;
    for mut s in steps {
        let go = |e: &E| replaced(e, &|e| if let Expr::Returned(p, 0) = e { plain.get(p).cloned() } else { None });
        let all = |l: &[E]| l.iter().map(go).collect::<Vec<_>>();
        s.action = match s.action {
            Action::Call { function, arguments, position } => Action::Call { function: go(&function), arguments: all(&arguments), position },
            Action::Set { target, value } => Action::Set { target: go(&target), value: go(&value) },
            Action::If { condition, to } => Action::If { condition: go(&condition), to },
            Action::Goto(to) => Action::Goto(to),
            Action::Return(l) => Action::Return(all(&l)),
            Action::For { variable, from, to, step, end } => Action::For { variable, from: go(&from), to: go(&to), step: go(&step), end },
            Action::Each { variables, function, arguments, end } => Action::Each { variables, function: go(&function), arguments: all(&arguments), end },
        };
        // Jumps to a call that is gone lead to the next step.
        s.target |= std::mem::take(&mut target);
        if let Action::Call { function, arguments, position } = &s.action
            && let Some(first) = arguments.first().filter(|_| wraps(function))
        {
            plain.insert(*position, first.clone());
            target = s.target;
            continue;
        }
        out.push(s);
    }
    out
}

/// Numbers for the results of calls, only for those that are used
pub fn results(steps: &[Step]) -> HashMap<usize, usize> {
    let mut used = BTreeSet::new();
    let mut look = |e: &E| {
        e.any(&mut |e| {
            if let Expr::Returned(at, _) = e {
                used.insert(*at);
            }
            false
        });
    };
    for s in steps {
        match &s.action {
            Action::Call { function, arguments, .. } => [function].into_iter().chain(arguments).for_each(&mut look),
            Action::Set { target, value } => [target, value].into_iter().for_each(&mut look),
            Action::If { condition, .. } => look(condition),
            Action::Goto(_) => {}
            Action::Return(l) => l.iter().for_each(&mut look),
            Action::For { from, to, step, .. } => [from, to, step].into_iter().for_each(&mut look),
            Action::Each { function, arguments, .. } => [function].into_iter().chain(arguments).for_each(&mut look),
        }
    }
    used.into_iter().enumerate().map(|(i, at)| (at, i + 1)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write;

    fn abc(op: u32, a: u32, b: u32, c: u32, k: bool) -> u32 {
        op | a << 7 | (k as u32) << 15 | b << 16 | c << 24
    }
    fn abx(op: u32, a: u32, bx: u32) -> u32 {
        op | a << 7 | bx << 15
    }
    fn jump(by: i64) -> u32 {
        op::JMP | ((by + 0xFF_FFFF) as u32) << 7
    }

    fn show(f: &Function, own: bool) -> Vec<String> {
        let steps = steps(f, &["G".to_owned()], own).unwrap();
        let results = results(&steps);
        let e = |e: &E| e.show(&|n| n.to_owned(), &results);
        let list = |l: &[E]| l.iter().map(e).collect::<Vec<_>>().join(", ");
        steps.iter().map(|s| {
            let mut out = if s.target { format!("{}: ", s.at) } else { String::new() };
            _ = match &s.action {
                Action::Call { function, arguments, position } => {
                    let name = results.get(position).map_or(String::new(), |r| format!("r{r} = "));
                    write!(out, "{name}{}({})", e(function), list(arguments))
                }
                Action::Set { target, value } => write!(out, "{} = {}", e(target), e(value)),
                Action::If { condition, to } => write!(out, "if {} goto {to}", e(condition)),
                Action::Goto(to) => write!(out, "goto {to}"),
                Action::Return(l) => write!(out, "return {}", list(l)),
                Action::For { variable, from, to, step, end } => write!(out, "for {} = {}, {}, {} else {end}", e(variable), e(from), e(to), e(step)),
                Action::Each { variables, function, arguments, end } => write!(out, "each {} in {}({}) else {end}", list(variables), e(function), list(arguments)),
            };
            out
        }).collect()
    }

    fn function(params: u8, code: Vec<u32>, words: &[&str]) -> Function {
        Function { params, code, constants: words.iter().map(|w| Constant::Text((*w).into())).collect(), ..Function::default() }
    }

    #[test]
    fn calls_show_what_they_are_given() {
        // G.talk("hello", {id = "npc", 5}); return G.ask(self.name)
        let f = function(1, vec![
            abc(op::GETTABUP, 1, 0, 0, false),
            abx(op::LOADK, 2, 1),
            abc(op::NEWTABLE, 3, 0, 0, false),
            abc(op::EXTRAARG, 0, 0, 0, false),
            abc(op::SETFIELD, 3, 2, 3, true),
            abx(op::LOADI, 4, 5 + 0xFFFF),
            abc(op::SETLIST, 3, 1, 0, false),
            abc(op::CALL, 1, 3, 1, false),
            abc(op::GETTABUP, 1, 0, 4, false),
            abc(op::GETFIELD, 2, 0, 5, false),
            abc(op::TAILCALL, 1, 2, 0, false),
            abc(op::RETURN, 1, 0, 0, false),
            abc(op::RETURN0, 0, 0, 0, false),
        ], &["talk", "hello", "id", "npc", "ask", "name"]);
        assert_eq!(show(&f, true), ["G.talk(\"hello\", {id: \"npc\", 5})", "r1 = G.ask(self.name)", "return r1"]);
    }

    #[test]
    fn wrapped_values_are_shown_plainly() {
        let call = |f: &str, l: Vec<E>, position| Step { at: position, target: position == 1, action: Action::Call { function: Expr::name(f), arguments: l, position } };
        let returned = |p| Rc::new(Expr::Returned(p, 0));
        let steps = vec![call("hash", vec![Expr::text("npc")], 1), call("hash", vec![returned(1)], 2), call("walk", vec![returned(2)], 3)];
        let steps = unwrapped(steps, |f| matches!(f, Expr::Name(n) if n == "hash"));
        assert_eq!((steps.len(), steps[0].target), (1, true));
        assert!(matches!(&steps[0].action, Action::Call { arguments, .. } if arguments[0] == Expr::text("npc")));
    }

    #[test]
    fn values_of_both_ways_become_a_variable() {
        // local x; if a1 == "a" then x = 1 else x = 2 end; G.show(x)
        let f = function(1, vec![
            abc(op::EQK, 0, 0, 0, false),
            jump(2),
            abx(op::LOADI, 1, 1 + 0xFFFF),
            jump(1),
            abx(op::LOADI, 1, 2 + 0xFFFF),
            abc(op::GETTABUP, 2, 0, 1, false),
            abc(op::MOVE, 3, 1, 0, false),
            abc(op::CALL, 2, 2, 1, false),
            abc(op::RETURN0, 0, 0, 0, false),
        ], &["a", "show"]);
        assert_eq!(show(&f, false), ["if a1 ~= \"a\" goto 4", "v1 = 1", "goto 7", "4: v1 = 2", "7: G.show(v1)", "return "]);
    }

    #[test]
    fn loops_come_back_to_their_start() {
        // for i = 1, 3 do G.show(i) end
        let f = function(0, vec![
            abx(op::LOADI, 0, 1 + 0xFFFF),
            abx(op::LOADI, 1, 3 + 0xFFFF),
            abx(op::LOADI, 2, 1 + 0xFFFF),
            abx(op::FORPREP, 0, 3),
            abc(op::GETTABUP, 4, 0, 0, false),
            abc(op::MOVE, 5, 3, 0, false),
            abc(op::CALL, 4, 2, 1, false),
            abx(op::FORLOOP, 0, 4),
            abc(op::RETURN0, 0, 0, 0, false),
        ], &["show"]);
        assert_eq!(show(&f, false), ["3: for v3 = 1, 3, 1 else 8", "G.show(v3)", "goto 3", "8: return "]);
    }

    #[test]
    fn lists_are_gone_through() {
        // for k in G.pairs(a1) do G.show(k) end
        let f = function(1, vec![
            abc(op::GETTABUP, 1, 0, 0, false),
            abc(op::MOVE, 2, 0, 0, false),
            abc(op::CALL, 1, 2, 5, false),
            abx(op::TFORPREP, 1, 3),
            abc(op::GETTABUP, 6, 0, 1, false),
            abc(op::MOVE, 7, 5, 0, false),
            abc(op::CALL, 6, 2, 1, false),
            abc(op::TFORCALL, 1, 0, 1, false),
            abx(op::TFORLOOP, 1, 5),
            abc(op::RETURN0, 0, 0, 0, false),
        ], &["pairs", "show"]);
        assert_eq!(show(&f, false), [
            "r1 = G.pairs(a1)", "v3 = r1_3", "goto 7", "6: G.show(v5)", "v3 = v5", "7: each v5 in r1(r1_2, v3) else 9", "goto 6", "9: return ",
        ]);
    }

    #[test]
    fn old_values_are_kept() {
        // local old = self.n; self.n = 2; G.show(old)
        let f = function(1, vec![
            abc(op::GETFIELD, 1, 0, 0, false),
            abx(op::LOADI, 2, 2 + 0xFFFF),
            abc(op::SETFIELD, 0, 0, 2, false),
            abc(op::GETTABUP, 2, 0, 1, false),
            abc(op::MOVE, 3, 1, 0, false),
            abc(op::CALL, 2, 2, 1, false),
            abc(op::RETURN0, 0, 0, 0, false),
        ], &["n", "show"]);
        assert_eq!(show(&f, true), ["v1 = self.n", "self.n = 2", "G.show(v1)", "return "]);
    }

    #[test]
    fn damaged_code_ends_with_an_error() {
        assert!(steps(&function(0, vec![jump(50)], &[]), &[], false).is_err());
        assert!(steps(&function(0, vec![abc(op::EQK, 0, 0, 0, false)], &[]), &[], false).is_err());
        assert!(steps(&function(0, vec![127], &[]), &[], false).is_err());
        assert!(steps(&function(0, vec![abx(op::LOADK, 0, 9)], &[]), &[], false).is_err());
    }
}
