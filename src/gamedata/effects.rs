//! What items do, by the numbers that several generations share

use serde_json::{Map, Value, json};

/// How many hit points something restores
pub fn restored_hp(n: i64) -> Value {
    match n {
        253 => json!("quarter"),
        254 => json!("half"),
        255 => json!("all"),
        n => json!(n),
    }
}

/// How often one can use a move again
pub fn restored_pp(n: i64) -> Value {
    if n == 127 { json!("all") } else { json!(n) }
}

/// Gives the usual names to what Scarlet calls differently. `effect` keeps the rest.
pub fn usual(effect: &mut Map<String, Value>, item: &mut Value) {
    let mut take = |key: &str| effect.remove(key).and_then(|v| v.as_i64());
    if let Some(n) = take("recv_power") {
        item["restores_hp"] = restored_hp(n);
    }
    if let Some(n) = take("pp_rcv") {
        item["restores_pp"] = restored_pp(n);
    }
    const CURES: [(&str, &str); 8] = [
        ("recv_sleep", "sleep"), ("recv_poison", "poison"), ("recv_burn", "burn"), ("recv_freeze", "freeze"), ("recv_paralyze", "paralysis"),
        ("recv_confuse", "confusion"), ("recv_nemuke", "drowsiness"), ("recv_tousyou", "frostbite"),
    ];
    let cures: Vec<&str> = CURES.iter().filter(|c| take(c.0).is_some_and(|n| n != 0)).map(|c| c.1).collect();
    if !cures.is_empty() {
        item["cures"] = json!(cures);
    }
    const EFFORT: [(&str, &str); 6] =
        [("status_hp", "hp"), ("status_atk", "attack"), ("status_def", "defense"), ("status_spd", "speed"), ("status_satk", "special_attack"), ("status_sdef", "special_defense")];
    let effort: Map<String, Value> = EFFORT.iter().filter_map(|e| Some((e.1.to_owned(), json!(take(e.0)?)))).collect();
    if !effort.is_empty() {
        item["effort"] = effort.into();
    }
    let friendship = ["friendly1", "friendly2", "friendly3"].map(|k| take(k).unwrap_or(0));
    if friendship != [0; 3] {
        item["friendship_change"] = json!(friendship);
    }
}

/// Name of an edition by the number that all games use for it
pub fn edition(n: i64) -> Value {
    match n {
        30..=33 => json!(["sun", "moon", "ultra_sun", "ultra_moon"][n as usize - 30]),
        44 => json!("sword"),
        45 => json!("shield"),
        50 => json!("scarlet"),
        51 => json!("violet"),
        n => json!(n),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effects_get_the_names_of_other_games() {
        let mut effect = json!({"recv_power": 254, "pp_rcv": 127, "recv_nemuke": 1, "recv_burn": 1, "status_satk": -10, "friendly2": 5, "revival": 1}).as_object().cloned().unwrap();
        let mut item = json!({});
        usual(&mut effect, &mut item);
        assert_eq!(item, json!({"restores_hp": "half", "restores_pp": "all", "cures": ["burn", "drowsiness"], "effort": {"special_attack": -10}, "friendship_change": [0, 5, 0]}));
        assert_eq!(Value::from(effect), json!({"revival": 1}));
        assert_eq!([edition(31), edition(50), edition(99)], [json!("moon"), json!("scarlet"), json!(99)]);
    }
}
