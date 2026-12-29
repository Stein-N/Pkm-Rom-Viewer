//! Values, maps, texts and scripts of the games for the Switch.

pub mod galar;
pub mod hisui;
mod kanto;
mod kanto_places;
pub mod kanto_scripts;
pub mod lumiose;
pub mod paldea;
pub mod places;
pub mod scripts;
pub mod tables;
pub mod pawn_scripts;
mod texts;
mod triggers;

use super::program;
use super::schema::Sheets;
use super::trpfs::Trpfs;
use crate::gamedata::Dataset;
use crate::library::{Asset, Kind};
use paldea::Paldea;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use tables::Index;
use texts::{Packed, Texts};

/// Whether `read` knows the game
pub fn known(fs: &Trpfs) -> bool {
    fs.contains("avalon/data/personal_array.bin")
}

/// Pictures of the viewer by what they show
struct Pictures {
    /// Icons of Pokémon by number and name of the form
    icons: HashMap<usize, Vec<(String, String)>>,
    items: HashMap<usize, String>,
}

impl Pictures {
    fn read(assets: &[Asset]) -> Self {
        let mut out = Self { icons: HashMap::new(), items: HashMap::new() };
        for a in assets.iter().filter(|a| a.kind == Kind::Texture) {
            let Some((number, name)) = a.name.split_once(' ').and_then(|(n, r)| Some((n.parse::<usize>().ok()?, r))) else { continue };
            match a.group.as_str() {
                "Pokémon-Icons" => out.icons.entry(number).or_default().push((name.split_once(" · ").map_or("", |n| n.1).to_owned(), a.path.clone())),
                "Items" => _ = out.items.entry(number).or_insert_with(|| a.path.clone()),
                _ => {}
            }
        }
        out
    }

    /// The icon of a form by its name, and the first one for the usual form
    fn icon(&self, number: usize, form: usize, name: Option<&str>) -> Option<String> {
        let list = self.icons.get(&number)?;
        let own = |n: &str| list.iter().find(|i| i.0 == n).map(|i| i.1.clone());
        match form {
            0 => own("").or_else(|| own(name?)).or_else(|| Some(list.first()?.1.clone())),
            f => name.and_then(own).or_else(|| own(&format!("Form {f}"))),
        }
    }
}

/// 0 for Scarlet, 1 for Violet, by the number of the title in the program
fn edition(game: &Path) -> usize {
    const VIOLET: u64 = 0x0100_8F60_08C5_E000;
    let has = |d: Vec<u8>| d.windows(8).any(|w| w == VIOLET.to_le_bytes());
    std::fs::read(game.join("exefs/main.npdm")).is_ok_and(has).into()
}

/// Names of the places that rooms belong to, for lists
pub fn room_names(fs: &Trpfs) -> HashMap<String, String> {
    let sheets = Sheets::find(fs, |n| n.starts_with("arc/worlddatafield"));
    let names = super::source::messages(fs, "place_name").unwrap_or_default();
    let list = sheets.one(fs, "FieldInsideAreaArray").into_iter().chain(sheets.one(fs, "FieldInsideArea_su1Array")).chain(sheets.one(fs, "FieldInsideArea_su2Array"));
    let mut out = HashMap::new();
    for sheet in list {
        for r in sheet.rows() {
            let Some((name, i)) = r.text("name").zip(r.row("areaInfo")) else { continue };
            if let Some(n) = i.text("locationNameMain").and_then(|l| names.get(l)).filter(|n| crate::cast::readable(n)) {
                out.insert(name.to_owned(), n.clone());
            }
        }
    }
    out
}

/// Some evolutions need an item that the game does not have. These name it
/// instead of leading to a record.
fn without_items(texts: &Texts, out: &mut Dataset) {
    let names = texts.lines("common/itemname");
    let ids: Vec<String> = out.table("pokemon").iter().map(|r| r.id.clone()).collect();
    for id in ids {
        let missing = |v: &Value| v.as_str().filter(|i| out.get(i).is_none()).map(str::to_owned);
        let Some(r) = out.get(&id) else { continue };
        let forms = r.value["forms"].as_array().into_iter().flatten();
        let wanted: Vec<String> = [&r.value].into_iter().chain(forms).flat_map(|f| f["evolutions"].as_array().into_iter().flatten())
            .flat_map(|e| [missing(&e["item"]), missing(&e["held_item"])]).flatten().collect();
        if wanted.is_empty() {
            continue;
        }
        let change = |e: &mut Value| {
            for key in ["item", "held_item"] {
                let Some(number) = e[key].as_str().filter(|i| wanted.iter().any(|w| w == i)).and_then(|i| i.strip_prefix("item/")?.parse::<usize>().ok()) else { continue };
                e["missing_item"] = json!(names.get(number));
                e[key] = Value::Null;
            }
        };
        let Some(r) = out.get_mut(&id) else { continue };
        if let Some(l) = r.value["evolutions"].as_array_mut() {
            l.iter_mut().for_each(change);
        }
        for f in r.value["forms"].as_array_mut().into_iter().flatten() {
            if let Some(l) = f["evolutions"].as_array_mut() {
                l.iter_mut().for_each(change);
            }
        }
    }
}

/// Reads everything about Sword, Shield or one of the Let's Go games. `root` is the folder `romfs`,
/// `music` finds the piece for a place by its number in the sound banks.
pub fn read_galar(files: &crate::gfpak::files::Files, root: &Path, assets: &[Asset], areas: &[crate::gfpak::world::Area], music: &dyn Fn(u32) -> Option<String>) -> Dataset {
    let mut out = Dataset::default();
    let mut texts = Texts::read(Arc::new(texts::Loose(root.join("bin/message"))));
    let pictures = Pictures::read(assets);
    let icon = |number: usize, form: usize| pictures.icon(number, form, texts.name(&format!("ZKN_FORM_{number:03}_{form:03}")).map(str::to_owned).as_deref());
    let icons: HashMap<(usize, usize), Option<String>> = (1..1000).flat_map(|n| (0..30).map(move |f| (n, f))).map(|k| (k, icon(k.0, k.1))).collect();
    let icon = |number: usize, form: usize| icons.get(&(number, form)).cloned().flatten();
    let game = root.parent().unwrap_or(root).to_owned();
    if files.contains("bin/pokelib/personal/personal_total.bin") {
        kanto::read(files, &game, assets, areas, &pictures, &icon, music, &mut texts, &mut out);
    } else {
        galar::read(files, &game, areas, &pictures, &icon, &mut texts, &mut out);
    }
    without_items(&texts, &mut out);
    texts.finish(|_| None, &mut out);
    out
}

/// Reads everything about Legends: Arceus.
pub fn read_hisui(tree: &crate::switch::tree::Tree, assets: &[Asset]) -> Dataset {
    let mut out = Dataset::default();
    let mut texts = Texts::read(Arc::new(texts::Loose(tree.root.join("bin/message"))));
    let pictures = Pictures::read(assets);
    let forms: HashMap<(usize, usize), String> = (1..1000).flat_map(|n| (0..30).map(move |f| (n, f)))
        .filter_map(|(n, f)| Some(((n, f), texts.name(&format!("ZKN_FORM_{n:03}_{f:03}"))?.to_owned()))).collect();
    let icon = |number: usize, form: usize| pictures.icon(number, form, forms.get(&(number, form)).map(String::as_str));
    let game = tree.root.parent().unwrap_or(&tree.root).to_owned();
    hisui::read(tree, &game, &|p| assets.iter().any(|a| a.path == p), &pictures, &icon, &mut texts, &mut out);
    texts.finish(|_| None, &mut out);
    out
}

/// Reads everything about Legends: Z-A.
fn read_lumiose(fs: &Arc<Trpfs>, game: &Path, assets: &[Asset]) -> Dataset {
    let mut out = Dataset::default();
    let mut texts = Texts::read(Arc::new(Packed(fs.clone())));
    let sheets = Sheets::find(fs, |n| (n.starts_with("arc/worldik_data") || n.starts_with("arc/param_ai")) && !n.contains("species") && !n.contains("collision"));
    let (Ok(personal), Ok(moves)) = (fs.read("avalon/data/personal_array.bin"), fs.read("avalon/data/waza_array.bin")) else { return out };
    let mut index = Index::read(&personal, tables::LUMIOSE);
    Paldea::links(fs, &sheets, &mut index);
    let pictures = Pictures::read(assets);
    index.machines = lumiose::items(fs, &texts, &|i| pictures.items.get(&i).cloned(), &mut out);
    tables::types(&texts, program::chart_of(game).as_ref(), &mut out);
    let timing = lumiose::timing(fs, &sheets);
    let more = |i: i64, v: &mut Value| {
        timing.get(&i).and_then(Value::as_object).into_iter().flatten().for_each(|(k, x)| v[k] = x.clone());
    };
    tables::moves(&moves, tables::LUMIOSE, &texts, more, &mut out);
    tables::abilities(&texts, &mut out);
    tables::natures(&texts, &mut out);
    let icon = |species: usize, form: usize| {
        let number = index.number(species);
        pictures.icon(number, form, texts.name(&format!("ZKN_FORM_{number:03}_{form:03}")))
    };
    tables::pokemon(&personal, tables::LUMIOSE, &index, &texts, None, &icon, &mut out);
    without_items(&texts, &mut out);
    let p = Paldea { fs, sheets: &sheets, index: &index, edition: 0 };
    p.trainers(&mut texts, &mut out);
    lumiose::trainer_extras(&p, &texts, &mut out);
    lumiose::shops(fs, &texts, &mut out);
    let mut scripts = lumiose::scripts(fs).unwrap_or_default();
    lumiose::places(&p, &|path| assets.iter().any(|a| a.path == path), &mut scripts, &mut texts, &mut out);
    scripts.finish(&mut texts, &mut out);
    texts.finish(|_| None, &mut out);
    out
}

/// Reads everything about a game. `game` holds `exefs` and `romfs`.
pub fn read(fs: &Arc<Trpfs>, game: &Path, assets: &[Asset]) -> Dataset {
    if fs.is_legends() {
        return read_lumiose(fs, game, assets);
    }
    let mut out = Dataset::default();
    let mut texts = Texts::read(Arc::new(Packed(fs.clone())));
    // What Pokémon do on their own takes up most of the space.
    let sheets = Sheets::find(fs, |n| n.starts_with("arc/worlddata") && !n.contains("datapokemonpartner") && !n.contains("_species_") && !n.contains("_contact_data"));
    let (Ok(personal), Ok(moves)) = (fs.read("avalon/data/personal_array.bin"), fs.read("avalon/data/waza_array.bin")) else {
        out.notes.push("Die Werte der Pokémon wurden nicht gefunden.".into());
        return out;
    };
    let mut index = Index::read(&personal, tables::SCARLET);
    Paldea::links(fs, &sheets, &mut index);
    let edition = edition(game);
    let p = Paldea { fs, sheets: &sheets, index: &index, edition };
    let pictures = Pictures::read(assets);

    tables::types(&texts, program::chart_of(game).as_ref(), &mut out);
    tables::moves(&moves, tables::SCARLET, &texts, |_, _| {}, &mut out);
    tables::abilities(&texts, &mut out);
    tables::natures(&texts, &mut out);
    let icon = |species: usize, form: usize| {
        let number = index.number(species);
        pictures.icon(number, form, texts.name(&format!("ZKN_FORM_{number:03}_{form:03}")))
    };
    tables::pokemon(&personal, tables::SCARLET, &index, &texts, Some(edition), &icon, &mut out);
    p.items(&texts, &|i| pictures.items.get(&i).cloned(), &mut out);
    without_items(&texts, &mut out);
    p.trainers(&mut texts, &mut out);
    let areas = paldea::areas(&p, &texts);
    p.wild(&areas, &mut out);
    p.raids(&mut out);
    p.rewards(&mut out);
    p.shops(&texts, &mut out);
    p.gifts(&texts, &mut out);
    let (fixed, flights) = (p.fixed(), p.fly_points(&texts));
    let script = |name: &&str| fs.read(&format!("script/lua/bin/release/{name}/{name}.blua")).ok();
    let files: Vec<_> = ["main", "main_dynamic"].iter().filter_map(script).collect();
    let mut scripts = scripts::Scripts::read(&files.iter().map(|d| d.as_slice()).collect::<Vec<_>>());
    if scripts.is_none() {
        out.notes.push("Die Skripte wurden nicht gefunden.".into());
    }
    places::maps(fs, edition, &areas, &fixed, scripts.as_mut(), &|path| assets.iter().any(|a| a.kind == Kind::Texture && a.path == path), flights, &mut texts, &mut out);
    if let Some(s) = scripts {
        s.finish(&mut texts, &mut out);
    }
    texts.finish(|_| None, &mut out);
    out
}
