//! Values, maps, texts and scripts of the games for the Nintendo 3DS.

mod files;
mod tables;
mod texts;
mod trainers;

use super::rom::{Garc, Rom};
use crate::gamedata::Dataset;
use files::{Files, Members, members};
pub use files::Pair;
use rayon::prelude::*;
use std::sync::Arc;
use texts::Texts;

/// Whether `read` knows the game
pub fn known(rom: &Rom) -> bool {
    Pair::of(&rom.code).is_some()
}

/// Archives with only a few hundred small members, in which tables are looked for
fn small(rom: &Rom, least: usize, most: usize) -> Vec<Members> {
    let fits = |i: &usize| {
        let d = rom.data(*i);
        Garc::parse(d).is_ok_and(|g| (least..=most).contains(&g.members.len()) && g.members.iter().all(|m| m.1 < 0x4000))
    };
    (0..rom.files.len()).into_par_iter().filter(fits).map(|i| members(rom, i)).collect()
}

pub fn read(rom: &Arc<Rom>) -> Dataset {
    let mut out = Dataset::default();
    let Some(pair) = Pair::of(&rom.code) else { return out };
    let files = Files::find(rom, pair);
    if !files.missing.is_empty() {
        out.notes.push(format!("Nicht gefunden: {}", files.missing.join(", ")));
    }
    let mut texts = Texts::read(rom.clone());
    let index = tables::read(&files, &texts, &mut out);
    let _ids = trainers::read(&files, &small(rom, 2, 2), &mut texts, &index, &mut out);
    trainers::guests(&files, &small(rom, 40, 400), &small(rom, 999, 999), &texts, 0, &mut out);
    texts.finish(&mut out);
    out
}
