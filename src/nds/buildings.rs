//! What the buildings and objects of Pokémon Black and White are called.
//!
//! Models only have internal names like "c2_museum_01". The texts of the game
//! name the sights of each town, but nothing connects them with the models. The
//! table below does, checked against the rooms behind the doors. All others get
//! the place where they stand and what they are.

use super::rom::{Rom, narc};
use super::world::{self, Atlas};
use crate::cast::readable;
use crate::text;
use std::collections::{BTreeSet, HashMap};

/// Members of the text archive: names of places, and the texts of the town map
const PLACES: usize = 89;
const SIGHTS: usize = 185;

/// Models of a single, known building: text file and line of its name
const NAMED: [(&str, usize, usize); 23] = [
    ("pc_01", SIGHTS, 5),
    ("t1_labo_01", SIGHTS, 3),
    // The arena is in a restaurant.
    ("c1_rest_01", SIGHTS, 7),
    ("c1_school_01", SIGHTS, 9),
    ("c2_museum_01", SIGHTS, 14),
    ("c2_cafe_01", SIGHTS, 15),
    ("c03_gym_01", SIGHTS, 17),
    ("c04_gym_01", SIGHTS, 24),
    ("c04theater_01", SIGHTS, 26),
    ("c04station_01", SIGHTS, 27),
    ("c04ballpark_01", SIGHTS, 28),
    ("c04tcourt_01", SIGHTS, 29),
    ("c5_build_01", SIGHTS, 31),
    ("c5_market_01", SIGHTS, 33),
    ("c06_gym_01", SIGHTS, 36),
    ("c8_gym_01", SIGHTS, 46),
    ("c8_gym_02", SIGHTS, 46),
    ("mall_01", SIGHTS, 90),
    ("c11_untower_01", PLACES, 52),
    ("r7_toh_01", PLACES, 56),
    ("palpark_01", PLACES, 60),
    ("d13_house_01", PLACES, 63),
    ("d19_shirne01", PLACES, 70),
];

/// What models are, by their whole name or a word in it. Checked against
/// pictures of the models, as some words mislead.
const KINDS: [(&str, &str); 136] = [
    ("pc_01", "Pokémon-Center"),
    ("plant_01", "Hecke"),
    ("c04_plant_01", "Blumenbeet"),
    ("d7_machine_01", "Radlader"),
    ("d12_tower_01", "Leuchtturm"),
    ("tile_01", "Rohr"),
    ("tt_table01", "Rampe"),
    ("cart_01", "Lieferwagen"),
    ("c5_box_01", "Haus"),
    ("c6_plant_01", "Fabrik"),
    ("object01", "Statue"),
    ("object02", "Statue"),
    ("object03", "Statue"),
    ("house", "Haus"),
    ("bhouse", "Gewächshaus"),
    ("thouse", "Wohnwagen"),
    ("villa", "Villa"),
    ("build", "Gebäude"),
    ("buill", "Gebäude"),
    ("buildb", "Gebäude"),
    ("buildw", "Gebäude"),
    ("whouse", "Lagerhaus"),
    ("lhouse", "Leuchtturm"),
    ("labo", "Labor"),
    ("church", "Kirche"),
    ("tower", "Turm"),
    ("ctower", "Kontrollturm"),
    ("airport", "Flughafen"),
    ("windmill", "Windmühle"),
    ("inaba", "Hütte"),
    ("sodateya", "Pokémon-Pension"),
    ("nschool", "Kindergarten"),
    ("ruins", "Ruine"),
    ("gate", "Tor"),
    ("rgate", "Tor"),
    ("gateway", "Torbogen"),
    ("badgegate", "Ordenstor"),
    ("arch", "Laubengang"),
    ("door", "Tür"),
    ("entrance", "Eingang"),
    ("road", "Straße"),
    ("elevator", "Aufzug"),
    ("pcev", "Aufzug"),
    ("stair", "Treppe"),
    ("container", "Container"),
    ("ktmr", "Container"),
    ("ship", "Schiff"),
    ("fvessel", "Fischerboot"),
    ("plan", "Flugzeug"),
    ("crane", "Kran"),
    ("train", "Zug"),
    ("gtrain", "Modelleisenbahn"),
    ("conveyor", "Förderband"),
    ("belt", "Förderband"),
    ("machine", "Maschine"),
    ("pcmachine", "Maschine"),
    ("jyuuki", "Maschine"),
    ("dendo", "Ruhmeshalle"),
    ("carousel", "Karussell"),
    ("fwheel", "Riesenrad"),
    ("poke", "Pikachu-Figur"),
    ("statue", "Statue"),
    ("fountain", "Brunnen"),
    ("bell", "Glocke"),
    ("flag", "Flagge"),
    ("monolith", "Monolith"),
    ("pillar", "Säule"),
    ("kairyu", "Dragoran-Skelett"),
    ("sign", "Schild"),
    ("kanban", "Schild"),
    ("slamp", "Straßenlaterne"),
    ("light", "Licht"),
    ("ligth", "Laterne"),
    ("vender", "Automat"),
    ("dust", "Mülleimer"),
    ("fence", "Zaun"),
    ("slide", "Rutsche"),
    ("sandbox", "Sandkasten"),
    ("roadcone", "Leitkegel"),
    ("sandbag", "Sandhaufen"),
    ("fream", "Stahlträger"),
    ("drum", "Fass"),
    ("box", "Kiste"),
    ("parasol", "Sonnenschirm"),
    ("chair", "Stuhl"),
    ("pcchair", "Stuhl"),
    ("table", "Tisch"),
    ("pctable", "Tisch"),
    ("desk", "Tisch"),
    ("pcdesk", "Computertisch"),
    ("shelf", "Regal"),
    ("pcshelf", "Regal"),
    ("bed", "Bett"),
    ("sink", "Spüle"),
    ("ref", "Kühlschrank"),
    ("tv", "Fernseher"),
    ("monitor", "Bildschirm"),
    ("pc", "Computer"),
    ("wii", "Wii"),
    ("poster", "Poster"),
    ("art", "Bild"),
    ("win", "Fenster"),
    ("vase", "Vase"),
    ("cashier", "Kasse"),
    ("globe", "Globus"),
    ("globbe", "Globus"),
    ("chushion", "Sitzkissen"),
    ("mat", "Matte"),
    ("bottle", "Flasche"),
    ("piano", "Klavier"),
    ("drumset", "Schlagzeug"),
    ("tengai", "Baldachin"),
    ("mball", "Pokéball"),
    ("treasure", "Schatz"),
    ("quicksand", "Treibsand"),
    ("plant", "Pflanze"),
    ("thicket", "Busch"),
    ("tree", "Baum"),
    ("ptree", "Felsen"),
    ("dtree", "Baumstamm"),
    ("stump", "Baumstumpf"),
    ("grass", "Gras"),
    ("ground", "Boden"),
    ("lake", "See"),
    ("cloud", "Wolke"),
    ("kemuri", "Rauch"),
    ("rock", "Felsen"),
    ("searock", "Felsen"),
    ("drock", "Felsen"),
    ("denkiiwa", "Felsen"),
    ("stone", "Stein"),
    ("ice", "Eis"),
    ("fireplace", "Ofen"),
    ("warp", "Warpfeld"),
    ("outwarp", "Warpfeld"),
    ("pwarp", "Warpfeld"),
];

pub struct Buildings {
    texts: HashMap<usize, Vec<String>>,
    /// Places by model
    sites: HashMap<String, BTreeSet<String>>,
}

impl Buildings {
    pub fn read(rom: &Rom, atlas: &Atlas) -> Option<Self> {
        let file = rom.find_role("a/0/0/2")?;
        let members = narc(rom.data(file)).ok()?;
        // The sequels have a longer list of places, but another one of sights.
        let places = world::places(rom);
        let files: &[(usize, usize)] = if places == PLACES { &[(PLACES, PLACES), (SIGHTS, SIGHTS)] } else { &[(PLACES, places)] };
        let texts = files.iter().filter_map(|&(i, m)| Some((i, text::lines(members.get(m)?).ok()?))).collect();
        Some(Self { texts, sites: atlas.sites(rom).ok()? })
    }

    /// Without a table of places, buildings are only called by their kind.
    pub fn kinds() -> Self {
        Self { texts: HashMap::new(), sites: HashMap::new() }
    }

    /// The name of a building in the language of the game, or else its place and
    /// kind, like "Nevaio City, Haus".
    pub fn label(&self, model: &str) -> Option<String> {
        let named = NAMED.iter().find(|n| n.0 == model);
        let name = named.and_then(|(_, file, line)| self.texts.get(file)?.get(*line)).filter(|n| readable(n));
        if let Some(name) = name {
            return Some(name.clone());
        }
        // A model that stands in several places belongs to none of them.
        let place = self.sites.get(model).filter(|s| s.len() == 1).and_then(BTreeSet::first).map(String::as_str);
        let parts: Vec<&str> = place.into_iter().chain(kind(model)).collect();
        (!parts.is_empty()).then(|| parts.join(", "))
    }
}

fn kind(model: &str) -> Option<&'static str> {
    let find = |w: &str| KINDS.iter().find(|k| k.0 == w).map(|k| k.1);
    find(model).or_else(|| model.split(|c: char| !c.is_ascii_lowercase()).find_map(find))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buildings() -> Buildings {
        let sites = [
            ("c7_house_01", vec!["Nevaio City"]),
            ("c5_house_01", vec!["Marea City", "Route 6"]),
            ("gate_01", vec!["Route 9", "Route 11"]),
        ];
        let sites = sites.map(|(m, s)| (m.to_owned(), s.into_iter().map(str::to_owned).collect()));
        let mut sights = vec![String::new(); 15];
        sights[14] = "Museum von Septerna".into();
        Buildings { texts: HashMap::from([(SIGHTS, sights)]), sites: sites.into() }
    }

    #[test]
    fn names_come_from_the_game_if_it_has_one() {
        let b = buildings();
        assert_eq!(b.label("c2_museum_01").as_deref(), Some("Museum von Septerna"));
        assert_eq!(b.label("c7_house_01").as_deref(), Some("Nevaio City, Haus"));
        assert_eq!(b.label("xyz"), None);
    }

    #[test]
    fn models_in_several_places_only_show_their_kind() {
        let b = buildings();
        assert_eq!(b.label("c5_house_01").as_deref(), Some("Haus"));
        assert_eq!(b.label("gate_01").as_deref(), Some("Tor"));
    }

    #[test]
    fn whole_names_come_before_words() {
        assert_eq!(kind("c6_plant_01"), Some("Fabrik"));
        assert_eq!(kind("plant01"), Some("Pflanze"));
        assert_eq!(kind("d5container01"), Some("Container"));
        assert_eq!(kind("time_anime"), None);
    }
}
