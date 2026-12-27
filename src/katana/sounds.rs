//! Names and groups of the sounds. The banks of voices, steps and actions only
//! contain hashes, so their names are guessed.

use super::archive::Archive;
use super::{hash, ktsr};
use rayon::prelude::*;
use std::collections::HashMap;

pub const VOICES: &str = "Pokémon-Rufe";
const OTHER: &str = "Weitere Sounds";

/// Beginnings of the names of banks and their groups in the order of the list
const GROUPS: [(&str, &str); 14] = [
    ("BGM_CD", "Musik · CDs"),
    ("BGM", "Musik"),
    ("PV_", VOICES),
    ("SE_SYS", "Effekte · Menü"),
    ("SE_ACT_PC", "Effekte · Spielfigur"),
    ("SE_ACT_NPC", "Effekte · Pokémon"),
    ("SE_FS", "Effekte · Schritte"),
    ("SE_BLC", "Effekte · Blöcke & Möbel"),
    ("SE_GMK", "Effekte · Spielelemente"),
    ("SE_ITM", "Effekte · Items"),
    ("SE_AMB_OBJ", "Effekte · Umgebung"),
    ("SE_AMB", "Effekte · Umgebung"),
    ("SE_EVT", "Effekte · Zwischensequenzen"),
    ("", OTHER),
];
const BANKS: [&str; 15] = [
    "BGM", "BGM_CD", "SE_SYS", "SE_AMB", "SE_AMB_OBJ", "SE_EVT", "SE_EVT_A", "SE_EVT_ED", "SE_GMK", "SE_BLC", "SE_ITM", "SE_ACT_PC",
    "SE_ACT_NPC", "SE_FS_PC", "SE_FS_NPC",
];

/// Voices of a species: middle of the names, label
const MOODS: [(&str, &str); 5] = [
    ("Neutral", "ruhig"), ("PositiveW", "erfreut"), ("PositiveS", "begeistert"), ("NegativeW", "verstimmt"), ("NegativeS", "wütend"),
];
const LENGTHS: [(&str, &str); 2] = [("Short", "kurz"), ("Long", "lang")];

/// Names of effects that no file contains
const EFFECTS: [&str; 85] = [
    "SE_ACT_PC_GRAB", "SE_ACT_PC_HUNGRY", "SE_ACT_PC_CRAFT_LOOP", "SE_ACT_PC_SHALLOW", "SE_ACT_PC_SHALLOW_SIGN", "SE_ACT_PC_EAT",
    "SE_ACT_PC_INHALE_LOOP", "SE_ACT_PC_INHALE_WATER_LOOP", "SE_ACT_PC_SKILL_DIG", "SE_ACT_PC_HEADBUTT_SIGN", "SE_ACT_PC_HEADBUTT_SWING_S",
    "SE_ACT_PC_HEADBUTT_SWING_L", "SE_ACT_PC_LEAFAGE_BLOOM", "SE_ACT_PC_LEAFAGE_SIGN", "SE_ACT_PC_MOTION_JUMP", "SE_ACT_PC_MOTION_SPIN_START",
    "SE_ACT_PC_MOTION_SPIN_END", "SE_ACT_PC_MOTION_WEAK", "SE_ACT_PC_MOTION_NORMAL", "SE_ACT_PC_MOTION_REPEL", "SE_ACT_PC_TRANSFORM_SPIN",
    "SE_ACT_PC_TRANSFORM_SIGN", "SE_ACT_PC_ROLLOUT_JUMP", "SE_ACT_PC_ROLLOUT_REPEL", "SE_ACT_PC_ROLLOUT_STOP", "SE_ACT_PC_FLY_FLAP_MIDDLE",
    "SE_ACT_PC_SPIT_OUT", "SE_ACT_PC_POKEDEX_OPEN", "SE_ACT_PC_POKEDEX_HOLD", "SE_ACT_PC_SURF_JUMP", "SE_ACT_PC_SURF_LAND",
    "SE_ACT_PC_SURF_WATERFALL_LOOP", "SE_ACT_PC_SWIM_FAST", "SE_ACT_PC_PICK_UP", "SE_ACT_PC_LAVA_SMOKE", "SE_ACT_PC_LAND_GATHER_LARGE",
    "SE_ACT_PC_APPEAR_BALL", "SE_ACT_PC_ROLL_ATTACK_LOOP", "SE_ACT_PC_TROLLEY_STOP", "SE_ACT_PC_TROLLEY_CHANGE", "SE_ACT_PC_S004_FUTON_IN",
    "SE_ACT_PC_S004_FUTON_OUT", "SE_ACT_NPC_SLEEP_LOOP", "SE_ACT_NPC_APPEAR", "SE_ACT_NPC_ROLL_LOOP", "SE_ACT_NPC_ROLL_LOOP_START",
    "SE_ACT_NPC_WHOOSH_L", "SE_ACT_NPC_DIG", "SE_ACT_NPC_EAT_S", "SE_ACT_NPC_EAT_M", "SE_ACT_NPC_EAT_L", "SE_ACT_NPC_MYU_SPIN",
    "SE_ACT_NPC_MYU_SPIN_END", "SE_ACT_NPC_DERIBADO_FLAP", "SE_ACT_NPC_SHARITATSU_TRANSFORM_START", "SE_ACT_NPC_SHARITATSU_TRANSFORM_END",
    "SE_ACT_NPC_BORUKENION_FIREWORK", "SE_ACT_NPC_HANEKKO_FLAP", "SE_ACT_NPC_WATER_JET_LOOP", "SE_ACT_NPC_MODOBURU_PAINT",
    "SE_ACT_NPC_WORK_WATER_S", "SE_ACT_NPC_WORK_WATER_M", "SE_ACT_NPC_WORK_WATER_L", "SE_ACT_NPC_WORK_BUBBLE", "SE_ACT_NPC_WORK_CHARGE_S",
    "SE_ACT_NPC_WORK_CHARGE_M", "SE_ACT_NPC_WORK_FIRE_S", "SE_ACT_NPC_WORK_FIRE_M", "SE_ACT_NPC_WORK_FIRE_L", "SE_ACT_NPC_WORK_ELECTRIC",
    "SE_ACT_NPC_WORK_CUT", "SE_ACT_NPC_WORK_CUT_M", "SE_ACT_NPC_EMO_QUESTION", "SE_ACT_NPC_EMO_MUSIC_LOOP", "SE_ACT_NPC_EMO_SAD_LOOP",
    "SE_ACT_NPC_EMO_YAWN_LOOP", "SE_ACT_NPC_ROCK_HIT", "SE_ACT_NPC_MOPIKACHU_CHARGE_LOOP", "SE_ACT_NPC_MOPIKACHU_CHARGE_END",
    "SE_ACT_NPC_FLAP_WING_S", "SE_ACT_NPC_FLAP_WING_M", "SE_ACT_NPC_FLAP_WING_L", "SE_ACT_NPC_COMMON_DOWN", "SE_ACT_NPC_S003_HAND",
    "SE_ACT_NPC_S002_SPARKLING_SHOWER",
];

/// A bank by the number of its object
#[derive(Clone, Copy)]
pub struct Bank {
    pub file: u32,
    /// File with the long sounds
    pub stream: Option<u32>,
}

pub struct Item {
    pub group: &'static str,
    pub name: String,
    pub path: String,
    pub bank: Bank,
    /// Place in the bank
    pub at: usize,
}

/// Lists all sounds in the order of the groups. `effects` are names of effects
/// from the tables, `species` tells the label of a Pokémon by its number.
pub fn list(archive: &Archive, banks: &HashMap<u32, Bank>, effects: impl Iterator<Item = String>, species: impl Fn(usize) -> String) -> Vec<Item> {
    let titles = titles();
    let effects = variants(effects.chain(EFFECTS.map(String::from)));
    let read = |(id, bank): (&u32, &Bank)| {
        // Banks that cannot be read have no sounds to show.
        let list = archive.read(bank.file).and_then(|d| ktsr::list(&d)).unwrap_or_default();
        (*id, *bank, list)
    };
    let read: Vec<_> = banks.par_iter().map(read).collect();
    let mut out = Vec::new();
    for (id, bank, sounds) in read {
        let first = sounds.first().map_or("", |s| s.name.as_str());
        let title = titles.get(&id).cloned().unwrap_or_else(|| format!("{id:08x}"));
        let known = if titles.contains_key(&id) { &title } else { first };
        let order = GROUPS.iter().position(|g| known.starts_with(g.0)).unwrap_or(GROUPS.len() - 1);
        let voice = title.strip_prefix("PV_").map(|n| (speaker(n, &species), voices(&title)));
        for s in sounds {
            // Placeholders are silent.
            if s.name.contains("DUMMY") {
                continue;
            }
            let (place, name) = match &voice {
                Some((species, voices)) => match voices.get(&s.id) {
                    Some((i, label)) => (*i, format!("{species} · {label}")),
                    None => (usize::MAX, format!("{species} · {:08x}", s.id)),
                },
                None if !s.name.is_empty() => (0, s.name),
                None => effects.get(&s.id).map_or_else(|| (1, format!("{title} · {:08x}", s.id)), |n| (0, n.clone())),
            };
            // The voices of a species stay together, unknown effects come last.
            let key = if voice.is_some() { (order, 0, title.clone(), place) } else { (order, place, name.clone(), 0) };
            let path = format!("{title}#{:08x}", s.id);
            out.push((key, Item { group: GROUPS[order].1, name, path, bank, at: s.at }));
        }
    }
    out.sort_by(|a, b| (&a.0, &a.1.path).cmp(&(&b.0, &b.1.path)));
    out.dedup_by(|a, b| a.1.path == b.1.path);
    out.into_iter().map(|o| o.1).collect()
}

/// Names of banks by the numbers of their objects. Additions to the game have
/// banks with a number at the end.
fn titles() -> HashMap<u32, String> {
    let seasons = std::iter::once(String::new()).chain((2..20).map(|n| format!("_S{n:03}")));
    let names = seasons.flat_map(|s| BANKS.map(|b| format!("{b}{s}"))).chain((0..2000).flat_map(voice_banks));
    names.flat_map(|n| ["CE1", "SE1"].map(|e| (hash(&format!("{e}ResourceSoundBank［{n}］")), n.clone()))).collect()
}

/// The species and the forms with voices of their own
fn voice_banks(n: usize) -> impl Iterator<Item = String> {
    std::iter::once(format!("PV_{n:04}")).chain((1..10).map(move |form| format!("PV_{n:04}_{form:02}")))
}

/// "0849_01" -> "0849 Riffex · 01"
fn speaker(number: &str, species: impl Fn(usize) -> String) -> String {
    let (number, form) = number.split_once('_').unwrap_or((number, ""));
    let name = number.parse().map_or_else(|_| number.to_owned(), species);
    if form.is_empty() { name } else { format!("{name} · {form}") }
}

/// Several versions of a sound have letters at the end.
fn variants(names: impl Iterator<Item = String>) -> HashMap<u32, String> {
    let all = |n: String| ('A'..='Z').map(|c| format!("{n}_{c}")).chain([n.clone()]).collect::<Vec<_>>();
    names.flat_map(all).map(|n| (hash(&n), n)).collect()
}

/// Place and label of all sounds of a species, whose bank is `PV_0025`.
fn voices(bank: &str) -> HashMap<u32, (usize, String)> {
    let mut list = vec![(bank.to_owned(), "Ruf".to_owned())];
    for (mood, mood_label) in MOODS {
        for (length, length_label) in LENGTHS {
            list.extend(('A'..='D').map(|c| (format!("{bank}_{mood}_{length}_{c}"), format!("{mood_label}, {length_label} {c}"))));
        }
    }
    list.into_iter().enumerate().map(|(i, (name, label))| (hash(&name), (i, label))).collect()
}

#[cfg(test)]
mod tests {
    use super::super::{archive, ktsr::tests::bank};
    use super::*;

    #[test]
    fn hashes_get_names() {
        // Numbers from the game
        assert_eq!(voices("PV_0052")[&0x344F_9BAB], (10, "erfreut, kurz B".into()));
        assert_eq!([&titles()[&0xF376_4FE8], &titles()[&0x6CBA_E976]], ["BGM", "PV_0849_01"]);
        assert_eq!(speaker("0849_01", |n| format!("{n} Riffex")), "849 Riffex · 01");
        assert_eq!(variants(["SE_A".to_owned()].into_iter())[&hash("SE_A_C")], "SE_A_C");
    }

    #[test]
    fn sounds_are_sorted_into_groups() {
        let dir = std::env::temp_dir().join(format!("pkm-katana-sounds-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let object = |n: &str| hash(&format!("CE1ResourceSoundBank［{n}］"));
        let files = [bank(hash("PV_0025"), b""), bank(5, b"BGM001_X"), bank(hash("SE_FS_NPC_STEP_B"), b""), bank(6, b""), bank(7, b"BGM000_DUMMY")];
        let list_of: Vec<(u32, u32, &[u8])> = files.iter().enumerate().map(|(i, f)| (i as u32 + 1, archive::SOUNDS, &f[..])).collect();
        archive::tests::write(&dir, &list_of);
        let a = Archive::open(&dir).unwrap();
        let ids = [object("PV_0025"), object("BGM"), object("SE_FS_NPC"), 99, 100, 101];
        let banks = ids.iter().enumerate().map(|(i, id)| (*id, Bank { file: i as u32 + 1, stream: None })).collect();
        let l = super::list(&a, &banks, ["SE_FS_NPC_STEP".to_owned()].into_iter(), |n| format!("{n:04} Pikachu"));
        let found: Vec<_> = l.iter().map(|i| (i.group, i.name.as_str())).collect();
        assert_eq!(found, [("Musik", "BGM001_X"), (VOICES, "0025 Pikachu · Ruf"), ("Effekte · Schritte", "SE_FS_NPC_STEP_B"), (OTHER, "00000063 · 00000006")]);
        assert_eq!(l[0].path, "BGM#00000005");
        drop(a);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
