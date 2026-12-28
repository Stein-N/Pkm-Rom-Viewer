//! Names from the texts and tables of Pokémon Omega Ruby and Alpha Sapphire.

use super::data::Pair;
use super::rom::{Garc, Rom};
use crate::bytes::Bytes;
use crate::cast::{Cast, readable};
use crate::text;
use std::collections::HashMap;

/// Base values of all Pokémon, and their size; the last member holds them in one piece.
fn personal(pair: Pair) -> (&'static str, usize) {
    match pair {
        Pair::XY => ("a/2/1/8", 64),
        Pair::Oras => ("a/1/9/5", 80),
        _ => ("a/0/1/7", 84),
    }
}

/// Texts in German, or in English if there are none
pub fn text_archives(pair: Pair) -> [&'static str; 2] {
    match pair {
        Pair::XY => ["a/0/7/7", "a/0/7/4"],
        Pair::Oras => ["a/0/7/6", "a/0/7/3"],
        _ => ["a/0/3/5", "a/0/3/2"],
    }
}

/// Not part of the table
const EGG_ICON: usize = 973;
const UNOWN: usize = 201;
const ARCEUS: usize = 493;
/// Types in the order in which Arceus takes them on.
const TYPES: [&str; 18] = [
    "Normal", "Kampf", "Flug", "Gift", "Boden", "Gestein", "Käfer", "Geist", "Stahl", "Feuer", "Wasser", "Pflanze",
    "Elektro", "Psycho", "Eis", "Drache", "Unlicht", "Fee",
];

#[derive(Default)]
pub struct Names {
    pub species: Vec<String>,
    pub moves: Vec<String>,
    pub items: Vec<String>,
    /// Names of all forms by species, starting with the usual one
    pub(super) forms: Vec<Vec<String>>,
    /// Icon -> name
    pub icons: HashMap<usize, String>,
    /// Picture of trainers -> name
    pub trainers: HashMap<usize, String>,
}

impl Names {
    pub fn read(rom: &Rom, pair: Pair) -> Self {
        let mut out = Self::default();
        for l in text_lists(rom, pair) {
            let start = (l.get(1).map(String::as_str), l.get(2).map(String::as_str));
            match start {
                (Some("Bisasam"), Some("Bisaknosp")) | (Some("Bulbasaur"), Some("Ivysaur")) if l.len() > 700 && out.species.is_empty() => {
                    out.species = l;
                }
                (Some("Meisterball" | "Master Ball"), _) if l.len() > 700 && out.items.is_empty() => out.items = l,
                (Some("Pfund"), _) | (Some("Pound"), _) if l.len() > 600 && out.moves.is_empty() => out.moves = l,
                _ => {}
            }
        }
        // The list goes on with unused entries.
        let count = out.species.len().min(pair.last_pokemon() + 1);
        out.forms = form_names(rom, pair, count).unwrap_or_default();
        if let Some(table) = rom.program().ok().and_then(|p| icon_table(&p, count)) {
            out.name_icons(&table);
        }
        out
    }

    fn species(&self, id: usize) -> Option<&String> {
        self.species.get(id).filter(|n| readable(n))
    }

    /// What sets a form apart, counted from 0 for the usual one.
    pub fn form(&self, id: usize, form: usize) -> Option<String> {
        match id {
            UNOWN => return Some(char::from(*b"ABCDEFGHIJKLMNOPQRSTUVWXYZ!?".get(form)?).to_string()),
            ARCEUS => return TYPES.get(form).map(|t| (*t).to_owned()),
            _ => {}
        }
        let name = self.forms.get(id)?.get(form).filter(|n| readable(n))?;
        (Some(name) != self.species(id)).then(|| name.clone())
    }

    /// "0006 Glurak · Mega-Glurak X"
    fn label(&self, id: usize, form: usize) -> Option<String> {
        let name = format!("{id:04} {}", self.species(id)?);
        Some(match self.form(id, form) {
            Some(f) => format!("{name} · {f}"),
            None if form > 0 => format!("{name} · Form {}", form + 1),
            None => name,
        })
    }

    fn name_icons(&mut self, table: &[Icons]) {
        for (id, row) in table.iter().enumerate() {
            let forms: Vec<(usize, String)> =
                row.forms.iter().enumerate().filter_map(|(f, icon)| Some((*icon, self.label(id, f)?))).collect();
            let mirrored: Vec<(usize, String)> = row
                .mirrored
                .iter()
                .enumerate()
                .filter_map(|(f, icon)| Some((*icon, self.label(id, if row.forms.is_empty() { 0 } else { f })? + " · Gespiegelt")))
                .collect();
            // The usual form comes first and wins if several share an icon.
            for (icon, name) in forms.into_iter().chain(mirrored) {
                self.icons.entry(icon).or_insert(name);
            }
            if let Some(name) = self.species(id).map(|n| format!("{id:04} {n}")) {
                self.icons.entry(row.male).or_insert(name.clone());
                self.icons.entry(row.female).or_insert(name + " · Weiblich");
            }
        }
        self.icons.insert(0, "0000 Unbekannt".into());
        self.icons.insert(EGG_ICON, "0000 Ei".into());
    }

    /// Says who the pictures of trainers show. `classes` has the picture of
    /// each class, for those no trainer belongs to.
    pub fn name_trainers(&mut self, cast: &Cast, classes: &[(usize, String)]) {
        for (picture, class) in classes {
            let name = cast.label(&picture.to_string()).or_else(|| readable(class).then(|| class.clone()));
            if let Some(n) = name {
                self.trainers.entry(*picture).or_insert(n);
            }
        }
    }
}

/// All texts. There is one archive per language; German comes first if it is
/// present.
pub fn text_lists(rom: &Rom, pair: Pair) -> impl Iterator<Item = Vec<String>> {
    text_archives(pair).into_iter().filter_map(|p| rom.find(p)).flat_map(|f| {
        let g = Garc::parse(rom.data(f)).ok();
        (0..g.as_ref().map_or(0, |g| g.members.len())).filter_map(move |i| text::lines(&g.as_ref()?.get(i)).ok())
    })
}

/// The list starts with the usual form of every species. All others follow,
/// as many as the base values say.
fn form_names(rom: &Rom, pair: Pair, species: usize) -> Option<Vec<Vec<String>>> {
    let (path, size) = personal(pair);
    let g = Garc::parse(rom.data(rom.find(path)?)).ok()?;
    let personal = g.get(g.members.len().checked_sub(1)?);
    let counts: Vec<usize> =
        (0..species).map(|i| personal.u8_at(i * size + 0x20).map_or(1, |n| n.max(1) as usize)).collect();
    let extra: usize = counts.iter().sum::<usize>() - species;
    // Weights and heights have as many entries, but no gaps.
    let list = text_lists(rom, pair).find(|l| {
        l.len() == species + 1 + extra && l[1].is_empty() && l[species].is_empty() && !l[species + 1].is_empty()
    })?;
    Some(split_forms(&list, &counts))
}

fn split_forms(list: &[String], counts: &[usize]) -> Vec<Vec<String>> {
    let mut more = list[counts.len() + 1..].iter().cloned();
    counts.iter().zip(list).map(|(n, usual)| std::iter::once(usual.clone()).chain(more.by_ref().take(n - 1)).collect()).collect()
}

/// Icons of a species.
#[derive(Debug, PartialEq)]
struct Icons {
    male: usize,
    female: usize,
    forms: Vec<usize>,
    /// The same looking the other way, for Pokémon with different sides
    mirrored: Vec<usize>,
}

/// The program lists the icons of all species: male, female, addresses of the
/// lists for forms and mirrored forms, and how long these are. The table is found
/// by its start, where only Venusaur, Charizard and Blastoise have forms.
fn icon_table(program: &[u8], species: usize) -> Option<Vec<Icons>> {
    const ROW: usize = 16;
    const LOADED_AT: usize = 0x10_0000;
    const START: [u16; 10] = [0, 1, 2, 4, 5, 6, 9, 10, 11, 13];
    let word = |at: usize| program.u16_at(at).unwrap_or(u16::MAX);
    let matches = |at: &usize| START.iter().enumerate().all(|(i, v)| word(at + ROW * i) == *v && word(at + ROW * i + 2) == *v);
    let at = (0..program.len().saturating_sub(ROW * species)).step_by(4).find(matches)?;
    let list = |address: usize, count: usize| -> Vec<usize> {
        let Some(at) = address.checked_sub(LOADED_AT) else { return Vec::new() };
        (0..count).map_while(|i| program.u16_at(at + 2 * i).ok().map(usize::from)).collect()
    };
    (0..species)
        .map(|i| {
            let row = program.sub(at + ROW * i, ROW).ok()?;
            let part = |p: usize| Some((row.u32_at(4 + 4 * p).ok()? as usize, row.u16_at(12 + 2 * p).ok()? as usize));
            let (first, second) = (part(0)?, part(1)?);
            Some(Icons {
                male: row.u16_at(0).ok()? as usize,
                female: row.u16_at(2).ok()? as usize,
                forms: list(first.0, first.1),
                mirrored: list(second.0, second.1),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forms_follow_the_usual_ones() {
        let list: Vec<String> = ["", "", "Normalform", "", "Mega-A", "Angriffsform", "Initiativeform"].map(str::to_owned).into();
        let forms = split_forms(&list, &[1, 2, 3]);
        assert_eq!(forms[0], [""]);
        assert_eq!(forms[1], ["", "Mega-A"]);
        assert_eq!(forms[2], ["Normalform", "Angriffsform", "Initiativeform"]);
    }

    #[test]
    fn icons_are_read_from_the_program() {
        let mut d = vec![0xFFu8; 8];
        for (i, v) in [0u16, 1, 2, 4, 5, 6, 9, 10, 11, 13].into_iter().enumerate() {
            let list: u32 = if i == 3 { 0x10_0000 + 8 + 160 } else { 0 };
            d.extend(v.to_le_bytes().repeat(2));
            d.extend(list.to_le_bytes());
            d.extend([0; 4]);
            d.extend(if i == 3 { [2, 0, 0, 0] } else { [0; 4] });
        }
        d.extend([4, 0, 3, 0, 0, 0, 0, 0]);
        let table = icon_table(&d, 10).unwrap();
        assert_eq!(table[3], Icons { male: 4, female: 4, forms: vec![4, 3], mirrored: vec![] });
        assert_eq!(table[9], Icons { male: 13, female: 13, forms: vec![], mirrored: vec![] });
        let mut names = Names {
            species: (0..10).map(|i| format!("P{i}")).collect(),
            forms: (0..10).map(|i| if i == 3 { vec![String::new(), "Mega-P3".into()] } else { vec![String::new()] }).collect(),
            ..Names::default()
        };
        names.name_icons(&table);
        assert_eq!(names.icons[&4], "0003 P3");
        assert_eq!(names.icons[&3], "0003 P3 · Mega-P3");
        assert_eq!(names.icons[&13], "0009 P9");
    }
}
