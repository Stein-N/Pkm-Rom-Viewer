//! Names of numbers from the program: Unity keeps the names of all types and
//! their fields in `global-metadata.dat`, and with them the values of enums.

use crate::bytes::Bytes;
use anyhow::{Result, ensure};
use std::collections::HashMap;

const MAGIC: u32 = 0xFAB1_1BAF;
/// The layout below is the one of this version.
const VERSION: u32 = 24;
/// Bytes of a type, and where its first field, its first type inside and the counts of both are
const TYPE: usize = 92;
const FIELDS: usize = 4 * 9;
const INNER: usize = 4 * 13;
const FIELD_COUNT: usize = 4 * 17 + 4;
const INNER_COUNT: usize = 4 * 17 + 8;

/// A place in the file and a size, by the number of the part
fn part(d: &[u8], i: usize) -> Result<(usize, usize)> {
    Ok((d.u32_at(8 * i)? as usize, d.u32_at(8 * i + 4)? as usize))
}

/// Lists of numbers that a function of the program puts together from blocks of
/// one size, in the order in which it uses them: each function with at least as
/// many as wanted whose blocks are all valid
pub fn blocks(d: &[u8], size: usize, wanted: usize, valid: &dyn Fn(&[u8]) -> bool) -> Result<Vec<Vec<u8>>> {
    ensure!(d.u32_at(0)? == MAGIC && d.u32_at(4)? == VERSION, "unknown version of the metadata");
    let word = |at: usize| d.u32_at(at).unwrap_or(u32::MAX);
    let ((names, _), (values, value_size), (data, _), (types, type_size)) = (part(d, 3)?, part(d, 8)?, part(d, 9)?, part(d, 20)?);
    let ((lists, list_size), (pairs, _), (fields, _)) = (part(d, 23)?, part(d, 24)?, part(d, 25)?);
    let constants: HashMap<u32, usize> = (0..value_size / 12).map(|i| (word(values + 12 * i), word(values + 12 * i + 8) as usize)).collect();
    let mut out = Vec::new();
    for t in (0..type_size / TYPE).map(|i| types + TYPE * i) {
        // The compiler keeps such blocks as fields of a class of its own.
        if !d.get(names + word(t) as usize..).is_some_and(|n| n.starts_with(b"<PrivateImplementationDetails>")) {
            continue;
        }
        let (first, count) = (word(t + FIELDS), u32::from(d.u16_at(t + FIELD_COUNT)?));
        for l in 0..list_size / 8 {
            let (start, n) = (word(lists + 8 * l) as usize, word(lists + 8 * l + 4) as usize);
            let block = |k: usize| {
                let of = word(pairs + 8 * k + 4);
                // The upper bits say what it is, here a field.
                let field = Some(word(fields + 8 * (of & 0x1FFF_FFFF) as usize + 4)).filter(|f| of >> 29 == 4 && *f < count)?;
                let at = data + constants.get(&(first + field))?;
                d.get(at..at + size).filter(|b| valid(b))
            };
            let found: Vec<&[u8]> = (start..start + n.min(1000)).filter_map(block).collect();
            if found.len() >= wanted {
                out.push(found.concat());
            }
        }
    }
    Ok(out)
}

/// Enums by their name, with the one of the class around them: "EvWork.FLAG_INDEX"
#[derive(Default)]
pub struct Enums(HashMap<String, Vec<(String, i32)>>);

impl Enums {
    pub fn read(d: &[u8]) -> Result<Self> {
        ensure!(d.u32_at(0)? == MAGIC && d.u32_at(4)? == VERSION, "unknown version of the metadata");
        let ((names, _), (values, value_size), (data, _), (fields, field_size)) = (part(d, 3)?, part(d, 8)?, part(d, 9)?, part(d, 12)?);
        let ((inner, _), (types, type_size)) = (part(d, 16)?, part(d, 20)?);
        ensure!(type_size % TYPE == 0, "unknown size of a type");
        let name = |i: u32| -> Result<String> {
            let rest = d.get(names + i as usize..).unwrap_or_default();
            Ok(String::from_utf8_lossy(&rest[..rest.iter().position(|b| *b == 0).unwrap_or(0)]).into_owned())
        };
        // Constants by the number of the field
        let mut constants: HashMap<u32, i32> = HashMap::new();
        for i in 0..value_size / 12 {
            let at = d.u32_at(values + 12 * i + 8)?;
            if let Ok(v) = d.i32_at(data.saturating_add(at as usize)) {
                constants.insert(d.u32_at(values + 12 * i)?, v);
            }
        }
        let count = type_size / TYPE;
        let mut around: HashMap<u32, String> = HashMap::new();
        for i in 0..count {
            let at = types + TYPE * i;
            for k in 0..u32::from(d.u16_at(at + INNER_COUNT)?) {
                let child = d.u32_at(inner + 4 * (d.u32_at(at + INNER)? + k) as usize)?;
                around.insert(child, name(d.u32_at(at)?)?);
            }
        }
        let mut out = HashMap::new();
        for i in 0..count {
            let at = types + TYPE * i;
            let (first, n) = (d.u32_at(at + FIELDS)?, u32::from(d.u16_at(at + FIELD_COUNT)?));
            let mut list = Vec::new();
            for f in first..first.saturating_add(n) {
                if let Some(v) = constants.get(&f).filter(|_| (f as usize) < field_size / 12) {
                    list.push((name(d.u32_at(fields + 12 * f as usize)?)?, *v));
                }
            }
            if !list.is_empty() {
                let own = name(d.u32_at(at)?)?;
                out.entry(around.get(&(i as u32)).map_or(own.clone(), |a| format!("{a}.{own}"))).or_insert(list);
            }
        }
        Ok(Self(out))
    }

    /// Names of an enum by their numbers, the first one of each. The name of
    /// the class around it may be left out, then the longest one counts.
    pub fn names(&self, name: &str) -> HashMap<i64, &str> {
        let end = format!(".{name}");
        let list = self.0.get(name).or_else(|| self.0.iter().filter(|(n, _)| n.ends_with(&end)).max_by_key(|(n, l)| (l.len(), std::cmp::Reverse(*n))).map(|e| e.1));
        let mut out = HashMap::new();
        for (n, v) in list.into_iter().flatten() {
            out.entry(i64::from(*v)).or_insert(n.as_str());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enums_have_the_name_of_their_class() {
        // A class with an enum inside that has two values
        let words = |l: &[u32]| l.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
        let names = b"Outer\0Kind\0One\0Two\0value__\0".to_vec();
        let start = 8 * 33;
        let mut parts: Vec<Vec<u8>> = vec![Vec::new(); 27];
        parts[3] = names;
        parts[8] = words(&[1, 0, 0, 2, 0, 4]);
        parts[9] = words(&[5, 9]);
        // Fields: one without a value, then the two
        parts[12] = words(&[19, 0, 0, 11, 0, 0, 15, 0, 0]);
        parts[16] = words(&[1]);
        let kind = |name: u32, fields: u16, inner: u16| {
            let mut t = vec![0u8; TYPE];
            t[..4].copy_from_slice(&name.to_le_bytes());
            t[FIELD_COUNT..FIELD_COUNT + 2].copy_from_slice(&fields.to_le_bytes());
            t[INNER_COUNT..INNER_COUNT + 2].copy_from_slice(&inner.to_le_bytes());
            t
        };
        parts[20] = [kind(0, 0, 1), kind(6, 3, 0)].concat();
        let (mut head, mut body) = (words(&[MAGIC, VERSION]), Vec::new());
        for p in &parts[1..] {
            head.extend(words(&[(start + body.len()) as u32, p.len() as u32]));
            body.extend(p);
        }
        head.resize(start, 0);
        let d = [head, body].concat();
        let e = Enums::read(&d).unwrap();
        assert_eq!(e.names("Outer.Kind"), HashMap::from([(5, "One"), (9, "Two")]));
        assert_eq!(e.names("Kind").len(), 2);
        assert!(blocks(&d, 4, 1, &|_| true).unwrap().is_empty() && e.names("Other").is_empty() && Enums::read(&d[..100]).is_err() && Enums::read(b"other").is_err());
    }

    #[test]
    fn blocks_come_in_the_order_of_their_use() {
        let words = |l: &[u32]| l.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
        let start = 8 * 33;
        let mut parts: Vec<Vec<u8>> = vec![Vec::new(); 27];
        parts[3] = b"<PrivateImplementationDetails>\0".to_vec();
        // Two fields with four bytes each
        parts[8] = words(&[0, 0, 0, 1, 0, 4]);
        parts[9] = b"onestwos".to_vec();
        let mut t = vec![0u8; TYPE];
        t[FIELD_COUNT] = 2;
        parts[20] = t;
        // A function that uses a type, then the second field and the first one
        parts[23] = words(&[0, 3]);
        parts[24] = words(&[0, 1 << 29, 1, 4 << 29 | 1, 2, 4 << 29]);
        parts[25] = words(&[0, 0, 0, 1]);
        let (mut head, mut body) = (words(&[MAGIC, VERSION]), Vec::new());
        for p in &parts[1..] {
            head.extend(words(&[(start + body.len()) as u32, p.len() as u32]));
            body.extend(p);
        }
        head.resize(start, 0);
        let d = [head, body].concat();
        assert_eq!(blocks(&d, 4, 2, &|_| true).unwrap(), [b"twosones".to_vec()]);
        assert!(blocks(&d, 4, 2, &|b| b[0] == b'o').unwrap().is_empty());
    }
}
