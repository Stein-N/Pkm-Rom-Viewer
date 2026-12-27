//! German words for what the game only names in Japanese or English.

/// Battle backgrounds by the name of their bundle
const ARENAS: [(&str, &str); 88] = [
    ("g001", "Grasland"), ("g002", "Fabrik"), ("g004", "Blumenwiese"), ("g005", "Wald"), ("g006", "Höhle"), ("g007", "Höhle, auf dem Wasser"),
    ("g008", "Gebirge"), ("g009", "Süßwasser"), ("g010", "Meer"), ("g011", "Strand"), ("g012", "Wahrheitsgrotte"),
    ("g013", "Kühnheitsgrotte"), ("g014", "Stärkegrotte"), ("g015", "Innenraum mit Holzboden"),
    ("g016", "Innenraum mit Fliesen"), ("g017", "Schneefeld"), ("g018", "Blizzach-Tempel"), ("g020", "Sumpf"), ("g021", "Alte Villa"),
    ("g022", "Turm der Ruhenden"), ("g023", "Kampffläche"), ("g024", "Arena Erzelingen, Veit"), ("g025", "Arena Ewigenau, Silvana"),
    ("g026", "Arena Schleiede, Hilda"), ("g027", "Arena Weideburg, Marinus"), ("g028", "Arena Herzhofen, Lamina"),
    ("g029", "Arena Fleetburg, Adam"), ("g030", "Arena Blizzach, Frida"), ("g031", "Arena Sonnewik, Volkner"),
    ("g032", "Team Galaktik, Rüpel"), ("g033", "Team Galaktik, Saturn"), ("g034", "Team Galaktik, Mars"), ("g035", "Team Galaktik, Jupiter"),
    ("g036", "Team Galaktik, Zyrus"), ("g037", "Speersäule (Perl)"), ("g038", "Pokémon Liga, Herbaro"), ("g039", "Pokémon Liga, Teresa"),
    ("g040", "Pokémon Liga, Ignaz"), ("g041", "Pokémon Liga, Lucian"), ("g042", "Pokémon Liga, Cynthia"), ("g043", "Duellturm"),
    ("g044", "Hamanasu-Park 1"), ("g045", "Hamanasu-Park 2"), ("g046", "Kolosseum"), ("g047", "Untergrundhöhlen"),
    ("g048", "Untergrundhöhlen, Gras"), ("g049", "Untergrundhöhlen, See"), ("g050", "Untergrundhöhlen, Sand"),
    ("g051", "Untergrundhöhlen, Vulkan"), ("g052", "Untergrundhöhlen, Kristalle"), ("g053", "Untergrundhöhlen, Sumpf"),
    ("g054", "Untergrundhöhlen, Schnee"), ("g055", "Untergrundhöhlen, Eis"), ("g056", "Höhle, tief im Inneren"),
    ("g058", "Neumondinsel"), ("g059", "Arena Erzelingen, Trainer"), ("g060", "Arena Ewigenau, Trainer"), ("g061", "Arena Schleiede, Trainer"),
    ("g062", "Arena Weideburg, Trainer"), ("g063", "Arena Herzhofen, Trainer"), ("g064", "Arena Fleetburg, Trainer"),
    ("g065", "Arena Blizzach, Trainer"), ("g066", "Arena Sonnewik, Trainer"), ("g067", "Grasland im Osten"), ("g069", "Speersäule 2 (Diamant)"),
    ("g070", "Höhle ohne Bauten"), ("g071", "Hintergrund 1"), ("g072", "Hintergrund 2"), ("g073", "Hintergrund 3"), ("g074", "Hintergrund 4"),
    ("g075", "Hintergrund 5"), ("g076", "Hintergrund 6"), ("g077", "Hintergrund 7"), ("g078", "Hintergrund 8"), ("g081", "Speersäule 2 (Diamant)"),
    ("g082", "Speersäule 2 (Perl)"), ("cont001", "Wettbewerb, Rang 1"), ("cont002", "Wettbewerb, Rang 2"), ("cont003", "Wettbewerb, Rang 3"),
    ("cont004", "Wettbewerb, Rang 4"), ("eventarea001", "Vorspann, rot"), ("eventarea002", "Vorspann, blau"),
    ("eventarea003", "Entwicklung"), ("eventarea004", "Wahl des ersten Pokémon"), ("eventarea005", "Globale Wunderstation"),
    ("eventarea006", "Ruhmeshalle"), ("eventarea007", "Geheimgeschehen"), ("eventarea011", "Tausch"),
];

/// People without an entry in the table of trainers
const PEOPLE: [(&str, &str); 45] = [
    ("0003", "Barry"), ("0002", "Barry"), ("0004", "Lucius"), ("0005", "Lucia"), ("2001", "Cynthia"), ("2003", "Professor Eibe"), ("2004", "Professor Eich"),
    ("2005", "Mama"), ("2006", "Mutter"), ("2007", "Raissa"), ("2008", "Avenaro"), ("2009", "Orisa"), ("2010", "Charlie"), ("2011", "Urs"),
    ("2012", "Empfangsdame"), ("2013", "Schwester Joy"), ("2014", "Mann"), ("2015", "Empfangsdame"), ("2016", "Großmutter"), ("2017", "Kind"),
    ("2018", "Jasmin"), ("2022", "Großmutter"), ("2023", "Dame"), ("2024", "Verkäufer"), ("2025", "Baby"), ("2026", "Vater"),
    ("2027", "Forscherin"), ("2028", "Bewohner"), ("2029", "Bewohnerin"), ("2030", "Mann"), ("2031", "Firmenchef"), ("2032", "Dienstmädchen"),
    ("2033", "Spieleentwickler"), ("2034", "Vater des Firmenchefs"), ("2035", "Dicker Mann"), ("2036", "Mutter"), ("2037", "Vater"),
    ("2038", "Mädchen"), ("2039", "Mann"), ("2040", "Großvater"), ("2041", "Kind"), ("2042", "Frau"), ("2043", "Frau"), ("2044", "Frau"), ("1081", "Kellner"),
];

/// Items the balls belong to, starting with model 201
const BALLS: [usize; 26] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 492, 493, 494, 495, 496, 497, 498, 499, 576, 851];

const OBJECTS: [(&str, &str); 27] = [
    ("0008", "Geschenk"), ("0230", "Lehmkugel"), ("0231", "Nasser Matsch"), ("0299", "Seltsamer Ball"), ("0301", "Delegator-Puppe"),
    ("1001", "Koffer"), ("1003", "Fahrrad"), ("1004", "Fahrrad"), ("1005", "Angel"), ("1006", "Profiangel"), ("1007", "Superangel"),
    ("1008", "Manaphy-Ei"), ("1009", "Ordenkoffer"), ("1010", "Pokémon-Ei"), ("1012", "Rennrad"), ("1013", "Enton-Gießkanne"),
    ("1014", "Knurpskocher"), ("1015", "Ballkapsel"), ("1016", "Mixer"), ("2100", "Knurps"),
    ("1017", "Bidifas"), ("1018", "Staraptor"), ("1019", "Diamant"), ("1020", "Perle"), ("2000", "Truhe"), ("2001", "Truhe"), ("2002", "Truhe"),
];

/// Parts of names of things on maps, the special ones first
const THINGS: [(&str, &str); 64] = [
    ("PokeCen", "Pokémon-Center"), ("FShop", "Blumenladen"), ("Bicycleshop", "Fahrradladen"), ("Shop", "Supermarkt"), ("Gym", "Arena"),
    ("LogHouse", "Holzhaus"), ("House", "Haus"), ("Apart", "Wohnhaus"), ("Laboratory", "Labor"), ("GlobalTrade", "Globale Wunderstation"),
    ("PokeCompany", "Pokétch-Firma"), ("TVkotobuki", "Fernsehsender"), ("TrainersSchool", "Trainerschule"), ("Museum", "Museum"),
    ("HakutaiBuild", "Galaktik-Gebäude"), ("GingaBuild", "Galaktik-Zentrale"), ("Ajito", "Galaktik-Lager"), ("Church", "Kirche"),
    ("Stadium", "Wettbewerbshalle"), ("LoveClub", "Pokémon-Fanclub"), ("BreedingCenter", "Pokémon-Hort"), ("Boutique", "Boutique"),
    ("Depart", "Einkaufszentrum"), ("Warehouse", "Lagerhalle"), ("Viewing", "Aussichtspunkt"), ("Shrine", "Schrein"), ("Lighthouse", "Leuchtturm"),
    ("Temple", "Tempel"), ("Mansion", "Villa"), ("LostTower", "Turm der Ruhenden"), ("SpiritTower", "Geweihter Turm"), ("PowerPlant", "Kraftwerk"),
    ("Windmill", "Windrad"), ("SteelMill", "Eisenhütte"), ("Station", "Bahnhof"), ("Ship", "Schiff"), ("Container", "Container"),
    ("Fence", "Zaun"), ("SignBoard", "Schild"), ("Guide", "Wegweiser"), ("Post", "Briefkasten"), ("Rock", "Felsen"), ("Tree", "Baum"),
    ("Climb", "Kletterwand"), ("Statue", "Statue"), ("Fountain", "Brunnen"), ("Bench", "Bank"), ("StreetLight", "Straßenlaterne"),
    ("bridge", "Brücke"), ("Bridge", "Brücke"), ("Pier", "Steg"), ("Stair", "Treppe"), ("BarrierGate", "Absperrung"), ("JumpRamp", "Sprungschanze"),
    ("Bicycle", "Fahrrad"), ("Coal", "Kohle"), ("HvyMachine", "Baumaschine"), ("Conveyor", "Förderband"), ("RailCrossing", "Bahnübergang"),
    ("Signal", "Bahnsignal"), ("Pillar", "Pfeiler"), ("ParaAntena", "Parabolantenne"), ("Implant", "Bepflanzung"), ("Flower", "Blumen"),
];

/// Ground, water and helpers that are nothing on their own
const LAND: [&str; 34] = [
    "Ground", "Cliff", "Pond", "Water", "Step", "Seam", "Curb", "ComGrass", "ComFlower", "GimGrass", "PlaneGrass", "SnowCover", "Puddle", "HeightFog",
    "RootShadow", "RoomInner", "Footpath", "SeedSoil", "SandFall", "Sidewalk", "Landing", "InOut", "EntShadow", "NoShadow", "GuideLight",
    "OutLight", "CaveIn", "Collision", "Collider", "Audio", "Effect", "Pebbles", "Intake", "StreetLights",
];

fn find(list: &[(&str, &'static str)], key: &str) -> Option<&'static str> {
    list.iter().find(|e| e.0 == key).map(|e| e.1)
}

/// Places of music that belong to no town
pub fn music(zone: &str) -> Option<&'static str> {
    let list = [
        ("PC", "Pokémon-Center"), ("FS", "Supermarkt"), ("GYM", "Arena"), ("UG", "Untergrund"), ("BICYCLE", "Fahrrad"), ("GMS", "Globale Wunderstation"),
        ("RAIN", "Regen"), ("SNOWSTORM", "Schneesturm"), ("SANDSTORM", "Sandsturm"), ("FOG", "Nebel"), ("VOLCANO", "Vulkan"),
    ];
    find(&list, zone)
}

pub fn arena(bundle: &str) -> Option<&'static str> {
    find(&ARENAS, bundle)
}

/// "fc2005_00" -> "Mama"
pub fn person(model: &str) -> Option<&'static str> {
    find(&PEOPLE, model.get(2..6)?)
}

pub fn object(model: &str) -> Option<&'static str> {
    find(&OBJECTS, model.get(2..6)?)
}

/// Item shown by a model like "ob0204_00"
pub fn ball(model: &str) -> Option<usize> {
    let number: usize = model.get(2..6)?.parse().ok()?;
    BALLS.get(number.checked_sub(201)?).copied()
}

/// Name of a thing on a map without its number, or nothing for the land
/// itself: "P_T_007_House_01 (3)" -> "T_007_House_01", "Haus"
pub fn thing(name: &str) -> Option<(String, Option<&'static str>)> {
    let name = name.split(" (").next().unwrap_or(name).trim_end();
    let plain = name.strip_prefix("P_")?;
    if LAND.iter().any(|l| plain.contains(l)) {
        return None;
    }
    Some((plain.to_owned(), THINGS.iter().find(|t| plain.contains(t.0)).map(|t| t.1)))
}

/// Floor at the end of a Japanese title: "デパート 4F" -> "3. OG"
pub fn floor(title: &str) -> Option<String> {
    let digits = |s: &str| s.chars().rev().take_while(char::is_ascii_digit).count();
    let end = title.trim_end().strip_suffix('F')?;
    let (rest, number) = end.split_at(end.len() - digits(end));
    let number: u32 = number.parse().ok()?;
    Some(match number {
        n if rest.ends_with('B') => format!("{n}. UG"),
        1 => "EG".into(),
        n => format!("{}. OG", n - 1),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_german() {
        assert_eq!(arena("g001"), Some("Grasland"));
        assert_eq!((person("fc2005_00"), person("x")), (Some("Mama"), None));
        assert_eq!((ball("ob0204_00"), ball("ob0008_00"), ball("ob0299_00")), (Some(4), None, None));
        assert_eq!(thing("P_T_007_House_01 (3)"), Some(("T_007_House_01".into(), Some("Haus"))));
        assert_eq!(thing("P_X_01"), Some(("X_01".into(), None)));
        assert_eq!((thing("P_C_001_Ground_01"), thing("Offset")), (None, None));
        assert_eq!(floor("トバリ:デパート 4F"), Some("3. OG".into()));
        assert_eq!((floor("ポケセン B1F"), floor("1F"), floor("ジム")), (Some("1. UG".into()), Some("EG".into()), None));
    }
}
