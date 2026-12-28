//! Reads compiled Lua files, here those of version 5.4: functions with their code and constants.

use crate::bytes::Bytes;
use anyhow::{Result, bail};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub enum Constant {
    Nil,
    Bool(bool),
    Int(i64),
    Real(f64),
    Text(Arc<str>),
}

/// Where a function finds a variable of the functions around it
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outer {
    /// In a register of the function around it, or among its own outer variables
    pub in_register: bool,
    pub index: u8,
}

#[derive(Default, Debug)]
pub struct Function {
    /// Lines in the source, 0 for the whole file
    pub first_line: u32,
    pub params: u8,
    pub code: Vec<u32>,
    pub constants: Vec<Constant>,
    pub outer: Vec<Outer>,
    pub functions: Vec<Function>,
    /// Names of the outer variables and parameters, if they were kept
    pub outer_names: Vec<String>,
    pub locals: Vec<(String, u32, u32)>,
    /// From Lua 5.3, whose loops have one register less for themselves
    pub old: bool,
}

impl Function {
    /// First variable of a loop over a list, counted from its first register
    pub fn first_of_loop(&self) -> usize {
        if self.old { 3 } else { 4 }
    }
}

const MAGIC: &[u8] = b"\x1bLua\x54\0\x19\x93\r\n\x1a\n\x04\x08\x08";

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

    /// Seven bits in each byte, the highest first. The last byte is marked.
    fn number(&mut self) -> Result<usize> {
        let mut n = 0usize;
        loop {
            let b = self.byte()?;
            n = n.checked_mul(128).and_then(|n| n.checked_add((b & 0x7F) as usize)).unwrap_or(usize::MAX);
            if b & 0x80 != 0 {
                return Ok(n);
            }
        }
    }

    /// Amount of things that follow, which each take at least a byte
    fn count(&mut self) -> Result<usize> {
        let n = self.number()?;
        if n > self.d.len() - self.at.min(self.d.len()) {
            bail!("too many entries");
        }
        Ok(n)
    }

    fn text(&mut self) -> Result<String> {
        let n = self.number()?;
        Ok(if n == 0 { String::new() } else { String::from_utf8_lossy(self.bytes(n - 1)?).into_owned() })
    }

    fn function(&mut self, depth: usize) -> Result<Function> {
        if depth > 100 {
            bail!("functions are nested too deeply");
        }
        self.text()?;
        let first_line = self.number()? as u32;
        self.number()?;
        let params = self.byte()?;
        self.bytes(2)?;
        let n = self.count()?;
        let code = self.bytes(n.saturating_mul(4))?.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect();
        let mut f = Function { first_line, params, code, ..Function::default() };
        for _ in 0..self.count()? {
            f.constants.push(match self.byte()? {
                0 => Constant::Nil,
                1 => Constant::Bool(false),
                17 => Constant::Bool(true),
                3 => Constant::Int(self.bytes(8)?.u64_at(0)? as i64),
                19 => Constant::Real(f64::from_bits(self.bytes(8)?.u64_at(0)?)),
                4 | 20 => Constant::Text(self.text()?.into()),
                k => bail!("constant of kind {k}"),
            });
        }
        for _ in 0..self.count()? {
            let b = self.bytes(3)?;
            f.outer.push(Outer { in_register: b[0] != 0, index: b[1] });
        }
        for _ in 0..self.count()? {
            f.functions.push(self.function(depth + 1)?);
        }
        let n = self.count()?;
        self.bytes(n)?;
        for _ in 0..self.count()? {
            self.number()?;
            self.number()?;
        }
        for _ in 0..self.count()? {
            f.locals.push((self.text()?, self.number()? as u32, self.number()? as u32));
        }
        for _ in 0..self.count()? {
            f.outer_names.push(self.text()?);
        }
        Ok(f)
    }
}

pub fn read(d: &[u8]) -> Result<Function> {
    if super::old::is_chunk(d) {
        return super::old::read(d);
    }
    if !is_chunk(d) {
        bail!("not a compiled Lua 5.4 file");
    }
    // A whole number, a real one and the amount of outer variables follow.
    let mut r = Reader { d, at: MAGIC.len() + 17 };
    r.function(0)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub fn number(n: usize) -> Vec<u8> {
        let mut out = vec![(n & 0x7F) as u8 | 0x80];
        let mut n = n >> 7;
        while n > 0 {
            out.insert(0, (n & 0x7F) as u8);
            n >>= 7;
        }
        out
    }

    fn text(s: &str) -> Vec<u8> {
        [number(s.len() + 1), s.as_bytes().to_vec()].concat()
    }

    /// The bytes of a function without names
    pub fn function(params: u8, code: &[u32], constants: &[Constant], outer: &[Outer], functions: &[Vec<u8>]) -> Vec<u8> {
        let mut d = [number(0), number(1), number(9), vec![params, 0, 20], number(code.len())].concat();
        code.iter().for_each(|c| d.extend(c.to_le_bytes()));
        d.extend(number(constants.len()));
        for c in constants {
            match c {
                Constant::Nil => d.push(0),
                Constant::Bool(b) => d.push(if *b { 17 } else { 1 }),
                Constant::Int(n) => {
                    d.push(3);
                    d.extend(n.to_le_bytes());
                }
                Constant::Real(n) => {
                    d.push(19);
                    d.extend(n.to_le_bytes());
                }
                Constant::Text(s) => {
                    d.push(4);
                    d.extend(text(s));
                }
            }
        }
        d.extend(number(outer.len()));
        outer.iter().for_each(|o| d.extend([o.in_register as u8, o.index, 0]));
        d.extend(number(functions.len()));
        functions.iter().for_each(|f| d.extend(f));
        d.extend([0x80; 4]);
        d
    }

    pub fn file(main: &[u8]) -> Vec<u8> {
        [MAGIC, &[0; 16], &[1], main].concat()
    }

    #[test]
    fn functions_and_constants_are_read() {
        let long = "x".repeat(200);
        let constants = [Constant::Text("print".into()), Constant::Int(-3), Constant::Real(0.5), Constant::Bool(true), Constant::Nil, Constant::Text(long.as_str().into())];
        let inner = function(2, &[7], &[], &[Outer { in_register: true, index: 4 }], &[]);
        let d = file(&function(0, &[1, 2], &constants, &[], &[inner]));
        let f = read(&d).unwrap();
        assert_eq!((f.code.as_slice(), f.constants.as_slice()), (&[1, 2][..], &constants[..]));
        assert_eq!((f.functions[0].params, f.functions[0].outer[0].index), (2, 4));
        // Damaged files end with an error.
        assert!((0..d.len()).all(|n| read(&d[..n]).is_err()));
    }
}
