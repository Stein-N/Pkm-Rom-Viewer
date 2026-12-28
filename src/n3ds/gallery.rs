//! Categories of the pictures and models in Pokémon Omega Ruby and Alpha
//! Sapphire.

use super::names::Names;
use crate::cast::readable;
use crate::sorting::move_label;

/// Archives of X and Y with the ones of Omega Ruby and Alpha Sapphire that hold
/// the same things
const XY: [(&str, &str); 38] = [
    ("a/0/0/7", "a/0/0/8"), ("a/0/0/9", "a/0/1/0"), ("a/0/1/3", "a/0/1/4"), ("a/0/1/5", "a/0/1/6"), ("a/0/1/6", "a/0/1/7"), ("a/0/1/7", "a/0/1/8"),
    ("a/0/2/4", "a/0/2/3"), ("a/0/3/4", "a/0/3/2"), ("a/0/4/1", "a/0/3/9"), ("a/0/6/2", "a/0/6/0"), ("a/0/6/6", "a/0/6/4"), ("a/0/8/9", "a/0/8/8"),
    ("a/0/9/3", "a/0/9/1"), ("a/0/9/4", "a/0/9/2"), ("a/1/0/1", "a/1/0/0"), ("a/1/0/6", "a/1/0/5"), ("a/1/0/9", "a/1/0/6"), ("a/1/1/2", "a/1/0/8"),
    ("a/1/2/0", "a/1/1/4"), ("a/1/4/0", "a/1/3/3"), ("a/1/4/6", "a/1/3/6"), ("a/1/5/2", "a/1/4/0"), ("a/1/5/9", "a/1/4/5"), ("a/1/6/0", "a/1/4/6"),
    ("a/1/6/5", "a/1/5/2"), ("a/1/7/3", "a/1/5/8"), ("a/1/7/8", "a/1/6/0"), ("a/1/8/8", "a/1/6/9"), ("a/2/0/1", "a/1/8/0"), ("a/2/3/8", "a/2/1/1"),
    ("a/2/4/8", "a/2/2/1"), ("a/2/6/6", "a/2/3/7"),
    // Clothes for women, and models that only stand for their category
    ("a/0/8/8", "a/0/8/8"), ("a/1/5/6", "a/2/3/7"), ("a/2/1/0", "a/2/7/0"), ("a/2/1/1", "a/2/7/0"), ("a/2/2/4", "a/2/6/0"), ("a/2/3/0", "a/1/6/3"),
];
/// These are the same in both pairs, all other numbers mean something else.
const SAME: [&str; 5] = ["a/0/0/0", "a/0/0/2", "a/0/0/3", "a/0/0/5", "a/0/2/1"];

/// The archive of Omega Ruby that an archive of X and Y corresponds to
pub fn role(path: &str, xy: bool) -> &str {
    if !xy || SAME.contains(&path) {
        return path;
    }
    XY.iter().find(|r| r.0 == path).map_or("", |r| r.1)
}

/// The other way round
pub fn archive(role: &'static str, xy: bool) -> &'static str {
    if xy { XY.iter().find(|r| r.1 == role).map_or(role, |r| r.0) } else { role }
}

/// Archives with one picture per file: category and what to call them.
const PICTURES: [(&str, &str, &str); 9] = [
    (ICONS, "Pokémon-Icons", "Icon"),
    ("a/0/9/2", "Items", "Item"),
    ("a/0/9/9", "Items · Pokériegel & Pofflés", "Pokériegel"),
    ("a/1/0/8", "Trainer-Avatare", "Avatar"),
    ("a/1/4/5", "Overlay · Supertraining", "Trainingssack"),
    ("a/1/4/6", "Items · Pokériegel & Pofflés", "Pofflé"),
    (PORTRAITS, "Trainer", "Trainer"),
    (POKEMON, "Pokémon-Bilder", "Pokémon"),
    ("a/2/7/7", "Pokémon-Sprites", ""),
];

/// Category of a menu by a word in the title of its layout. The first match
/// counts.
const MENUS: [(&str, &[&str]); 8] = [
    ("Titelbild & Abspann", &["titlelogo", "gf_logo", "staffroll", "title_", "hundsome"]),
    ("Overlay · Wettbewerb", &["contest", "live_meet", "appeal", "layout_disp_poke", "camera_select", "brender", "photo"]),
    ("Overlay · Kampf-Einleitung", &["gym_", "big_four", "champion", "poke_0", "poke_sp", "poke_z", "vs_demo", "trainer0", "flare", "wild_sp", "coruni"]),
    ("Overlay · Kampf", &["battle", "btlv", "ally_gauge", "exp_bar", "damage_type"]),
    ("Overlay · PokéMonAmi", &["kawai", "kwg", "nuts", "balloon"]),
    ("Overlay · Supertraining", &["training", "sand_bag", "stage_poke"]),
    ("Overlay · PokéNav & Karte", &["navi", "map", "pmn", "place_name", "skytrip"]),
    (
        "Overlay · PSS & Online",
        &[
            "pss", "gts", "trade", "connect", "friend", "profile", "matching", "msg", "comm_", "gamesync", "fushigi",
            "eshop", "qr_", "homenix", "interfare", "assist_power", "trail_dl", "team_lower", "hologram",
        ],
    ),
];
/// Archives in which every menu belongs to the same category.
const MENU_ARCHIVES: [(&str, &str); 6] = [
    ("a/0/0/0", "Overlay · Pokémon-Bericht"),
    ("a/0/0/2", "Overlay · Pokémon-Bericht"),
    ("a/0/0/5", "Overlay · Kampf"),
    ("a/0/1/6", "Overlay · PokéMonAmi"),
    ("a/0/1/7", "Overlay · PokéMonAmi"),
    ("a/0/1/8", "Overlay · PokéMonAmi"),
];

pub const ITEMS: &str = "a/0/9/2";
/// Large pictures of all Pokémon
pub const POKEMON: &str = "a/2/6/3";
const ICONS: &str = "a/0/9/1";
pub const PORTRAITS: &str = "a/1/6/0";
/// Each trainer has three pictures.
const POSES: [&str; 3] = ["Ganzkörper", "Porträt", "Schatten"];

/// Archives with models: what they hold
const MODELS: [(&str, &str); 52] = [
    ("a/0/0/3", "Kampfobjekte"),
    ("a/0/1/0", "Himmel & Wetter"),
    ("a/0/1/4", "Karten · Fernsicht"),
    ("a/0/2/3", "Gebäude & Objekte"),
    ("a/0/3/9", "Karten"),
    ("a/0/6/0", "Himmel & Wetter"),
    ("a/0/6/4", "Feld-Effekte"),
    ("a/0/8/8", "Trainer-Kleidung (X/Y)"),
    ("a/1/0/5", "Pokébälle"),
    ("a/1/0/6", "Menü-Szenen"),
    ("a/1/1/4", "Supertraining"),
    ("a/1/3/3", "Trainer (Kampf)"),
    ("a/1/3/6", "Kampfhintergründe"),
    ("a/1/5/8", "Bildschirm-Effekte"),
    ("a/1/6/3", "Feld-Effekte"),
    ("a/1/8/0", "Bildschirm-Effekte"),
    ("a/2/0/9", "Bewegte Kartenobjekte"),
    ("a/2/1/1", "Feld-Effekte"),
    ("a/2/2/1", "Bildschirm-Effekte"),
    ("a/2/3/7", "Zwischensequenzen"),
    ("a/2/5/1", "Überflug"),
    ("a/2/5/3", "Überflug"),
    ("a/2/5/4", "Überflug"),
    ("a/2/5/7", "Geheimbasis-Dekoration"),
    ("a/2/6/0", "Arenen & Pokémon Liga"),
    ("a/2/6/1", "Arenen & Pokémon Liga"),
    ("a/2/6/6", "Arenen & Pokémon Liga"),
    ("a/2/6/7", "DexNav-Verstecke"),
    ("a/2/7/0", "Bewegte Kartenobjekte"),
    ("a/2/7/1", "Arenen & Pokémon Liga"),
    ("a/2/7/2", "Bewegte Kartenobjekte"),
    ("a/2/7/3", "Arenen & Pokémon Liga"),
    ("a/2/7/4", "Arenen & Pokémon Liga"),
    ("a/2/7/5", "Zwischensequenzen"),
    ("a/2/8/1", "Bewegte Kartenobjekte"),
    ("a/2/8/2", "Bildschirm-Effekte"),
    ("a/2/8/4", "Bewegte Kartenobjekte"),
    ("a/2/8/5", "Bewegte Kartenobjekte"),
    ("a/2/8/6", "Bewegte Kartenobjekte"),
    ("a/2/8/7", "Bewegte Kartenobjekte"),
    ("a/2/8/8", "Bewegte Kartenobjekte"),
    ("a/2/8/9", "Bewegte Kartenobjekte"),
    ("a/2/9/0", "Bewegte Kartenobjekte"),
    ("a/2/9/1", "Feld-Effekte"),
    ("a/2/9/2", "Bewegte Kartenobjekte"),
    ("a/2/9/3", "Arenen & Pokémon Liga"),
    ("a/2/9/5", "Bewegte Kartenobjekte"),
    ("a/2/9/6", "Bewegte Kartenobjekte"),
    ("a/2/9/7", "Bewegte Kartenobjekte"),
    ("a/2/9/8", "Bildschirm-Effekte"),
    ("a/1/6/9", "Zwischensequenzen"),
    ("a/0/2/1", "Charaktere"),
];

/// Category of a model. Three archives mix several kinds, which differ in
/// their names. Empty for archives without a known purpose.
pub fn model(path: &str, name: &str) -> &'static str {
    let starts = |list: &[&str]| list.iter().any(|p| name.starts_with(p));
    match path {
        // People, and everything else that stands on the maps like a person
        "a/0/2/1" if starts(&["pm"]) => "Pokémon auf der Karte",
        "a/0/2/1" if !name.contains("tr0") => "Gegenstände",
        "a/0/3/2" => match () {
            _ if starts(&["ew", "es"]) => "Attacken",
            // Contests: moves, champions, performance and results
            _ if starts(&["ec"]) => "Wettbewerb-Effekte",
            _ if starts(&["enc"]) => "Kampfübergänge",
            _ if starts(&["em", "ee", "ea", "mega", "ob"]) => "Kampf-Effekte",
            _ => "Testmodelle",
        },
        "a/1/5/2" if starts(&["shinka", "tradedemo", "ob0200", "egg", "plate"]) => "Tausch, Entwicklung & Ei",
        "a/1/5/2" => "Zwischensequenzen",
        _ => MODELS.iter().find(|m| m.0 == path).map_or("", |m| m.1),
    }
}

/// Items that are balls, by the number of their model from 1.
fn ball(number: usize) -> Option<usize> {
    match number {
        1..=16 => Some(number),
        17..=24 => Some(number - 17 + 492),
        25 => Some(576),
        _ => None,
    }
}

/// Name of a model for people, if the game has one.
pub fn model_name(path: &str, name: &str, names: &Names) -> Option<String> {
    match path {
        "a/1/0/5" => {
            let item = ball(name.strip_prefix("ob02")?.get(..2)?.parse().ok()?)?;
            Some(format!("{item:04} {} · {name}", names.items.get(item).filter(|n| readable(n))?))
        }
        "a/0/3/2" => move_label(&names.moves, name),
        _ => None,
    }
}

/// The program lists the picture of every item. The table is found by its
/// start: a picture for "no item", then the first ones in order.
fn item_table(program: &[u8], items: usize, pictures: usize) -> Option<Vec<usize>> {
    const KNOWN: usize = 17;
    let word = |d: &[u8]| u32::from_le_bytes([d[0], d[1], d[2], d[3]]) as usize;
    let start: Vec<u8> = (0..KNOWN as u32).flat_map(u32::to_le_bytes).collect();
    let mut at = 4;
    while let Some(d) = program.get(at - 4..at - 4 + 4 * items) {
        if d[4..].starts_with(&start) {
            let table: Vec<usize> = d.chunks_exact(4).map(word).collect();
            if table.iter().all(|p| *p < pictures) {
                return Some(table);
            }
        }
        at += 4;
    }
    None
}

/// Category, name and number of each item picture. Several items may share a
/// picture, which is then listed for all of them.
pub fn items(program: &[u8], names: &[String], pictures: usize) -> Option<Vec<(&'static str, String, usize)>> {
    let table = item_table(program, names.len(), pictures)?;
    let nothing = table[0];
    // Items without a picture point to the first one, a ball.
    let shown = |(id, p): &(usize, usize)| readable(&names[*id]) && *id > 0 && *p != nothing && (*p > 0 || *id == 1);
    let rows: Vec<(usize, usize)> = table.into_iter().enumerate().filter(shown).collect();
    let used: std::collections::HashSet<usize> = rows.iter().map(|r| r.1).collect();
    let mut out: Vec<_> = rows.into_iter().map(|(id, p)| ("Items", format!("{id:04} {}", names[id]), p)).collect();
    out.extend((0..pictures).filter(|p| !used.contains(p)).map(|p| ("Items · Weitere", format!("Bild {p:04}"), p)));
    Some(out)
}

pub fn picture(path: &str, member: usize, names: &Names) -> (String, String) {
    let Some((_, group, label)) = PICTURES.iter().find(|p| p.0 == path) else {
        return match path {
            // Backgrounds with and without buttons, one for each theme
            "a/0/0/5" => ("Overlay · Kampf".into(), format!("Hintergrund {member:04}")),
            "" => ("Overlay · Weitere".into(), format!("Bild {member:04}")),
            _ => ("Overlay · Weitere".into(), format!("Bild {} · {member:04}", &path[path.len().min(2)..])),
        };
    };
    let known = match path {
        ICONS => names.icons.get(&member).cloned(),
        PORTRAITS => {
            let (id, pose) = (member / POSES.len(), POSES[member % POSES.len()]);
            Some(format!("{id:03} {} · {pose}", names.trainers.get(&id).map_or("Trainer", |n| n)))
        }
        _ => None,
    };
    if let Some(name) = known {
        return ((*group).to_owned(), name);
    }
    let name = match *label {
        // In the order of the Pokédex, starting with the first one
        "" => match names.species.get(member + 1).filter(|n| readable(n)) {
            Some(n) => format!("{:04} {n}", member + 1),
            None => format!("{:04}", member + 1),
        },
        label => format!("{label} {member:04}"),
    };
    ((*group).to_owned(), name)
}

pub fn menu(path: &str, title: &str) -> &'static str {
    if let Some((_, group)) = MENU_ARCHIVES.iter().find(|a| a.0 == path) {
        return group;
    }
    let found = MENUS.iter().find(|(_, words)| words.iter().any(|w| title.contains(w)));
    found.map_or("Overlay · Menüs", |m| m.0)
}

/// Category of textures that belong to models.
pub fn textures(path: &str) -> Option<&'static str> {
    Some(match path {
        "a/0/1/0" => "Himmel & Wetter",
        "a/0/1/4" => "Karten-Texturen",
        "a/0/8/8" => "Trainer-Kleidung (X/Y)",
        "a/1/1/4" | "a/1/4/0" | "a/1/8/0" | "a/2/9/8" => "Effekte",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menus_find_their_category() {
        assert_eq!(menu("a/0/0/5", "yes_no"), "Overlay · Kampf");
        assert_eq!(menu("a/0/3/3", "contest01_start"), "Overlay · Wettbewerb");
        assert_eq!(menu("a/1/7/9", "friend_safari_lower"), "Overlay · PSS & Online");
        assert_eq!(menu("a/0/6/1", "bag"), "Overlay · Menüs");
    }

    #[test]
    fn items_get_the_picture_of_the_table() {
        // Twenty items: none, 17 in order, one sharing a picture, one without
        let mut table: Vec<u32> = vec![19];
        table.extend(0..17);
        table.extend([3, 0]);
        let program: Vec<u8> = [7u32, 0].iter().chain(&table).flat_map(|v| v.to_le_bytes()).collect();
        let names: Vec<String> = (0..20).map(|i| format!("Name {i}")).collect();
        let list = items(&program, &names, 20).unwrap();
        assert_eq!(list[0], ("Items", "0001 Name 1".into(), 0));
        assert_eq!(list[17], ("Items", "0018 Name 18".into(), 3));
        assert_eq!(list[18], ("Items · Weitere", "Bild 0017".into(), 17));
        assert_eq!(list.len(), 18 + 3);
        assert!(items(&program, &names, 10).is_none());
    }

    #[test]
    fn small_pictures_follow_the_pokedex() {
        let names = Names {
            species: ["Ei", "Bisasam"].map(str::to_owned).into(),
            trainers: [(13, "Flavia, Arenaleiterin".into())].into(),
            ..Names::default()
        };
        assert_eq!(picture("a/2/7/7", 0, &names), ("Pokémon-Sprites".into(), "0001 Bisasam".into()));
        assert_eq!(picture("a/0/9/2", 3, &names), ("Items".into(), "Item 0003".into()));
        assert_eq!(picture(PORTRAITS, 40, &names), ("Trainer".into(), "013 Flavia, Arenaleiterin · Porträt".into()));
        assert_eq!(picture(PORTRAITS, 2, &names).1, "000 Trainer · Schatten");
    }

    #[test]
    fn models_are_sorted_by_archive_and_name() {
        assert_eq!(model("a/0/2/1", "rstr0012_00_fi"), "Charaktere");
        assert_eq!(model("a/0/2/1", "pm0025_00_fi"), "Pokémon auf der Karte");
        assert_eq!(model("a/0/2/1", "monsball"), "Gegenstände");
        assert_eq!(model("a/0/3/2", "ew008_df_ca_ice01"), "Attacken");
        assert_eq!(model("a/0/3/2", "ec_water01_bgM"), "Wettbewerb-Effekte");
        assert_eq!(model("a/1/5/2", "shinka_ballM"), "Tausch, Entwicklung & Ei");
        assert_eq!(model("a/9/9/9", "x"), "");
        let mut items = vec![String::from("?"); 600];
        items[492] = "Turboball".into();
        let names = Names { items, ..Names::default() };
        assert_eq!(model_name("a/1/0/5", "ob0217_00", &names), Some("0492 Turboball · ob0217_00".into()));
        assert_eq!(model_name("a/1/0/5", "ob0200_01", &names), None);
    }
}
