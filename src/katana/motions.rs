//! Finds the animations of a model. The game only keeps hashes of their names,
//! but the names follow from the one of the model and a number.

use super::hash;

/// Animations of the older games, with the names they have there. Those for the
/// water are 10000 higher, those for the air 20000.
const COMMON: [&str; 53] = [
    "00000_defaultwait01_loop", "00001_battlewait01_loop", "00010_defaultidle01", "00011_defaultidle02", "00021_turn_r090", "00024_turn_l090",
    "00030_walk01_loop", "00100_run01_loop", "00140_stepin01", "00145_stepout01", "00150_jump01", "00270_rest01", "00280_sleep01", "00290_eat01",
    "00293_eat02", "00300_roar01", "00320_refresh01", "00330_search01", "00400_attack01", "00410_attack02", "00420_attack03", "00450_rangeattack01",
    "00460_rangeattack02", "00500_damage01", "00501_damage02", "00510_stun01", "00520_down01", "00550_glad01", "00560_notice01", "00563_hate01",
    "08000_eye01", "08100_mouth01", "08200_loop01", "08300_default_loop01", "00451_extend01", "00452_shrink",
    // Numbers of species that were not taken from Scarlet and Violet
    "00011_defaultidle01", "00041_walk01_loop", "00071_run01_loop", "00250_refresh01", "00260_search01", "00350_glad01", "00360_notice01",
    "00363_hate01", "01000_battlewait01", "01300_roar01", "01400_attack01", "01410_attack02", "01450_rangeattack01", "01460_rangeattack02",
    "01500_damage01", "01501_damage02", "01520_down01",
];

/// More of them, of which only the hash of the end of the name is known. The
/// labels tell what they look like.
const NAMELESS: [(u32, &str); 6] = [
    (0x5317_FF74, "Brüllen 2"), (0xB6AB_C471, "Verharren"), (0xB99E_74D6, "Ducken"), (0x6A41_9171, "Aufrichten"),
    (0xBCF9_2946, "Drehung 1"), (0xC040_8E4F, "Drehung 2"),
];

/// Labels for the beginning, the repeated part and the end of a movement by
/// the number of the first one
type Phases = &'static [(u32, &'static str)];
type Labels = &'static [(u32, &'static str)];

const CREATURE_PHASES: Phases = &[
    (1500, "Gehen · Wasser oder Luft"), (1600, "Rennen · Wasser oder Luft"), (2020, "Schlafen"), (2025, "Schlafen · Wasser oder Luft"), (2030, "Essen"),
    (2035, "Essen · Wasser oder Luft"), (2280, "Ohnmacht"), (2285, "Ohnmacht · Wasser oder Luft"), (2290, "Ohnmacht · Wasser oder Luft"),
];
const CREATURE: Labels = &[
    (0, "Stehen"), (5, "Stehen"), (100, "Stehen · Wasser oder Luft"), (1000, "Gehen"), (1001, "Gehen · Schleife"), (1002, "Gehen · Ende"),
    (1010, "Gehen · Wasser oder Luft"), (1100, "Rennen"), (1101, "Rennen · Schleife"), (1102, "Rennen · Ende"), (1110, "Rennen · Wasser oder Luft"),
    (1200, "Sprung · Start"), (1201, "Sprung · Luft"), (1202, "Sprung · Landung"), (1210, "Sprung · Wasser oder Luft · Start"),
    (1211, "Sprung · Wasser oder Luft"), (1212, "Sprung · Wasser oder Luft · Landung"), (1400, "Drehung nach rechts"), (1401, "Drehung nach links"),
    (1700, "Sprung · Wasser oder Luft · Start"), (1701, "Sprung · Wasser oder Luft"), (1702, "Sprung · Wasser oder Luft · Ende"), (2000, "Reden"),
    (2005, "Reden · Wasser"), (2040, "Brüllen"), (2045, "Brüllen · Wasser oder Luft"), (2050, "Warten 1"), (2055, "Warten 1 · Wasser oder Luft"),
    (2060, "Warten 2"), (2065, "Warten 2 · Wasser oder Luft"), (2070, "Schütteln"), (2075, "Schütteln · Wasser oder Luft"), (2080, "Freude"),
    (2085, "Freude"), (2090, "Bemerken"), (2095, "Bemerken · Wasser oder Luft"), (2100, "Ablehnung"), (2105, "Ablehnung · Wasser oder Luft"),
    (2110, "Geben"), (2115, "Geben · Wasser"), (2120, "Nehmen"), (2125, "Nehmen · Wasser"), (2170, "Wut"), (2175, "Wut · Wasser"),
    (2180, "Niedergeschlagen"), (2185, "Niedergeschlagen · Wasser"), (2190, "Tatendrang"), (2195, "Tatendrang · Wasser"), (2200, "Staunen"),
    (2205, "Staunen · Wasser"), (2210, "Nachdenken"), (2215, "Nachdenken · Wasser"), (2230, "Gefühl 1"), (2240, "Gefühl 2"),
    (2510, "Brüllen · Wasser oder Luft"), (2540, "Freude · Luft"), (2550, "Bemerken · Wasser"), (2560, "Ablehnung · Luft"), (3000, "Nahangriff 1"),
    (3005, "Nahangriff 1 · Wasser oder Luft"), (3010, "Nahangriff 2"), (3015, "Nahangriff 2 · Wasser oder Luft"), (3020, "Fernangriff 1"),
    (3025, "Fernangriff 1 · Wasser oder Luft"), (3030, "Fernangriff 2"), (3035, "Fernangriff 2 · Wasser oder Luft"), (3040, "Spezial 1"),
    (3050, "Spezial 2"), (3100, "Nahangriff 1 · Wasser oder Luft"), (3110, "Fernangriff 2 · Wasser oder Luft"), (3150, "Treffer 1"), (3151, "Treffer 2"),
    (3155, "Treffer 1 · Wasser oder Luft"), (3156, "Treffer 2 · Wasser"), (3160, "Lähmung"), (3165, "Treffer 2 · Wasser oder Luft"), (3170, "Lähmung"),
    (3175, "Lähmung · Wasser"),
];

const PLAYER_PHASES: Phases = &[
    (1401, "Leiter hinauf"), (1404, "Leiter hinab"), (1412, "Stange hinab"), (1500, "Lore"), (2040, "Nachdenken"), (2050, "Sitzen"),
    (2060, "Schlafen · links"), (2070, "Essen"), (2111, "Freude"), (2130, "Einsaugen"), (2136, "Einsaugen · Luft"), (2150, "Wirbeln"),
    (2153, "Wirbeln rückwärts"), (2260, "Tauchen"), (2330, "Beförderer"), (2420, "Wippe"), (3000, "Werkelhaltung"), (3500, "Ausspuckhaltung"),
    (4091, "Schaufler"), (4120, "Stärke"), (4140, "Wasser ausspucken"), (5020, "Ohnmacht"), (6020, "Major Bob"), (6030, "Erika"), (6040, "Koga"),
    (6050, "Sabrina"), (6080, "Bruno"), (6120, "Herbeiwinken"), (6135, "Danke"), (6140, "Verlegen"), (6145, "Dösen"),
    (6151, "Warten auf Einschlagen"), (6155, "Stolz"), (6160, "Lächeln"), (6165, "Klatschen"), (6170, "Daumen hoch"), (6230, "Fauchen"),
    (6235, "Los geht's"), (6240, "Jubeln"), (6243, "Jubeln · rechts"), (6246, "Jubeln · links"), (6260, "Aufwärmen"), (6280, "Umarmung"),
    (6290, "Wangenherz"), (6330, "Luftgitarre"), (6340, "Singen"), (6350, "Breakdance"), (6370, "Friedenszeichen"),
    (7003, "Schweif einziehen"), (7006, "Tauchen · Ausspucken"), (7503, "Blase · Ausspucken"), (8050, "Auftauchen"), (8060, "Abtauchen"),
];
const PLAYER: Labels = &[
    (0, "Stehen"), (1001, "Gehen"), (1002, "Gehen · Ende"), (1006, "Tragen · Gehen"), (1007, "Tragen · Gehen · Ende"),
    (1010, "Ausspucken · Gehen"), (1011, "Ausspucken · Gehen · Ende"), (1101, "Rennen"), (1102, "Rennen · Ende"), (1106, "Tragen · Rennen"),
    (1107, "Tragen · Rennen · Ende"), (1110, "Ausspucken · Rennen"), (1111, "Ausspucken · Rennen · Ende"), (1200, "Sprung · Start"),
    (1201, "Sprung · Luft"), (1202, "Sprung · Landung"), (1203, "Sprung · Landung groß"), (1204, "Sprung · Landung mittel"),
    (1220, "Ausspucken · Sprung · Start"), (1222, "Ausspucken · Sprung · Landung"), (1407, "Leiter aufstellen"), (1415, "Stange aufstellen"),
    (2000, "Reden"), (2020, "Aufheben"), (2021, "Aufheben · oben"), (2030, "Staunen"), (2053, "Sitzen · Drehung nach links"),
    (2054, "Sitzen · Drehung nach rechts"), (2055, "Sitzen · Start links"), (2056, "Sitzen · Start rechts"), (2057, "Sitzen · Ende am Platz"),
    (2063, "Schlafen · rechts · Start"), (2064, "Schlafen · rechts · Ende"), (2067, "Schlafen · Ende am Platz"), (2080, "Geben"),
    (2085, "Nehmen"), (2090, "Schlagen"), (2100, "Enttäuschung"), (2110, "Freude"), (2115, "Haus betreten"), (2119, "Haus betreten · U-Boot"),
    (2120, "Haus verlassen"), (2124, "Haus verlassen · U-Boot"), (2133, "Einsaugen · Schlucken"), (2134, "Einsaugen · Gehen"),
    (2135, "Einsaugen · Gehen · Ende"), (2139, "Einsaugen · Luft · Schlucken"), (2160, "Gruß"), (2200, "Ja"), (2230, "Notausstieg · Start"),
    (2235, "Notausstieg · Ende"), (2250, "Knallbonbon"), (2300, "Baden · Start links"), (2301, "Baden · Start rechts"),
    (2302, "Baden · Schleife"), (2303, "Baden · Ende links"), (2304, "Baden · Ende rechts"), (2325, "Ausspucken · Übergang zum Rennen"),
    (3011, "Schritt vor · Schleife"), (3021, "Schritt zurück · Schleife"), (3031, "Schritt nach links · Schleife"),
    (3041, "Schritt nach rechts · Schleife"), (3050, "Umdrehen · rechts"), (3051, "Umdrehen · links"), (3060, "Hinstellen"), (3070, "Pflanzen"),
    (3080, "Selbstaufnahme · links"), (3081, "Selbstaufnahme · rechts"), (3082, "Selbstaufnahme · links · Bewegung"),
    (3083, "Selbstaufnahme · rechts · Bewegung"), (4000, "Blattwerk"), (4001, "Blattwerk · Auslösung"), (4010, "Umgraben"),
    (4011, "Umgraben · Schleife"), (4020, "Aquaknarre"), (4021, "Aquaknarre · Auslösung"), (4030, "Ausspucken"), (4031, "Ausspucken · oben"),
    (4032, "Ausspucken · unten"), (4033, "Ausspucken · nach unten"), (4035, "Ausspucken · Luft"), (4040, "Zerschneider"),
    (4041, "Zerschneider · oben"), (4042, "Zerschneider · unten"), (4044, "Zerschneider · Auslösung"), (4045, "Zerschneider · oben · Auslösung"),
    (4046, "Zerschneider · unten · Auslösung"), (4050, "Surfer · Start"), (4051, "Surfer · Ende"), (4060, "Kopfnuss"),
    (4061, "Kopfnuss · Auslösung"), (4070, "Zertrümmerer · Start"), (4071, "Zertrümmerer · rechts"), (4072, "Zertrümmerer · links"),
    (4073, "Zertrümmerer · rechts · Ende"), (4074, "Zertrümmerer · links · Ende"), (4090, "Schaufler"), (4100, "Zertrümmerer · oben · Start"),
    (4101, "Zertrümmerer · unten · Start"), (4130, "Zertrümmerer · Luft"), (4135, "Zerschneider · Luft"), (4300, "Aquaknarre · Wasser · Start"),
    (4310, "Aquaknarre · Wasser · Auslösung"), (5000, "Treffer"), (6127, "Winken"), (6150, "Einschlagen"), (6300, "Hinsetzen · Start"),
    (6301, "Hinsetzen · Schleife"), (6303, "Hinsetzen · Ende"), (6320, "Schulterzucken"), (7001, "Tauchen · Auslösung"),
    (7002, "Tauchen · Auflösung"), (7009, "Schweif einziehen · Auslösung"), (7010, "Schweif einziehen · Auflösung"),
    (7011, "Tauchen · Ausspucken · Auslösung"), (7012, "Tauchen · Ausspucken · Auflösung"), (7501, "Blase · Auslösung"),
    (7502, "Blase · Auflösung"), (7506, "Blase · Ausspucken · Auslösung"), (7507, "Blase · Ausspucken · Auflösung"),
    (7512, "Blase · Einsaugen · Auslösung"), (7513, "Blase · Einsaugen · Auflösung"), (7516, "Blase · Wasser · Auslösung"),
    (7517, "Blase · Wasser · Auflösung"), (8000, "Wasser · Stehen"), (8010, "Wasser · Gehen"), (8011, "Wasser · Gehen · Ende"),
    (8015, "Wasser · Rennen"), (8016, "Wasser · Rennen · Ende"), (8020, "Wasser · Nein"),
];

/// Poses for parts of the face. The ends of their names are only known as
/// hashes, the labels tell what they look like.
const FACES: [(u32, &str, &str); 32] = [
    (0x621C_2B89, EYES, "normal"), (0x0FFB_DEB4, EYES, "normal · zu"), (0xA354_3129, EYES, "geschlossen"), (0x92C7_6E72, EYES, "lachend"),
    (0x8710_DF91, EYES, "fröhlich"), (0x7C28_9B06, EYES, "fröhlich · zu"), (0x0D3D_7BD9, EYES, "wütend"), (0x0255_374E, EYES, "wütend · zu"),
    (0x5946_3EA8, EYES, "traurig"), (0xF890_535D, EYES, "traurig · zu"), (0xC127_6B87, EYES, "weinend"), (0x6071_803C, EYES, "weinend · zu"),
    (0x02D8_186D, EYES, "überrascht"), (0xE60B_1162, EYES, "überrascht · zu"), (0xE09D_3D07, EYES, "besonders"), (0x2A95_BEF2, EYES, "besonders · zu"),
    (0xF700_DE4A, EYES, "lächelnd"), (0xA4E0_9175, EYES, "lächelnd · zu"), (0x0186_ECF8, EYES, "schmollend"), (0xF69E_A86D, EYES, "schmollend · zu"),
    (0xAA67_36C4, EYES, "betrübt"), (0x835C_75DA, EYES, "Backen aufblasen"), (0x1798_19FE, EYES, "ruhig · zu"), (0x0981_67C9, EYES, "ruhig"),
    (0x83F4_69D3, MOUTH, "normal · zu"), (0x8BA6_0F32, MOUTH, "normal · offen"), (0x9BA6_71D9, MOUTH, "fröhlich · zu"),
    (0x8A29_785A, MOUTH, "fröhlich · offen"), (0xA6F7_4E61, MOUTH, "traurig · zu"), (0x3BDC_0122, MOUTH, "traurig · offen"),
    (0x8FEF_E2F8, MOUTH, "besonders · zu"), (0x7E72_E979, MOUTH, "besonders · offen"),
];
/// The player has one pose for the whole face.
const FACE: &str = "Skelett · Gesicht";
/// Kinds of animations that can run at the same time. They are applied in
/// alphabetical order, the face has to come last.
const BODY: &str = "Skelett";
const EYES: &str = "Skelett · Augen";
const MOUTH: &str = "Skelett · Mund";

/// Looks of the player that move in their own way
const TRANSFORMED: [&str; 4] = ["NAMINORI", "SORAWOTOBU", "KOROGARU", "DENJIFUYU"];
const TRANSFORMED_LABELS: Labels = &[
    (0, "Stehen"), (1000, "Gehen"), (1100, "Rennen"), (1200, "Sprung · Start"), (1201, "Sprung · Luft"), (1202, "Sprung · Landung"),
    (4000, "Verwandlung · Start"), (4001, "Verwandlung · Ende"),
];

/// Animations of furniture and plants. Which of them an object uses is only
/// known to the program of the game.
pub fn of_objects() -> Vec<Motion> {
    (0..10000).map(|n| Motion { name: format!("BP_{n:04}"), id: id(&format!("BP_{n:04}")), kind: BODY }).collect()
}

/// An animation a model may have
pub struct Motion {
    pub name: String,
    /// Number of the object
    pub id: u32,
    pub kind: &'static str,
}

const TYPE: &str = "CE1ResourceAnimationModel［";

/// Number of the object with an animation
fn id(name: &str) -> u32 {
    hash(&format!("{TYPE}{name}］"))
}

fn label(number: u32, phases: Phases, labels: Labels) -> Option<String> {
    let phase = |(first, name): &(u32, &str)| {
        let part = ["Start", "Schleife", "Ende"].get(number.checked_sub(*first)? as usize)?;
        Some(format!("{name} · {part}"))
    };
    let named = labels.iter().find(|l| l.0 == number).map(|l| l.1.to_owned());
    named.or_else(|| phases.iter().find_map(phase))
}

/// Hash of a text whose end is only known as a hash.
fn join(start: &str, rest: u32) -> u32 {
    (0..start.len()).fold(1u32, |p, _| p.wrapping_mul(31)).wrapping_mul(rest).wrapping_add(hash(start))
}

/// All numbers of an animation set that starts with `name`.
fn numbered(name: &str, ending: &str, phases: Phases, labels: Labels) -> impl Iterator<Item = Motion> {
    let extra = match ending {
        "_w_m" => " · Panzer",
        "_w_d" => " · Blase",
        _ => "",
    };
    (0..10000).map(move |n| {
        let label = label(n, phases, labels).map_or(String::new(), |l| format!(" {l}"));
        Motion { name: format!("{n:04}{label}{extra}"), id: id(&format!("{name}_{n:04}{ending}")), kind: BODY }
    })
}

/// Animations a model with this internal name can have, the best ones first.
/// Most of them do not exist.
pub fn of_model(path: &str) -> Vec<Motion> {
    let part = |from: usize| path.get(from..).unwrap_or("");
    let digits = path.get(2..7).filter(|d| d.bytes().all(|b| b.is_ascii_digit()));
    let Some(number) = digits.and_then(|d| d.parse::<u32>().ok()) else { return Vec::new() };
    // "FUSHIGIBANA_01_00": name, form and its version
    let mut look = part(8).rsplitn(3, '_');
    let (version, form, name) = (look.next().unwrap_or(""), look.next().unwrap_or(""), look.next().unwrap_or(""));
    let creature = path.starts_with("PM");
    let faces = FACES.iter().map(|&(rest, kind, name)| {
        let id = join(&format!("{TYPE}{path}"), rest);
        Motion { name: name.to_owned(), id, kind: if creature { kind } else { FACE } }
    });
    if creature {
        let own = [format!("{name}_{form}_{version}"), name.to_owned(), format!("{name}_MO")];
        let own = own.iter().flat_map(|n| numbered(n, "", CREATURE_PHASES, CREATURE));
        let mut common = Vec::new();
        for (form, version) in [(form, version), (form, "51"), (form, "00"), ("00", "00")] {
            for n in COMMON {
                for place in ["0", "1", "2"] {
                    let name = format!("{place}{}", &n[1..]);
                    let id = id(&format!("gf_pm{number:04}_{form}_{version}_{name}"));
                    common.push(Motion { name, id, kind: BODY });
                }
            }
            let start = format!("{TYPE}gf_pm{number:04}_{form}_{version}");
            common.extend(NAMELESS.iter().map(|&(rest, name)| Motion { name: name.to_owned(), id: join(&start, rest), kind: BODY }));
        }
        return own.chain(common).chain(faces).collect();
    }
    if let Some(name) = TRANSFORMED.iter().find(|t| **t == name) {
        return numbered(name, "", &[], TRANSFORMED_LABELS).chain(faces).collect();
    }
    if path.starts_with("PC00000") {
        return ["", "_w_m", "_w_d"].iter().flat_map(|e| numbered("PC", e, PLAYER_PHASES, PLAYER)).chain(faces).collect();
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(path: &str, name: &str) -> Vec<(&'static str, u32)> {
        of_model(path).into_iter().filter(|m| m.name == name).map(|m| (m.kind, m.id)).collect()
    }

    #[test]
    fn names_lead_to_the_animations() {
        // Numbers of objects in the game
        assert!(find("PM00838_TOROGGON_00_00", "00300_roar01").contains(&(BODY, 0xCC31_AACC)));
        assert!(find("PM00143_KABIGON_00_01", "2026 Schlafen · Wasser oder Luft · Schleife").contains(&(BODY, 0x1ABA_63B3)));
        assert!(find("PC00000_00_00", "1101 Rennen · Panzer").contains(&(BODY, 0x8F1F_2749)));
        assert_eq!(find("PC00001_NAMINORI_00_00", "1000 Gehen"), [(BODY, id("NAMINORI_1000"))]);
        assert!(of_objects().iter().any(|m| m.name == "BP_1009" && m.id == id("BP_1009")));
        for odd in ["", "PM", "PM0002ä_X_00_00", "PC_HAIR_0001", "0000000a"] {
            assert!(of_model(odd).is_empty(), "{odd}");
        }
    }

    #[test]
    fn labels_tell_the_phase() {
        let l = |n| label(n, PLAYER_PHASES, PLAYER);
        assert_eq!([l(2130), l(2132), l(2133), l(9999)].map(|l| l.unwrap_or_default()), ["Einsaugen · Start", "Einsaugen · Ende", "Einsaugen · Schlucken", ""]);
    }

    #[test]
    fn hashes_are_joined() {
        assert_eq!(join("Pika", hash("chu")), hash("Pikachu"));
        assert_eq!(join("", hash("é")), hash("é"));
        let faces = of_model("PM00025_PIKACHU_00_00").into_iter().filter(|m| m.kind != BODY).count();
        assert_eq!(faces, FACES.len());
    }
}
