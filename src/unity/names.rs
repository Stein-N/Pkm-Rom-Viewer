//! What the tables and message files of the game say about its files.

use super::files::{Files, Library};
use super::labels;
use super::value::Value;
use crate::cast::{Cast, readable};
use anyhow::{Context, Result};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Message files with names
const TABLES: [&str; 14] = [
    "ss_monsname", "ss_zkn_form", "ss_itemname", "ss_wazaname", "ss_typename", "ss_fld_dressup_item_name", "ss_ribbon", "ss_btl_app",
    "dp_trainers_name", "dp_trainers_type", "dp_fld_areaname", "dp_fld_areaname_display", "dp_underground_name", "dp_stickers_name",
];

/// Reads one table of a bundle by the end of its name in the listing.
pub fn table(library: &Library, bundle: &str, name: &str) -> Result<Value> {
    let mut files = Files::new(library);
    let file = files.open(bundle)?;
    let end = format!("/{name}.asset").to_lowercase();
    let at = files.contained(file)?.into_iter().find(|(n, _)| n.to_lowercase().ends_with(&end)).with_context(|| format!("{name} fehlt"))?.1;
    files.read(at)
}

/// The only table of a bundle
fn first_table(library: &Library, bundle: &str) -> Result<Value> {
    let mut files = Files::new(library);
    let file = files.open(bundle)?;
    let at = files.contained(file)?.first().context("empty bundle")?.1;
    files.read(at)
}

/// Species, form and sex a model stands for
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Being {
    pub species: usize,
    pub form: usize,
    pub female: bool,
}

#[derive(Default)]
pub struct Names {
    /// German texts by their label
    texts: HashMap<String, String>,
    /// Beings by the name of their model without the number of the colors
    beings: HashMap<String, Being>,
    cast: Cast,
    /// Outfits of the players by the name of the model
    outfits: HashMap<String, String>,
    /// Places by the bundle of their map or by the short name of a zone
    places: BTreeMap<String, String>,
    pub moves: Vec<String>,
    /// Species by the number of a statue
    statues: HashMap<usize, usize>,
}

/// The words of a message without markup
fn words(entry: &Value) -> String {
    let mut out = String::new();
    for w in entry.get("wordDataArray").list() {
        out += w.get("str").text();
        // Lines break here.
        if w.get("eventID").int() == 1 && !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out.trim().to_owned()
}

fn messages(library: &Library, language: &str) -> Result<HashMap<String, String>> {
    let mut out = HashMap::new();
    for bundle in [format!("Message/{language}"), "Message/common_msbt".to_owned()] {
        let mut files = Files::new(library);
        let Ok(file) = files.open(&bundle) else { continue };
        for (name, at) in files.contained(file)? {
            let Some((_, name)) = name.rsplit_once('/') else { continue };
            let wanted = |t: &&str| name.strip_prefix(language).is_some_and(|n| n.trim_start_matches('_').trim_end_matches(".asset") == *t);
            if !TABLES.iter().any(wanted) {
                continue;
            }
            let entries = files.read(at)?;
            out.extend(entries.get("labelDataArray").list().iter().map(|e| (e.get("labelName").text().to_owned(), words(e))));
        }
    }
    Ok(out)
}

impl Names {
    /// Missing tables only cost the names they contain.
    pub fn read(library: &Library) -> Self {
        let mut out = Self { texts: messages(library, "german").unwrap_or_default(), ..Default::default() };
        if let Ok(v) = table(library, "Dpr/masterdatas", "pokemoninfo") {
            for c in v.get("Catalog").list().iter().rev() {
                let being = Being { species: c.get("MonsNo").size(), form: c.get("FormNo").size(), female: c.get("Sex").int() == 1 };
                let model = c.get("AssetBundleName").text();
                // The one for both sexes comes first.
                out.beings.insert(model.rsplit_once('_').map_or(model, |m| m.0).to_owned(), being);
            }
        }
        if let Ok(v) = table(library, "Dpr/masterdatas", "characterdressdata") {
            for d in v.get("Data").list() {
                let Some(name) = out.text(d.get("MSLabel").text()).map(str::to_owned) else { continue };
                for model in ["BattleGraphic", "FieldGraphic"] {
                    out.outfits.insert(d.get(model).text().to_owned(), name.clone());
                }
            }
        }
        if let Ok(v) = table(library, "Dpr/masterdatas", "trainertable") {
            let kinds: Vec<(&str, String)> = v
                .get("TrainerType")
                .list()
                .iter()
                .map(|t| (t.get("ModelID").text(), out.text(t.get("LabelTrType").text()).unwrap_or_default().to_owned()))
                .collect();
            for t in v.get("TrainerData").list() {
                let Some((model, class)) = kinds.get(t.get("TypeID").size()).filter(|_| t.get("TypeID").int() > 0) else { continue };
                out.cast.add(model.trim_start_matches("tr"), out.texts.get(t.get("NameLabel").text()).map_or("", |n| n), class);
            }
        }
        out.moves = (0..1000).map_while(|i| out.texts.get(&format!("WAZANAME_{i:03}")).cloned()).collect();
        if let Ok(v) = first_table(library, "Dpr/statueeffectdata") {
            out.statues = v.get("table").list().iter().map(|s| (s.get("statueId").size(), s.get("monsId").size())).collect();
        }
        out.read_places(library);
        out
    }

    fn read_places(&mut self, library: &Library) {
        let mut files = Files::new(library);
        let read = |files: &mut Files| -> Result<Value> {
            let file = files.open("Dpr/scriptableobjects/gamesettings")?;
            let at = files.contained(file)?.first().context("no settings")?.1;
            let settings = files.read(at)?;
            let info = files.follow(at.file, settings.get("mapInfo")).context("no maps")?;
            files.read(info)
        };
        let Ok(info) = read(&mut files) else { return };
        let mut maps: BTreeMap<String, (HashSet<String>, String)> = BTreeMap::new();
        for z in info.get("ZoneData").list() {
            let (bundle, title) = (z.get("AssetBundleName").text(), z.get("Caption").text());
            let label = [z.get("MSLabel"), z.get("PokePlaceName")].iter().find_map(|l| self.text(l.text())).unwrap_or_default().to_owned();
            if bundle.starts_with("fields/") {
                // The music is named like the zone: "R201_Day"
                if let Some(Value::Text(music)) = z.get("BGM").list().first() {
                    let zone = music.split('_').next().unwrap_or(music).to_lowercase();
                    self.places.entry(zone).or_insert(label);
                }
            } else if !bundle.is_empty() {
                let entry = maps.entry(bundle.to_lowercase()).or_insert_with(|| (HashSet::new(), title.to_owned()));
                entry.0.insert(label);
            }
        }
        for (bundle, (places, title)) in maps {
            let shared = places.len() > 1;
            let code = bundle.rsplit('/').next().unwrap_or(&bundle);
            let kind = [("gym", "Arena"), ("pc", "Pokémon-Center"), ("fs", "Supermarkt"), ("secretbase", "Geheimbasis")];
            let kind = kind.iter().find(|k| code.contains(k.0)).map(|k| k.1.to_owned());
            // Several towns share a map.
            let place = places.into_iter().next().filter(|p| !p.is_empty() && !shared);
            // Music and models of caves only name their number.
            if let (Some(place), Some(zone)) = (&place, code.get(..3).filter(|z| z.starts_with('d'))) {
                self.places.entry(zone.to_owned()).or_insert_with(|| place.clone());
            }
            let parts: Vec<String> = [place, kind, labels::floor(&title)].into_iter().flatten().collect();
            if !parts.is_empty() {
                self.places.insert(bundle, parts.join(" · "));
            }
        }
    }

    pub fn text(&self, label: &str) -> Option<&str> {
        self.texts.get(label).map(String::as_str).filter(|t| readable(t))
    }

    pub fn species(&self, number: usize) -> Option<&str> {
        self.text(&format!("MONSNAME_{number:03}")).filter(|_| number > 0)
    }

    /// Name of a form, if the species has several
    pub fn form(&self, species: usize, form: usize) -> Option<String> {
        const UNOWN: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ!?";
        match species {
            201 => UNOWN.chars().nth(form).map(String::from),
            // Shaped by a type each
            493 => (form > 0).then(|| self.text(&format!("TYPENAME_{form:03}")).map(str::to_owned)).flatten(),
            _ => {
                let name = self.text(&format!("ZKN_FORM_{species:03}_{form:03}"))?;
                (Some(name) != self.species(species)).then(|| name.to_owned())
            }
        }
    }

    /// "pm0422_12" -> "0422 Schalellos · Östliches Meer"
    pub fn being(&self, model: &str) -> Option<String> {
        let being = self.beings.get(model)?;
        let mut out = format!("{:04} {}", being.species, self.species(being.species)?);
        if let Some(form) = self.form(being.species, being.form) {
            out += &format!(" · {form}");
        }
        // A model of its own for one of the sexes
        if being.female && model.ends_with("_01") {
            out += " · weiblich";
        }
        Some(out)
    }

    /// Name of a character by the number of its model
    pub fn character(&self, model: &str) -> Option<String> {
        if let Some(outfit) = self.outfits.get(model) {
            let hero = if model.contains("0001_") { "Lucius" } else { "Lucia" };
            return Some(format!("{hero} · {outfit}"));
        }
        // Only the first look of some characters is in the table.
        let base = format!("{}_00", model.get(2..6)?);
        let known = model.get(2..).and_then(|m| self.cast.label(m)).or_else(|| self.cast.label(&base));
        known.or_else(|| labels::person(model).map(str::to_owned))
    }

    /// Place of a map by its bundle, or of a zone like "R201a"
    pub fn place(&self, name: &str) -> Option<&str> {
        let name = name.to_lowercase();
        let zone = || self.places.get(name.trim_end_matches(['a', 'b']));
        self.places.get(&name).or_else(zone).map(String::as_str)
    }

    pub fn statue(&self, number: usize) -> Option<String> {
        let species = *self.statues.get(&number)?;
        Some(format!("{species:04} {}", self.species(species)?))
    }

    /// Berries follow each other in the list of items, except for the last ones.
    pub fn berry(&self, number: usize) -> Option<String> {
        self.item(if number > 64 { 621 + number } else { 148 + number })
    }

    /// "0149 Amrenabeere"
    pub fn item(&self, number: usize) -> Option<String> {
        Some(format!("{number:04} {}", self.text(&format!("ITEMNAME_{number:03}"))?))
    }

    /// "pm0025_00_01_00" -> "0025 Pikachu · weiblich". Icons count the forms of
    /// a species from zero and have a number for the sex.
    pub fn icon(&self, name: &str) -> Option<String> {
        let mut parts = name.strip_prefix("pm")?.split('_').map(|p| p.parse::<usize>());
        let mut next = || parts.next()?.ok();
        let (species, form, sex, colors) = (next()?, next()?, next()?, next()?);
        let mut out = format!("{species:04} {}", if species == 0 { "Ei" } else { self.species(species)? });
        if let Some(form) = self.form(species, form) {
            out += &format!(" · {form}");
        }
        if sex == 1 {
            out += " · weiblich";
        }
        if colors == 1 {
            out += " · schillernd";
        }
        Some(out)
    }
}
