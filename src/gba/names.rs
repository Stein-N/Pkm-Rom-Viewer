//! Names of things that have none in the cartridge: figures on the maps and
//! songs. All are known by their numbers only.

use super::rom::Rom;

/// The games differ in the numbers of songs and figures.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Edition {
    RubySapphire,
    Emerald,
    FireRedLeafGreen,
}

pub fn edition(rom: &Rom) -> Option<Edition> {
    match rom.code.get(..3)? {
        "AXV" | "AXP" => Some(Edition::RubySapphire),
        "BPE" => Some(Edition::Emerald),
        "BPR" | "BPG" => Some(Edition::FireRedLeafGreen),
        _ => None,
    }
}

/// Figures of Ruby, Sapphire and Emerald
const HOENN: [&str; 239] = [
    "Brix", "Brix · Eilrad", "Brix · Surfer", "Brix · VM-Einsatz", "Dicker Junge", "Ninjajunge", "Zwilling", "Junge 1", "Mädchen 1", "Junge 2",
    "Mädchen 2", "Kleiner Junge", "Kleines Mädchen", "Junge 3", "Mädchen 3", "Reicher Junge", "Frau 1", "Dicker Mann", "Pokéfan ♀", "Mann 1",
    "Frau 2", "Experte", "Expertin", "Mann 2", "Frau 3", "Pokéfan ♂", "Frau 4", "Koch", "Empfangsdame", "Alter Mann",
    "Alte Frau", "Camper", "Picknickerin", "Mann 3", "Frau 5", "Teenager", "Käfersammler", "Psycho", "Schuljunge", "Sammler",
    "Hexe", "Rayquaza · ruhend", "Schwimmer", "Schwimmerin", "Schwarzgurt", "Schönheit", "Forscher 1", "Göre", "Gentleman", "Matrose",
    "Angler", "Triathlet · Läufer", "Triathletin · Läuferin", "Tuberin", "Tuber", "Wanderer", "Triathlet · Radfahrer", "Triathletin · Radfahrerin", "Schwester", "Itemball",
    "Beerenbaum", "Beerenbaum · jung", "Beerenbaum · groß", "Brix · Kunstrad", "Professor Birk", "Mann 4", "Mann 5", "Reporter", "Reporterin", "Barde",
    "Anabel", "Tucker", "Greta", "Vincent", "Noland", "Lucy", "Natu-Puppe", "Magnetilo-Puppe", "Schiggy-Puppe", "Felino-Puppe",
    "Pikachu-Puppe", "Porygon2-Puppe", "Zerschneidbarer Baum", "Verkäufer", "Verkäuferin auf dem Dach", "Teala", "Zertrümmerbarer Fels", "Verschiebbarer Fels", "Boot von Mr. Brack", "Maike",
    "Maike · Eilrad", "Maike · Kunstrad", "Maike · Surfer", "Maike · VM-Einsatz", "Umzugswagen", "Muntier mit Kiste", "Muntier von hinten", "Tasche von Professor Birk", "Zigzachs 1", "Künstler",
    "Rivale Brix", "Rivale Brix · Eilrad", "Rivale Brix · Kunstrad", "Rivale Brix · Surfer", "Rivale Brix · VM-Einsatz", "Rivalin Maike", "Rivalin Maike · Eilrad", "Rivalin Maike · Kunstrad", "Rivalin Maike · Surfer", "Rivalin Maike · VM-Einsatz",
    "Kameramann", "Brix · Taucher", "Maike · Taucher", "Umzugskiste", "Seilbahn", "Forscher 2", "Devon-Mitarbeiter", "Team Aqua ♂", "Team Aqua ♀", "Team Magma ♂",
    "Team Magma ♀", "Ulrich", "Antonia", "Frosina", "Dragan", "Felizia", "Kamillo", "Walter", "Flavia", "Norman",
    "Wibke", "Svenja", "Ben", "Wassili", "Troy", "Heiko", "Kleiner Junge 3", "Brix · Angeln", "Maike · Angeln", "Alte Frau im Bad",
    "MS Tide", "Schatten des U-Boots", "Pichu-Puppe", "Pikachu-Puppe (Deko)", "Marill-Puppe", "Togepi-Puppe", "Feurigel-Puppe", "Endivie-Puppe", "Karnimani-Puppe", "Pummeluff-Puppe",
    "Mauzi-Puppe", "Piepi-Puppe", "Ditto-Puppe", "Kussilla-Puppe", "Geckarbor-Puppe", "Flemmli-Puppe", "Hydropi-Puppe", "Zwirrlicht-Puppe", "Isso-Puppe", "Puppance-Puppe",
    "Kecleon-Puppe", "Azurill-Puppe", "Eneco-Puppe", "Wablu-Puppe", "Schluppuck-Puppe", "Loturzel-Puppe", "Samurzel-Puppe", "Pika-Kissen", "Rundes Kissen", "Kuss-Kissen",
    "Zickzack-Kissen", "Spiral-Kissen", "Karo-Kissen", "Ball-Kissen", "Gras-Kissen", "Feuer-Kissen", "Wasser-Kissen", "Große Relaxo-Puppe", "Große Rizeros-Puppe", "Große Lapras-Puppe",
    "Große Bisaflor-Puppe", "Große Glurak-Puppe", "Große Turtok-Puppe", "Große Wailmer-Puppe", "Große Regirock-Puppe", "Große Regice-Puppe", "Große Registeel-Puppe", "Latias", "Latios", "Junge mit Game Boy",
    "Wettbewerbsrichter", "Brix · Gießen", "Maike · Gießen", "Brix · Dekorieren", "Maike · Dekorieren", "Adrian", "Marc", "Kyogre", "Groudon", "Fossil",
    "Regirock", "Regice", "Registeel", "Eneco", "Kecleon", "Kyogre · schlafend", "Groudon · schlafend", "Rayquaza", "Zigzachs 2", "Pikachu",
    "Azumarill", "Wingull", "Kecleon · Schatten", "Tuber · schwimmend", "Azurill", "Mutter", "Brix · Linkspiel", "Maike · Linkspiel", "Juan", "Scott",
    "Fiffyen", "Kyogre · seitlich", "Groudon · seitlich", "Bote vom Geheimgeschehen", "Statue im Knobelhaus", "Kirlia", "Zwirrklop", "Schwester der Kontaktebene", "Mogelbaum", "Mew",
    "Rot", "Blatt", "Deoxys", "Deoxys · Dreieck", "Brandon", "Brix · Rubin & Saphir", "Maike · Rubin & Saphir", "Lugia", "Ho-Oh",
];

/// What Ruby and Sapphire have in place of some of those
const RUBY: [(usize, &str); 12] = [
    (5, "Kleiner Junge 1"), (6, "Kleines Mädchen 1"), (15, "Junge 4"), (41, "Frau 8"), (70, "Hipster"), (71, "Tauscher"), (72, "Erzähler"),
    (73, "Plappermaul"), (95, "Maschock mit Kiste"), (96, "Maschock von hinten"), (98, "Fiffyen"), (189, "Junge 5"),
];

/// Figures of FireRed and LeafGreen
const KANTO: [&str; 152] = [
    "Rot", "Rot · Fahrrad", "Rot · Surfer", "Rot · VM-Einsatz", "Rot · Angeln", "Rot · Kampffahnder", "Rot · Kampffahnder auf dem Rad", "Blatt", "Blatt · Fahrrad", "Blatt · Surfer",
    "Blatt · VM-Einsatz", "Blatt · Angeln", "Blatt · Kampffahnder", "Blatt · Kampffahnder auf dem Rad", "Brix", "Maike", "Kleiner Junge", "Kleines Mädchen", "Teenager", "Junge",
    "Käfersammler", "Sitzender Junge", "Göre", "Frau 1", "Kampfgirl", "Mann", "Rocker", "Dicker Mann", "Frau 2", "Schönheit",
    "Mann mit Glatze", "Frau 3", "Alter Mann 1", "Alter Mann 2", "Alter Mann · liegend", "Alte Frau", "Tuber · schwimmend", "Tuberin", "Tuber", "Camper",
    "Picknickerin", "Ass-Trainer", "Ass-Trainerin", "Schwimmer · im Wasser", "Schwimmerin · im Wasser", "Schwimmer · an Land", "Schwimmerin · an Land", "Arbeiter", "Arbeiterin", "Team Rocket ♂",
    "Team Rocket ♀", "Junge mit Game Boy", "Pokémaniac", "Biker", "Schwarzgurt", "Forscher", "Wanderer", "Angler", "Medium", "Koch",
    "Polizist", "Gentleman", "Matrose", "Kapitän", "Schwester", "Empfangsdame", "Empfangsdame der Kontaktebene", "Empfangsherr", "Verkäufer", "Bote vom Geheimgeschehen",
    "Leiter des Trainerturms", "Professor Eich", "Blau", "Bill", "Siegfried", "Agathe", "Daisy", "Lorelei", "Mr. Fuji", "Bruno",
    "Rocko", "Misty", "Major Bob", "Erika", "Koga", "Sabrina", "Pyro", "Giovanni", "Mutter", "Celio",
    "Pokédude", "Arena-Berater", "Itemball", "Karte", "Pokédex", "Zerschneidbarer Baum", "Zertrümmerbarer Fels", "Verschiebbarer Fels", "Fossil", "Rubin",
    "Saphir", "Altbernstein", "Arenaschild", "Schild", "Trainertipps", "Klemmbrett", "Meteorit", "Lapras-Puppe", "Schnellboot", "Relaxo",
    "Habitak", "Tragosso", "Quappo", "Piepi", "Tauboss", "Pummeluff", "Taubsi", "Chaneira", "Amonitas", "Kangama",
    "Pikachu", "Enton", "Nidoran♀", "Nidoran♂", "Nidorino", "Mauzi", "Jurob", "Voltobal", "Flegmon", "Lahmus",
    "Machollo", "Knuddeluff", "Dodu", "Ibitak", "Maschock", "Lapras", "Zapdos", "Lavados", "Arktos", "Mewtu",
    "Mew", "Entei", "Suicune", "Raikou", "Lugia", "Ho-Oh", "Celebi", "Kabuto", "Deoxys · Verteidigungsform", "Deoxys · Angriffsform",
    "Deoxys · Normalform", "MS Anne",
];

pub fn figure(edition: Option<Edition>, k: usize) -> String {
    let name = match edition {
        Some(Edition::FireRedLeafGreen) => KANTO.get(k).copied(),
        Some(Edition::RubySapphire) => RUBY.iter().find(|r| r.0 == k).map(|r| r.1).or(HOENN.get(k).copied()),
        Some(Edition::Emerald) => HOENN.get(k).copied(),
        None => None,
    };
    format!("{k:03} {}", name.unwrap_or("Figur"))
}

const MUSIC: &str = "Musik";
const JINGLES: &str = "Jingles";

/// Sounds 1 to 269 of Emerald. The letter in front is the category: menu,
/// field, battle, weather, contest, others and moves.
const SOUNDS: [&str; 269] = [
    "mItem benutzen", "mPC · anmelden", "mPC · aus", "mPC · an", "mAuswahl", "mMenü öffnen", "fGegen die Wand", "fTür", "fAusgang", "fKante hinunter",
    "fFahrradklingel", "kNicht sehr effektiv", "kEffektiv", "kSehr effektiv", "kBall öffnet sich", "kPokémon besiegt", "kFlucht", "fSchiebetür", "fSchiff", "fKnall",
    "mPin", "mBoo", "kBall", "wWettbewerb · Platz", "sBuchstabe A", "sBuchstabe I", "sBuchstabe U", "sBuchstabe E", "sBuchstabe O", "sBuchstabe N",
    "mErfolg", "mFehlschlag", "kErfahrung", "fFahrradsprung", "fSchalter", "mKlick", "sFu Zaku", "wWettbewerb · Zustand sinkt", "fSturz in Bad Lavastadt", "fEistreppe",
    "fEis bricht", "fEis knackt", "fFallen", "fAufschließen", "fWarp hinein", "fWarp hinaus", "fSchutz", "fDrehtor", "fUmzugswagen fährt", "fUmzugswagen hält",
    "fUmzugswagen wird entladen", "fUmzugswagen · Tür", "sBeerenmixer", "mKarte", "mSpeichern", "kBall springt 1", "kBall springt 2", "kBall springt 3", "kBall springt 4", "kBall · Tausch",
    "kBall · Wurf", "sNote C", "sNote D", "sNote E", "sNote F", "sNote G", "sNote A", "sNote H", "sNote hohes C", "fPfütze",
    "fBrücke", "fItemradar", "fTürgong", "sBallon rot", "sBallon blau", "sBallon gelb", "fZerbrechliche Tür", "fSchlammball", "fVergiftung im Feld", "fRolltreppe",
    "rGewitter", "rGewitter endet", "rPlatzregen", "rPlatzregen endet", "rRegen", "rRegen endet", "rDonner 1", "rDonner 2", "fAufzug", "kWenig KP",
    "kErfahrung voll", "sRoulette · Kugel 1", "sRoulette · Kugel 2", "sSchwalbini · Flügelschlag", "mKasse", "wWettbewerb · Herz", "wWettbewerb · Vorhang auf", "wWettbewerb · Vorhang zu", "wWettbewerb · Symbol wechselt", "wWettbewerb · Symbol verschwindet",
    "wWettbewerb · Pokémon dreht sich", "kSchillernd", "sVorspann · Stoß", "kPorträt", "wApplaus", "fGetränkeautomat", "fKugel", "mPokédex · Blättern", "mPokédex · Seite", "mPokéNav · an",
    "mPokéNav · aus", "mPokédex · Suche", "sEi schlüpft", "kTeamanzeige erscheint", "kTeamanzeige · Ball", "kTeamanzeige verschwindet", "fGlasflöte", "aDonnerblitz 1", "aDonnerblitz 2", "aHärtner",
    "aNachtmahr", "aÜberwurf 1", "aÜberwurf 2", "aBlubber 1", "aBlubber 2", "aBlubber 3", "aRegentanz", "aZerschneider", "aFadenschuss 1", "aFadenschuss 2",
    "aSteinwurf", "aWindstoß 1", "aWindstoß 2", "aDuplexhieb", "aDoppelteam", "aKlingensturm 1", "aEissturm", "aDonnerwelle", "aKometenhieb", "aMegakick 1",
    "aMegakick 2", "aKrabbhammer", "aSprungkick", "aFlammenrad 1", "aFlammenrad 2", "aFlammenwurf", "aFeuerschlag", "aToxin", "aLäuterfeuer 1", "aLäuterfeuer 2",
    "aGlut", "aBodycheck", "aBlizzard 1", "aBlizzard 2", "aKratzer", "aKlammer", "aFlügelschlag", "aFliegen", "aSandwirbel", "aKlingensturm 2",
    "aBiss", "aKopfnuss", "aSurfer", "aHydropumpe", "aWhirlpool", "aHornattacke", "aRutenschlag", "aWeißnebel", "aGiftpuder", "aKlammergriff",
    "aDrachenwut", "aGesang", "aAbgesang", "aZahltag", "aSchaufler", "aIrrschlag", "aFinale", "aExplosion", "aAbsorber 2", "aAbsorber 1",
    "aKreideschrei", "aBlubbstrahl 1", "aBlubbstrahl 2", "aSuperschall", "aBauchtrommel", "aMetronom", "aKnochmerang", "aSchlecker", "aPsystrahl 1", "aFinte",
    "aSchwerttanz", "aSilberblick", "aAngeberei 1", "aAngeberei 2", "aVitalglocke", "aKonfustrahl", "aSchnarcher", "aDurchbruch", "aGigasauger", "aPsystrahl 2",
    "aSolarstrahl", "aBlättertanz", "aTeleport", "aKomprimator", "aNachahmer", "aSternschauer", "aReflektor", "aBarriere", "aScanner", "aZielschuss",
    "aMondschein", "aCharme", "aLadevorgang", "aStärke", "aHyperstrahl 1", "aKaskade", "aGegenschlag", "aSäurepanzer", "aSandsturm", "aTriplette 1",
    "aTriplette 2", "aZugabe 1", "aZugabe 2", "aStafette", "aMilchgetränk", "aAnziehung 1", "aAnziehung 2", "aMorgengrauen", "aSchmeichler", "aSandgrab",
    "aGrasflöte", "aEntfessler", "aTaucher", "aErdbeben", "aWindhose", "aLockduft", "aGähner", "aHimmelhieb", "aStatuswert steigt", "aHitzewelle",
    "aAufruhr", "aHagelsturm", "aKosmik-Kraft", "aTaumeltanz", "aStatuswert sinkt", "aDunkelnebel", "aHyperstrahl 2", "fTür (Kanto)", "mKarte umdrehen", "mKarten werden gemischt",
    "mKarte öffnet sich", "mBeutel · Cursor", "mBeutel · Fach", "mBall-Klick", "mKasse (Kanto)", "fSchiffshorn der MS Anne", "mHilfe öffnen", "mHilfe schließen", "mHilfe · Fehler", "fDeoxys bewegt sich",
    "sPokémon-Sprung · geschafft", "sPokémon-Sprung · verfehlt", "mPokéNav · Anruf", "mPokéNav · Auflegen", "kKampfarena · Zeit um 1", "kKampfarena · Zeit um 2", "fDuellkoloss · Vorhang zu", "fDuellkoloss · Vorhang auf", "fMogelbaum schüttelt sich",
];

/// Songs from number 350 on in Emerald. An asterisk marks short ones.
const SONGS: [&str; 209] = [
    "Wurzelheim (Test)", "Route 38 (Johto)", "*Pokémon gefangen", "Sieg gegen wildes Pokémon", "Sieg gegen Arenaleiter", "Sieg in der Pokémon Liga", "Kommunikationszentrum (Kristall)", "Marmoria City (Johto)", "Kampf gegen legendäre Raubkatze (Kristall)", "Route 101",
    "Route 110", "Route 120", "Blütenburg City", "Rosaltstadt", "Arena", "Surfer", "Blütenburgwald", "*Level-Aufstieg", "*Heilung", "*Orden erhalten",
    "*Item erhalten", "*Entwicklung geglückt", "*TM oder VM erhalten", "Museum in Seegraulb City", "Route 122", "Meeresmuseum", "*Entwicklung beginnt", "Entwicklung", "*Attacke vergessen", "Begegnung · Mädchen",
    "Begegnung · Mann", "Schiffswrack", "Baumhausen City", "Labor von Professor Birk", "Duellturm (Rubin & Saphir)", "Begegnung · Schwimmer", "Urzeithöhle", "*Beere erhalten", "Legendäres Pokémon erwacht", "*Spielautomat · Jackpot",
    "*Spielautomat · Gewinn", "*Pech gehabt", "Roulette", "Linkwettbewerb 1", "Linkwettbewerb 2", "Linkwettbewerb 3", "Linkwettbewerb 4", "Begegnung · Reiche", "Wiesenflur", "Metarost City",
    "Pokémon-Center", "Route 104", "Route 119", "Fahrrad", "Pokémon-Supermarkt", "Wurzelheim", "Schlotberg", "Begegnung · Frau", "Seegraulb City", "Wüste (Route 111)",
    "Hilferuf", "Unter Wasser", "Sieg gegen Trainer", "Titelbild", "Vorspann", "Begegnung · Maike", "Begegnung · Heftig", "Begegnung · Ass-Trainer", "Route 113", "Begegnung · Team Aqua",
    "Folge mir", "Begegnung · Brix", "Prachtpolis City", "Begegnung · Verdächtige", "Sieg gegen Team Aqua & Magma", "Seilbahn", "Spielhalle", "Faustauhaven", "Safari-Zone", "Siegesstraße",
    "Versteck von Team Aqua & Magma", "Seefahrt", "Pyroberg (innen)", "Graphitport City", "Pyroberg (außen)", "Trainerschule", "Ruhmeshalle", "Laubwechselfeld", "Versiegelte Kammer", "Wettbewerb · Sieger",
    "Wettbewerb", "Begegnung · Team Magma", "Vorspann · Kampf", "Ungewöhnliches Wetter", "Wetter · Groudon", "Xeneroville", "Wettbewerb · Ergebnis", "Raum der Ruhmeshalle", "Knobelhaus", "Begegnung · Zwillinge",
    "Begegnung · Top Vier", "Begegnung · Wanderer", "Wettbewerbshalle", "Begegnung · Reporter", "Begegnung · Champ", "Abspann", "Ende", "Kampfzone", "Kampfarena", "*Gewinnpunkte erhalten",
    "*PokéNav · Trainer registriert", "Kampfpyramide", "Kampfpyramide · Spitze", "Kampfpalast", "Rayquaza erscheint", "Duellturm", "*Symbol erhalten", "Duellkuppel", "Duellkoloss", "Kampffabrik",
    "Kampf gegen Rayquaza", "Kampf gegen Kampfkoryphäe", "Kampf gegen Mew", "Duellkuppel · Eingangshalle", "Kampf gegen wildes Pokémon", "Kampf gegen Team Aqua & Magma", "Kampf gegen Trainer", "Kampf gegen Arenaleiter", "Kampf gegen Champ", "Kampf gegen Regirock, Regice und Registeel",
    "Kampf gegen Kyogre und Groudon", "Kampf gegen Rivalen", "Kampf gegen Top Vier", "Kampf gegen Anführer von Team Aqua & Magma", "Folge mir (Kanto)", "Spielhalle (Kanto)", "Versteck von Team Rocket", "Arena (Kanto)", "Lied von Pummeluff", "Vorspann · Kampf (Kanto)",
    "Titelbild (Kanto)", "Zinnoberinsel", "Lavandia", "*Heilung (Kanto)", "Fahrrad (Kanto)", "Begegnung · Team Rocket", "Begegnung · Mädchen (Kanto)", "Begegnung · Junge (Kanto)", "Ruhmeshalle (Kanto)", "Vertania-Wald",
    "Mondberg", "Pokémon-Haus", "Abspann (Kanto)", "Route 1", "Route 24", "Route 3", "Route 11", "Siegesstraße (Kanto)", "Kampf gegen Arenaleiter (Kanto)", "Kampf gegen Trainer (Kanto)",
    "Kampf gegen wildes Pokémon (Kanto)", "Kampf gegen Champ (Kanto)", "Alabastia", "Labor von Professor Eich", "Professor Eich", "Pokémon-Center (Kanto)", "MS Anne", "Surfer (Kanto)", "Pokémon-Turm", "Silph Co.",
    "Fuchsania City", "Prismania City", "Sieg gegen Trainer (Kanto)", "Sieg gegen wildes Pokémon (Kanto)", "Sieg gegen Arenaleiter (Kanto)", "Orania City", "Marmoria City", "Begegnung · Rivale", "Rivale geht", "*Pokédex-Bewertung",
    "*Basis-Item erhalten", "*Pokémon gefangen · Anfang", "*Foto", "Game Freak", "Pokémon gefangen (Kanto)", "Neues Spiel · Anleitung", "Neues Spiel · Einleitung", "Neues Spiel · Ende", "Pokémon-Sprung", "Kontaktebene",
    "Netzwerkzentrum", "Geheimgeschehen", "Beerenpflücken", "Höhle der Eilande", "Lehr-TV · Sendung", "Route der Eilande", "Verlies der Eilande", "Eilande 1 bis 3", "Eilande 4 und 5", "Eilande 6 und 7",
    "*Pokéflöte", "Kampf gegen Deoxys", "Kampf gegen Mewtu", "Kampf gegen legendäres Pokémon", "Begegnung · Arenaleiter", "Begegnung · Deoxys", "Trainerturm", "Alabastia · langsam", "Lehr-TV · Menü",
];

/// Numbers in Emerald of the songs 256 to 271 of FireRed and LeafGreen
const SHARED: [usize; 16] = [368, 367, 370, 371, 369, 372, 387, 376, 377, 477, 476, 435, 389, 390, 378, 391];

/// The number that a sound or song of another edition has in Emerald
fn in_emerald(edition: Edition, k: usize) -> Option<usize> {
    match edition {
        Edition::Emerald => Some(k),
        Edition::RubySapphire => match k {
            0..=247 | 350..=456 => Some(k),
            457..=466 => Some(k + 17),
            _ => None,
        },
        Edition::FireRedLeafGreen => match k {
            0..=24 => Some(k),
            25..=47 => Some(k + 6),
            48..=255 => Some(k + 7),
            256..=271 => Some(SHARED[k - 256]),
            272..=346 => Some(k + 212),
            _ => None,
        },
    }
}

/// Category and name of a song. `player` is the voice of the engine that
/// plays it: the first one is for music.
pub fn song(edition: Option<Edition>, k: usize, player: u32) -> (&'static str, String) {
    let number = edition.and_then(|e| in_emerald(e, k));
    if let Some(name) = number.and_then(|n| SONGS.get(n.checked_sub(350)?)) {
        // The additions only tell the regions apart where both occur.
        let name = if edition == Some(Edition::FireRedLeafGreen) { name.trim_end_matches(" (Kanto)") } else { name };
        return match name.strip_prefix('*') {
            Some(n) => (JINGLES, format!("{k:04} {n}")),
            None => (MUSIC, format!("{k:04} {name}")),
        };
    }
    if let Some(name) = number.and_then(|n| SOUNDS.get(n.checked_sub(1)?)) {
        let group = match name.as_bytes()[0] {
            b'm' => "Effekte · Menü",
            b'f' => "Effekte · Feld",
            b'k' => "Effekte · Kampf",
            b'r' => "Effekte · Wetter",
            b'w' => "Effekte · Wettbewerb",
            b'a' => "Effekte · Attacken",
            _ => "Effekte · Weitere",
        };
        return (group, format!("{k:04} {}", &name[1..]));
    }
    match (edition, k) {
        (Some(Edition::Emerald), 559..=609) | (Some(Edition::RubySapphire), 248..=298) => ("Effekte · Barde", format!("{k:04} Laut")),
        (Some(Edition::RubySapphire), 467) => (MUSIC, format!("{k:04} Radioturm (Johto)")),
        _ if player == 0 => (MUSIC, format!("Lied {k:04}")),
        _ => ("Effekte · Weitere", format!("Klang {k:04}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn songs_are_known_in_all_editions() {
        use Edition::*;
        let name = |e, k| song(Some(e), k, 0).1;
        assert_eq!((name(Emerald, 405), name(RubySapphire, 405)), ("0405 Wurzelheim".into(), "0405 Wurzelheim".into()));
        assert_eq!((name(Emerald, 476), name(RubySapphire, 459)), ("0476 Kampf gegen Trainer".into(), "0459 Kampf gegen Trainer".into()));
        assert_eq!((name(Emerald, 512), name(FireRedLeafGreen, 300)), ("0512 Alabastia".into(), "0300 Alabastia".into()));
        assert_eq!((name(Emerald, 558), name(FireRedLeafGreen, 346)), ("0558 Lehr-TV · Menü".into(), "0346 Lehr-TV · Menü".into()));
        assert_eq!(song(Some(FireRedLeafGreen), 256, 2), (JINGLES, "0256 Heilung".into()));
        assert_eq!(song(Some(Emerald), 118, 1), ("Effekte · Attacken", "0118 Donnerblitz 1".into()));
        assert_eq!(song(Some(FireRedLeafGreen), 111, 1), ("Effekte · Attacken", "0111 Donnerblitz 1".into()));
        assert_eq!(song(Some(FireRedLeafGreen), 25, 1).1, "0025 Erfolg");
        assert_eq!(song(Some(Emerald), 269, 1).1, "0269 Mogelbaum schüttelt sich");
        assert_eq!(song(None, 301, 0), (MUSIC, "Lied 0301".into()));
        assert_eq!(song(None, 5, 1), ("Effekte · Weitere", "Klang 0005".into()));
    }

    #[test]
    fn figures_are_known_in_all_editions() {
        let name = |e, k| figure(e, k);
        assert_eq!(name(Some(Edition::Emerald), 95), "095 Muntier mit Kiste");
        assert_eq!(name(Some(Edition::RubySapphire), 95), "095 Maschock mit Kiste");
        assert_eq!(name(Some(Edition::FireRedLeafGreen), 71), "071 Professor Eich");
        assert_eq!((name(Some(Edition::Emerald), 238), name(None, 7)), ("238 Ho-Oh".into(), "007 Figur".into()));
    }
}
