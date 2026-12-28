//! Tables with the schema the game keeps next to them.
//!
//! Scarlet, Violet and Legends: Z-A store a binary FlatBuffers schema (BFBS)
//! for most of their data files, under the same path with another ending.
//! Fields go by their real names this way, and files are found by the type of
//! their contents instead of by a path.

use super::flat::{self, Table};
use super::trpfs::{Trpfs, other_ending};
use crate::bytes::Bytes;
use anyhow::{Context, Result};
use rayon::prelude::*;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::Arc;

/// Kinds of values as FlatBuffers numbers them
mod kind {
    pub const BOOL: u8 = 2;
    pub const BYTE: u8 = 3;
    pub const UBYTE: u8 = 4;
    pub const SHORT: u8 = 5;
    pub const USHORT: u8 = 6;
    pub const INT: u8 = 7;
    pub const UINT: u8 = 8;
    pub const LONG: u8 = 9;
    pub const ULONG: u8 = 10;
    pub const FLOAT: u8 = 11;
    pub const DOUBLE: u8 = 12;
    pub const STRING: u8 = 13;
    pub const VECTOR: u8 = 14;
    pub const OBJECT: u8 = 15;
}

struct Field {
    name: String,
    id: usize,
    /// Position inside of a struct
    offset: usize,
    kind: u8,
    element: u8,
    /// Object or enumeration the value belongs to
    index: Option<usize>,
    default: i64,
    default_real: f64,
}

struct Object {
    name: String,
    is_struct: bool,
    size: usize,
    fields: Vec<Field>,
}

pub struct Schema {
    objects: Vec<Object>,
    enums: Vec<HashMap<i64, String>>,
    enum_names: Vec<String>,
    root: usize,
}

fn long(t: &Table, i: usize) -> i64 {
    t.u64(i, 0) as i64
}

fn short(t: &Table, i: usize) -> usize {
    t.field(i).and_then(|p| t.buf.u16_at(p).ok()).unwrap_or(0) as usize
}

impl Schema {
    pub fn is(d: &[u8]) -> bool {
        d.get(4..8) == Some(b"BFBS")
    }

    pub fn read(d: &[u8]) -> Result<Self> {
        let r = flat::root(d)?;
        let field = |f: Table| {
            let t = f.table(1)?;
            Some(Field {
                name: f.str(0)?.to_owned(),
                id: short(&f, 2),
                offset: short(&f, 3),
                kind: t.u8(0, 0),
                element: t.u8(1, 0),
                index: usize::try_from(t.i32(2, -1)).ok(),
                default: long(&f, 4),
                default_real: f.field(5).and_then(|p| d.u64_at(p).ok()).map_or(0.0, f64::from_bits),
            })
        };
        let object = |o: Table| {
            let mut fields: Vec<Field> = o.vec(1).tables().filter_map(field).collect();
            fields.sort_by_key(|f| f.id);
            Object { name: o.str(0).unwrap_or_default().to_owned(), is_struct: o.u8(2, 0) != 0, size: o.u32(4, 0) as usize, fields }
        };
        let objects: Vec<Object> = r.vec(0).tables().map(object).collect();
        let values = |e: Table| e.vec(1).tables().filter_map(|v| Some((long(&v, 1), v.str(0)?.to_owned()))).collect();
        let name = r.table(4).and_then(|t| t.str(0)).context("no root type")?;
        let root = objects.iter().position(|o| o.name == name).context("root type")?;
        let enum_names = r.vec(1).tables().map(|e| e.str(0).unwrap_or_default().to_owned()).collect();
        Ok(Self { objects, enums: r.vec(1).tables().map(values).collect(), enum_names, root })
    }

    /// Name of the type of the whole file
    pub fn root_name(&self) -> &str {
        &self.objects[self.root].name
    }
}

/// One table or struct of a file with its schema
#[derive(Clone, Copy)]
pub struct Row<'a> {
    schema: &'a Schema,
    object: usize,
    at: Table<'a>,
}

impl<'a> Row<'a> {
    pub fn root(schema: &'a Schema, data: &'a [u8]) -> Result<Self> {
        Ok(Self { schema, object: schema.root, at: flat::root(data)? })
    }

    fn field(&self, name: &str) -> Option<&'a Field> {
        self.schema.objects.get(self.object)?.fields.iter().find(|f| f.name.eq_ignore_ascii_case(name))
    }

    fn position(&self, f: &Field) -> Option<usize> {
        if self.schema.objects.get(self.object)?.is_struct { Some(self.at.pos + f.offset) } else { self.at.field(f.id) }
    }

    pub fn has(&self, name: &str) -> bool {
        self.field(name).is_some()
    }

    fn number(&self, f: &Field) -> Value {
        let position = self.position(f);
        match (position, f.kind) {
            (Some(p), _) => scalar(self.at.buf, p, f.kind),
            (None, kind::FLOAT | kind::DOUBLE) => json!(f.default_real),
            (None, kind::BOOL) => json!(f.default != 0),
            (None, _) => json!(f.default),
        }
    }

    /// Whole numbers and yes or no
    pub fn int(&self, name: &str) -> i64 {
        self.field(name).map_or(0, |f| match self.number(f) {
            Value::Bool(b) => b.into(),
            v => v.as_i64().or_else(|| v.as_u64().map(|v| v as i64)).unwrap_or(0),
        })
    }

    pub fn flag(&self, name: &str) -> bool {
        self.int(name) != 0
    }

    pub fn float(&self, name: &str) -> f64 {
        self.field(name).and_then(|f| self.number(f).as_f64()).unwrap_or(0.0)
    }

    /// Text that is not empty
    pub fn text(&self, name: &str) -> Option<&'a str> {
        let f = self.field(name).filter(|f| f.kind == kind::STRING)?;
        string(self.at.buf, self.position(f)?).filter(|s| !s.is_empty())
    }

    /// Name of the value of an enumeration
    pub fn word(&self, name: &str) -> Option<&'a str> {
        let f = self.field(name)?;
        self.schema.enums.get(f.index?)?.get(&self.int(name)).map(String::as_str)
    }

    pub fn row(&self, name: &str) -> Option<Row<'a>> {
        let f = self.field(name).filter(|f| f.kind == kind::OBJECT)?;
        self.below(f.index?, self.position(f)?)
    }

    fn below(&self, object: usize, p: usize) -> Option<Row<'a>> {
        let buf = self.at.buf;
        let pos = if self.schema.objects.get(object)?.is_struct { p } else { p + buf.u32_at(p).ok()? as usize };
        Some(Row { schema: self.schema, object, at: Table { buf, pos } })
    }

    /// Position of the first element and their count
    fn list(&self, f: &Field) -> Option<(usize, usize)> {
        let p = self.position(f).filter(|_| f.kind == kind::VECTOR)?;
        let pos = p + self.at.buf.u32_at(p).ok()? as usize;
        let count = self.at.buf.u32_at(pos).ok()? as usize;
        (count <= self.at.buf.len()).then_some((pos + 4, count))
    }

    pub fn rows(&self, name: &str) -> Vec<Row<'a>> {
        let Some((f, (pos, count))) = self.field(name).filter(|f| f.element == kind::OBJECT).and_then(|f| Some((f, self.list(f)?))) else {
            return Vec::new();
        };
        let Some(object) = f.index else { return Vec::new() };
        let step = self.schema.objects.get(object).map_or(4, |o| if o.is_struct { o.size } else { 4 });
        (0..count).filter_map(|i| self.below(object, pos + step * i)).collect()
    }

    pub fn ints(&self, name: &str) -> Vec<i64> {
        let Some((f, (pos, count))) = self.field(name).and_then(|f| Some((f, self.list(f)?))) else { return Vec::new() };
        let Some(size) = size(f.element) else { return Vec::new() };
        (0..count).filter_map(|i| scalar(self.at.buf, pos + size * i, f.element).as_i64()).collect()
    }

    pub fn texts(&self, name: &str) -> Vec<&'a str> {
        let Some((pos, count)) = self.field(name).filter(|f| f.element == kind::STRING).and_then(|f| self.list(f)) else { return Vec::new() };
        (0..count).filter_map(|i| string(self.at.buf, pos + 4 * i)).collect()
    }

    /// Names of all fields in their order
    pub fn names(&self) -> impl Iterator<Item = &'a str> {
        self.schema.objects.get(self.object).into_iter().flat_map(|o| o.fields.iter().map(|f| f.name.as_str()))
    }

    /// Everything in it, with the names of enumerations. Fields that are not
    /// stored have their default value.
    pub fn json(&self) -> Value {
        let mut out = Map::new();
        for f in self.schema.objects.get(self.object).iter().flat_map(|o| &o.fields) {
            let v = match f.kind {
                kind::STRING => json!(self.text(&f.name)),
                kind::OBJECT => self.row(&f.name).map_or(Value::Null, |r| r.json()),
                kind::VECTOR if f.element == kind::OBJECT => self.rows(&f.name).iter().map(Row::json).collect(),
                kind::VECTOR if f.element == kind::STRING => json!(self.texts(&f.name)),
                kind::VECTOR => self.numbers(f),
                _ => self.word(&f.name).map_or_else(|| self.number(f), |w| json!(w)),
            };
            out.insert(f.name.clone(), v);
        }
        Value::Object(out)
    }

    fn numbers(&self, f: &Field) -> Value {
        let (Some((pos, count)), Some(size)) = (self.list(f), size(f.element)) else { return json!([]) };
        (0..count).map(|i| scalar(self.at.buf, pos + size * i, f.element)).collect()
    }
}

fn string(buf: &[u8], p: usize) -> Option<&str> {
    let s = p + buf.u32_at(p).ok()? as usize;
    std::str::from_utf8(buf.sub(s + 4, buf.u32_at(s).ok()? as usize).ok()?).ok()
}

fn size(kind: u8) -> Option<usize> {
    Some(match kind {
        1..=kind::UBYTE => 1,
        kind::SHORT | kind::USHORT => 2,
        kind::INT | kind::UINT | kind::FLOAT => 4,
        kind::LONG | kind::ULONG | kind::DOUBLE => 8,
        _ => return None,
    })
}

fn scalar(b: &[u8], p: usize, kind: u8) -> Value {
    let get = || -> Result<Value> {
        Ok(match kind {
            kind::BOOL => json!(b.u8_at(p)? != 0),
            kind::BYTE => json!(b.u8_at(p)? as i8),
            1 | kind::UBYTE => json!(b.u8_at(p)?),
            kind::SHORT => json!(b.i16_at(p)?),
            kind::USHORT => json!(b.u16_at(p)?),
            kind::INT => json!(b.i32_at(p)?),
            kind::UINT => json!(b.u32_at(p)?),
            kind::LONG => json!(b.u64_at(p)? as i64),
            kind::ULONG => json!(b.u64_at(p)?),
            kind::FLOAT => json!(b.f32_at(p)?),
            kind::DOUBLE => json!(f64::from_bits(b.u64_at(p)?)),
            _ => Value::Null,
        })
    };
    get().unwrap_or(Value::Null)
}

/// A file with its schema
pub struct Sheet {
    schema: Schema,
    data: Arc<Vec<u8>>,
    /// Hash of the path of the file
    pub hash: u64,
}

impl Sheet {
    pub fn root(&self) -> Option<Row<'_>> {
        Row::root(&self.schema, &self.data).ok()
    }

    /// Enumerations by name with their values in order
    pub fn enums(&self) -> Vec<(&str, Vec<(i64, &str)>)> {
        self.schema.enum_names.iter().zip(&self.schema.enums).map(|(name, e)| {
            let mut l: Vec<(i64, &str)> = e.iter().map(|(n, w)| (*n, w.as_str())).collect();
            l.sort();
            (name.as_str(), l)
        }).collect()
    }

    /// The rows of a file that is only a list
    pub fn rows(&self) -> Vec<Row<'_>> {
        self.root().map(|r| r.rows("values")).unwrap_or_default()
    }
}

/// All files with a schema, by the type of their contents
pub struct Sheets {
    found: HashMap<String, Vec<(Arc<Vec<u8>>, u64)>>,
}

impl Sheets {
    /// Looks into the packs whose name is `wanted`.
    pub fn find(fs: &Trpfs, wanted: impl Fn(&str) -> bool + Sync) -> Self {
        let packs: Vec<u32> = (0..fs.packs.len() as u32).filter(|p| wanted(&fs.packs[*p as usize].name)).collect();
        let list: Vec<(String, Arc<Vec<u8>>, u64)> = packs.into_par_iter().flat_map_iter(|p| {
            let files = fs.unpack(p).unwrap_or_default();
            let schemas = files.iter().filter(|(_, d)| Schema::is(d));
            schemas.filter_map(|(h, d)| {
                let name = flat::root(d).ok()?.table(4)?.str(0)?.to_owned();
                Some((name, d.clone(), other_ending(*h, ".bfbs", ".bin")))
            }).collect::<Vec<_>>()
        }).collect();
        let mut found: HashMap<String, Vec<(Arc<Vec<u8>>, u64)>> = HashMap::new();
        for (name, schema, hash) in list {
            found.entry(name).or_default().push((schema, hash));
        }
        found.values_mut().for_each(|l| l.sort_by_key(|e| e.1));
        Self { found }
    }

    /// Names of the types there are
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.found.keys().map(String::as_str)
    }

    /// All files of a type
    pub fn all(&self, fs: &Trpfs, name: &str) -> Vec<Sheet> {
        let load = |(schema, hash): &(Arc<Vec<u8>>, u64)| {
            Some(Sheet { schema: Schema::read(schema).ok()?, data: fs.read_hash(*hash).ok()?, hash: *hash })
        };
        self.found.get(name).into_iter().flatten().filter_map(load).collect()
    }

    /// The only file of a type, or the first one
    pub fn one(&self, fs: &Trpfs, name: &str) -> Option<Sheet> {
        self.all(fs, name).into_iter().next()
    }
}

#[cfg(test)]
mod tests {
    use super::super::flat::build::{V, file};
    use super::*;

    fn ty(kind: u8, element: u8, index: i32) -> V {
        V::Table(vec![V::U8(kind), V::U8(element), V::I32(index)])
    }

    fn field(name: &str, id: u16, kind: V, default: i64) -> V {
        V::Table(vec![V::text(name), kind, V::U16(id), V::U16(4 * id), V::U64(default as u64)])
    }

    fn schema() -> Vec<u8> {
        let point = V::Table(vec![
            V::text("Point"), V::List(vec![field("x", 0, ty(kind::FLOAT, 0, -1), 0), field("z", 1, ty(kind::FLOAT, 0, -1), 0)]), V::U8(1), V::I32(4), V::I32(8),
        ]);
        let row = V::Table(vec![V::text("Row"), V::List(vec![
            field("name", 0, ty(kind::STRING, 0, -1), 0), field("level", 1, ty(kind::INT, 0, -1), 5),
            field("kind", 2, ty(kind::USHORT, 0, 0), 0), field("spots", 3, ty(kind::VECTOR, kind::OBJECT, 0), 0),
        ])]);
        let all = V::Table(vec![V::text("RowArray"), V::List(vec![field("values", 0, ty(kind::VECTOR, kind::OBJECT, 1), 0)])]);
        let kinds = V::Table(vec![V::text("Kind"), V::List(vec![
            V::Table(vec![V::text("GRASS"), V::U64(0)]), V::Table(vec![V::text("WATER"), V::U64(3)]),
        ])]);
        file(&V::Table(vec![V::List(vec![point, row, all]), V::List(vec![kinds]), V::None, V::None, V::Table(vec![V::text("RowArray")])]))
    }

    #[test]
    fn rows_go_by_the_names_of_the_schema() {
        let schema = Schema::read(&schema()).unwrap();
        assert_eq!(schema.root_name(), "RowArray");
        let point = |x: f32, z: f32| V::Struct([x.to_le_bytes(), z.to_le_bytes()].concat());
        let first = V::Table(vec![V::text("a"), V::I32(-7), V::U16(3), V::List(vec![point(1.0, 2.5), point(3.0, 4.0)])]);
        let data = file(&V::Table(vec![V::List(vec![first, V::Table(vec![V::text("b")])])]));
        let rows = Row::root(&schema, &data).unwrap().rows("values");
        assert_eq!((rows[0].text("name"), rows[0].int("LEVEL"), rows[0].word("kind")), (Some("a"), -7, Some("WATER")));
        assert_eq!(rows[0].rows("spots").iter().map(|p| p.float("z")).collect::<Vec<_>>(), [2.5, 4.0]);
        // What is missing has the default of the schema.
        assert_eq!(rows[1].json(), json!({"name": "b", "level": 5, "kind": "GRASS", "spots": []}));
        assert!(rows[1].text("nothing").is_none() && !rows[1].has("nothing"));
    }

    #[test]
    fn damaged_files_are_no_schema() {
        assert!(Schema::read(&[0; 12]).is_err());
        let d = schema();
        for n in (0..d.len()).step_by(7) {
            _ = Schema::read(&d[..n]);
        }
    }
}
