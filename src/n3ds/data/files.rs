//! Archives with the data of the games. They only have numbers, which differ
//! from game to game, so each one is told by what is in it. The usual place
//! is looked at first.

use crate::bytes::Bytes;
use crate::n3ds::rom::{Garc, Rom, package};
use rayon::prelude::*;

/// Games that share their formats
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pair {
    XY,
    Oras,
    SunMoon,
    Ultra,
}

impl Pair {
    pub fn of(code: &str) -> Option<Self> {
        // "CTR-P-ECLA"; the last letter is the region.
        Some(match code.rsplit('-').next()?.get(..3)? {
            "EKJ" | "EK2" => Self::XY,
            "ECR" | "ECL" => Self::Oras,
            "BND" | "BNE" => Self::SunMoon,
            "A2A" | "A2B" => Self::Ultra,
            _ => return None,
        })
    }

    pub fn seventh(self) -> bool {
        matches!(self, Self::SunMoon | Self::Ultra)
    }

    /// The highest number in the Pokédex
    pub fn last_pokemon(self) -> usize {
        match self {
            Self::XY | Self::Oras => 721,
            Self::SunMoon => 802,
            Self::Ultra => 807,
        }
    }
}

/// Which of the two editions, 0 or 1
pub fn edition(code: &str) -> usize {
    usize::from(["EK2", "ECL", "BNE", "A2B"].iter().any(|c| code.contains(c)))
}

pub type Members = Vec<Vec<u8>>;

/// All members of an archive, unpacked
pub fn members(rom: &Rom, file: usize) -> Members {
    let Ok(g) = Garc::parse(rom.data(file)) else { return Members::new() };
    (0..g.members.len()).into_par_iter().map(|i| g.get(i).into_owned()).collect()
}

/// Archives by what they hold
pub struct Files {
    /// Product code
    pub game: String,
    pub pair: Pair,
    pub personal: Members,
    pub learned: Members,
    pub evolutions: Members,
    pub megas: Members,
    pub eggs: Members,
    pub moves: Members,
    pub items: Members,
    pub trainers: Members,
    pub classes: Members,
    pub parties: Members,
    /// The program and its parts by name
    pub code: Vec<(String, Vec<u8>)>,
    /// Which file a script with a number is in, for the seventh generation
    pub ranges: Vec<super::scripts::Range>,
    pub missing: Vec<&'static str>,
}

/// Usual places: values of Pokémon, attacks by level, evolutions, megas, egg
/// moves, moves, items, trainers, classes, teams
fn usual(pair: Pair) -> [&'static str; 10] {
    match pair {
        Pair::XY => ["a/2/1/8", "a/2/1/4", "a/2/1/5", "a/2/1/6", "a/2/1/3", "a/2/1/2", "a/2/2/0", "a/0/3/8", "a/0/3/9", "a/0/4/0"],
        Pair::Oras => ["a/1/9/5", "a/1/9/1", "a/1/9/2", "a/1/9/3", "a/1/9/0", "a/1/8/9", "a/1/9/7", "a/0/3/6", "a/0/3/7", "a/0/3/8"],
        Pair::SunMoon | Pair::Ultra => ["a/0/1/7", "a/0/1/3", "a/0/1/4", "a/0/1/5", "a/0/1/2", "a/0/1/1", "a/0/1/9", "a/1/0/5", "a/1/0/4", "a/1/0/6"],
    }
}

/// Whether nearly all members of an archive have one of these sizes
fn sized(g: &Garc, least: usize, sizes: &[usize]) -> bool {
    let n = g.members.len();
    // Packed members are larger than they look, but these files never are.
    n >= least && g.members.iter().filter(|m| sizes.contains(&m.1)).count() + 2 >= n
}

impl Files {
    pub fn find(rom: &Rom, pair: Pair) -> Self {
        let mut missing = Vec::new();
        let [personal, learned, evolutions, megas, eggs, moves, items, trainers, classes, parties] = usual(pair);
        let archives: Vec<(usize, Garc)> = (0..rom.files.len()).filter_map(|i| Some((i, Garc::parse(rom.data(i)).ok()?))).collect();
        let mut find = |what: &'static str, path: &str, fits: &dyn Fn(&Garc) -> bool| -> (usize, Members) {
            let at = |g: &(usize, Garc)| fits(&g.1).then_some(g.0);
            let found = archives.iter().filter(|g| rom.files[g.0].path == path).find_map(at).or_else(|| archives.iter().find_map(at));
            match found {
                Some(i) => (i, members(rom, i)),
                None => {
                    missing.push(what);
                    (usize::MAX, Members::new())
                }
            }
        };
        let (values, evolves, changes) = match pair {
            Pair::XY => (0x40, 48, 24),
            Pair::Oras => (0x50, 48, 24),
            _ => (0x54, 64, 16),
        };
        // Bulbasaur comes first; the last member repeats all others.
        let first = |g: &Garc, i: usize, start: &[u8]| g.members.len() > i && g.get(i).starts_with(start);
        let (_, personal) = find("Werte der Pokémon", personal, &|g| sized(g, 700, &[values]) && first(g, 1, &[45, 49, 49, 45, 65, 65]));
        let count = personal.len().saturating_sub(1);
        let (_, learned) = find("Attacken nach Level", learned, &|g| g.members.len() == count && first(g, 1, &[33, 0, 1, 0]));
        let (_, evolutions) = find("Entwicklungen", evolutions, &|g| g.members.len() == count && sized(g, 700, &[evolves]) && first(g, 1, &[4, 0]));
        let (_, megas) = find("Mega-Entwicklungen", megas, &|g| g.members.len() == count && sized(g, 700, &[changes]) && first(g, 3, &[1, 0, 1, 0]));
        // Count, then the attacks. Bulbasaur has seven or more.
        let egg = |g: &Garc| {
            let d = g.get(1);
            let at = if pair.seventh() { 2 } else { 0 };
            g.members.len() > 700 && g.members.iter().all(|m| m.1 < 120) && d.u16_at(at).is_ok_and(|n| n > 4 && (n as usize) < 30 && d.len() >= at + 2 + 2 * n as usize && d.len() < at + 6 + 2 * n as usize)
        };
        let (_, eggs) = find("Ei-Attacken", eggs, &egg);
        let moves = find("Attacken", moves, &|g| if g.members.len() == 1 { package(&g.get(0)).is_some_and(|(n, p)| n == "WD" && p.len() > 600) } else { sized(g, 600, &[36]) && first(g, 1, &[0, 0, 1, 40, 100, 35]) }).1;
        let moves = match moves.as_slice() {
            [one] => package(one).map(|p| p.1.into_iter().map(<[u8]>::to_vec).collect()).unwrap_or_default(),
            _ => moves,
        };
        // Number 4 is a ball for 200, stored as a tenth.
        let (_, items) = find("Items", items, &|g| sized(g, 700, &[36]) && first(g, 4, &[20, 0]));
        let row = if pair == Pair::Oras { 24 } else { 20 };
        let is_class = |g: &Garc| sized(g, 100, &[if pair.seventh() { 20 } else { 16 }]);
        let (at, trainers) = find("Trainer", trainers, &|g| sized(g, 400, &[row]) && g.members.len() < 1200 && (pair != Pair::XY || g.members.len() != 999));
        // The classes and teams lie next to them.
        let near = |step: isize| at.checked_add_signed(step).map(|i| archives.iter().find(|a| a.0 == i));
        let (_, classes) = find("Trainerklassen", classes, &|g| is_class(g) && [near(1), near(-1)].into_iter().flatten().flatten().any(|a| std::ptr::eq(&a.1, g)));
        let (_, parties) = find("Teams der Trainer", parties, &|g| g.members.len() == trainers.len() && [near(2), near(1)].into_iter().flatten().flatten().any(|a| std::ptr::eq(&a.1, g)));
        // Numbers from 1000 on, in the first of two such files
        let is_ranges = |g: &Garc| g.members.len() == 1 && g.members[0].1.is_multiple_of(10) && g.get(0).starts_with(&[0xE8, 0x03, 0xB7, 0x0B, 1, 0]);
        let ranges = if pair.seventh() { find("Nummern der gemeinsamen Skripte", "a/1/3/9", &is_ranges).1 } else { Members::new() };
        let ranges = ranges.first().map(|d| super::scripts::listed(d)).unwrap_or_default();
        let mut code = vec![("code".to_owned(), rom.program().unwrap_or_default())];
        code.extend(rom.files.iter().enumerate().filter_map(|(i, f)| Some((f.path.strip_suffix(".cro")?.to_owned(), rom.data(i).to_vec()))));
        Self { game: rom.code.clone(), pair, personal, learned, evolutions, megas, eggs, moves, items, trainers, classes, parties, code, ranges, missing }
    }

    /// What follows a sequence of bytes in the program, starting with it
    pub fn find_bytes(&self, start: &[u8]) -> Option<&[u8]> {
        self.code.iter().find_map(|(_, d)| Some(&d[find_in(d, start)?..]))
    }

    pub fn find_words(&self, start: &[u16]) -> Option<&[u8]> {
        self.find_bytes(&start.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>())
    }

    /// Part of the program by its name
    pub fn part(&self, name: &str) -> &[u8] {
        self.code.iter().find(|c| c.0 == name).map_or(&[], |c| &c.1)
    }
}

pub fn find_in(d: &[u8], start: &[u8]) -> Option<usize> {
    let first = *start.first()?;
    let mut at = 0;
    while let Some(i) = d.get(at..)?.iter().position(|b| *b == first) {
        if d[at + i..].starts_with(start) {
            return Some(at + i);
        }
        at += i + 1;
    }
    None
}

/// The first `count` words
pub fn words(d: &[u8], count: usize) -> Vec<u16> {
    d.as_chunks::<2>().0.iter().take(count).map(|b| u16::from_le_bytes(*b)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_come_in_pairs() {
        assert_eq!(["CTR-P-ECRA", "CTR-P-EK2A", "CTR-P-A2BA", "CTR-P-XXXX"].map(Pair::of), [Some(Pair::Oras), Some(Pair::XY), Some(Pair::Ultra), None]);
        assert_eq!(["CTR-P-ECRA", "CTR-P-ECLA", "CTR-P-BNEA"].map(edition), [0, 1, 1]);
    }

    #[test]
    fn tables_are_found_by_their_start() {
        assert_eq!((find_in(&[1, 1, 2, 3], &[1, 2]), find_in(&[1, 1], &[1, 2])), (Some(1), None));
        assert_eq!(words(&[1, 0, 2, 1, 9], 5), [1, 258]);
    }
}
