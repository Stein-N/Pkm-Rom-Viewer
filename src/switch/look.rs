//! Material tables (TRMMT): the looks a model can have.
//!
//! A table holds named sets, such as the shiny colors of a Pokémon, each with
//! its material file. Switches inside of a set choose colors and hide meshes.

use super::flat::{self, Table};
use super::model::{dir_of, join};
use anyhow::{Context, Result};
use std::collections::{HashMap, HashSet};

/// What differs from the material file a model names itself
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Look {
    /// Another material file
    pub file: Option<String>,
    /// Whole numbers by material and parameter, usually places in a palette
    pub numbers: HashMap<(String, String), i32>,
    pub hidden: HashSet<String>,
}

/// Switch and its position
pub type Choice = (String, usize);

fn set<'a>(table: &Table<'a>, name: &str) -> Option<Table<'a>> {
    table.vec(2).tables().find(|s| s.str(0) == Some(name))
}

/// The material file of the set `name`, relative to the table.
pub fn file_of(data: &[u8], name: &str) -> Option<String> {
    Some(set(&flat::root(data).ok()?, name)?.vec(1).str(0)?.to_owned())
}

/// Reads the set `name` of the table at `path` with some switches turned.
pub fn read(data: &[u8], path: &str, name: &str, choices: &[Choice]) -> Result<Look> {
    let set = set(&flat::root(data)?, name).context("no such look")?;
    let mut look = Look { file: set.vec(1).str(0).map(|f| join(dir_of(path), f)), ..Look::default() };
    for switch in set.vec(3).tables() {
        // Without a choice the first position counts.
        let position = switch.str(0).and_then(|n| choices.iter().find(|c| c.0 == n)).map_or(0, |c| c.1);
        let Some(body) = switch.table(10) else { continue };
        for material in body.vec(1).tables() {
            let Some(owner) = material.str(0) else { continue };
            for parameter in material.vec(4).tables() {
                let values = parameter.vec(1);
                if let Some(n) = parameter.str(0).filter(|_| position < values.len) {
                    look.numbers.insert((owner.to_owned(), n.to_owned()), values.u32(position) as i32);
                }
            }
        }
        for mesh in body.vec(2).tables() {
            let shown = mesh.vec(1);
            if let Some(n) = mesh.str(0).filter(|_| position < shown.len && shown.u8(position) == 0) {
                look.hidden.insert(n.to_owned());
            }
        }
    }
    Ok(look)
}
