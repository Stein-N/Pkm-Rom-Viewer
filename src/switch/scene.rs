//! Objects of a scene file (TRSCN) with their place, components and settings.
//!
//! An entry holds the name of its type, its data as a nested buffer and its
//! children. Copies of a template keep both one level deeper.

use super::flat::{self, Table};
use crate::bytes::Bytes;
use glam::{EulerRot, Mat4, Quat, Vec3};
use serde_json::{Map, Value, json};

/// Kinds of values in a property sheet
mod kind {
    pub const WHOLE: u8 = 1;
    pub const REAL: u8 = 2;
    pub const TEXT: u8 = 3;
    /// Name of the value of an enumeration
    pub const CHOICE: u8 = 7;
    pub const LIST: u8 = 8;
    pub const GROUP: u8 = 9;
}

#[derive(Clone, Copy)]
pub struct Entry<'a> {
    pub kind: &'a str,
    pub data: Table<'a>,
    /// Name of this copy of a template
    own_name: Option<&'a str>,
    /// Template it is a copy of
    pub template: Option<&'a str>,
    at: Table<'a>,
}

impl<'a> Entry<'a> {
    fn read(t: Table<'a>) -> Option<Self> {
        let (kind, data) = (t.str(0)?, flat::root(t.vec(1).bytes()).ok()?);
        if kind == "trinity_ObjectTemplate" {
            let inner = flat::root(data.vec(5).bytes()).ok()?;
            return Some(Self { kind: data.str(4)?, data: inner, own_name: data.str(0), template: data.str(1), at: t });
        }
        Some(Self { kind, data, own_name: None, template: None, at: t })
    }

    pub fn name(&self) -> &'a str {
        self.own_name.or(self.data.str(0)).unwrap_or_default()
    }

    pub fn children(&self) -> impl Iterator<Item = Entry<'a>> {
        self.at.vec(2).tables().filter_map(Entry::read)
    }

    /// Whether it has a place of its own instead of describing its parent
    pub fn is_object(&self) -> bool {
        matches!(self.kind, "trinity_SceneObject" | "trinity_ScenePoint")
    }

    /// Whether its place is an offset from its parent. Otherwise it is final,
    /// although the object lies below another one.
    pub fn is_relative(&self) -> bool {
        self.data.u8(if self.kind == "trinity_ScenePoint" { 2 } else { 3 }, 0) != 0
    }

    /// Final place of an object, or that of its parent for its parts
    pub fn place(&self, parent: Mat4) -> Mat4 {
        match self.is_object() {
            true if self.is_relative() => parent * self.local(),
            true => self.local(),
            false => parent,
        }
    }

    /// Place as it is stored
    pub fn local(&self) -> Mat4 {
        match self.kind {
            "trinity_SceneObject" => self.data.table(1).map_or(Mat4::IDENTITY, |t| transform(&t)),
            "trinity_ScenePoint" => Mat4::from_translation(self.data.floats(1).unwrap_or_default().into()),
            _ => Mat4::IDENTITY,
        }
    }

    pub fn component(&self, kind: &str) -> Option<Table<'a>> {
        self.children().find(|c| c.kind == kind).map(|c| c.data)
    }

    /// Property sheets: name and settings
    pub fn sheets(&self) -> Vec<(&'a str, Value)> {
        self.children().filter(|c| c.kind == "trinity_PropertySheet").map(|c| (c.data.str(0).unwrap_or_default(), settings(&c.data))).collect()
    }
}

/// Entries of a scene, or none if the file is something else
pub fn entries(d: &[u8]) -> impl Iterator<Item = Entry<'_>> {
    flat::root(d).ok().into_iter().flat_map(|r| r.vec(4).tables()).filter_map(Entry::read)
}

/// Name of a scene file
pub fn name(d: &[u8]) -> Option<&str> {
    let r = flat::root(d).ok()?;
    // Entries are components of the engine or the game, or other scenes.
    let known = |k: &&str| ["trinity_", "ti_", "pe_"].iter().any(|p| k.starts_with(p)) || *k == "SubScene";
    r.vec(4).table(0)?.str(0).filter(known)?;
    r.str(0)
}

/// Names of the scenes that a scene includes
pub fn included(d: &[u8]) -> Vec<&str> {
    fn walk<'a>(t: &Table<'a>, out: &mut Vec<&'a str>) {
        if t.str(0) == Some("SubScene") {
            let path = flat::root(t.vec(1).bytes()).ok().and_then(|d| d.str(0));
            out.extend(path.map(|p| p.rsplit('/').next().unwrap_or(p)).and_then(|p| p.rsplit_once('.')).map(|p| p.0));
        }
        t.vec(2).tables().for_each(|c| walk(&c, out));
    }
    let mut out = Vec::new();
    if let Ok(r) = flat::root(d) {
        r.vec(4).tables().for_each(|t| walk(&t, &mut out));
    }
    out
}

/// Calls `f` for all entries that have a place, parents first, with the final
/// place and the names of the objects above.
pub fn walk<'a>(list: impl Iterator<Item = Entry<'a>>, parent: Mat4, above: &mut Vec<&'a str>, f: &mut impl FnMut(&Entry<'a>, Mat4, &[&'a str])) {
    for e in list {
        let here = e.place(parent);
        if e.is_object() {
            f(&e, here, above);
        }
        above.push(e.name());
        walk(e.children(), here, above, f);
        above.pop();
    }
}

/// Scale, turns around the three axes in radians, and position
pub fn transform(t: &Table) -> Mat4 {
    placed(t.floats(0).unwrap_or([1.0; 3]), t.floats(1).unwrap_or_default(), t.floats(2).unwrap_or_default())
}

/// The scenes come from Unity, which turns around z first, then x, then y.
pub fn placed(scale: [f32; 3], [x, y, z]: [f32; 3], at: [f32; 3]) -> Mat4 {
    Mat4::from_scale_rotation_translation(scale.into(), Quat::from_euler(EulerRot::YXZ, y, x, z), at.into())
}

/// Turn around the vertical axis in degrees, 0 looks along +z
pub fn heading(m: &Mat4) -> f32 {
    let ahead = m.transform_vector3(Vec3::Z);
    let turn = ahead.x.atan2(ahead.z).to_degrees();
    // The same direction always has the same number.
    if turn < -0.005 { turn + 360.0 } else { turn.max(0.0) }
}

/// The settings of a property sheet by name
fn settings(sheet: &Table) -> Value {
    let mut out = Map::new();
    for group in sheet.vec(2).tables() {
        out.extend(properties(&group));
    }
    Value::Object(out)
}

fn properties(group: &Table) -> Map<String, Value> {
    group.vec(0).tables().filter_map(|p| Some((p.str(0)?.to_owned(), value(p.u8(1, 0), &p.table(2)?)))).collect()
}

fn value(kind: u8, t: &Table) -> Value {
    match kind {
        kind::WHOLE => json!(t.field(0).and_then(|p| t.buf.u64_at(p).ok()).unwrap_or(0) as i64),
        kind::REAL => json!(t.field(0).and_then(|p| t.buf.u64_at(p).ok()).map_or(0.0, f64::from_bits)),
        kind::TEXT | kind::CHOICE => json!(t.str(0).unwrap_or_default()),
        kind::GROUP => Value::Object(properties(t)),
        // Kinds and values lie next to each other.
        kind::LIST => {
            let (kinds, values) = (t.vec(0), t.vec(1));
            (0..kinds.len.min(values.len)).filter_map(|i| Some(value(kinds.u8(i), &values.table(i)?))).collect()
        }
        // Something the games are not known to use
        k => json!(format!("kind {k}")),
    }
}

#[cfg(test)]
mod tests {
    use super::super::flat::build::{V, file};
    use super::*;

    fn entry(kind: &str, data: V, children: Vec<V>) -> V {
        let bytes = file(&data).into_iter().map(V::U8).collect();
        V::Table(vec![V::text(kind), V::List(bytes), V::List(children)])
    }

    fn property(name: &str, kind: u8, value: V) -> V {
        V::Table(vec![V::text(name), V::U8(kind), V::Table(vec![value])])
    }

    #[test]
    fn scenes_name_what_they_include() {
        let sub = |p: &str| entry("SubScene", V::Table(vec![V::text(p)]), vec![]);
        let d = file(&V::Table(vec![V::text("list"), V::None, V::None, V::None, V::List(vec![sub("../a_/a_1.trscn"), entry("ti_X", V::Table(vec![V::text("x")]), vec![sub("b.trsog")])])]));
        assert_eq!(included(&d), ["a_1", "b"]);
    }

    #[test]
    fn objects_have_places_and_settings() {
        let sheet = V::Table(vec![V::text("item"), V::None, V::List(vec![V::Table(vec![V::List(vec![
            property("number", 1, V::U64(24)),
            property("size", 2, V::U64(1.5f64.to_bits())),
            property("offset", 9, V::List(vec![property("tag", 3, V::text("a"))])),
            V::Table(vec![V::text("case"), V::U8(8), V::Table(vec![V::List(vec![V::U8(3), V::U8(1)]), V::List(vec![V::Table(vec![V::text("b")]), V::Table(vec![V::U64(2)])])])]),
        ])])])]);
        let floats = |v: [f32; 3]| V::Struct(v.iter().flat_map(|v| v.to_le_bytes()).collect());
        let place = V::Table(vec![floats([1.0; 3]), floats([0.0, std::f32::consts::FRAC_PI_2, 0.0]), floats([5.0, 1.0, 2.0])]);
        let point = entry("trinity_ScenePoint", V::Table(vec![V::text("point"), floats([0.0, 0.0, 3.0]), V::U8(1)]), vec![]);
        // Below the same object, but at a place of its own
        let own = entry("trinity_ScenePoint", V::Table(vec![V::text("own"), floats([6.0, 1.0, 3.0])]), vec![]);
        let object = entry("trinity_SceneObject", V::Table(vec![V::text("ball"), place]), vec![entry("trinity_PropertySheet", sheet, vec![]), point, own]);
        let d = file(&V::Table(vec![V::text("scene"), V::None, V::None, V::None, V::List(vec![object])]));

        assert_eq!(name(&d), Some("scene"));
        let mut found = Vec::new();
        walk(entries(&d), Mat4::IDENTITY, &mut Vec::new(), &mut |e, m, above| {
            found.push((e.name().to_owned(), m.transform_point3(Vec3::ZERO).round(), heading(&m).round(), above.len(), e.sheets()));
        });
        assert_eq!(found[0].1, Vec3::new(5.0, 1.0, 2.0));
        assert_eq!(found[0].4, [("item", json!({"number": 24, "size": 1.5, "offset": {"tag": "a"}, "case": ["b", 2]}))]);
        // Three ahead of an object that looks along +x
        assert_eq!((found[1].0.as_str(), found[1].1, found[1].2, found[1].3), ("point", Vec3::new(8.0, 1.0, 2.0), 90.0, 1));
        assert_eq!((found[2].0.as_str(), found[2].1, found[2].3), ("own", Vec3::new(6.0, 1.0, 3.0), 1));
    }
}
