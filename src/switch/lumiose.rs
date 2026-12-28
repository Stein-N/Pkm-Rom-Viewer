//! What is different in Legends: Z-A: packs with several models, people put
//! together from parts and tables that say who they are.

use super::{events, flat};
use super::model::{dir_of, join};
use super::people::{self, Outfit, Person};
use super::source::messages;
use super::trpfs::Trpfs;
use crate::cast::{Cast, readable};
use anyhow::{Context, Result};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Model files are small, everything they consist of is not.
const MODEL_SIZE: usize = 4096;

/// Printable text that ends in `end`, up to and without it
fn before<'a>(d: &'a [u8], end: &str) -> Option<&'a str> {
    let at = d.windows(end.len()).position(|w| w == end.as_bytes())?;
    let start = d[..at].iter().rposition(|b| !b.is_ascii_graphic()).map_or(0, |i| i + 1);
    std::str::from_utf8(&d[start..at]).ok()
}

/// Models that share a pack with the one it is named after. They are called
/// like their first mesh and lie in the same folder or in one next to it.
pub fn hidden_models(fs: &Trpfs, solved: &[(u32, String)]) -> Vec<String> {
    let several = |p: &&(u32, String)| {
        ["field/", "demo/", "chara/model_", "pokemon/", "effect/"].iter().any(|a| p.1.starts_with(a))
            && !p.1.ends_with(".bntx") && !p.1.starts_with("field/share_tex")
    };
    let packs: BTreeMap<u32, &str> = solved.iter().filter(several).map(|(i, p)| (*i, dir_of(p))).collect();
    let found = packs.into_par_iter().flat_map_iter(|(pack, dir)| {
        let mut out = Vec::new();
        for (hash, d) in fs.small_files(pack, MODEL_SIZE).unwrap_or_default() {
            let Some(name) = before(&d, ".trmsh") else { continue };
            let name = name.split("_lod").next().unwrap_or(name);
            let area = dir_of(dir.trim_end_matches('/'));
            let places = [format!("{dir}{name}.trmdl"), format!("{area}{name}/{name}.trmdl"), format!("{dir}{name}/{name}.trmdl")];
            out.extend(places.into_iter().find(|p| fs.hash_of(p) == hash));
        }
        out
    });
    found.collect()
}

/// Textures a model uses, by the name of its material file.
pub fn textures_of(fs: &Trpfs, model: &str) -> Vec<String> {
    let stem = model.trim_end_matches(".trmdl");
    let read = |path: String| {
        let d = fs.read_alone(&path).ok()?;
        let materials = flat::root(&d).ok()?.vec(1);
        let names = materials.tables().flat_map(|m| m.vec(2).tables()).filter_map(|t| t.str(1));
        Some(names.map(|n| join(dir_of(model), n)).collect::<Vec<_>>())
    };
    ["", "_rare", "_00", "_01", "_02", "_03"].iter().filter_map(|end| read(format!("{stem}{end}.trmtr"))).flatten().collect()
}

/// Names of sound events, from the packs that mention most of them.
pub fn sound_words(fs: &Trpfs) -> Vec<String> {
    const PACKS: [&str; 12] = [
        "arc/scriptluabinrelease", "arc/worldik_obj_templateeffect", "arc/worldik_obj_templateevent", "arc/worldexlaudio",
        "arc/ik_charamotion_pcbase", "arc/ik_charamotion_ob", "arc/ik_charamotion_cc_base", "arc/ik_charamotion_uq", "arc/uisystem", "arc/ik_demo", "arc/ik_eventbin", "arc/worldik_datapokemonai",
    ];
    let mut packs: Vec<u32> = (0..fs.packs.len() as u32)
        .filter(|&i| PACKS.iter().any(|p| fs.packs[i as usize].name.starts_with(p)))
        .collect();
    // All Pokémon walk and jump with the same few sounds.
    let pokemon = |i: &u32| Some(&fs.packs[*i as usize].name).is_some_and(|n| n.starts_with("arc/ik_pokemondata") && !n.contains("icon"));
    packs.extend((0..fs.packs.len() as u32).filter(pokemon).step_by(8));
    // The larger files with models and movements have none.
    let moving = |n: &str| n.starts_with("arc/ik_charamotion") || n.starts_with("arc/ik_pokemon");
    let limit = |p: u32| if moving(&fs.packs[p as usize].name) { 100_000 } else { usize::MAX };
    let words = packs.into_par_iter().filter_map(|p| fs.small_files(p, limit(p)).ok()).flatten_iter();
    let words = words.filter(|(_, d)| !d.starts_with(b"BNTX")).flat_map_iter(|(_, d)| events::words(&d).collect::<Vec<_>>());
    words.collect()
}

/// Files that place people in the city. Their paths are not known.
const TEMPLATES: u64 = 0xa415_86eb_0dfd_71cb;
const CAST: u64 = 0x19f5_b271_19e8_6931;

/// Trades and gangs by the names of the models, with the label of the trainer
/// class the game shows for them.
const TRADES: [(&str, &str); 37] = [
    ("researcher", "RESEARCHER"),
    ("ga_member_m", "STAR_F_MZ"),
    ("ju_member_f", "STAR_F_JUSTICE"),
    ("pa_member_f", "STAR_F_SABI_F"),
    ("pa_member_m", "STAR_F_SABI"),
    ("co_member_m", "STAR_F_QUASAR"),
    ("co_member_f", "STAR_F_QUASAR"),
    ("nu_member_m", "STAR_F_NUVO"),
    ("nu_member_f", "STAR_F_NUVO"),
    ("pclady_f", "PCFRONT"),
    ("collector_m", "COLLECTOR"),
    ("driver_m", "BIRDDRIBER"),
    ("driver_f", "BIRDDRIBER_F"),
    ("jogger_m", "STAR_F_JOGGER"),
    ("jogger_f", "STAR_F_JOGGER_F"),
    ("ol_f", "OL"),
    ("businessman_m", "BUSINESS"),
    ("waiter_m", "WAITER"),
    ("waitress_f", "WAITERESS"),
    ("schoolkids_m", "SKID"),
    ("schoolkids_f", "SKID_F"),
    ("hope_m", "HOPEM"),
    ("veteran_m", "DHUSBAND"),
    ("veteran_f", "DHUSBAND_F"),
    ("police_m", "POLICE"),
    ("police_f", "POLICE_F"),
    ("occult_f", "OCCULTW"),
    ("backpacker_m", "BACKPACKER"),
    ("backpacker_f", "BACKPACKER_F"),
    ("elite_m", "ELITEM"),
    ("elite_f", "ELITEW"),
    ("artist_f", "ARTIST"),
    ("delivery_m", "DELIVERY"),
    ("delivery_f", "DELIVERY_F"),
    ("tourist_m", "TOURISTM"),
    ("tourist_f", "TOURISTW"),
    ("battlegirl_f", "BATTLEG"),
];

/// Names of the people by the start of their model, "tr0013_00", and the rest
/// of the model's name, "detective".
fn names(fs: &Trpfs) -> Result<(Cast, HashMap<String, String>)> {
    let (templates, cast) = (fs.read_hash(TEMPLATES)?, fs.read_hash(CAST)?);
    let mut trades = HashMap::new();
    let mut models: HashMap<u32, String> = HashMap::new();
    for t in flat::root(&templates)?.vec(0).tables() {
        let Some(name) = t.str(1).and_then(|p| p.rsplit('/').next()?.strip_suffix(".trsot")) else { continue };
        let Some((id, rest)) = name.get(..9).zip(name.get(10..)).filter(|(id, _)| id.starts_with("tr")) else { continue };
        models.insert(t.u32(0, 0), id.to_owned());
        // "fa00_ra01_jogger_f": the face and the shade come first.
        let shade = |w: &str| ["fa", "bo", "ra"].iter().any(|p| w.strip_prefix(p).is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit())));
        let words: Vec<&str> = rest.split('_').skip_while(|w| shade(w) || ["on", "off"].contains(w)).collect();
        // One name lacks a separator.
        if !words.contains(&"holo") && !words.first().is_some_and(|w| w.starts_with("ra0")) {
            trades.entry(id.to_owned()).or_insert(words.join("_"));
        }
    }
    let list = messages(fs, "namelist")?;
    let mut people = Cast::default();
    for t in flat::root(&cast)?.vec(0).tables().flat_map(|t| t.vec(1).tables()) {
        if let (Some(id), Some(name)) = (models.get(&t.u32(0, 0)), t.str(1).and_then(|l| list.get(l))) {
            people.add(id, name, "");
        }
    }
    Ok((people, trades))
}

/// Everyone with a name to show, in the order of their numbers.
pub fn everyone(fs: &Trpfs) -> Vec<(String, Person)> {
    let (cast, trades) = names(fs).unwrap_or_default();
    let classes = messages(fs, "trtype").unwrap_or_default();
    let packs = (0..fs.packs.len() as u32).filter(|&i| fs.packs[i as usize].name.starts_with("arc/ik_charasavm_"));
    let mut found: BTreeMap<String, (String, Person)> = BTreeMap::new();
    for files in packs.filter_map(|i| fs.unpack(i).ok()) {
        for mut person in files.values().filter_map(|d| people::person(d).ok().flatten()) {
            let id = person.path.rsplit('/').next().unwrap_or_default().to_owned();
            let trade = trades.get(&id).map(String::as_str).unwrap_or_default();
            let class = TRADES.iter().find(|t| trade.starts_with(t.0)).and_then(|t| classes.get(&format!("MSG_TRTYPE_{}", t.1)));
            // Passers-by share their model with one or two people of the story.
            let known = (person.path.contains("/savm_uq/") || trade.starts_with("rival")).then(|| cast.label(&id)).flatten();
            let label = known.or_else(|| class.filter(|c| readable(c)).cloned());
            let name = if trade.is_empty() { id.clone() } else { format!("{id}_{trade}") };
            person.path = format!("{}/{name}/{name}.ccdatam", dir_of(&person.path).trim_end_matches('/'));
            found.insert(id, (label.map_or(name.clone(), |l| format!("{name} ({l})")), person));
        }
    }
    found.into_values().collect()
}

/// What the player wears at the beginning, as a man and as a woman: the kind
/// of part and the entry in its master file.
const STARTS: [(&str, [(&str, &str); 7]); 2] = [
    ("Blouson, Haarknoten", [
        ("p2_upb", "p2_upb0001_00_blousonoff_normal_r00_c00"),
        ("p2_lwb", "p2_lwb0001_00_wide_tex_00_r00_c00"),
        ("face", "p0_face0000_00_round_normal_00"),
        ("hrs", "p0_hrs0005_00_halfup"),
        ("ftw", "p0_ftw0001_00_sockssneakers_tex_00_00"),
        ("bag", "p0_bag0000_00_round_normal_00"),
        ("glv", "p0_glv0000_00_barehands"),
    ]),
    ("Blouson, offenes Haar", [
        ("p1_upb", "p1_upb0001_00_blousonoff_normal_r00_c00"),
        ("p1_lwb", "p1_lwb0001_00_wide_tex_00_r00_c00"),
        ("face", "p0_face0000_00_round_normal_00"),
        ("hrs", "p0_hrs0002_00_medium"),
        ("ftw", "p0_ftw0001_00_sockssneakers_tex_00_00"),
        ("bag", "p0_bag0000_00_round_normal_00"),
        ("glv", "p0_glv0000_00_barehands"),
    ]),
];

/// The player with their clothes of the beginning.
pub fn player(fs: &Trpfs) -> Result<Person> {
    let outfit = |(label, parts): &(&str, [(&str, &str); 7])| -> Result<Outfit> {
        let mut files = vec![("chara/sav_pc_base/p0_base/p0_base.ccdata".to_owned(), String::new())];
        for (kind, entry) in parts {
            let list = people::entries(&*fs.read(&format!("chara/savm_pc/{kind}/{kind}.ccdatam"))?)?;
            // Not every body has the same choice, so another entry will do.
            let start = entry.get(..13).unwrap_or(entry);
            let found = list.iter().find(|e| e.0 == *entry).or_else(|| list.iter().find(|e| e.0.starts_with(start))).or(list.first());
            let (_, file, look) = found.with_context(|| format!("{entry} fehlt"))?;
            files.push((file.clone(), look.clone()));
        }
        Ok(((*label).to_owned(), files))
    };
    let outfits = STARTS.iter().map(outfit).collect::<Result<_>>()?;
    Ok(Person { path: "chara/savm_pc/player".into(), outfits })
}

/// A garment or haircut of the player in all of its colors.
pub fn garment(fs: &Trpfs, model: &str) -> Option<Person> {
    let folder = model.strip_prefix("chara/model_pc/")?.split('/').next()?;
    // "p2_upb0001_00": what depends on the body has a master file for each.
    let kind = if folder.starts_with("p0_") { folder.get(3..6) } else { folder.get(..6) }?;
    let list = people::entries(&*fs.read(&format!("chara/savm_pc/{kind}/{kind}.ccdatam")).ok()?).ok()?;
    let data = format!("chara/sav_pc/{folder}/{folder}.ccdata");
    let colors = list.into_iter().filter(|e| e.1 == data).enumerate();
    let outfits: Vec<Outfit> = colors.map(|(i, (_, file, look))| (format!("Farbe {}", i + 1), vec![(file, look)])).collect();
    (outfits.len() > 1).then(|| Person { path: data, outfits })
}

/// Models without anything to see: skeletons, what only stops the player and the
/// cubes that mark places in cutscenes
pub fn is_empty(path: &str) -> bool {
    ["_base.trmdl", "_hicol.trmdl", "loc_world.trmdl", "_loc.trmdl", "cmn_loc_hokaku.trmdl", "ob9999_99.trmdl"].iter().any(|e| path.ends_with(e))
}

/// Folders often say more than the file: "ob0014_00_sweets/ob0014_00.trmdl"
pub fn full_name(path: &str, name: String) -> String {
    let folder = path.rsplit('/').nth(1).unwrap_or_default();
    if folder.starts_with(&name) { folder.to_owned() } else { name }
}

/// Category of a model of Lumiose City by its folders and name.
pub fn place(path: &str) -> &'static str {
    let parts: Vec<&str> = path.split('/').collect();
    let kind = parts.get(3).and_then(|p| p.split_once('_')).map_or("", |p| p.1);
    match parts[..] {
        [_, _, "env", ..] => "Umgebung · Gegenstände",
        _ if kind.starts_with('i') => "Gebäude & Innenräume",
        _ if kind.starts_with("ar") || kind.starts_with("b_") || kind == "b" => "Umgebung · Bauwerke & Objekte",
        _ if kind.starts_with("pl") || kind.starts_with("sp_pl") => "Umgebung · Pflanzen",
        // Pieces of the ground and rows of houses, some of them for far away
        _ if ["g", "clod", "battle", "net_battle", "wildzone", "battlezone"].contains(&kind) => "Umgebung · Stadtteile",
        _ if kind.starts_with("sp") => "Umgebung · Felsen & Höhlen",
        _ => "Umgebung · Weitere",
    }
}

/// Parts of models that people use as a whole
pub fn whole_models(fs: &Trpfs, everyone: &[(String, Person)]) -> BTreeSet<String> {
    let first = |p: &Person| {
        let (path, _) = p.outfits.first()?.1.first()?;
        let data = fs.read(path).ok()?;
        let parts = flat::root(&data).ok()?.vec(0);
        (parts.len == 1).then(|| Some(join(dir_of(path), parts.table(0)?.str(2)?))).flatten()
    };
    everyone.iter().filter_map(|(_, p)| first(p)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_are_sorted_by_place_and_named_by_folder() {
        assert_eq!(place("field/model/t1/t1_i001_2/t1_i001_2.trmdl"), "Gebäude & Innenräume");
        assert_eq!(place("field/model/t1/t1_ar/t1_ar046/t1_ar046a.trmdl"), "Umgebung · Bauwerke & Objekte");
        assert_eq!(place("field/model/t4/t4_sp_pl/t4_sp_pl001/t4_sp_pl001.trmdl"), "Umgebung · Pflanzen");
        assert_eq!(place("field/model/env/field_item/field_item027/field_item027.trmdl"), "Umgebung · Gegenstände");
        assert_eq!(full_name("chara/model_ob/ob0014_00_sweets/ob0014_00.trmdl", "ob0014_00".into()), "ob0014_00_sweets");
        assert_eq!(full_name("field/model/t1/t1_g/t1_blue/t1_red.trmdl", "t1_red".into()), "t1_red");
        assert!(is_empty("demo/ev/d110/d110_loc_world/d110loc_world.trmdl"));
    }

    #[test]
    fn meshes_name_their_model() {
        assert_eq!(before(b"\0\x05t1_ar046l.trmsh\0", ".trmsh"), Some("t1_ar046l"));
        assert_eq!(before(b"nothing", ".trmsh"), None);
    }
}
