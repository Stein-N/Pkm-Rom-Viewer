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
