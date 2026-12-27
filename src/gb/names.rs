//! Names the program adds, because the games only have numbers for them.

/// Music of the first generation by bank, in the order of the numbers. Those
/// differ a little between the versions. The first entry is only silence.
const FIRST: [(usize, &[&str]); 3] = [
    (0x02, &[
        "", "Alabastia", "Pokémon-Center", "Arena", "Vertania City", "Azuria City", "Prismania City",
        "Zinnoberinsel", "Orania City", "Lavandia", "M.S. Anne", "Professor Eich erscheint",
        "Der Rivale erscheint", "Begleitung", "Safari-Zone", "Pokémon geheilt", "Route 1", "Route 24", "Route 3",
        "Route 11", "Indigo Plateau",
    ]),
    (0x08, &[
        "Kampf gegen Arenaleiter", "Kampf gegen Trainer", "Kampf gegen wildes Pokémon", "Letzter Kampf",
        "Sieg gegen Trainer", "Sieg gegen wildes Pokémon", "Sieg gegen Arenaleiter",
    ]),
    (0x1F, &[
        "Titelbild", "Abspann", "Ruhmeshalle", "Eichs Labor", "Pummeluffs Lied", "Fahrrad", "Surfer", "Spielhalle",
        "Kampf im Vorspann", "Höhle 1", "Höhle 2", "Höhle 3", "Pokémon-Villa", "Pokémon-Turm", "Silph Co.",
        "Böser Trainer erscheint", "Trainerin erscheint", "Trainer erscheint",
    ]),
];

/// Music of the second generation from number 1 on; the last ones are only in
/// Crystal
const SECOND: [&str; 102] = [
    "Titelbild", "Route 1", "Route 3", "Route 12", "Magnetzug", "Kampf gegen Arenaleiter (Kanto)",
    "Kampf gegen Trainer (Kanto)", "Kampf gegen wildes Pokémon (Kanto)", "Pokémon-Center", "Wanderer erscheint",
    "Göre erscheint", "Polizist erscheint", "Pokémon geheilt", "Lavandia", "Route 2", "Mondberg", "Rundgang",
    "Spielhalle", "Fahrrad", "Ruhmeshalle", "Vertania City", "Prismania City", "Sieg gegen Trainer",
    "Sieg gegen wildes Pokémon", "Sieg gegen Arenaleiter", "Platz am Mondberg", "Arena", "Alabastia",
    "Pokémon-Talk", "Professor Eich", "Der Rivale erscheint", "Der Rivale geht", "Surfer", "Entwicklung",
    "Nationalpark", "Abspann", "Azalea City", "Rosalia City", "Kimono-Girl erscheint", "Einheitstunnel",
    "Kampf gegen wildes Pokémon (Johto)", "Kampf gegen Trainer (Johto)", "Route 30", "Teak City", "Viola City",
    "Kampf gegen Arenaleiter (Johto)", "Kampf gegen Champ", "Kampf gegen Rivalen", "Kampf gegen Team Rocket",
    "Professor Lind", "Dunkelhöhle", "Route 29", "Route 36", "M.S. Aqua", "Teenager erscheint",
    "Schönheit erscheint", "Team Rocket erscheint", "Pokémaniac erscheint", "Weiser erscheint", "Neuborkia",
    "Dukatia City", "Orania City", "Pokémon-Kanal", "Pokéflöten-Kanal", "Zinnturm", "Knofensa-Turm",
    "Turmruine", "Leuchtturm", "See des Zorns", "Indigo Plateau", "Route 37", "Rocket-Versteck", "Drachenhöhle",
    "Kampf gegen wildes Pokémon (Nacht)", "Radio in den Alph-Ruinen", "Pokémon gefangen", "Route 26", "Mutter",
    "Siegesstraße", "Pokémon-Schlaflied", "Pokémon-Marsch", "Vorspann 1", "Vorspann 2", "Hauptmenü",
    "Alph-Ruinen", "Team Rocket greift an", "Tanztheater", "Käferturnier (Ergebnis)", "Käferturnier",
    "Rocket-Radiosignal", "Drucker", "Nach dem Abspann", "Sandra", "Mobiladapter-Menü", "Mobiladapter",
    "Buenas Passwort", "Eusin erscheint", "Vorspann (Kristall)", "Duellturm", "Kampf gegen Suicune",
    "Duellturm (Eingang)", "Mobil-Center",
];

/// Name of a piece of music by its bank and its place among those of the bank
pub fn song(second: bool, bank: usize, place: usize) -> Option<&'static str> {
    let list = if second { &SECOND[..] } else { FIRST.iter().find(|s| s.0 == bank)?.1 };
    list.get(place).copied().filter(|n| !n.is_empty())
}

/// German names of the towns, which the western versions call differently
const TOWNS: [(&str, &str); 23] = [
    ("PALLET TOWN", "Alabastia"),
    ("VIRIDIAN CITY", "Vertania City"),
    ("PEWTER CITY", "Marmoria City"),
    ("CERULEAN CITY", "Azuria City"),
    ("LAVENDER TOWN", "Lavandia"),
    ("VERMILION CITY", "Orania City"),
    ("CELADON CITY", "Prismania City"),
    ("FUCHSIA CITY", "Fuchsania City"),
    ("CINNABAR ISLAND", "Zinnoberinsel"),
    ("INDIGO PLATEAU", "Indigo Plateau"),
    ("SAFFRON CITY", "Saffronia City"),
    ("NEW BARK TOWN", "Neuborkia"),
    ("CHERRYGROVE CITY", "Rosalia City"),
    ("VIOLET CITY", "Viola City"),
    ("AZALEA TOWN", "Azalea City"),
    ("CIANWOOD CITY", "Anemonia City"),
    ("GOLDENROD CITY", "Dukatia City"),
    ("OLIVINE CITY", "Oliviana City"),
    ("ECRUTEAK CITY", "Teak City"),
    ("MAHOGANY TOWN", "Mahagonia City"),
    ("LAKE OF RAGE", "See des Zorns"),
    ("BLACKTHORN CITY", "Ebenholz City"),
    ("NATIONAL PARK", "Nationalpark"),
];

pub fn place(name: &str) -> String {
    TOWNS.iter().find(|t| t.0 == name).map_or_else(|| super::rom::capitalized(name), |t| t.1.to_owned())
}

/// Places of the first generation, whose maps have no names: towns, then
/// routes
pub fn outdoor(map: usize) -> Option<String> {
    match map {
        0..=10 => Some(TOWNS[map].1.to_owned()),
        12..=36 => Some(format!("Route {}", map - 11)),
        _ => None,
    }
}

/// Trainers of the second generation that all are just called "Leader" or the like
pub fn person(class: usize) -> Option<&'static str> {
    Some(match class {
        1 => "Falk",
        2 => "Bianka",
        3 => "Kai",
        4 => "Jens",
        5 => "Norbert",
        6 => "Jasmin",
        7 => "Hartwig",
        8 => "Sandra",
        11 => "Willi",
        13 => "Bruno",
        14 => "Melanie",
        15 => "Koga",
        16 => "Siegfried",
        17 => "Rocko",
        18 => "Misty",
        19 => "Major Bob",
        21 => "Erika",
        26 => "Janina",
        35 => "Sabrina",
        46 => "Pyro",
        63 => "Rot",
        64 => "Blau",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_lead_to_names() {
        assert_eq!(song(false, 0x1F, 0), Some("Titelbild"));
        assert_eq!((song(true, 0x3A, 59), song(false, 2, 0), song(true, 0x3A, 200)), (Some("Neuborkia"), None, None));
        assert_eq!([0, 11, 12, 36, 37].map(outdoor), [Some("Alabastia".into()), None, Some("Route 1".into()), Some("Route 25".into()), None]);
        assert_eq!((place("VIOLET CITY"), place("ROUTE 29")), ("Viola City".into(), "Route 29".into()));
    }
}
