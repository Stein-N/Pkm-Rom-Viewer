//! What the tables and message files of the game say about its files.

use super::files::{Files, Library};
use super::value::Value;
use crate::cast::{Cast, readable};
use anyhow::{Context, Result};
use std::collections::{BTreeMap, HashMap};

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
    /// Places by the bundle of their map
    places: BTreeMap<String, String>,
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
        out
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
        self.cast.label(model.get(2..6)?)
    }

    pub fn place(&self, bundle: &str) -> Option<&str> {
        self.places.get(bundle).map(String::as_str)
    }
}
