//! Lua 5.3: other files and instructions with the same meaning. They are
//! turned into the ones of 5.4, so that one translation does for both.

use super::chunk::{Constant, Function, Outer};
use super::flow::op;
use crate::bytes::Bytes;
use anyhow::{Result, bail};

const MAGIC: &[u8] = b"\x1bLua\x53\0\x19\x93\r\n\x1a\n\x04\x08\x04\x08\x08";
/// Registers for constants, above all that the compiler uses
const SPARE: [u32; 2] = [253, 254];

pub fn is_chunk(d: &[u8]) -> bool {
    d.starts_with(MAGIC)
}

struct Reader<'a> {
    d: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        let b = self.d.sub(self.at, n)?;
        self.at += n;
        Ok(b)
    }

    fn byte(&mut self) -> Result<u8> {
        Ok(self.bytes(1)?[0])
    }

    fn int(&mut self) -> Result<u32> {
        self.bytes(4)?.u32_at(0)
    }

    /// Amount of things that follow, which each take at least a byte
    fn count(&mut self) -> Result<usize> {
        let n = self.int()? as usize;
        if n > self.d.len() {
            bail!("too many entries");
        }
        Ok(n)
    }

    fn text(&mut self) -> Result<String> {
        let n = match self.byte()? {
            0xFF => self.bytes(8)?.u64_at(0)? as usize,
            n => n as usize,
        };
        Ok(if n == 0 { String::new() } else { String::from_utf8_lossy(self.bytes(n - 1)?).into_owned() })
    }

    fn function(&mut self, depth: usize) -> Result<Function> {
        if depth > 100 {
            bail!("functions are nested too deeply");
        }
        self.text()?;
        let first_line = self.int()?;
        self.int()?;
        let params = self.byte()?;
        self.bytes(2)?;
        let n = self.count()?;
        let code: Vec<u32> = self.bytes(4 * n)?.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect();
        let mut f = Function { first_line, params, old: true, ..Function::default() };
        for _ in 0..self.count()? {
            f.constants.push(match self.byte()? {
                0 => Constant::Nil,
                1 => Constant::Bool(self.byte()? != 0),
                3 => Constant::Real(f64::from_bits(self.bytes(8)?.u64_at(0)?)),
                19 => Constant::Int(self.bytes(8)?.u64_at(0)? as i64),
                4 | 20 => Constant::Text(self.text()?.into()),
                k => bail!("constant of kind {k}"),
            });
        }
        for _ in 0..self.count()? {
            let b = self.bytes(2)?;
            f.outer.push(Outer { in_register: b[0] != 0, index: b[1] });
        }
        for _ in 0..self.count()? {
            f.functions.push(self.function(depth + 1)?);
        }
        let n = self.count()?;
        self.bytes(4 * n)?;
        for _ in 0..self.count()? {
            f.locals.push((self.text()?, self.int()?, self.int()?));
        }
        for _ in 0..self.count()? {
            f.outer_names.push(self.text()?);
        }
        // Positions of the variables are those of the old code.
        let (code, places) = translated(&code, &f.constants)?;
        let place = |p: &u32| places.get(*p as usize).copied().unwrap_or(code.len()) as u32;
        f.locals.iter_mut().for_each(|l| (l.1, l.2) = (place(&l.1), place(&l.2)));
        f.code = code;
        Ok(f)
    }
}

pub fn read(d: &[u8]) -> Result<Function> {
    if !is_chunk(d) {
        bail!("not a compiled Lua 5.3 file");
    }
    // A whole number, a real one and the amount of outer variables follow.
    let mut r = Reader { d, at: MAGIC.len() + 17 };
    r.function(0)
}

fn abc(op: u32, a: u32, b: u32, c: u32, k: bool) -> u32 {
    op | (a & 0xFF) << 7 | (k as u32) << 15 | (b & 0xFF) << 16 | (c & 0xFF) << 24
}

fn abx(op: u32, a: u32, bx: u32) -> u32 {
    op | (a & 0xFF) << 7 | bx << 15
}

/// The same instructions for 5.4 and where each of the old ones went.
/// Constants among the operands get a register if there is no form for them.
fn translated(code: &[u32], constants: &[Constant]) -> Result<(Vec<u32>, Vec<usize>)> {
    let mut out = Vec::new();
    let mut places = Vec::with_capacity(code.len());
    // Position in the new code, kind of jump, and the old position it leads to
    let mut jumps: Vec<(usize, i64)> = Vec::new();
    for (at, i) in code.iter().enumerate() {
        places.push(out.len());
        let (a, b, c, bx) = (i >> 6 & 0xFF, i >> 23 & 0x1FF, i >> 14 & 0x1FF, i >> 14);
        let to = at as i64 + 1 + i64::from(bx) - 0x1FFFF;
        let is_text = |x: u32| x >= 256 && matches!(constants.get(x as usize - 256), Some(Constant::Text(_)));
        // Puts an operand into a register.
        let held = |out: &mut Vec<u32>, x: u32, spare: usize| {
            if x < 256 {
                return x;
            }
            out.push(abx(op::LOADK, SPARE[spare], x - 256));
            SPARE[spare]
        };
        match i & 0x3F {
            0 => out.push(abc(op::MOVE, a, b, 0, false)),
            1 => out.push(abx(op::LOADK, a, bx)),
            2 => out.push(abx(op::LOADKX, a, 0)),
            3 => {
                out.push(abc(if b != 0 { op::LOADTRUE } else { op::LOADFALSE }, a, 0, 0, false));
                if c != 0 {
                    jumps.push((out.len(), at as i64 + 2));
                    out.push(op::JMP);
                }
            }
            4 => out.push(abc(op::LOADNIL, a, b, 0, false)),
            5 => out.push(abc(op::GETUPVAL, a, b, 0, false)),
            6 if is_text(c) => out.push(abc(op::GETTABUP, a, b, c - 256, false)),
            6 => {
                let key = held(&mut out, c, 0);
                out.push(abc(op::GETUPVAL, SPARE[1], b, 0, false));
                out.push(abc(op::GETTABLE, a, SPARE[1], key, false));
            }
            7 if is_text(c) => out.push(abc(op::GETFIELD, a, b, c - 256, false)),
            7 => {
                let key = held(&mut out, c, 0);
                out.push(abc(op::GETTABLE, a, b, key, false));
            }
            8 if is_text(b) => out.push(abc(op::SETTABUP, a, b - 256, c, c >= 256)),
            8 => {
                let key = held(&mut out, b, 0);
                out.push(abc(op::GETUPVAL, SPARE[1], a, 0, false));
                out.push(abc(op::SETTABLE, SPARE[1], key, c, c >= 256));
            }
            9 => out.push(abc(op::SETUPVAL, a, b, 0, false)),
            10 if is_text(b) => out.push(abc(op::SETFIELD, a, b - 256, c, c >= 256)),
            10 => {
                let key = held(&mut out, b, 0);
                out.push(abc(op::SETTABLE, a, key, c, c >= 256));
            }
            11 => out.push(abc(op::NEWTABLE, a, 0, 0, false)),
            12 => out.push(abc(op::SELF, a, b, c, c >= 256)),
            // Both versions have the operators in the same order.
            o @ 13..=24 => {
                let (x, y) = (held(&mut out, b, 0), held(&mut out, c, 1));
                out.push(abc(op::ADD + o - 13, a, x, y, false));
            }
            o @ 25..=28 => out.push(abc(op::UNM + o - 25, a, b, 0, false)),
            29 => {
                out.push(abc(op::CONCAT, b, (c + 1).saturating_sub(b), 0, false));
                if a != b {
                    out.push(abc(op::MOVE, a, b, 0, false));
                }
            }
            30 => {
                jumps.push((out.len(), to));
                out.push(op::JMP);
            }
            o @ 31..=33 => {
                let (x, y) = (held(&mut out, b, 0), held(&mut out, c, 1));
                out.push(abc(op::EQ + o - 31, x, y, 0, a != 0));
            }
            34 => out.push(abc(op::TEST, a, 0, 0, c != 0)),
            35 => out.push(abc(op::TESTSET, a, b, 0, c != 0)),
            36 => out.push(abc(op::CALL, a, b, c, false)),
            37 => out.push(abc(op::TAILCALL, a, b, 0, false)),
            38 => out.push(abc(op::RETURN, a, b, 0, false)),
            39 => {
                jumps.push((out.len(), to));
                out.push(abx(op::FORLOOP, a, 0));
            }
            40 => {
                jumps.push((out.len(), to));
                out.push(abx(op::FORPREP, a, 0));
            }
            41 => out.push(abc(op::TFORCALL, a, 0, c, false)),
            42 => {
                jumps.push((out.len(), to));
                // Counted from the first register of the loop
                out.push(abx(op::TFORLOOP, a.saturating_sub(2), 0));
            }
            43 => {
                // Blocks of 50 entries. Very long lists have their number behind.
                let block = if c == 0 { code.get(at + 1).map_or(0, |e| e >> 6) } else { c };
                let first = block.saturating_sub(1).saturating_mul(50);
                out.push(abc(op::SETLIST, a, b, first, first > 255));
                if first > 255 {
                    out.push(op::EXTRAARG | (first >> 8) << 7);
                }
            }
            44 => out.push(abx(op::CLOSURE, a, bx)),
            45 => out.push(abc(op::VARARG, a, 0, b, false)),
            // A large number for the instruction before, where it is still needed
            46 if code.get(at.wrapping_sub(1)).is_some_and(|p| p & 0x3F == 2) => out.push(op::EXTRAARG | (i >> 6) << 7),
            46 => {}
            o => bail!("instruction {o}"),
        }
    }
    for (at, to) in jumps {
        let Some(new) = usize::try_from(to).ok().and_then(|t| places.get(t)) else { bail!("jump out of the function") };
        let (at, new) = (at as i64, *new as i64);
        let by = match out[at as usize] & 0x7F {
            op::JMP => {
                out[at as usize] = op::JMP | ((new - at - 1 + 0xFF_FFFF) as u32) << 7;
                continue;
            }
            // Leads behind the end of the loop, not to it
            op::FORPREP => new - at - 1,
            _ => at + 1 - new,
        };
        let Ok(by) = u32::try_from(by) else { bail!("loop in the wrong direction") };
        out[at as usize] |= by << 15;
    }
    Ok((out, places))
}

#[cfg(test)]
mod tests {
    use super::super::flow::{Action, steps};
    use super::*;

    fn old(op: u32, a: u32, b: u32, c: u32) -> u32 {
        op | a << 6 | c << 14 | b << 23
    }

    fn jump(op: u32, a: u32, by: i32) -> u32 {
        op | a << 6 | ((by + 0x1FFFF) as u32) << 14
    }

    fn file(params: u8, code: &[u32], constants: &[Constant]) -> Vec<u8> {
        let mut d = [MAGIC, &[0; 16], &[1, 0], &[0; 8], &[params, 0, 20]].concat();
        d.extend((code.len() as u32).to_le_bytes());
        code.iter().for_each(|c| d.extend(c.to_le_bytes()));
        d.extend((constants.len() as u32).to_le_bytes());
        for c in constants {
            match c {
                Constant::Text(t) => {
                    d.extend([4, t.len() as u8 + 1]);
                    d.extend(t.as_bytes());
                }
                Constant::Int(n) => {
                    d.push(19);
                    d.extend(n.to_le_bytes());
                }
                _ => d.push(0),
            }
        }
        // One outer variable, the globals
        d.extend([1, 0, 0, 0, 1, 0]);
        d.extend([0; 16]);
        d
    }

    #[test]
    fn calls_conditions_and_loops_are_translated() {
        let k = |n: u32| 256 + n;
        let constants = [Constant::Text("print".into()), Constant::Int(3), Constant::Text("name".into())];
        let code = [
            old(31, 0, 0, k(1)), // if parameter == 3
            jump(30, 0, 3),
            old(6, 1, 0, k(0)),
            old(7, 2, 0, k(2)),
            old(36, 1, 2, 1),
            // for v in f(1, 2, 3)
            jump(30, 0, 2),
            old(6, 7, 0, k(0)),
            old(36, 7, 1, 1),
            old(41, 1, 0, 1),
            jump(42, 3, -4),
            old(38, 0, 1, 0),
        ];
        let d = file(1, &code, &constants);
        let f = read(&d).unwrap();
        let steps = steps(&f, &["_G".to_owned()], false).unwrap();
        let calls = steps.iter().filter(|s| matches!(s.action, Action::Call { .. })).count();
        assert_eq!(calls, 2);
        assert!(steps.iter().any(|s| matches!(&s.action, Action::Each { variables, .. } if variables.len() == 1)));
        assert!(steps.iter().any(|s| matches!(s.action, Action::If { .. })));
        (0..d.len()).for_each(|n| _ = read(&d[..n]));
        assert!(read(b"\x1bLua\x54").is_err());
    }
}
