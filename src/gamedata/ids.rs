//! Ids of records that most games number from 1 on.

use serde_json::{Value, json};

/// "move/33", null for zero, which stands for nothing
fn id(kind: &str, n: i64) -> Value {
    if n <= 0 { Value::Null } else { json!(format!("{kind}/{n}")) }
}

pub fn move_id(n: impl Into<i64>) -> Value {
    id("move", n.into())
}

pub fn item_id(n: impl Into<i64>) -> Value {
    id("item", n.into())
}

pub fn ability_id(n: impl Into<i64>) -> Value {
    id("ability", n.into())
}

/// The first type has the number 0.
pub fn type_id(n: u8) -> Value {
    json!(format!("type/{n}"))
}
