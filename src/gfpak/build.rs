//! Writes small FlatBuffers for tests.

pub enum Field {
    None,
    Byte(u8),
    Int(u32),
    Floats(Vec<f32>),
    Text(&'static str),
    Table(Vec<Field>),
    Tables(Vec<Vec<Field>>),
    Texts(Vec<&'static str>),
    Bytes(Vec<u8>),
    Shorts(Vec<u16>),
    /// Numbers in a list, unlike `Floats`, which stand in the table
    List(Vec<f32>),
}
use Field::*;

pub fn file(root: Vec<Field>) -> Vec<u8> {
    let mut out = vec![0; 4];
    let at = table(&mut out, &root);
    out[..4].copy_from_slice(&(at as u32).to_le_bytes());
    out
}

fn align(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(4), 0);
}

fn point(out: &mut [u8], from: usize, to: usize) {
    out[from..from + 4].copy_from_slice(&((to - from) as u32).to_le_bytes());
}

fn text(out: &mut Vec<u8>, s: &str) -> usize {
    align(out);
    let at = out.len();
    out.extend((s.len() as u32).to_le_bytes());
    out.extend(s.as_bytes());
    out.push(0);
    at
}

/// A list of offsets to what `one` writes
fn list<T>(out: &mut Vec<u8>, items: &[T], one: impl Fn(&mut Vec<u8>, &T) -> usize) -> usize {
    align(out);
    let at = out.len();
    out.extend((items.len() as u32).to_le_bytes());
    out.resize(at + 4 + 4 * items.len(), 0);
    for (i, item) in items.iter().enumerate() {
        let to = one(out, item);
        point(out, at + 4 + 4 * i, to);
    }
    at
}

fn table(out: &mut Vec<u8>, fields: &[Field]) -> usize {
    align(out);
    let slots = out.len();
    out.extend((4 + 2 * fields.len() as u16).to_le_bytes());
    out.resize(slots + 4 + 2 * fields.len(), 0);
    align(out);
    let at = out.len();
    out.extend(((at - slots) as u32).to_le_bytes());
    let mut later = Vec::new();
    for (i, f) in fields.iter().enumerate() {
        let offset = (out.len() - at) as u16;
        match f {
            None => continue,
            Byte(b) => out.extend([*b, 0, 0, 0]),
            Int(v) => out.extend(v.to_le_bytes()),
            Floats(v) => v.iter().for_each(|v| out.extend(v.to_le_bytes())),
            _ => {
                later.push((out.len(), f));
                out.extend([0; 4]);
            }
        }
        out[slots + 4 + 2 * i..][..2].copy_from_slice(&offset.to_le_bytes());
    }
    let size = (out.len() - at) as u16;
    out[slots + 2..slots + 4].copy_from_slice(&size.to_le_bytes());
    for (from, f) in later {
        let to = match f {
            Text(s) => text(out, s),
            Table(t) => table(out, t),
            Tables(l) => list(out, l, |out, t| table(out, t)),
            Texts(l) => list(out, l, |out, s| text(out, s)),
            Bytes(b) => {
                align(out);
                let at = out.len();
                out.extend((b.len() as u32).to_le_bytes());
                out.extend(b);
                at
            }
            Shorts(v) => {
                align(out);
                let at = out.len();
                out.extend((v.len() as u32).to_le_bytes());
                v.iter().for_each(|v| out.extend(v.to_le_bytes()));
                at
            }
            List(v) => {
                align(out);
                let at = out.len();
                out.extend((v.len() as u32).to_le_bytes());
                v.iter().for_each(|v| out.extend(v.to_le_bytes()));
                at
            }
            _ => unreachable!("written in place"),
        };
        point(out, from, to);
    }
    at
}
