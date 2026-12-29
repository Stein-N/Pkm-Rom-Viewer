//! Objects described by type trees, read without knowing their classes.

use crate::bytes::Bytes;
use anyhow::{Context, Result, bail, ensure};
use std::sync::Arc;

/// Names of types and fields that files refer to by their place in this list
const COMMON: &str = "AABB\0AnimationClip\0AnimationCurve\0AnimationState\0Array\0Base\0BitField\0bitset\0bool\0char\0ColorRGBA\0Component\0\
data\0deque\0double\0dynamic_array\0FastPropertyName\0first\0float\0Font\0GameObject\0Generic Mono\0GradientNEW\0GUID\0GUIStyle\0int\0list\0\
long long\0map\0Matrix4x4f\0MdFour\0MonoBehaviour\0MonoScript\0m_ByteSize\0m_Curve\0m_EditorClassIdentifier\0m_EditorHideFlags\0m_Enabled\0\
m_ExtensionPtr\0m_GameObject\0m_Index\0m_IsArray\0m_IsStatic\0m_MetaFlag\0m_Name\0m_ObjectHideFlags\0m_PrefabInternal\0m_PrefabParentObject\0\
m_Script\0m_StaticEditorFlags\0m_Type\0m_Version\0Object\0pair\0PPtr<Component>\0PPtr<GameObject>\0PPtr<Material>\0PPtr<MonoBehaviour>\0\
PPtr<MonoScript>\0PPtr<Object>\0PPtr<Prefab>\0PPtr<Sprite>\0PPtr<TextAsset>\0PPtr<Texture>\0PPtr<Texture2D>\0PPtr<Transform>\0Prefab\0\
Quaternionf\0Rectf\0RectInt\0RectOffset\0second\0set\0short\0size\0SInt16\0SInt32\0SInt64\0SInt8\0staticvector\0string\0TextAsset\0TextMesh\0\
Texture\0Texture2D\0Transform\0TypelessData\0UInt16\0UInt32\0UInt64\0UInt8\0unsigned int\0unsigned long long\0unsigned short\0vector\0Vector2f\0\
Vector3f\0Vector4f\0m_ScriptingClassIdentifier\0Gradient\0Type*\0int2_storage\0int3_storage\0BoundsInt\0m_CorrespondingSourceObject\0\
m_PrefabInstance\0m_PrefabAsset\0FileSize\0Hash128\0";

/// Padding to four bytes follows the field.
const ALIGN: u32 = 0x4000;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Shape {
    /// Integer of a size, with sign or without
    Int(usize, bool),
    Float,
    Double,
    Text,
    Array,
    Struct,
}

#[derive(Debug)]
struct Field {
    level: u8,
    shape: Shape,
    name: Arc<str>,
    align: bool,
    /// Index behind the last field inside of this one
    end: usize,
}

/// Fields of a class in the order of the data, nested by their level
#[derive(Debug)]
pub struct Tree(Vec<Field>);

/// Size of one field in the file
pub(super) const NODE: usize = 32;

impl Tree {
    pub fn parse(nodes: &[u8], names: &[u8]) -> Result<Self> {
        let name = |at: u32| -> Result<Arc<str>> {
            let (list, at) = if at >> 31 == 1 { (COMMON.as_bytes(), at & 0x7FFF_FFFF) } else { (names, at) };
            Ok(super::bundle::text(list, at as usize)?.0.into())
        };
        let mut out: Vec<Field> = Vec::new();
        for n in nodes.chunks_exact(NODE) {
            let (kind, flags) = (name(n.u32_at(4)?)?, n.u32_at(20)?);
            let shape = match &*kind {
                _ if n[3] & 1 != 0 => Shape::Array,
                "SInt8" => Shape::Int(1, true),
                "UInt8" | "char" | "bool" => Shape::Int(1, false),
                "short" | "SInt16" => Shape::Int(2, true),
                "unsigned short" | "UInt16" => Shape::Int(2, false),
                "int" | "SInt32" => Shape::Int(4, true),
                "unsigned int" | "UInt32" | "Type*" => Shape::Int(4, false),
                "long long" | "SInt64" | "unsigned long long" | "UInt64" | "FileSize" => Shape::Int(8, true),
                "float" => Shape::Float,
                "double" => Shape::Double,
                "string" => Shape::Text,
                _ => Shape::Struct,
            };
            out.push(Field { level: n[2], shape, name: name(n.u32_at(8)?)?, align: flags & ALIGN != 0, end: 0 });
        }
        for i in 0..out.len() {
            out[i].end = (i + 1..out.len()).find(|k| out[*k].level <= out[i].level).unwrap_or(out.len());
        }
        ensure!(out.first().is_some_and(|f| f.end == out.len()), "type tree without a root");
        Ok(Self(out))
    }

    pub fn read(&self, d: &[u8]) -> Result<Value> {
        let mut at = 0;
        self.value(d, &mut at, 0)
    }

    fn children(&self, i: usize) -> impl Iterator<Item = usize> {
        let end = self.0[i].end;
        std::iter::successors(Some(i + 1).filter(|k| *k < end), move |k| Some(self.0[*k].end).filter(|k| *k < end))
    }

    fn value(&self, d: &[u8], at: &mut usize, i: usize) -> Result<Value> {
        let f = &self.0[i];
        let take = |at: &mut usize, n: usize| -> Result<usize> {
            d.sub(*at, n)?;
            *at += n;
            Ok(*at - n)
        };
        let mut align = f.align;
        let out = match f.shape {
            Shape::Int(size, signed) => {
                let p = take(at, size)?;
                Value::Int(match (size, signed) {
                    (1, true) => d[p] as i8 as i64,
                    (1, false) => d[p] as i64,
                    (2, true) => d.i16_at(p)? as i64,
                    (2, false) => d.u16_at(p)? as i64,
                    (4, true) => d.i32_at(p)? as i64,
                    (4, false) => d.u32_at(p)? as i64,
                    _ => d.u64_at(p)? as i64,
                })
            }
            Shape::Float => Value::Float(d.f32_at(take(at, 4)?)?),
            Shape::Double => Value::Float(f64::from_bits(d.u64_at(take(at, 8)?)?) as f32),
            Shape::Text => {
                let n = d.u32_at(take(at, 4)?)? as usize;
                let p = take(at, n)?;
                // The array inside carries the alignment.
                align |= self.children(i).any(|k| self.0[k].align);
                Value::Text(String::from_utf8_lossy(&d[p..p + n]).into_owned())
            }
            Shape::Array => self.array(d, at, i)?,
            Shape::Struct => {
                let mut fields = Vec::new();
                for k in self.children(i) {
                    fields.push((self.0[k].name.clone(), self.value(d, at, k)?));
                }
                // Vectors, maps and the like only wrap their array.
                if fields.len() == 1 && &*fields[0].0 == "Array" { fields.remove(0).1 } else { Value::Struct(fields) }
            }
        };
        if align {
            *at = at.next_multiple_of(4);
        }
        Ok(out)
    }

    fn array(&self, d: &[u8], at: &mut usize, i: usize) -> Result<Value> {
        let mut parts = self.children(i);
        let (_, Some(item)) = (parts.next(), parts.next()) else { bail!("array without content") };
        let n = d.u32_at(*at)? as usize;
        *at += 4;
        let f = &self.0[item];
        let plain = |size: usize| d.sub(*at, n.checked_mul(size).context("array size")?);
        let (out, size) = match f.shape {
            _ if f.align => (None, 0),
            Shape::Int(1, _) => (Some(Value::Bytes(plain(1)?.to_vec())), 1),
            Shape::Int(2, signed) => {
                let read = |b: &[u8; 2]| if signed { i16::from_le_bytes(*b) as i32 as u32 } else { u16::from_le_bytes(*b) as u32 };
                (Some(Value::Ints(plain(2)?.as_chunks().0.iter().map(read).collect())), 2)
            }
            Shape::Int(4, _) => (Some(Value::Ints(plain(4)?.as_chunks().0.iter().map(|b| u32::from_le_bytes(*b)).collect())), 4),
            Shape::Float => (Some(Value::Floats(plain(4)?.as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)).collect())), 4),
            _ => (None, 0),
        };
        if let Some(out) = out {
            *at += n * size;
            return Ok(out);
        }
        // Every item takes at least a byte, so damaged counts end here.
        ensure!(n <= d.len().saturating_sub(*at), "array of {n} items is too long");
        (0..n).map(|_| self.value(d, at, item)).collect::<Result<_>>().map(Value::List)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Int(i64),
    Float(f32),
    Text(String),
    Bytes(Vec<u8>),
    Ints(Vec<u32>),
    Floats(Vec<f32>),
    List(Vec<Value>),
    Struct(Vec<(Arc<str>, Value)>),
}

static NOTHING: Value = Value::List(Vec::new());

/// A list of whole numbers, however it is stored
pub fn numbers(v: &Value) -> Vec<i64> {
    match v {
        Value::Ints(l) => l.iter().map(|n| i64::from(*n)).collect(),
        Value::List(l) => l.iter().map(Value::int).collect(),
        _ => Vec::new(),
    }
}

/// Missing fields read as zero or empty, as they would by default in Unity.
impl Value {
    pub fn has(&self, name: &str) -> bool {
        matches!(self, Self::Struct(f) if f.iter().any(|f| &*f.0 == name))
    }

    /// A field, or one further inside: `get("m_Shapes.shapes")`
    pub fn get(&self, path: &str) -> &Value {
        path.split('.').fold(self, |v, name| match v {
            Self::Struct(f) => f.iter().find(|f| &*f.0 == name).map_or(&NOTHING, |f| &f.1),
            _ => &NOTHING,
        })
    }

    pub fn int(&self) -> i64 {
        match self {
            Self::Int(v) => *v,
            Self::Float(v) => *v as i64,
            _ => 0,
        }
    }
    pub fn size(&self) -> usize {
        usize::try_from(self.int()).unwrap_or(0)
    }
    pub fn flag(&self) -> bool {
        self.int() != 0
    }
    pub fn float(&self) -> f32 {
        match self {
            Self::Int(v) => *v as f32,
            Self::Float(v) => *v,
            _ => 0.0,
        }
    }
    pub fn text(&self) -> &str {
        if let Self::Text(t) = self { t } else { "" }
    }
    pub fn bytes(&self) -> &[u8] {
        if let Self::Bytes(b) = self { b } else { &[] }
    }
    pub fn ints(&self) -> &[u32] {
        if let Self::Ints(v) = self { v } else { &[] }
    }
    pub fn floats(&self) -> &[f32] {
        if let Self::Floats(v) = self { v } else { &[] }
    }
    pub fn list(&self) -> &[Value] {
        if let Self::List(v) = self { v } else { &[] }
    }
    /// Fields of a structure as numbers: vectors, colors and the like
    pub fn vector<const N: usize>(&self) -> [f32; N] {
        let Self::Struct(f) = self else { return [0.0; N] };
        std::array::from_fn(|i| f.get(i).map_or(0.0, |f| f.1.float()))
    }
    /// Key and value of the entries of a map
    pub fn pairs(&self) -> impl Iterator<Item = (&Value, &Value)> {
        self.list().iter().map(|p| (p.get("first"), p.get("second")))
    }

    /// For looking at unknown objects; lists are cut after `longest` items
    pub fn json(&self, longest: usize) -> serde_json::Value {
        use serde_json::Value as Json;
        match self {
            Self::Int(v) => (*v).into(),
            Self::Float(v) => (*v).into(),
            Self::Text(v) => v.as_str().into(),
            Self::Bytes(v) => format!("{} bytes {:?}", v.len(), &v[..v.len().min(longest)]).into(),
            Self::Ints(v) => v.iter().take(longest).map(|v| Json::from(*v)).collect(),
            Self::Floats(v) => v.iter().take(longest).map(|v| Json::from(*v)).collect(),
            Self::List(v) => v.iter().take(longest).map(|v| v.json(longest)).collect(),
            Self::Struct(f) => Json::Object(f.iter().map(|(name, v)| (name.to_string(), v.json(longest))).collect()),
        }
    }
}
