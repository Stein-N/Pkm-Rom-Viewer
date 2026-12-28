//! Minimal schema-less FlatBuffers reader.

use crate::bytes::Bytes;
use anyhow::{Result, bail};

#[derive(Clone, Copy)]
pub struct Table<'a> {
    pub buf: &'a [u8],
    pub pos: usize,
}

#[derive(Clone, Copy)]
pub struct Vector<'a> {
    pub buf: &'a [u8],
    pub pos: usize,
    pub len: usize,
}

pub fn root(buf: &[u8]) -> Result<Table<'_>> {
    let pos = buf.u32_at(0)? as usize;
    let t = Table { buf, pos };
    t.vtable()?;
    Ok(t)
}

impl<'a> Table<'a> {
    fn vtable(&self) -> Result<(usize, usize)> {
        let vt = self.pos as i64 - self.buf.i32_at(self.pos)? as i64;
        if vt < 0 {
            bail!("bad vtable");
        }
        let size = self.buf.u16_at(vt as usize)? as usize;
        if size < 4 || !size.is_multiple_of(2) {
            bail!("bad vtable size");
        }
        Ok((vt as usize, size))
    }

    /// Absolute position of field `i`, if present.
    pub fn field(&self, i: usize) -> Option<usize> {
        let (vt, size) = self.vtable().ok()?;
        let slot = 4 + 2 * i;
        if slot + 2 > size {
            return None;
        }
        let off = self.buf.u16_at(vt + slot).ok()? as usize;
        (off != 0).then_some(self.pos + off)
    }
    pub fn field_count(&self) -> usize {
        self.vtable().map(|(_, s)| (s - 4) / 2).unwrap_or(0)
    }

    pub fn u8(&self, i: usize, d: u8) -> u8 {
        self.field(i).and_then(|p| self.buf.u8_at(p).ok()).unwrap_or(d)
    }
    pub fn u32(&self, i: usize, d: u32) -> u32 {
        self.field(i).and_then(|p| self.buf.u32_at(p).ok()).unwrap_or(d)
    }
    pub fn i32(&self, i: usize, d: i32) -> i32 {
        self.u32(i, d as u32) as i32
    }
    pub fn u64(&self, i: usize, d: u64) -> u64 {
        self.field(i).and_then(|p| self.buf.u64_at(p).ok()).unwrap_or(d)
    }
    pub fn f32(&self, i: usize, d: f32) -> f32 {
        self.field(i).and_then(|p| self.buf.f32_at(p).ok()).unwrap_or(d)
    }
    /// Inline struct made of `N` floats.
    pub fn floats<const N: usize>(&self, i: usize) -> Option<[f32; N]> {
        let p = self.field(i)?;
        let mut out = [0.0; N];
        for (k, v) in out.iter_mut().enumerate() {
            *v = self.buf.f32_at(p + 4 * k).ok()?;
        }
        Some(out)
    }
    pub fn table(&self, i: usize) -> Option<Table<'a>> {
        let p = self.field(i)?;
        let t = Table { buf: self.buf, pos: p + self.buf.u32_at(p).ok()? as usize };
        t.vtable().ok()?;
        Some(t)
    }
    pub fn str(&self, i: usize) -> Option<&'a str> {
        read_str(self.buf, self.field(i)?)
    }
    pub fn vec(&self, i: usize) -> Vector<'a> {
        let empty = Vector { buf: self.buf, pos: 0, len: 0 };
        let Some(p) = self.field(i) else { return empty };
        let Ok(o) = self.buf.u32_at(p) else { return empty };
        let pos = p + o as usize;
        match self.buf.u32_at(pos) {
            Ok(n) if (n as usize) <= self.buf.len() => {
                Vector { buf: self.buf, pos: pos + 4, len: n as usize }
            }
            _ => empty,
        }
    }
}

fn read_str(buf: &[u8], p: usize) -> Option<&str> {
    let s = p + buf.u32_at(p).ok()? as usize;
    let n = buf.u32_at(s).ok()? as usize;
    std::str::from_utf8(buf.sub(s + 4, n).ok()?).ok()
}

impl<'a> Vector<'a> {
    pub fn bytes(&self) -> &'a [u8] {
        self.buf.sub(self.pos, self.len).unwrap_or(&[])
    }
    pub fn table(&self, i: usize) -> Option<Table<'a>> {
        if i >= self.len {
            return None;
        }
        let p = self.pos + 4 * i;
        let t = Table { buf: self.buf, pos: p + self.buf.u32_at(p).ok()? as usize };
        t.vtable().ok()?;
        Some(t)
    }
    pub fn tables(self) -> impl Iterator<Item = Table<'a>> {
        (0..self.len).filter_map(move |i| self.table(i))
    }
    pub fn str(&self, i: usize) -> Option<&'a str> {
        if i >= self.len {
            return None;
        }
        read_str(self.buf, self.pos + 4 * i)
    }
    pub fn strs(self) -> impl Iterator<Item = &'a str> {
        (0..self.len).filter_map(move |i| self.str(i))
    }
    pub fn u8(&self, i: usize) -> u8 {
        self.buf.u8_at(self.pos + i).unwrap_or(0)
    }
    pub fn u16(&self, i: usize) -> u16 {
        self.buf.u16_at(self.pos + 2 * i).unwrap_or(0)
    }
    pub fn u32(&self, i: usize) -> u32 {
        self.buf.u32_at(self.pos + 4 * i).unwrap_or(0)
    }
    pub fn u64(&self, i: usize) -> u64 {
        self.buf.u64_at(self.pos + 8 * i).unwrap_or(0)
    }
    pub fn f32(&self, i: usize) -> f32 {
        f32::from_bits(self.u32(i))
    }
}

/// Schema-less structure dump used by the `probe` tool to study unknown files.
pub fn dump(buf: &[u8], max_depth: usize, max_items: usize) -> String {
    let mut out = String::new();
    if let Ok(t) = root(buf) {
        dump_table(&t, 0, max_depth, max_items, &mut out);
    }
    out
}

fn dump_table(t: &Table, depth: usize, max: usize, items: usize, out: &mut String) {
    use std::fmt::Write;
    let pad = "  ".repeat(depth);
    for i in 0..t.field_count() {
        let Some(p) = t.field(i) else { continue };
        let raw = t.buf.u32_at(p).unwrap_or(0);
        let _ = write!(out, "{pad}[{i}] raw={raw:#x} f={:.4}", f32::from_bits(raw));
        if let Some(s) = t.str(i).filter(|s| !s.is_empty() && s.chars().all(|c| !c.is_control())) {
            let _ = writeln!(out, " str={s:?}");
            continue;
        }
        if raw % 4 == 0 && raw >= 4
            && let Some(sub) = t.table(i).filter(|s| s.field_count() < 64 && plausible(s)) {
                let _ = writeln!(out, " table");
                if depth < max {
                    dump_table(&sub, depth + 1, max, items, out);
                }
                continue;
            }
        let v = t.vec(i);
        if raw >= 4 && v.len > 0 && v.pos + v.len <= t.buf.len() {
            let _ = write!(out, " vec len={}", v.len);
            if (0..v.len.min(2)).all(|k| v.table(k).is_some_and(|s| plausible(&s))) {
                let _ = writeln!(out, " tables");
                if depth < max {
                    for (k, s) in v.tables().take(items).enumerate() {
                        let _ = writeln!(out, "{pad} #{k}");
                        dump_table(&s, depth + 1, max, items, out);
                    }
                }
                continue;
            }
            if let Some(s) = v.str(0).filter(|s| !s.is_empty() && s.chars().all(|c| !c.is_control())) {
                let _ = writeln!(out, " strs {s:?} {:?}", v.str(1));
                continue;
            }
            let _ = write!(out, " bytes={:02x?}", &t.buf[v.pos..(v.pos + 32).min(t.buf.len())]);
        }
        out.push('\n');
    }
}

fn plausible(t: &Table) -> bool {
    let Ok((vt, size)) = t.vtable() else { return false };
    let Ok(obj) = t.buf.u16_at(vt + 2) else { return false };
    let n = (size - 4) / 2;
    obj >= 4
        && n > 0
        && n < 64
        && (0..n).all(|i| t.buf.u16_at(vt + 4 + 2 * i).is_ok_and(|o| o < obj && (o == 0 || o >= 4)))
}

/// Writes small files for tests.
#[cfg(test)]
pub mod build {
    #[derive(Clone)]
    pub enum V {
        /// A field that is not stored
        None,
        U8(u8),
        U16(u16),
        I32(i32),
        U64(u64),
        F32(f32),
        Text(String),
        Table(Vec<V>),
        List(Vec<V>),
        /// Bytes that lie in the table or list itself
        Struct(Vec<u8>),
    }

    impl V {
        pub fn text(s: &str) -> V {
            V::Text(s.to_owned())
        }

        /// Bytes in the table, or none for what is only referred to
        fn inline(&self) -> Option<Vec<u8>> {
            Some(match self {
                V::U8(v) => vec![*v],
                V::U16(v) => v.to_le_bytes().to_vec(),
                V::I32(v) => v.to_le_bytes().to_vec(),
                V::U64(v) => v.to_le_bytes().to_vec(),
                V::F32(v) => v.to_le_bytes().to_vec(),
                V::Struct(b) => b.clone(),
                _ => return None,
            })
        }
    }

    pub fn file(v: &V) -> Vec<u8> {
        let mut d = vec![0; 4];
        put(&mut d, 0, v);
        d
    }

    /// Writes a value behind everything else and refers to it from `at`.
    fn put(d: &mut Vec<u8>, at: usize, v: &V) {
        d.resize(d.len().next_multiple_of(8), 0);
        let mut later = Vec::new();
        let start = match v {
            V::Table(fields) => {
                let layout = d.len();
                let mut offsets = Vec::new();
                let mut body = vec![0; 4];
                for f in fields {
                    if matches!(f, V::None) {
                        offsets.push(0);
                        continue;
                    }
                    let bytes = f.inline();
                    body.resize(body.len().next_multiple_of(bytes.as_ref().map_or(4, |b| b.len().min(8)).max(1)), 0);
                    offsets.push(body.len() as u16);
                    match bytes {
                        Some(b) => body.extend(b),
                        None => {
                            later.push((body.len(), f));
                            body.extend([0; 4]);
                        }
                    }
                }
                d.extend((4 + 2 * offsets.len() as u16).to_le_bytes());
                d.extend((body.len() as u16).to_le_bytes());
                offsets.iter().for_each(|o| d.extend(o.to_le_bytes()));
                d.resize(d.len().next_multiple_of(8), 0);
                let start = d.len();
                body[..4].copy_from_slice(&((start - layout) as i32).to_le_bytes());
                d.extend(body);
                start
            }
            V::List(list) => {
                let start = d.len();
                d.extend((list.len() as u32).to_le_bytes());
                for v in list {
                    match v.inline() {
                        Some(b) => d.extend(b),
                        None => {
                            later.push((d.len() - start, v));
                            d.extend([0; 4]);
                        }
                    }
                }
                start
            }
            V::Text(s) => {
                let start = d.len();
                d.extend((s.len() as u32).to_le_bytes());
                d.extend(s.as_bytes());
                d.push(0);
                start
            }
            _ => return,
        };
        let distance = (start - at) as u32;
        d[at..at + 4].copy_from_slice(&distance.to_le_bytes());
        for (offset, v) in later {
            put(d, start + offset, v);
        }
    }
}
