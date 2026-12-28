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
    pub tint: Tint,
    /// Start of the texture names of another print, "p1_tps0004_03_upperbody"
    pub print: Option<String>,
}

impl Look {
    /// Name of a texture with the print of this look. Prints differ in the
    /// number after the name of the garment.
    pub fn printed(&self, texture: &str) -> Option<String> {
        const GARMENT: usize = "p1_tps0004_".len();
        let print = self.print.as_ref()?;
        let fits = texture.get(..GARMENT) == print.get(..GARMENT) && texture.get(GARMENT + 2..)?.starts_with(print.get(GARMENT + 2..)?);
        fits.then(|| format!("{print}{}", &texture[print.len()..]))
    }
}

/// Colors that tables give to a person instead of the material file
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Tint {
    /// Color of the first layer, which is always the skin
    pub skin: Option<[f32; 3]>,
    /// Colors of the other layers
    pub layers: [Option<[f32; 3]>; 3],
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prints_replace_the_number_of_a_garment() {
        let look = Look { print: Some("p1_tps0004_03_upperbody".into()), ..Look::default() };
        assert_eq!(look.printed("p1_tps0004_00_upperbody_alb.bntx").as_deref(), Some("p1_tps0004_03_upperbody_alb.bntx"));
        assert_eq!(look.printed("p1_tps0004_00_belt_alb.bntx"), None);
        assert_eq!(look.printed("x.bntx"), None);
        assert_eq!(Look::default().printed("p1_tps0004_00_upperbody_alb.bntx"), None);
    }
}
