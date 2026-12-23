//! Categories of the pictures in Pokémon Omega Ruby and Alpha Sapphire.

use crate::cast::readable;

/// Archives with one picture per file: category and what to call them.
const PICTURES: [(&str, &str, &str); 9] = [
    ("a/0/9/1", "Pokémon-Icons", "Icon"),
    ("a/0/9/2", "Items", "Item"),
    ("a/0/9/9", "Items · Pokériegel & Pofflés", "Pokériegel"),
    ("a/1/0/8", "Trainer-Avatare", "Avatar"),
    ("a/1/4/5", "Overlay · Supertraining", "Trainingssack"),
    ("a/1/4/6", "Items · Pokériegel & Pofflés", "Pofflé"),
    ("a/1/6/0", "Trainer", "Trainer"),
    ("a/2/6/3", "Pokémon-Bilder", "Pokémon"),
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

pub fn picture(path: &str, member: usize, species: &[String]) -> (String, String) {
    let Some((_, group, label)) = PICTURES.iter().find(|p| p.0 == path) else {
        return ("Overlay · Weitere".into(), format!("Bild {} · {member:04}", &path[path.len().min(2)..]));
    };
    let name = match *label {
        // In the order of the Pokédex, starting with the first one
        "" => match species.get(member + 1).filter(|n| readable(n)) {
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
        let species: Vec<String> = ["Ei", "Bisasam"].map(str::to_owned).into();
        assert_eq!(picture("a/2/7/7", 0, &species), ("Pokémon-Sprites".into(), "0001 Bisasam".into()));
        assert_eq!(picture("a/0/9/2", 3, &species), ("Items".into(), "Item 0003".into()));
    }
}
