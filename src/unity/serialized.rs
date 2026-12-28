//! Serialized files: tables of objects together with the types they have.

use super::bundle::{Bundle, text};
use super::value::{NODE, Tree, Value};
use crate::bytes::Bytes;
use anyhow::{Context, Result, bail, ensure};
use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

/// Numbers of the classes the viewer reads
pub mod class {
    pub const GAME_OBJECT: i32 = 1;
    pub const TRANSFORM: i32 = 4;
    pub const MATERIAL: i32 = 21;
    pub const MESH_RENDERER: i32 = 23;
    pub const TEXTURE: i32 = 28;
    pub const MESH_FILTER: i32 = 33;
    pub const MESH: i32 = 43;
    pub const SHADER: i32 = 48;
    pub const CLIP: i32 = 74;
    pub const AVATAR: i32 = 90;
    pub const CONTROLLER: i32 = 91;
    pub const ANIMATOR: i32 = 95;
    pub const BEHAVIOUR: i32 = 114;
    pub const SKINNED_RENDERER: i32 = 137;
    pub const BUNDLE: i32 = 142;
    pub const SPRITE: i32 = 213;
    pub const OVERRIDES: i32 = 221;
    pub const RECT: i32 = 224;
    pub const ATLAS: i32 = 687078895;
}

struct Type {
    class: i32,
    /// Places of the fields and their names in the file
    tree: Option<(Range<usize>, Range<usize>)>,
    parsed: OnceLock<Option<Arc<Tree>>>,
}

#[derive(Clone, Copy, Debug)]
pub struct Object {
    pub id: i64,
    pub class: i32,
    start: usize,
    len: usize,
    kind: usize,
}

pub struct Serialized {
    data: Vec<u8>,
    types: Vec<Type>,
    pub objects: Vec<Object>,
    /// Names of the files that references with a number above zero point to
    pub externals: Vec<String>,
}

struct Reader<'a> {
    d: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn skip(&mut self, n: usize) -> Result<usize> {
        self.d.sub(self.at, n)?;
        self.at += n;
        Ok(self.at - n)
    }
    fn u8(&mut self) -> Result<u8> {
        self.d.u8_at(self.skip(1)?)
    }
    fn i32(&mut self) -> Result<i32> {
        self.d.i32_at(self.skip(4)?)
    }
    fn count(&mut self) -> Result<usize> {
        let n = self.i32()? as u32 as usize;
        ensure!(n <= self.d.len(), "implausible count {n}");
        Ok(n)
    }
    fn text(&mut self) -> Result<String> {
        let (s, at) = text(self.d, self.at)?;
        self.at = at;
        Ok(s)
    }

    fn kind(&mut self, trees: bool, version: u32, reference: bool) -> Result<Type> {
        let class = self.i32()?;
        self.u8()?;
        let script = self.d.i16_at(self.skip(2)?)?;
        if class == class::BEHAVIOUR || reference && script >= 0 {
            self.skip(16)?;
        }
        self.skip(16)?;
        let mut tree = None;
        if trees {
            let (n, names) = (self.count()?, self.count()?);
            let nodes = self.skip(n.checked_mul(NODE).context("type tree")?)?;
            let at = self.skip(names)?;
            tree = Some((nodes..nodes + n * NODE, at..at + names));
            if version >= 21 {
                if reference {
                    (0..3).try_for_each(|_| self.text().map(drop))?;
                } else {
                    let n = self.count()?;
                    self.skip(4 * n)?;
                }
            }
        }
        Ok(Type { class, tree, parsed: OnceLock::new() })
    }
}

impl Serialized {
    /// Classes in the first file of a bundle, without unpacking the objects
    pub fn classes(bundle: &Bundle) -> Result<BTreeSet<i32>> {
        let node = bundle.nodes.iter().find(|n| !n.name.contains(".res")).context("empty bundle")?;
        let head = bundle.read(node, 0, 48)?;
        let (short, version) = (head.u32_at(0)?.swap_bytes() as usize, head.u32_at(8)?.swap_bytes());
        ensure!((19..=22).contains(&version), "unknown version {version}");
        let (start, size) = if version >= 22 { (48, head.u32_at(20)?.swap_bytes() as usize) } else { (20, short) };
        let data = bundle.read(node, start, size.min(node.len.saturating_sub(start)))?;
        let mut r = Reader { d: &data, at: 0 };
        r.text()?;
        r.i32()?;
        let trees = r.u8()? != 0;
        let n = r.count()?;
        (0..n).map(|_| Ok(r.kind(trees, version, false)?.class)).collect()
    }

    pub fn parse(data: Vec<u8>) -> Result<Self> {
        let be = |at: usize| data.u32_at(at).map(u32::swap_bytes);
        let version = be(8)?;
        // Versions of Unity 2019 and 2020
        if !(19..=22).contains(&version) {
            bail!("Unity-Datei in Version {version} wird nicht unterstützt");
        }
        ensure!(data.u8_at(16)? == 0, "big-endian Unity file");
        let wide = version >= 22;
        let base = if wide { data.u64_at(32)?.swap_bytes() as usize } else { be(12)? as usize };
        let mut r = Reader { d: &data, at: if wide { 48 } else { 20 } };
        r.text()?;
        r.i32()?;
        let trees = r.u8()? != 0;
        let n = r.count()?;
        let types = (0..n).map(|_| r.kind(trees, version, false)).collect::<Result<Vec<_>>>()?;
        let n = r.count()?;
        let mut objects = Vec::with_capacity(n.min(1 << 16));
        for _ in 0..n {
            r.at = r.at.next_multiple_of(4);
            let id = r.d.u64_at(r.skip(8)?)? as i64;
            let start = if wide { r.d.u64_at(r.skip(8)?)? as usize } else { r.i32()? as u32 as usize };
            let (len, kind) = (r.i32()? as u32 as usize, r.i32()? as u32 as usize);
            let class = types.get(kind).context("object without a type")?.class;
            objects.push(Object { id, class, start: base.checked_add(start).context("object place")?, len, kind });
        }
        for _ in 0..r.count()? {
            r.i32()?;
            r.at = r.at.next_multiple_of(4);
            r.skip(8)?;
        }
        let mut externals = Vec::new();
        for _ in 0..r.count()? {
            r.text()?;
            r.skip(20)?;
            let path = r.text()?;
            externals.push(path.rsplit('/').next().unwrap_or(&path).to_lowercase());
        }
        objects.sort_by_key(|o| o.id);
        Ok(Self { data, types, objects, externals })
    }

    pub fn object(&self, id: i64) -> Option<&Object> {
        self.objects.binary_search_by_key(&id, |o| o.id).ok().map(|i| &self.objects[i])
    }

    pub fn of_class(&self, class: i32) -> impl Iterator<Item = &Object> {
        self.objects.iter().filter(move |o| o.class == class)
    }

    fn tree(&self, kind: usize) -> Option<Arc<Tree>> {
        let t = self.types.get(kind)?;
        let parse = || {
            let (nodes, names) = t.tree.clone()?;
            Tree::parse(self.data.get(nodes)?, self.data.get(names)?).ok().map(Arc::new)
        };
        t.parsed.get_or_init(parse).clone()
    }

    pub fn read(&self, o: &Object) -> Result<Value> {
        let tree = self.tree(o.kind).context("Unity-Datei ohne Typbeschreibungen")?;
        tree.read(self.data.sub(o.start, o.len)?).with_context(|| format!("object {} of class {}", o.id, o.class))
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Fields that describe a value, and its data
    fn describe(v: &Value, name: &str, level: u8, nodes: &mut Vec<u8>, names: &mut Vec<u8>, data: &mut Vec<u8>) {
        let mut node = |level: u8, kind: &str, name: &str, array: bool, align: bool, nodes: &mut Vec<u8>| {
            let mut place = |s: &str| {
                let at = names.len() as u32;
                names.extend(s.bytes().chain([0]));
                at
            };
            let (kind, name) = (place(kind), place(name));
            nodes.extend([1, 0, level, array as u8]);
            nodes.extend([kind, name, 0, 0, if align { 0x4000 } else { 0 }, 0, 0].iter().flat_map(|n| n.to_le_bytes()));
        };
        let fill = |data: &mut Vec<u8>| data.resize(data.len().next_multiple_of(4), 0);
        let mut array = |kind: &str, count: usize, bytes: Vec<u8>, nodes: &mut Vec<u8>, data: &mut Vec<u8>| {
            node(level, if kind == "char" { "string" } else { "vector" }, name, false, false, nodes);
            node(level + 1, "Array", "Array", true, true, nodes);
            node(level + 2, "int", "size", false, false, nodes);
            if !kind.is_empty() {
                node(level + 2, kind, "data", false, false, nodes);
            }
            data.extend((count as u32).to_le_bytes());
            data.extend(bytes);
            fill(data);
        };
        match v {
            Value::Text(t) => array("char", t.len(), t.clone().into_bytes(), nodes, data),
            Value::Bytes(b) => array("UInt8", b.len(), b.clone(), nodes, data),
            Value::Ints(l) => array("unsigned int", l.len(), l.iter().flat_map(|n| n.to_le_bytes()).collect(), nodes, data),
            Value::Floats(l) => array("float", l.len(), l.iter().flat_map(|n| n.to_le_bytes()).collect(), nodes, data),
            Value::List(l) if l.is_empty() => array("int", 0, Vec::new(), nodes, data),
            Value::List(l) => {
                array("", l.len(), Vec::new(), nodes, data);
                for (i, v) in l.iter().enumerate() {
                    // All items share the fields of the first one.
                    let mut spare = Vec::new();
                    describe(v, "data", level + 2, if i == 0 { nodes } else { &mut spare }, names, data);
                }
            }
            Value::Int(n) => {
                node(level, "long long", name, false, false, nodes);
                data.extend(n.to_le_bytes());
            }
            Value::Float(f) => {
                node(level, "float", name, false, false, nodes);
                data.extend(f.to_le_bytes());
            }
            Value::Struct(fields) => {
                node(level, "Thing", name, false, false, nodes);
                for (name, v) in fields {
                    describe(v, name, level + 1, nodes, names, data);
                }
            }
        }
    }

    /// A file with some objects: number, class and content
    pub fn pack(objects: &[(i64, i32, Value)], externals: &[&str]) -> Vec<u8> {
        let mut meta = b"2019.4.27f1\0".to_vec();
        meta.extend(38u32.to_le_bytes());
        meta.push(1);
        meta.extend((objects.len() as u32).to_le_bytes());
        let mut all = Vec::new();
        for (_, class, v) in objects {
            let (mut nodes, mut names, mut data) = (Vec::new(), Vec::new(), Vec::new());
            describe(v, "Base", 0, &mut nodes, &mut names, &mut data);
            meta.extend(class.to_le_bytes());
            meta.extend([0, 0xFF, 0xFF]);
            meta.extend(vec![0; if *class == class::BEHAVIOUR { 32 } else { 16 }]);
            meta.extend([(nodes.len() / NODE) as u32, names.len() as u32].iter().flat_map(|n| n.to_le_bytes()));
            meta.extend(nodes);
            meta.extend(names);
            meta.extend(0u32.to_le_bytes());
            all.push(data);
        }
        meta.extend((objects.len() as u32).to_le_bytes());
        let mut at = 0;
        for (i, ((id, ..), data)) in objects.iter().zip(&all).enumerate() {
            meta.resize((meta.len() + 20).next_multiple_of(4) - 20, 0);
            meta.extend(id.to_le_bytes());
            meta.extend([at as u32, data.len() as u32, i as u32].iter().flat_map(|n| n.to_le_bytes()));
            at += data.len();
        }
        meta.extend(0u32.to_le_bytes());
        meta.extend((externals.len() as u32).to_le_bytes());
        for e in externals {
            meta.extend(vec![0; 21]);
            meta.extend(format!("archive:/{e}/{e}\0").bytes());
        }
        let base = 20 + meta.len();
        let mut out: Vec<u8> = [meta.len() as u32, (base + at) as u32, 21, base as u32].iter().flat_map(|n| n.to_be_bytes()).collect();
        out.extend([0; 4]);
        out.extend(meta);
        all.iter().for_each(|d| out.extend(d));
        out
    }

    pub fn thing(fields: Vec<(&str, Value)>) -> Value {
        Value::Struct(fields.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }

    #[test]
    fn objects_describe_themselves() {
        let v = thing(vec![
            ("m_Name", Value::Text("Pikachu".into())),
            ("bytes", Value::Bytes(vec![1, 2, 3])),
            ("numbers", Value::Ints(vec![7, 8])),
            ("inner", thing(vec![("x", Value::Float(1.5)), ("y", Value::Int(-2))])),
            ("list", Value::List(vec![thing(vec![("a", Value::Text("b".into()))]), thing(vec![("a", Value::Text("cde".into()))])])),
            ("empty", Value::List(Vec::new())),
        ]);
        let data = pack(&[(-5, 114, v.clone()), (3, 1, thing(vec![("m_Name", Value::Text("x".into()))]))], &["CAB-Other"]);
        let s = Serialized::parse(data.clone()).unwrap();
        assert_eq!((s.objects.len(), s.externals.as_slice()), (2, &["cab-other".to_owned()][..]));
        let read = s.read(s.object(-5).unwrap()).unwrap();
        assert_eq!(read.get("m_Name").text(), "Pikachu");
        assert_eq!((read.get("bytes").bytes(), read.get("numbers").ints()), (&[1, 2, 3][..], &[7, 8][..]));
        assert_eq!((read.get("inner.x").float(), read.get("inner.y").int()), (1.5, -2));
        assert_eq!(read.get("list").list()[1].get("a").text(), "cde");
        assert_eq!((read.get("missing.field").int(), read.get("empty").list().len(), read.has("inner")), (0, 0, true));
        assert_eq!(s.of_class(1).count(), 1);
        // Damaged files give errors.
        for n in 0..data.len() {
            let _ = Serialized::parse(data[..n].to_vec()).map(|s| s.objects.iter().for_each(|o| drop(s.read(o))));
        }
    }
}
