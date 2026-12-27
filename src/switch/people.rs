//! People of Legends: Z-A, put together from clothes, a face and hair.
//!
//! A master file (CCDATAM) lists the outfits of a person, a data file (CCDATA)
//! the parts of a body with their animations and the colors of each outfit.

use super::anim::TrinityClip;
use super::files::Files;
use super::flat;
use super::look::{self, Choice, Look};
use super::model::{self, dir_of, join};
use crate::library::LoadedModel;
use crate::scene::*;
use anyhow::{Context, Result};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

const SKIN: &str = "color_skin";

/// Outfit of a person: its name and the data files with the look in each
pub type Outfit = (String, Vec<(String, String)>);

#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    pub path: String,
    pub outfits: Vec<Outfit>,
}

/// A model with the choice of its materials
#[derive(Clone, Default, Debug, PartialEq)]
struct Part {
    model: String,
    materials: Option<String>,
    set: String,
    choices: Vec<Choice>,
}

/// The entries of a master file: name, data file and look.
pub fn entries(master: &[u8]) -> Result<Vec<(String, String, String)>> {
    let entry = |t: flat::Table| {
        let path = t.str(1).filter(|p| p.ends_with(".ccdata"))?;
        Some((t.str(0)?.to_owned(), join("chara/savm/x", path), t.str(2).unwrap_or_default().to_owned()))
    };
    Ok(flat::root(master)?.vec(0).tables().filter_map(entry).collect())
}

/// Builds a person from a master file. Outfits are called after what sets them
/// apart: "tr0040_00_fa01_ra01_on" is another face and shade with a bag.
pub fn person(master: &[u8]) -> Result<Option<Person>> {
    let list = entries(master)?;
    let Some((_, first, _)) = list.first() else { return Ok(None) };
    let id = first.rsplit('/').next().unwrap_or_default().get(..9).unwrap_or_default();
    if !id.starts_with("tr") {
        return Ok(None);
    }
    let mut number = 0;
    let outfits = list.iter().map(|(name, file, look)| {
        let words: Vec<&str> = name.get(id.len()..).unwrap_or_default().split('_').collect();
        let label = if words.contains(&"holo") {
            if words.contains(&"red") { "Hologramm, rot".to_owned() } else { "Hologramm".to_owned() }
        } else {
            number += 1;
            if number == 1 { "Normal".to_owned() } else { format!("Variante {number}") }
        };
        (label, vec![(file.clone(), look.clone())])
    });
    let outfits = outfits.collect();
    let area = first.split('/').nth(1).unwrap_or_default().replacen("sav_", "savm_", 1);
    Ok(Some(Person { path: format!("chara/{area}/{id}"), outfits }))
}

/// Parts and animation tables of a data file.
fn parts(data: &[u8], path: &str, look: &str) -> Result<(Vec<Part>, BTreeSet<String>)> {
    let (root, dir) = (flat::root(data)?, dir_of(path));
    let chosen = root.vec(3).tables().find(|t| t.str(0) == Some(look));
    let (mut found, mut motions) = (Vec::new(), BTreeSet::new());
    for t in root.vec(0).tables() {
        let name = t.str(0).unwrap_or_default();
        let own = chosen.and_then(|c| c.vec(1).tables().find(|p| p.str(0) == Some(name)));
        motions.extend(t.vec(6).strs().filter(|m| m.contains('/')).map(|m| join(dir, m)));
        let Some(model) = t.str(2).filter(|m| !m.is_empty()) else { continue };
        found.push(Part {
            model: join(dir, model),
            materials: t.str(3).filter(|m| !m.is_empty()).map(|m| join(dir, m)),
            set: own.and_then(|o| o.str(1)).or(t.str(5)).unwrap_or_default().to_owned(),
            choices: own.into_iter().flat_map(|o| o.vec(2).tables())
                .filter_map(|c| Some((c.str(0)?.to_owned(), c.u32(1, 0) as usize)))
                .collect(),
        });
    }
    Ok((found, motions))
}

fn load_part(fs: &dyn Files, part: &Part) -> Result<Model> {
    let look = match &part.materials {
        Some(path) => fs.read(path).and_then(|d| look::read(&d, path, &part.set, &part.choices)).unwrap_or_default(),
        None => Look::default(),
    };
    model::load_as(fs, &part.model, &look)
}

/// Names without extension of the animations next to a table
pub type Motions<'a> = &'a (dyn Fn(&str) -> Vec<String> + Sync);

pub fn load(fs: &dyn Files, person: &Person, outfit: usize, motions: Motions, wanted: &str) -> Result<LoadedModel> {
    let (_, files) = person.outfits.get(outfit).or(person.outfits.first()).context("outfit")?;
    let (mut all, mut tables) = (Vec::new(), BTreeSet::new());
    for (path, look) in files {
        let (list, more) = parts(&fs.read(path)?, path, look)?;
        all.extend(list);
        tables.extend(more);
    }
    // The face decides on the skin of the whole player.
    let face = all.iter().filter(|p| p.model.contains("_face"));
    let skin = face.flat_map(|p| &p.choices).find(|c| c.0 == SKIN).cloned();
    // A single garment gets the skin the player has in the beginning.
    let skin = skin.or_else(|| person.path.starts_with("chara/sav_pc/").then(|| (SKIN.to_owned(), 2)));
    if let Some(skin) = skin {
        for p in &mut all {
            p.choices.retain(|c| c.0 != SKIN);
            p.choices.push(skin.clone());
        }
    }
    let loaded: Vec<Result<Model>> = all.par_iter().map(|p| load_part(fs, p)).collect();
    let mut models = Vec::new();
    let mut problem = None;
    for m in loaded {
        match m {
            Ok(m) => models.push(m),
            // The bare body has only a skeleton.
            Err(e) => problem = problem.or(Some(e)),
        }
    }
    if let (true, Some(e)) = (models.is_empty(), problem) {
        return Err(e);
    }
    let name = person.path.rsplit('/').next().unwrap_or_default();
    let model = model::join_parts(name, models);
    let clips = clips(fs, &model, &tables, motions, wanted);
    let variants = if person.outfits.len() > 1 { person.outfits.iter().map(|o| o.0.clone()).collect() } else { Vec::new() };
    Ok(LoadedModel { model, clips, variants })
}

/// Movements of the parts. Those with the same name belong together.
pub fn clips(fs: &dyn Files, model: &Model, tables: &BTreeSet<String>, motions: Motions, wanted: &str) -> Vec<NamedClip> {
    let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let listed: Vec<(&String, Vec<String>)> = tables.par_iter().map(|t| (t, motions(t))).collect();
    for (table, names) in listed {
        for name in names.into_iter().filter(|n| n.starts_with(wanted)) {
            found.entry(name).or_default().insert(dir_of(table).to_owned());
        }
    }
    let load = |(name, dirs): (&String, &BTreeSet<String>)| {
        let mut whole: Option<TrinityClip> = None;
        for dir in dirs {
            let get = |ext: &str| fs.read(&format!("{dir}{name}.{ext}")).ok();
            let (bones, materials) = (get("tranm"), get("tracm"));
            let Ok(clip) = TrinityClip::load(bones.as_ref().map(|d| &d[..]), materials.as_ref().map(|d| &d[..])) else { continue };
            match &mut whole {
                Some(w) => w.extend(clip),
                None => whole = Some(clip),
            }
        }
        let clip = whole.filter(|c| c.matches(model) > 0)?;
        let name = if clip.is_additive() { format!("additiv_{name}") } else { name.clone() };
        Some(NamedClip { name, kind: "Skelett", clip: Arc::new(clip) })
    };
    found.par_iter().filter_map(load).collect()
}

/// Animations by path without extension, called after their file without `prefix`
pub fn load_clips(fs: &dyn Files, model: &Model, paths: Vec<String>, prefix: &str) -> Vec<NamedClip> {
    let load = |base: String| {
        let get = |ext: &str| fs.read(&format!("{base}.{ext}")).ok();
        let (bones, materials) = (get("tranm"), get("tracm"));
        let clip = TrinityClip::load(bones.as_ref().map(|d| &d[..]), materials.as_ref().map(|d| &d[..])).ok()?;
        let name = &base[dir_of(&base).len()..];
        (clip.matches(model) > 0).then(|| NamedClip {
            name: name.strip_prefix(prefix).unwrap_or(name).to_owned(),
            kind: if bones.is_some() { "Skelett" } else { "Material" },
            clip: Arc::new(clip),
        })
    };
    paths.into_par_iter().filter_map(load).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A FlatBuffers file: one vector of tables with strings only
    fn table(rows: &[&[&str]]) -> Vec<u8> {
        fn put(d: &mut Vec<u8>, at: usize) {
            let distance = (d.len() - at) as u32;
            d[at..at + 4].copy_from_slice(&distance.to_le_bytes());
        }
        let columns = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        // Table with one field, then the vector
        let mut d = vec![12, 0, 0, 0, 6, 0, 8, 0, 4, 0, 0, 0, 8, 0, 0, 0, 4, 0, 0, 0];
        d.extend((rows.len() as u32).to_le_bytes());
        let slots = d.len();
        d.extend(vec![0; 4 * rows.len()]);
        for (i, row) in rows.iter().enumerate() {
            let layout = d.len();
            d.extend(((4 + 2 * columns) as u16).to_le_bytes());
            d.extend(((4 + 4 * columns) as u16).to_le_bytes());
            (0..columns).for_each(|c| d.extend(((4 + 4 * c) as u16).to_le_bytes()));
            d.resize(d.len().next_multiple_of(4), 0);
            put(&mut d, slots + 4 * i);
            let at = d.len();
            d.extend(((at - layout) as u32).to_le_bytes());
            d.extend(vec![0; 4 * columns]);
            for (c, text) in row.iter().enumerate() {
                put(&mut d, at + 4 + 4 * c);
                d.extend((text.len() as u32).to_le_bytes());
                d.extend(text.as_bytes());
                d.push(0);
                d.resize(d.len().next_multiple_of(4), 0);
            }
        }
        d
    }

    #[test]
    fn a_master_file_lists_outfits() {
        let file = "../../sav_cc_vr/tr0040_00_fa00/tr0040_00_fa00.ccdata";
        let master = table(&[&["tr0040_00_fa00_ra00", file, "ra00"], &["tr0040_00_fa00_ra01", file, "ra01"], &["tr0040_00_fa00_holo_red", file, "holo_red"]]);
        let p = person(&master).unwrap().unwrap();
        assert_eq!(p.path, "chara/savm_cc_vr/tr0040_00");
        assert_eq!(p.outfits.iter().map(|o| &o.0[..]).collect::<Vec<_>>(), ["Normal", "Variante 2", "Hologramm, rot"]);
        assert_eq!(p.outfits[1].1, [("chara/sav_cc_vr/tr0040_00_fa00/tr0040_00_fa00.ccdata".to_owned(), "ra01".to_owned())]);
        // Data files have parts instead, and damaged ones nothing.
        assert_eq!(person(&table(&[&["drs", "", "x.trmdl"]])).unwrap(), None);
        assert!(person(&[1, 2, 3]).is_err());
    }
}
