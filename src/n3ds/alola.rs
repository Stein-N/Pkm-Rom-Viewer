//! Catalog of the models and pictures of Sun, Moon, Ultra Sun and Ultra Moon,
//! which are in Game Freak's own format. What a file is follows from the names
//! in it, as the numbers of the archives differ between the games.

use super::gf::{self, GfModel, Parts, Shader};
use super::data::islands::{self, Islands};
use super::names::{Names, text_archives};
use super::rom::{Garc, Rom, package};
use super::source::{Species, form_label, species_of_models};
use crate::bytes::Bytes;
use crate::cast::{Cast, readable};
use crate::library::{Asset, Kind, LoadedModel};
use crate::scene::{Clip, Model, NamedClip, Pose, Texture};
use crate::sorting::move_label;
use crate::text;
use anyhow::{Context, Result};
use rayon::prelude::*;
use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// Where something is in the ROM
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// Archive and first of the files of a Pokémon
    Pokemon(usize, usize),
    /// Archive, member and model in it
    Model(usize, usize, usize),
    /// Archive and member with nothing but textures
    Textures(usize, usize),
}

/// Files per Pokémon behind the table at the start: models, three sets of
/// textures, four of motions, and a small one
const STRIDE: usize = 9;

/// Members with a texture or a shader, by its name
type Shelf = HashMap<String, Vec<(usize, usize)>>;

#[derive(Default)]
pub struct Stock {
    textures: Shelf,
    shaders: Shelf,
    /// Paths of models that were left out, with the one that is the same
    pub same: HashMap<String, String>,
}

#[derive(Default)]
pub struct Found {
    pub assets: Vec<(Asset, Place)>,
    /// Tells copies of the same model, which many areas have
    marks: Vec<Option<u64>>,
    textures: Vec<(String, usize)>,
    shaders: Vec<(String, usize)>,
    /// Numbers that the developers gave Pokémon, which differ from the Pokédex, with
    /// those in the Pokédex
    pub numbers: Vec<(usize, usize)>,
    /// Labels of the models of Pokémon in battle by their name in the game: "pm0770_12"
    pub labels: Vec<(String, String)>,
    file: usize,
}

const SMALL: &str = "Pokémon-Bilder (klein)";
const ON_MAPS: &str = "Pokémon auf der Karte";
const MIRRORED: &str = "Gespiegelt";

/// Whether an archive holds the models of all Pokémon
fn is_pokemon(g: &Garc) -> bool {
    has_all_pokemon(&g.get(0), g.members.len(), || g.get(1).starts_with(b"PC"))
}

/// The same by the list in front of the models, the number of files and whether the first
/// model is a package. The archive with effects of battles is similar and as large in Ultra
/// Sun and Ultra Moon.
fn has_all_pokemon(table: &[u8], files: usize, packed: impl Fn() -> bool) -> bool {
    // Bulbasaur has the first model, Ivysaur the second.
    let begins = table.len() > 700 * 4 && table.starts_with(&[0, 0, 1]) && table.u16_at(4).is_ok_and(|n| n == 1);
    files > 700 * STRIDE && (files - 1).is_multiple_of(STRIDE) && begins && packed()
}

fn collect(d: &[u8]) -> Parts<'_> {
    let mut parts = Parts::default();
    gf::collect(d, &mut parts);
    parts
}

pub fn scan(rom: &Rom, file: usize, names: &Names) -> Found {
    let mut out = Found { file, ..Found::default() };
    let Ok(g) = Garc::parse(rom.data(file)) else { return out };
    let path = &rom.files[file].path;
    if is_pokemon(&g) {
        let table = g.get(0);
        let count = (g.members.len() - 1) / STRIDE;
        let species = species_of_models(&table, count);
        let models: Vec<Option<String>> = (0..count).into_par_iter().map(|i| collect(&g.get(1 + STRIDE * i)).models.first().map(GfModel::name)).collect();
        for (i, internal) in models.into_iter().enumerate() {
            let Some(internal) = internal else { continue };
            let form = internal.split('_').nth(1).and_then(|n| n.parse().ok()).unwrap_or(0);
            let known = species[i].and_then(|s| Some((s, names.species.get(s.id).filter(|n| readable(n))?)));
            if let (Some(s), Some(n)) = (species[i], internal.get(2..6).and_then(|n| n.parse().ok())) {
                out.numbers.push((n, s.id));
            }
            // Models of a Pokémon are in the order of its forms, with the one for females second.
            let nth = species[i].map_or(0, |s| species[..i].iter().rev().take_while(|o| **o == Some(s)).count());
            let count = species[i].map_or(0, |s| nth + species[i..].iter().take_while(|o| **o == Some(s)).count());
            let name = match known {
                Some((s, n)) => format!("{:04} {n}{}", s.id, nth_label(s, nth, count, names).unwrap_or_else(|| form_label(s, form, names))),
                None if internal.starts_with("pm0000") => format!("0000 {}", names.species.first().map_or("Ei", String::as_str)),
                None => format!("{i:04} {internal}"),
            };
            let first = 1 + STRIDE * i;
            if let Some(id) = internal.get(..9).filter(|_| known.is_some()) {
                out.labels.push((id.to_owned(), name.clone()));
            }
            out.assets.push((Asset { kind: Kind::Model, group: "Pokémon".into(), name, path: format!("{path}#{first}") }, Place::Pokemon(file, first)));
            out.marks.push(None);
        }
        return out;
    }
    type Member = (Vec<(String, u64)>, Vec<String>, Vec<String>);
    let read = |m: usize| -> Member {
        let d = g.get(m);
        let parts = collect(&d);
        (
            parts.models.iter().map(|x| (x.name(), x.mark())).collect(),
            parts.textures.iter().map(|t| t.name.clone()).collect(),
            parts.shaders.iter().map(|s| s.name.clone()).collect(),
        )
    };
    let members: Vec<Member> = (0..g.members.len()).into_par_iter().map(read).collect();
    let single = members.iter().filter(|m| m.0.is_empty() && m.1.len() == 1).count() * 2 > members.len();
    for (m, (models, textures, shaders)) in members.into_iter().enumerate() {
        for (i, (name, mark)) in models.iter().enumerate() {
            // Shadows of characters are flat copies.
            let (group, label) = model_label(name, names);
            let label = if name.is_empty() { format!("{m:04} Modell {i:02}") } else { label };
            out.assets.push((Asset { kind: Kind::Model, group: group.into(), name: label, path: format!("{path}#{m}.{i}") }, Place::Model(file, m, i)));
            out.marks.push(Some(*mark));
        }
        if models.is_empty() && !textures.is_empty() {
            let (group, name) = picture_label(&textures[0], names).filter(|_| single).unwrap_or_else(|| ("Texturen".into(), format!("{m:04} {}", textures[0])));
            out.assets.push((Asset { kind: Kind::Texture, group, name, path: format!("{path}#{m}") }, Place::Textures(file, m)));
            out.marks.push(None);
        }
        if !single {
            out.textures.extend(textures.into_iter().map(|t| (t, m)));
        }
        out.shaders.extend(shaders.into_iter().map(|t| (t, m)));
    }
    out
}

/// Puts the parts of all archives together and leaves out copies. The archive with the
/// areas of the maps has many of them, so it comes last.
pub fn join(mut found: Vec<Found>, areas: Option<usize>) -> (Vec<(Asset, Place)>, Stock) {
    found.sort_by_key(|f| Some(f.file) == areas);
    let (mut assets, mut stock) = (Vec::new(), Stock::default());
    let mut seen: HashMap<u64, String> = HashMap::new();
    for f in found {
        for ((asset, place), mark) in f.assets.into_iter().zip(f.marks) {
            match mark.map(|m| seen.entry(m)) {
                Some(Entry::Occupied(first)) => _ = stock.same.insert(asset.path, first.get().clone()),
                Some(Entry::Vacant(new)) => {
                    new.insert(asset.path.clone());
                    assets.push((asset, place));
                }
                None => assets.push((asset, place)),
            }
        }
        for (shelf, list) in [(&mut stock.textures, f.textures), (&mut stock.shaders, f.shaders)] {
            for (name, m) in list {
                let places = shelf.entry(name).or_default();
                if places.last() != Some(&(f.file, m)) {
                    places.push((f.file, m));
                }
            }
        }
    }
    // Several models may have the same name.
    let mut count: HashMap<(String, String), usize> = HashMap::new();
    for (a, _) in assets.iter_mut().filter(|a| a.0.kind == Kind::Model) {
        let n = count.entry((a.group.clone(), a.name.clone())).or_default();
        *n += 1;
        if *n > 1 {
            a.name += &format!(" ({n})");
        }
    }
    (assets, stock)
}

/// Names of the cries in their order, as the sequences that play them have them:
/// "PV003", "PV003_M01" for a mega evolution, "PVNJ_801" with a number of the developers.
/// `total` is how many cries there are, among them the voices of Pikachu at the end.
fn cry_labels(labels: &[String], total: usize) -> Vec<String> {
    // Some cries have a name with a number for each of their sequences: "PVXY750_01"
    let plain = |l: &str| match l.rsplit_once('_') {
        Some((start, end)) if end.len() == 2 && end.bytes().all(|b| b.is_ascii_digit()) => start.to_owned(),
        _ => l.to_owned(),
    };
    let mut groups: Vec<String> = Vec::new();
    let mut same = 0;
    let mut last = usize::MAX;
    for (i, l) in labels.iter().enumerate().filter(|(_, l)| l.starts_with("PV") && !l.starts_with("PV_") && !l.starts_with("PV025")) {
        // Each cry has five sequences. Either only the first one has a name, or all do.
        let l = plain(l);
        let goes_on = last.wrapping_add(1) == i && same % 5 != 0 && groups.last() == Some(&l);
        same = if goes_on { same + 1 } else { 1 };
        last = i;
        if !goes_on {
            groups.push(l);
        }
    }
    // Where a number is there twice and a later one is missing, the ones between slipped by
    // one: "821", "821", "822", "824". The length of these cries in Sword says so.
    let number = |l: &String| l.strip_prefix("PVNJ_").and_then(|n| n.parse::<usize>().ok());
    for i in 1..groups.len() {
        let Some(n) = number(&groups[i]).filter(|_| groups[i] == groups[i - 1]) else { continue };
        let slipped = (i..groups.len()).zip(n..).take_while(|(k, v)| number(&groups[*k]) == Some(*v)).count();
        if groups.get(i + slipped).and_then(number) == Some(n + slipped + 1) {
            (0..slipped).for_each(|k| groups[i + k] = format!("PVNJ_{}", n + k + 1));
        }
    }
    // What is left are the ones that Pikachu has in battle and with its caps.
    let voices = labels.iter().filter(|l| l.starts_with("PV_")).count();
    let pikachu = total.saturating_sub(voices + groups.len());
    let at = groups.iter().position(|l| l.starts_with("PV026")).unwrap_or(groups.len());
    groups.splice(at..at, std::iter::repeat_n("PV025".to_owned(), pikachu));
    groups
}

/// Name in the text of a sequence
fn sequence_label(d: &[u8]) -> String {
    let Some(at) = d.windows(4).position(|w| w == b"LABL").filter(|_| d.starts_with(b"CSEQ")) else { return String::new() };
    let is_name = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_';
    d[at + 4..].split(|b| !is_name(b)).find(|w| w.len() > 4 && w.starts_with(b"PV")).map(|w| String::from_utf8_lossy(w).into_owned()).unwrap_or_default()
}

/// Which form a cry belongs to. The names count the cries, and here the forms before share
/// the usual one: the colors of Floette up to the eternal flower, and the sizes of Pumpkaboo
/// and Gourgeist up to the largest, as in Sword.
fn form_of_cry(id: usize, cry: usize) -> usize {
    match (id, cry) {
        (670, 1) => 5,
        (710 | 711, 1) => 3,
        _ => cry,
    }
}

/// Tells which Pokémon a cry belongs to.
pub fn name_cries(rom: &Rom, numbers: &HashMap<usize, usize>, names: &Names, assets: &mut [Asset]) {
    let mut cries: Vec<&mut Asset> = assets.iter_mut().filter(|a| a.group == "Pokémon-Rufe").collect();
    let Some(file) = cries.first().and_then(|a| rom.find(a.path.split('#').next()?)) else { return };
    let Ok(g) = Garc::parse(rom.data(file)) else { return };
    let labels: Vec<String> = (0..g.members.len()).into_par_iter().map(|i| sequence_label(&g.get(i))).collect();
    let list = cry_labels(&labels, cries.len());
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (i, a) in cries.iter_mut().enumerate() {
        let Some(l) = list.get(i) else {
            a.group = "Pokémon-Rufe · Pikachu".into();
            a.name = format!("Stimme {:02}", i + 1 - list.len());
            continue;
        };
        let digits: String = l.chars().skip_while(|c| !c.is_ascii_digit()).take_while(char::is_ascii_digit).collect();
        let Ok(n) = digits.parse::<usize>() else { continue };
        let id = if l.starts_with("PVNJ") || l.starts_with("PVXY") { numbers.get(&n).copied() } else { Some(n) };
        let Some((id, name)) = id.and_then(|id| Some((id, names.species.get(id).filter(|n| readable(n))?))) else { continue };
        let end = l.split_once(&digits).map_or("", |e| e.1).trim_start_matches('_');
        let form = end.trim_start_matches(['M', 'F']).parse::<usize>().ok().map(|f| form_of_cry(id, f));
        let mut label = format!("{id:04} {name}");
        if let Some(k) = form {
            label += &format!(" · {}", names.form(id, k).unwrap_or_else(|| format!("Form {}", k + 1)));
        }
        let count = seen.entry(label.clone()).or_default();
        *count += 1;
        a.name = if *count > 1 { format!("{label} ({count})") } else { label };
    }
}

/// Who the models of people show: trainers on the maps have the number of their model, and
/// classes the ones on maps and in battle. All are places in the archives with the models.
pub fn name_people(rom: &Rom, pair: super::data::Pair, islands: &Islands, same: &HashMap<String, String>, assets: &mut [Asset]) {
    const TRAINERS: (usize, usize) = (7, 84);
    /// Script of the first trainer
    const FIRST: usize = 1000;
    let archive = |p: &str| Garc::parse(rom.data(rom.find(p)?)).ok();
    let Some([trainers, classes]) = super::data::trainer_tables(rom, pair) else { return };
    // The names of the classes, and the names of the trainers right before them
    let texts = text_archives(pair).iter().find_map(|p| {
        let g = archive(p)?;
        let lists: Vec<Vec<String>> = (0..g.members.len()).into_par_iter().map(|i| text::lines(&g.get(i)).unwrap_or_default()).collect();
        let at = (1..lists.len()).find(|i| lists[*i].len() == classes.len() && lists[i - 1].len() == trainers.len())?;
        // The guests of a battle facility have a list of names of their own.
        let guests: Vec<(usize, String)> = super::data::guest_classes(rom, classes.len()).into_iter().flat_map(|l| {
            let own = lists.iter().find(|n| n.len() == l.len() && n.iter().all(|t| readable(t) && t.chars().count() < 14)).cloned().unwrap_or_default();
            l.into_iter().zip(own).collect::<Vec<_>>()
        }).collect();
        Some((lists[at - 1].clone(), lists[at].clone(), guests))
    });
    let Some((names, class_names, guests)) = texts else { return };
    let mut field = Cast::default();
    let Ok(areas) = Garc::parse(rom.data(islands.at.areas)) else { return };
    let class = |t: usize| trainers.get(t).and_then(|d| d.u16_at(0).ok()).map_or(0, usize::from);
    let used: BTreeSet<usize> = islands.zones.iter().map(|z| z.area).filter(|a| *a != usize::MAX).collect();
    for a in used {
        let d = areas.get(a * islands::PER_AREA + islands::THINGS);
        for e in islands::things(&d).get(TRAINERS.0).into_iter().flatten().flat_map(|l| islands::entries(l, TRAINERS.1)) {
            let (Ok(model), Ok(script)) = (e.u32_at(0x30), e.u32_at(0x34)) else { continue };
            let t = (script as usize).wrapping_sub(FIRST);
            if let (Some(name), Some(class)) = (names.get(t), class_names.get(class(t))) {
                field.add(&model.to_string(), name, class);
            }
        }
    }
    let mut battle = Cast::default();
    for (t, name) in names.iter().enumerate().skip(1) {
        let c = class(t);
        let (Some(d), Some(class)) = (classes.get(c), class_names.get(c)) else { continue };
        // The first number is one that all models have, in no archive.
        for (at, cast) in [(8, &mut field), (12, &mut battle)] {
            if let Some(model) = d.u16_at(at).ok().filter(|m| *m != u16::MAX) {
                cast.add(&model.to_string(), name, class);
            }
        }
    }
    // Who only comes to the battle facility
    let mut guest = Cast::default();
    for (c, name) in &guests {
        if let (Some(model), Some(class)) = (classes.get(*c).and_then(|d| d.u16_at(12).ok()), class_names.get(*c)) {
            guest.add(&model.to_string(), name, class);
        }
    }
    // The same person has the same number in both archives: "tr0012".
    let id = |a: &Asset| a.name.strip_prefix("tr").and_then(|n| n.get(..4)).map(str::to_owned);
    let mut known: HashMap<String, String> = HashMap::new();
    for (cast, group) in [(&battle, "Trainer (Kampf)"), (&field, "Charaktere"), (&guest, "Trainer (Kampf)")] {
        // The archive with the most of them
        let mut count: HashMap<&str, usize> = HashMap::new();
        for a in assets.iter().filter(|a| a.group == group) {
            *count.entry(a.path.split('#').next().unwrap_or_default()).or_default() += 1;
        }
        let Some(path) = count.into_iter().max_by_key(|c| (c.1, c.0)).map(|c| c.0.to_owned()) else { continue };
        let paths: HashMap<&str, &Asset> = assets.iter().filter(|a| a.group == group).map(|a| (a.path.as_str(), a)).collect();
        let members = rom.find(&path).and_then(|f| Garc::parse(rom.data(f)).ok()).map_or(0, |g| g.members.len());
        for member in 0..members {
            let Some(label) = cast.label(&member.to_string()) else { continue };
            // Some classes have a copy of a model for themselves.
            let own = format!("{path}#{member}.0");
            let asset = paths.get(own.as_str()).or_else(|| paths.get(same.get(&own)?.as_str()));
            if let Some(id) = asset.and_then(|a| id(a)) {
                known.entry(id).or_insert(label);
            }
        }
    }
    for a in assets.iter_mut().filter(|a| matches!(a.group.as_str(), "Trainer (Kampf)" | "Charaktere")) {
        if let Some(label) = id(a).and_then(|i| known.get(&i)) {
            a.name += &format!(" ({label})");
        }
    }
}

/// Names the icons of Pokémon, which are in the order of the small pictures.
pub fn name_icons(assets: &mut [Asset]) {
    let member = |a: &Asset| a.path.split_once('#').and_then(|p| p.1.parse::<usize>().ok());
    let small: HashMap<usize, String> = assets.iter().filter(|a| a.group == SMALL).filter_map(|a| Some((member(a)?, a.name.clone()))).collect();
    let mut ends: HashMap<String, usize> = HashMap::new();
    let single = |a: &Asset| a.kind == Kind::Texture && a.group.starts_with("Overlay · ") && a.name.starts_with("Bild ");
    for a in assets.iter().filter(|a| single(a)) {
        let end = ends.entry(a.path.split('#').next().unwrap_or_default().to_owned()).or_default();
        *end = (*end).max(member(a).unwrap_or(0));
    }
    let last = small.keys().max().copied();
    // The last ones have names that say nothing. Ultra Sun and Ultra Moon have another
    // archive with a few more pictures than icons.
    let icons = ends.iter().filter(|c| last.is_some_and(|l| (l..l + 4).contains(c.1))).min_by_key(|c| (*c.1, c.0.as_str())).map(|c| c.0.clone());
    for a in assets.iter_mut().filter(|a| single(a)) {
        if icons.as_deref() == a.path.split('#').next() && let Some(n) = member(a).and_then(|m| small.get(&m)) {
            (a.group, a.name) = ("Pokémon-Icons".into(), n.clone());
        }
    }
}

/// What sets the model at a place among those of a Pokémon apart, if each form has one
fn nth_label(s: Species, nth: usize, count: usize, names: &Names) -> Option<String> {
    let forms = names.forms.get(s.id).map_or(1, Vec::len);
    let females = usize::from(s.female);
    if count != forms + females {
        return None;
    }
    Some(match nth {
        0 => String::new(),
        1 if s.female => " · Weiblich".into(),
        n => match names.form(s.id, n - females) {
            Some(name) => format!(" · {name}"),
            None => format!(" · Form {}", n - females + 1),
        },
    })
}

/// Category and label of a model by its name
fn model_label(name: &str, names: &Names) -> (&'static str, String) {
    let starts = |list: &[&str]| list.iter().any(|p| name.starts_with(p));
    let numbered = |p: &str| name.strip_prefix(p).is_some_and(|r| r.len() > 3 && r.as_bytes()[..4].iter().all(u8::is_ascii_digit));
    let field = name.contains("_fi") || name.ends_with("_shadow");
    let digits = |p: &str| name.strip_prefix(p).is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()));
    let group = match () {
        // These get their label from the model in battle.
        _ if numbered("pm") => return (ON_MAPS, name.to_owned()),
        _ if numbered("tr") || numbered("ts") => if field { "Charaktere" } else { "Trainer (Kampf)" },
        _ if starts(&["p1_", "p2_"]) => "Spielfigur & Kleidung",
        _ if numbered("ob") || numbered("it") || numbered("pb") => "Gegenstände",
        _ if starts(&["btl_"]) => "Kampfhintergründe",
        _ if starts(&["monsball"]) => "Pokébälle",
        _ if digits("ew") => return ("Attacken", move_label(&names.moves, name).unwrap_or_else(|| name.to_owned())),
        _ if starts(&["ee", "ek_", "em_", "ez_", "mew_", "BgFade", "into_"]) => "Kampf-Effekte",
        _ if starts(&["ev", "ed_", "sd", "cmn_"]) => "Zwischensequenzen",
        _ if starts(&["ef_", "encgrass", "fishing", "shadow_", "fxm", "bag_effect", "bgeffect"]) => "Feld-Effekte",
        _ if starts(&["cloud", "moon", "sky", "sun"]) => "Himmel & Wetter",
        _ if starts(&["jf_"]) => "Festival-Plaza",
        _ if name.contains("_bm_") || name.contains("bgparts") => "Gebäude & Objekte",
        _ if name.is_empty() || starts(&["map", "land"]) => "Karten",
        _ => "Weitere Modelle",
    };
    (group, name.to_owned())
}

/// Category and label of a picture with nothing else in its file. Its name says
/// which Pokémon it shows: "pokepic_003_01s_r_picfl"
fn picture_label(name: &str, names: &Names) -> Option<(String, String)> {
    let mut words = name.split('_');
    let kind = words.next()?;
    let (group, id) = match kind {
        "pokepic" => ("Pokémon-Bilder", words.next()?),
        // Their numbers are not those of the Pokédex. Labels follow once these are known.
        "poke" if name.starts_with("poke_icon_") => return Some((SMALL.into(), name.to_owned())),
        _ => return None,
    };
    let id: usize = id.parse().ok()?;
    let species = names.species.get(id).filter(|n| id > 0 && readable(n));
    let label = species.map_or_else(|| "0000 Unbekannt".to_owned(), |n| format!("{id:04} {n}"));
    let rest: Vec<&str> = words.collect();
    // Form and sex, then normal or rare colors
    let form = rest.first().copied().unwrap_or("");
    let (number, sex) = form.split_at(form.len().saturating_sub(1));
    let form = number.parse().ok().filter(|n| *n > 0).map_or(String::new(), |n| format!(" · {}", names.form(id, n).unwrap_or_else(|| format!("Form {}", n + 1))));
    let sex = if sex == "f" { " · Weiblich" } else { "" };
    let rare = rest.get(1) == Some(&"r");
    Some((format!("{group}{}", if rare { " (schillernd)" } else { "" }), format!("{label}{form}{sex}")))
}

/// Label of a small picture by its name, for those that the program does not list:
/// "poke_icon_722_mega_m_001". The number becomes the one in the Pokédex.
fn small_label(name: &str, numbers: &HashMap<usize, usize>, names: &Names) -> String {
    let mut words = name.trim_start_matches("poke_icon_").split('_');
    let id = words.next().and_then(|n| n.parse::<usize>().ok()).map_or(0, |n| numbers.get(&n).copied().unwrap_or(if n < 650 { n } else { 0 }));
    let Some(species) = names.species.get(id).filter(|n| id > 0 && readable(n)) else { return format!("0000 Unbekannt · {name}") };
    let label = format!("{id:04} {species}");
    let rest: Vec<&str> = words.collect();
    let end = rest.iter().position(|w| w.len() == 3 && w.parse::<usize>().is_ok()).unwrap_or(rest.len());
    let extra: Vec<&str> = rest[..end].iter().filter(|w| !matches!(**w, "m" | "normal")).map(|w| match *w {
        "f" | "fi" => "Weiblich",
        "r" => MIRRORED,
        "mega" => "Mega",
        "megax" => "Mega X",
        "megay" => "Mega Y",
        "alola" => "Alola-Form",
        "nushi" => "Herrscher",
        w => w,
    }).collect();
    if extra.is_empty() { label } else { format!("{label} · {}", extra.join(" ")) }
}

/// The program lists the small pictures of all Pokémon. An entry has the usual one and the
/// one for females, then those of all forms, looking to one side and to the other.
fn small_pictures(program: &[u8], species: usize, pictures: usize) -> Option<Vec<[Vec<usize>; 3]>> {
    const ENTRY: usize = 16;
    /// Where the program is in memory
    const BASE: usize = 0x10_0000;
    let word = |at: usize| program.u16_at(at).ok().map(usize::from);
    let entry = |at: usize| -> Option<[Vec<usize>; 3]> {
        let list = |pointer: usize, count: usize| -> Option<Vec<usize>> {
            let (p, n) = (program.u32_at(at + pointer).ok()? as usize, word(at + count)?);
            if p == 0 {
                return Some(Vec::new()).filter(|_| n == 0 || pointer == 4);
            }
            (0..n).map(|i| word(p.checked_sub(BASE)? + 2 * i).filter(|m| *m < pictures)).collect()
        };
        let usual = vec![word(at)?, word(at + 2)?];
        Some([usual, list(4, 12)?, list(8, 14)?]).filter(|e| e[0].iter().all(|m| *m < pictures))
    };
    // Nothing for the egg, then Bulbasaur with the first picture
    let mut start = vec![0u8; 20];
    (start[16], start[18]) = (1, 1);
    let found = |at: usize| (0..=species).map(|i| entry(at + ENTRY * i).filter(|e| i == 0 || e[0][0] > 0)).collect::<Option<Vec<_>>>();
    (0..program.len().checked_sub(ENTRY * (species + 1))?).step_by(4).filter(|at| program[*at..].starts_with(&start)).find_map(found)
}

/// Names the small pictures of Pokémon and their models on maps.
pub fn name_pokemon(program: &[u8], numbers: &HashMap<usize, usize>, labels: &HashMap<String, String>, names: &Names, assets: &mut [Asset]) {
    let member = |a: &Asset| a.path.split_once('#').and_then(|p| p.1.parse::<usize>().ok());
    let count = assets.iter().filter(|a| a.group == SMALL).filter_map(member).max().map_or(0, |m| m + 1);
    let mut known: HashMap<usize, String> = HashMap::new();
    let table = small_pictures(program, names.species.len().saturating_sub(1), count).unwrap_or_default();
    for (id, [usual, forms, mirrored]) in table.iter().enumerate().skip(1) {
        let Some(label) = names.species.get(id).filter(|n| readable(n)).map(|n| format!("{id:04} {n}")) else { continue };
        let form = |k: usize| if k == 0 { label.clone() } else { format!("{label} · {}", names.form(id, k).unwrap_or_else(|| format!("Form {}", k + 1))) };
        known.entry(usual[0]).or_insert_with(|| label.clone());
        known.entry(usual[1]).or_insert_with(|| format!("{label} · Weiblich"));
        for (k, m) in forms.iter().enumerate() {
            known.entry(*m).or_insert_with(|| form(k));
        }
        for (k, m) in mirrored.iter().enumerate() {
            known.entry(*m).or_insert_with(|| format!("{} · {MIRRORED}", form(k)));
        }
    }
    // The large ones of those that are always female say so for no reason.
    const FEMALE: &str = " · Weiblich";
    let both: HashSet<(String, String)> = assets.iter().filter(|a| a.group.starts_with("Pokémon-Bilder")).map(|a| (a.group.clone(), a.name.clone())).collect();
    for a in assets.iter_mut().filter(|a| a.group.starts_with("Pokémon-Bilder")) {
        if let Some(n) = a.name.strip_suffix(FEMALE).map(str::to_owned) && !both.contains(&(a.group.clone(), n.clone())) {
            a.name = n;
        }
    }
    for a in assets.iter_mut() {
        if a.group == SMALL {
            a.name = member(a).and_then(|m| known.get(&m).cloned()).unwrap_or_else(|| small_label(&a.name, numbers, names));
        } else if a.group == ON_MAPS && let Some(n) = a.name.get(..9) {
            // Some only move differently, so that none in battle has their name.
            if let Some(l) = labels.get(n).or_else(|| labels.get(&n[..6])) {
                a.name = format!("{l} · {}", a.name);
            }
        }
    }
}

/// Motions of a Pokémon by the file they are in and their place in it. The names
/// are those of the same motions in Omega Ruby, found by their length.
fn motion_name(set: usize, slot: usize) -> String {
    let known = match (set, slot) {
        (4, 0) => "ba10_waitA01",
        (4, 1) => "ba10_waitB01",
        (4, 3) => "ba01_landA01",
        (4, 4) => "ba01_landB01",
        (4, 5) => "ba01_landC01",
        (4, 6) => "ba01_land01",
        (4, 7) => "ba02_megaappeal01",
        (4, 8..=11) => return format!("ba20_buturi{:02}", slot - 7),
        (4, 12..=15) => return format!("ba21_tokusyu{:02}", slot - 11),
        (4, 16) => "ba30_damageS01",
        (4, 17) => "ba41_down01",
        _ => return format!("{}_{slot:02}", ["battle", "care", "field", "care_2"][(set - 4).min(3)]),
    };
    known.to_owned()
}

impl Stock {
    /// The member with something that is nearest to a place
    fn near(shelf: &Shelf, name: &str, (file, member): (usize, usize)) -> Option<(usize, usize)> {
        shelf.get(name)?.iter().copied().min_by_key(|a| (a.0 != file, a.1.abs_diff(member)))
    }

    fn member<T>(rom: &Rom, (file, member): (usize, usize), f: impl FnOnce(&Parts) -> Option<T>) -> Option<T> {
        let d = Garc::parse(rom.data(file)).ok()?.get(member);
        f(&collect(&d))
    }

    /// A model with textures and shaders from its own file, or from others
    pub fn build(&self, rom: &Rom, model: &GfModel, own: &Parts, at: (usize, usize)) -> Result<Model> {
        let [shaders, textures] = model.needs()?;
        let mut open: HashMap<(usize, usize), (Vec<&str>, Vec<&str>)> = HashMap::new();
        for name in shaders.iter().filter(|n| !own.shaders.iter().any(|s| s.name == **n)) {
            if let Some(p) = Self::near(&self.shaders, name, at) {
                open.entry(p).or_default().0.push(name);
            }
        }
        for name in textures.iter().filter(|n| !own.textures.iter().any(|t| t.name == **n)) {
            if let Some(p) = Self::near(&self.textures, name, at) {
                open.entry(p).or_default().1.push(name);
            }
        }
        let (mut more, mut images): (Vec<Shader>, HashMap<String, Texture>) = Default::default();
        for (p, (shaders, textures)) in open {
            Self::member(rom, p, |parts| {
                more.extend(parts.shaders.iter().filter(|s| shaders.contains(&s.name.as_str())).cloned());
                images.extend(parts.textures.iter().filter(|t| textures.contains(&t.name.as_str())).filter_map(|t| Some((t.name.clone(), t.decode().ok()?))));
                Some(())
            });
        }
        let all: Vec<&Shader> = own.shaders.iter().chain(&more).collect();
        model.model(&all, &mut |name| {
            own.textures.iter().find(|t| t.name == name).and_then(|t| t.decode().ok()).or_else(|| images.get(name).cloned())
        })
    }

    pub fn load(&self, rom: &Rom, place: Place, variant: usize) -> Result<LoadedModel> {
        match place {
            Place::Pokemon(file, first) => pokemon(rom, file, first, variant),
            Place::Model(file, member, index) => {
                let g = Garc::parse(rom.data(file))?;
                let d = g.get(member);
                let mut parts = collect(&d);
                let model = parts.models.get(index).context("model")?;
                let mut model = self.build(rom, model, &parts, (file, member))?;
                if parts.models.len() > 1 {
                    // Only what lies next to the model in its own package belongs to it.
                    parts.motions = package_of(&d, parts.models[index].data()).map(|p| collect(p).motions).unwrap_or_default();
                } else if parts.motions.is_empty() {
                    // Effects and scenes have their motions in the files behind them.
                    let next: Vec<_> = (member + 1..g.members.len()).map(|m| g.get(m)).take_while(|d| collect(d).models.is_empty()).take(24).collect();
                    let mut clips = Vec::new();
                    for (n, d) in next.iter().enumerate() {
                        let mut own = collect(d);
                        own.motions.iter_mut().for_each(|m| m.0 = m.0.replace("motion", &format!("motion_{n:02}")));
                        clips.extend(own.clips(&model).into_iter().filter(|c| c.clip.matches(&model) * 2 >= model.joint_names.len()));
                    }
                    return Ok(LoadedModel { model, clips, variants: Vec::new() });
                }
                let clips = parts.clips(&model);
                model.name = parts.models[index].name();
                Ok(LoadedModel { model, clips, variants: Vec::new() })
            }
            Place::Textures(..) => anyhow::bail!("not a model"),
        }
    }

    pub fn textures(&self, rom: &Rom, file: usize, member: usize) -> Result<Vec<Texture>> {
        let d = Garc::parse(rom.data(file))?.get(member);
        collect(&d).textures.iter().map(|t| t.decode()).collect()
    }
}

/// The innermost package around a part of `d`, unless it is the whole file
fn package_of<'a>(d: &'a [u8], part: &[u8]) -> Option<&'a [u8]> {
    let holds = |p: &[u8]| p.as_ptr() <= part.as_ptr() && part.as_ptr() < p.as_ptr_range().end;
    let inner = package(d)?.1.into_iter().find(|p| holds(p))?;
    match package(inner) {
        Some(_) => package_of(inner, part).or(Some(inner)),
        None => None,
    }
}

/// Several clips that play together: the body and its face
struct Together(Vec<Box<dyn Clip>>);

impl Clip for Together {
    fn frames(&self) -> f32 {
        self.0.first().map_or(1.0, |c| c.frames())
    }
    fn fps(&self) -> f32 {
        30.0
    }
    fn apply(&self, model: &Model, frame: f32, pose: &mut Pose) {
        self.0.iter().for_each(|c| c.apply(model, frame.min(c.frames()), pose));
    }
    fn matches(&self, model: &Model) -> usize {
        self.0.iter().map(|c| c.matches(model)).sum()
    }
}

fn motions(members: &[std::borrow::Cow<[u8]>], model: &Model) -> Vec<NamedClip> {
    let mut out: Vec<NamedClip> = Vec::new();
    for (k, d) in members.iter().enumerate().skip(4).take(4) {
        let Some((_, parts)) = package(d) else { continue };
        for (slot, p) in parts.iter().enumerate() {
            let clips: Vec<Box<dyn Clip>> = collect(p).motions.iter().filter_map(|m| super::gfmotion::parse(m.1).ok()).map(|c| Box::new(c) as Box<dyn Clip>).collect();
            let clip = Together(clips);
            if clip.matches(model) > 0 {
                out.push(NamedClip { name: motion_name(k, slot), kind: "Skelett", clip: Arc::new(clip) });
            }
        }
    }
    out
}

fn pokemon(rom: &Rom, file: usize, first: usize, variant: usize) -> Result<LoadedModel> {
    let g = Garc::parse(rom.data(file))?;
    let members: Vec<_> = (0..STRIDE).into_par_iter().map(|i| g.get(first + i)).collect();
    let own = collect(&members[0]);
    let sets = [collect(&members[1 + variant.min(1)]), collect(&members[3])];
    let shaders: Vec<&Shader> = own.shaders.iter().collect();
    // The first model is the detailed one, the second its shadow.
    let model = own.models.first().context("no model")?;
    let model = model.model(&shaders, &mut |name| sets.iter().find_map(|s| s.textures.iter().find(|t| t.name == name)?.decode().ok()))?;
    let mut clips = motions(&members, &model);
    if clips.is_empty() {
        // Some forms and females move like another model of the same Pokémon.
        let index = (first - 1) / STRIDE;
        let species = species_of_models(&g.get(0), (g.members.len() - 1) / STRIDE);
        let id = species.get(index).copied().flatten().map(|s| s.id);
        let mut others: Vec<usize> = (0..species.len()).filter(|i| *i != index && id.is_some() && species[*i].map(|s| s.id) == id).collect();
        others.sort_by_key(|i| (*i > index, i.abs_diff(index)));
        for other in others {
            let members: Vec<_> = (0..STRIDE).into_par_iter().map(|i| g.get(1 + STRIDE * other + i)).collect();
            let found: Vec<NamedClip> = motions(&members, &model).into_iter().filter(|c| c.clip.matches(&model) * 10 > model.joint_names.len() * 5).collect();
            if !found.is_empty() {
                clips = found;
                break;
            }
        }
    }
    Ok(LoadedModel { model, clips, variants: vec!["Normal".into(), "Schillernd".into()] })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Names {
        let mut species = vec!["Ei".to_owned()];
        species.extend((1..=30).map(|i| format!("Name {i}")));
        Names { species, moves: (0..60).map(|i| format!("Attacke {i}")).collect(), ..Names::default() }
    }

    #[test]
    fn models_are_sorted_by_their_names() {
        let n = names();
        assert_eq!(model_label("pm0025_00_fi", &n), ("Pokémon auf der Karte", "pm0025_00_fi".into()));
        assert_eq!(model_label("tr0007_00_fi", &n).0, "Charaktere");
        assert_eq!(model_label("tr0007_00", &n).0, "Trainer (Kampf)");
        assert_eq!(model_label("ew033_hit", &n), ("Attacken", "0033 Attacke 33 · ew033_hit".into()));
        assert_eq!((model_label("f0201_bm_door02", &n).0, model_label("", &n).0), ("Gebäude & Objekte", "Karten"));
    }

    #[test]
    fn icons_are_the_archive_with_as_many_pictures() {
        let picture = |group: &str, name: String, path: String| Asset { kind: Kind::Texture, group: group.into(), name, path };
        // Each map of the standard library has another order.
        for _ in 0..8 {
            let mut a: Vec<Asset> = (0..5).map(|i| picture(SMALL, format!("{i:04} Name"), format!("a/9/0/0#{i}"))).collect();
            a.extend((0..7).map(|i| picture("Overlay · Weitere", format!("Bild {i}"), format!("a/9/0/1#{i}"))));
            a.extend((0..5).map(|i| picture("Overlay · Weitere", format!("Bild {i}"), format!("a/9/0/2#{i}"))));
            name_icons(&mut a);
            assert!(a.iter().filter(|a| a.group == "Pokémon-Icons").all(|a| a.path.starts_with("a/9/0/2")));
            assert_eq!(a.last().unwrap().name, "0004 Name");
        }
    }

    #[test]
    fn only_one_archive_has_all_pokemon() {
        let mut table = vec![0u8; 4000];
        (table[2], table[4]) = (1, 1);
        assert!(has_all_pokemon(&table, 801 * STRIDE + 1, || true));
        assert!(!has_all_pokemon(&table, 801 * STRIDE + 5, || true) && !has_all_pokemon(&table, 801 * STRIDE + 1, || false));
        assert!(!has_all_pokemon(&table, 600 * STRIDE + 1, || true));
        table[4] = 0;
        assert!(!has_all_pokemon(&table, 801 * STRIDE + 1, || true));
    }

    #[test]
    fn pictures_name_their_pokemon() {
        let n = names();
        let label = |s: &str| picture_label(s, &n).unwrap();
        assert_eq!(label("pokepic_003_00f_n_picfl"), ("Pokémon-Bilder".into(), "0003 Name 3 · Weiblich".into()));
        assert_eq!(label("pokepic_003_01s_r_picfl"), ("Pokémon-Bilder (schillernd)".into(), "0003 Name 3 · Form 2".into()));
        assert_eq!(label("poke_icon_019_alola_m_001").0, "Pokémon-Bilder (klein)");
        let numbers = HashMap::from([(770, 18)]);
        assert_eq!(["poke_icon_019_alola_m_001", "poke_icon_770_r_001", "poke_icon_701_001"].map(|n| small_label(n, &numbers, &names())), ["0019 Name 19 · Alola-Form", "0018 Name 18 · Gespiegelt", "0000 Unbekannt · poke_icon_701_001"]);
        assert_eq!((label("pokepic_000").1, picture_label("fxmt_3", &n)), ("0000 Unbekannt".into(), None));
    }

    #[test]
    fn the_program_lists_small_pictures() {
        // Behind something else three Pokémon, the last one with two forms and one mirrored
        let mut d = vec![7u8; 8];
        let mut row = |w: [u16; 8]| d.extend(w.iter().flat_map(|v| v.to_le_bytes()));
        row([0; 8]);
        row([1, 1, 0, 0, 0, 0, 0, 0]);
        row([3, 2, 0, 0, 0, 0, 0, 0]);
        row([5, 5, 72, 0x10, 76, 0x10, 2, 1]);
        row([5, 4, 6, 0, 0, 0, 0, 0]);
        let l = small_pictures(&d, 3, 7).unwrap();
        assert_eq!((&l[2][0], &l[3]), (&vec![3, 2], &[vec![5, 5], vec![5, 4], vec![6]]));
        assert!(small_pictures(&d, 3, 6).is_none());
        let asset = |group: &str, name: &str, path: &str| Asset { kind: Kind::Texture, group: group.into(), name: name.into(), path: path.into() };
        let mut a: Vec<Asset> = (0..7).map(|i| asset(SMALL, "poke_icon_900_001", &format!("a#{i}"))).collect();
        a.push(asset("Pokémon-Bilder", "0001 Name 1 · Weiblich", "c#1"));
        a.push(asset(ON_MAPS, "pm0770_12_fi", "b#1.0"));
        a.push(asset(ON_MAPS, "pm0770_61_fi", "b#2.0"));
        let three = Names { species: (0..4).map(|i| format!("Name {i}")).collect(), ..Names::default() };
        name_pokemon(&d, &HashMap::new(), &HashMap::from([("pm0770_12".into(), "0718 Name · Klein".into()), ("pm0770".into(), "0718 Name".into())]), &three, &mut a);
        let names: Vec<&str> = a.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["0000 Unbekannt · poke_icon_900_001", "0001 Name 1", "0002 Name 2 · Weiblich", "0002 Name 2", "0003 Name 3 · Form 2", "0003 Name 3", "0003 Name 3 · Gespiegelt", "0001 Name 1", "0718 Name · Klein · pm0770_12_fi", "0718 Name · pm0770_61_fi"]);
    }

    #[test]
    fn cries_follow_their_sequences() {
        let mut l: Vec<String> = Vec::new();
        for (name, more) in [("PV024", 4), ("PV025", 0), ("PV025_BT", 0), ("PV026", 4), ("PV026_M01", 1)] {
            l.push(name.into());
            l.extend(vec![String::new(); more]);
        }
        l.extend(vec!["PVNJ_864".to_owned(); 10]);
        l.extend(["", "_01", "_02", "_03", "_04"].map(|e| format!("PVXY750{e}")));
        l.push("PV_PIKA_KW_01".into());
        assert_eq!(cry_labels(&l, 10), ["PV024", "PV025", "PV025", "PV025", "PV026", "PV026_M01", "PVNJ_864", "PVNJ_864", "PVXY750"]);
        let slipped: Vec<String> = [821, 821, 822, 824, 830, 830, 831, 832].iter().flat_map(|n| std::iter::once(format!("PVNJ_{n}")).chain(vec![String::new(); 4])).collect();
        assert_eq!(cry_labels(&slipped, 8), [821, 822, 823, 824, 830, 830, 831, 832].map(|n| format!("PVNJ_{n}")));
        assert_eq!([(6, 2), (646, 1), (670, 1), (711, 1)].map(|(id, cry)| form_of_cry(id, cry)), [2, 1, 5, 3]);
        assert_eq!((sequence_label(b"CSEQ..LABL\x01\x00PV009_M01\x00"), sequence_label(b"x")), ("PV009_M01".into(), String::new()));
    }

    #[test]
    fn motions_have_the_names_of_older_games() {
        assert_eq!([(4, 0), (4, 9), (4, 13), (6, 2)].map(|(a, b)| motion_name(a, b)), ["ba10_waitA01", "ba20_buturi02", "ba21_tokusyu02", "field_02"]);
    }
}
