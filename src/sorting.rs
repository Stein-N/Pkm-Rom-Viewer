//! Categories judged by the names the developers gave their files. Used for
//! games without a table of known archives, and for sounds and effects.

use crate::cast::readable;
use crate::library::{Asset, Kind};
use std::collections::BTreeMap;

/// Text in front of a number with at least `digits` digits: "ew0011_x" -> `ew`, 11
fn numbered(word: &str, digits: usize) -> Option<(&str, usize)> {
    let start = word.find(|c: char| c.is_ascii_digit())?;
    let end = word[start..].find(|c: char| !c.is_ascii_digit()).map_or(word.len(), |n| start + n);
    (end - start >= digits).then(|| Some((&word[..start], word[start..end].parse().ok()?)))?
}

/// The move an effect or sound belongs to: "ew020_1_ring" and "W020" are move 20.
fn move_of(name: &str) -> Option<usize> {
    name.split('_').find_map(|w| numbered(w, 3).filter(|(p, id)| matches!(*p, "ew" | "W") && *id > 0)).map(|(_, id)| id)
}

/// Puts the name of the move in front of an effect or sound.
pub fn move_label(moves: &[String], name: &str) -> Option<String> {
    let id = move_of(name)?;
    let label = moves.get(id).filter(|n| readable(n))?;
    Some(format!("{id:04} {label} · {name}"))
}

/// Category of a sound effect, named like "SE_XY_FLD_012" or "SE_W075_01".
pub fn effect(name: &str) -> &'static str {
    let words = || name.split('_');
    let has = |list: &[&str]| words().any(|w| list.contains(&w));
    match () {
        _ if move_of(name).is_some() => "Effekte · Attacken",
        _ if has(&["KW"]) => "Effekte · PokéMonAmi",
        _ if has(&["CON"]) => "Effekte · Wettbewerb",
        _ if has(&["MSCL"]) => "Effekte · Musical",
        _ if has(&["SP"]) => "Effekte · Supertraining",
        _ if has(&["FLD", "FT", "RU", "DV"]) => "Effekte · Feld",
        _ if has(&["BT", "BE", "TOUJOU"]) => "Effekte · Kampf",
        _ if words().any(|w| w.ends_with("DEMO")) => "Effekte · Zwischensequenzen",
        _ if has(&["SYS", "SAVE", "MESSAGE", "WINDOW", "PC"])
            || words().any(|w| ["SELECT", "DECIDE", "CANCEL", "OPEN", "CLOSE", "PAGE"].iter().any(|s| w.starts_with(s))) =>
        {
            "Effekte · Menü"
        }
        _ => "Effekte · Weitere",
    }
}

/// Category of a model or texture set by its own name.
fn model(name: &str) -> Option<&'static str> {
    let n = name.trim_start_matches(|c: char| c.is_ascii_digit() || c == ' ').to_lowercase();
    let starts = |list: &[&str]| list.iter().any(|p| n.starts_with(p));
    let has = |list: &[&str]| list.iter().any(|p| n.contains(p));
    // "pm0025_00", also with letters in front: "rstr0012_00"
    if let Some((prefix, _)) = numbered(n.split('_').next()?, 3) {
        let ends = |list: &[&str]| list.iter().any(|p| prefix.ends_with(p));
        match () {
            _ if ends(&["pm"]) => return Some("Pokémon"),
            _ if ends(&["tr"]) => return Some("Charaktere"),
            _ if ends(&["bt"]) => return Some("Trainer (Kampf)"),
            _ if ends(&["ob", "it"]) => return Some("Gegenstände"),
            _ if ends(&["ew", "ee", "es"]) => return Some("Attacken & Effekte"),
            _ => {}
        }
    }
    Some(match () {
        _ if starts(&["ec_", "ee_", "ef_", "em_", "eff_", "waza"]) => "Attacken & Effekte",
        _ if starts(&["enc_", "vs_"]) => "Kampfübergänge",
        _ if starts(&["btl_", "batt_"]) => "Kampfhintergründe",
        _ if starts(&["we_", "cloud", "sky"]) => "Himmel & Wetter",
        _ if starts(&["monsball"]) => "Gegenstände",
        _ if has(&["gym", "league"]) => "Arenen",
        _ if has(&["demo", "title", "ending", "staffroll", "opening"]) => "Zwischensequenzen",
        _ if has(&["grass", "kusa", "kage", "shadow", "splash", "shibuki"]) => "Feld-Effekte",
        _ if has(&["train", "ship", "boat"]) => "Schiffe & Fahrzeuge",
        _ if has(&["_bm_", "door", "house", "gate", "pc0"]) => "Gebäude & Objekte",
        _ if starts(&["map", "world"]) || numbered(&n, 2).is_some_and(|(p, _)| ["r", "t", "c", "d", "w"].contains(&p)) => "Karten",
        _ => return None,
    })
}

/// Category by the folders of games that name their files, such as Diamond,
/// Pearl and Platinum.
fn folder(path: &str) -> Option<&'static str> {
    const WORDS: [(&str, &str); 17] = [
        ("pokegra", "Pokémon-Sprites"),
        ("icongra", "Pokémon-Icons"),
        ("trgra", "Trainer"),
        ("itemtool", "Items"),
        ("build_model", "Gebäude & Objekte"),
        ("land_data", "Karten"),
        ("areadata", "Karten-Texturen"),
        ("mmodel", "Overworld-Sprites"),
        ("waza", "Attacken & Effekte"),
        ("weather", "Himmel & Wetter"),
        ("poketch", "Overlay · Pokétch"),
        ("zukan", "Overlay · Pokédex"),
        ("contest", "Overlay · Wettbewerb"),
        ("battle", "Overlay · Kampf"),
        ("title", "Titelbild & Intro"),
        ("demo", "Zwischensequenzen"),
        ("graphic", "Overlay · Menüs"),
    ];
    let path = path.to_lowercase();
    WORDS.iter().find(|w| path.contains(w.0)).map(|w| w.1)
}

/// Fills in the missing categories of all assets from one archive. `content` is
/// what its structure says. Otherwise what most of its names say holds for the
/// whole archive.
pub fn settle<'a>(path: &str, content: Option<&'static str>, assets: impl Iterator<Item = &'a mut Asset>) {
    let mut open: BTreeMap<Kind, Vec<&mut Asset>> = BTreeMap::new();
    for a in assets.filter(|a| a.group.is_empty()) {
        open.entry(a.kind).or_default().push(a);
    }
    let place = folder(path).or(content);
    for (kind, list) in open {
        let mut votes: BTreeMap<&str, usize> = BTreeMap::new();
        list.iter().filter_map(|a| model(&a.name)).for_each(|g| *votes.entry(g).or_default() += 1);
        let most = votes.into_iter().max_by_key(|v| v.1).filter(|v| v.1 * 2 > list.len()).map(|v| v.0);
        for a in list {
            let group = place.or(most).or_else(|| model(&a.name));
            a.group = match (kind, group) {
                (_, Some(g)) => g,
                (Kind::Texture, None) if a.name.starts_with("Grafik ") => "2D-Grafiken",
                (Kind::Texture, None) => "Weitere Texturen",
                _ => "Weitere Modelle",
            }
            .into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_are_found_in_names() {
        let moves: Vec<String> = ["-", "Pfund", "Karateschlag"].map(str::to_owned).into();
        assert_eq!(move_label(&moves, "ew001_df_slash"), Some("0001 Pfund · ew001_df_slash".into()));
        assert_eq!(move_label(&moves, "upm_ew0002_hand"), Some("0002 Karateschlag · upm_ew0002_hand".into()));
        assert_eq!(move_label(&moves, "SE_XY_W002"), Some("0002 Karateschlag · SE_XY_W002".into()));
        assert_eq!(move_label(&moves, "ew009_x"), None);
        assert_eq!(move_label(&moves, "ec_water01"), None);
    }

    #[test]
    fn effects_are_sorted_by_use() {
        assert_eq!(effect("SE_W075_01"), "Effekte · Attacken");
        assert_eq!(effect("SE_SG_FLD_BICYCLE2"), "Effekte · Feld");
        assert_eq!(effect("SE_XY_DECIDE1"), "Effekte · Menü");
        assert_eq!(effect("SE_LBDEMO_04"), "Effekte · Zwischensequenzen");
        assert_eq!(effect("SE_WALL"), "Effekte · Weitere");
    }

    #[test]
    fn unknown_archives_get_a_category() {
        let asset = |kind, name: &str| Asset { kind, group: String::new(), name: name.into(), path: String::new() };
        let sort = |path: &str, list: &[(Kind, &str)]| -> Vec<String> {
            let mut list: Vec<Asset> = list.iter().map(|(k, n)| asset(*k, n)).collect();
            settle(path, None, list.iter_mut());
            list.into_iter().map(|a| a.group).collect()
        };
        use Kind::{Model, Texture};
        // The majority decides, also for names that say nothing.
        assert_eq!(sort("a/0/0/7", &[(Model, "0000 pm0001_00"), (Model, "0001 pm0002_00"), (Model, "0002 dummy")]), ["Pokémon"; 3]);
        assert_eq!(sort("a/1/1/1", &[(Model, "rstr0012_00_fi"), (Model, "0004 cube"), (Texture, "abc")]), ["Charaktere", "Weitere Modelle", "Weitere Texturen"]);
        assert_eq!(sort("a/0/0/0", &[(Texture, "Grafik a/0/0/0 · 0001")]), ["2D-Grafiken"]);
        assert_eq!(sort("poketool/icongra/poke_icon.narc", &[(Texture, "Grafik 0001")]), ["Pokémon-Icons"]);
    }
}
