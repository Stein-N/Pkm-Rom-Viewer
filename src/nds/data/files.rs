//! Finds the archives with game data by what is in them, so that neither the
//! language nor the edition matters.

use crate::bytes::Bytes;
use crate::nds::rom::{Rom, narc};

/// Games that share their formats and script commands
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pair {
    DiamondPearl,
    Platinum,
    HeartGoldSoulSilver,
    BlackWhite,
    Black2White2,
}
use Pair::*;

impl Pair {
    pub fn of(code: &str) -> Option<Self> {
        Some(match code.get(..3)? {
            "ADA" | "APA" => DiamondPearl,
            "CPU" => Platinum,
            "IPK" | "IPG" => HeartGoldSoulSilver,
            "IRB" | "IRA" => BlackWhite,
            "IRE" | "IRD" => Black2White2,
            _ => return None,
        })
    }

    pub fn fifth(self) -> bool {
        matches!(self, BlackWhite | Black2White2)
    }
}

type Members<'a> = Vec<&'a [u8]>;

/// All archives with game data. One that was not found is empty.
#[derive(Default)]
pub struct Files<'a> {
    pub personal: Members<'a>,
    pub evolutions: Members<'a>,
    pub learned: Members<'a>,
    pub eggs: Members<'a>,
    pub moves: Members<'a>,
    pub items: Members<'a>,
    pub trainers: Members<'a>,
    pub parties: Members<'a>,
    /// Which trainer says a line of the texts of all trainers, and when
    pub trainer_lines: &'a [u8],
    pub wild: Members<'a>,
    /// Texts of menus and lists, then in the fifth generation those of the story
    pub texts: [Members<'a>; 2],
    pub scripts: Members<'a>,
    pub events: Members<'a>,
    pub matrices: Members<'a>,
    pub land: Members<'a>,
    /// Fifth generation: one table for all zones
    pub zones: &'a [u8],
    /// Fourth generation: internal names of the maps
    pub map_names: &'a [u8],
    pub missing: Vec<&'static str>,
}

/// Whether all members but the first have one of these sizes
fn sized(m: &Members, sizes: &[usize]) -> bool {
    m.len() > 1 && m[1..].iter().all(|d| sizes.contains(&d.len()))
}

/// Whether the second member, that of the first Pokémon, move or item, starts like this
fn starts(m: &Members, with: &[u8]) -> bool {
    m.get(1).is_some_and(|d| d.starts_with(with))
}

const BULBASAUR: [u8; 6] = [45, 49, 49, 45, 65, 65];

/// Two counts and the positions of the scripts end with this mark.
pub const SCRIPT_MARK: u16 = 0xFD13;

fn is_script(d: &[u8]) -> bool {
    (0..d.len().min(4096) / 4).any(|i| d.u16_at(4 * i).is_ok_and(|v| v == SCRIPT_MARK))
}

/// Signs, people, warps and triggers with their sizes
pub fn events_fit(d: &[u8], fifth: bool) -> bool {
    if fifth {
        let Some(&[a, b, c, e]) = d.get(4..8).and_then(|c| <&[u8; 4]>::try_from(c).ok()) else { return false };
        let size = 8 + 20 * a as usize + 36 * b as usize + 20 * c as usize + 22 * e as usize;
        return size <= d.len() && d.u32_at(0).is_ok_and(|s| s as usize + 4 == size || s as usize == size);
    }
    let mut at = 0;
    for size in [20, 32, 12, 16] {
        let Ok(n) = d.u32_at(at) else { return false };
        at += 4 + size * (n as usize).min(1000);
    }
    at == d.len()
}

pub fn matrix_fits(d: &[u8]) -> bool {
    let Some(&[w, h, headers, heights, name]) = d.get(..5).and_then(|c| <&[u8; 5]>::try_from(c).ok()) else { return false };
    let cells = w as usize * h as usize;
    cells > 0 && headers < 2 && heights < 2 && d.len() == 5 + name as usize + cells * (2 + 2 * headers as usize + heights as usize)
}

/// Bytes of a team by the kind of entry and the number of Pokémon
fn party_size(pair: Pair, kind: u8, count: u8) -> usize {
    let base = match pair {
        DiamondPearl => 6,
        _ => 8,
    };
    count as usize * (base + if kind & 1 != 0 { 8 } else { 0 } + if kind & 2 != 0 { 2 } else { 0 })
}

impl<'a> Files<'a> {
    pub fn find(rom: &'a Rom, pair: Pair) -> Self {
        let fifth = pair.fifth();
        let list: Vec<(&str, Members)> = rom
            .files
            .iter()
            .enumerate()
            .filter_map(|(i, f)| Some((f.path.as_str(), narc(rom.data(i)).ok()?)))
            .collect();
        let mut out = Self::default();
        // Later games carry the archives of the first one along, which are smaller.
        let best = |fits: &dyn Fn(&Members) -> bool| -> Members<'a> {
            let found = list.iter().filter(|(_, m)| fits(m));
            found.max_by_key(|(p, m)| (m.get(1).map_or(0, |d| d.len()), m.len(), p.contains("/pl_"))).map(|(_, m)| m.clone()).unwrap_or_default()
        };
        out.personal = best(&|m| m.len() > 490 && starts(m, &BULBASAUR) && (sized(m, &[44]) || sized(m, &[60, 76]) || fifth));
        out.evolutions = best(&|m| m.len() > 490 && sized(m, if fifth { &[42] } else { &[44] }) && starts(m, &[4, 0, 16, 0, 2, 0]));
        out.learned = best(&|m| m.len() > 490 && starts(m, if fifth { &[33, 0, 1, 0] } else { &[0x21, 0x02] }));
        out.moves = best(&|m| {
            m.len() > 460 && if fifth { sized(m, &[36]) && m[1].get(3..6) == Some(&[40, 100, 35]) } else { sized(m, &[16]) && m[1].get(2..7) == Some(&[0, 40, 0, 100, 35]) }
        });
        out.items = best(&|m| m.len() > 430 && if fifth { sized(m, &[36]) && !m[1].starts_with(&[0, 0, 40]) && m.len() > 600 } else { sized(m, &[34]) });
        out.eggs = if fifth {
            best(&|m| m.len() > 600 && m.iter().all(|d| d.len() == 2 * d.u16_at(0).map_or(0, |n| n as usize + 1) || d.is_empty()) && m.iter().any(|d| d.len() > 20))
        } else {
            // The older games keep them in the program.
            best(&|m| m.len() == 1 && m[0].starts_with(&[0x21, 0x4E]))
        };
        for (i, (_, m)) in list.iter().enumerate() {
            // Two archives in a row: who it is, and his team
            if m.len() > 600 && sized(m, &[20]) && let Some((_, p)) = list[i + 1..].iter().chain(&list[..i]).find(|(_, p)| {
                let fits = |(t, p): (&&[u8], &&[u8])| p.len() >= party_size(pair, t[0], t[3]) && p.len() < party_size(pair, t[0], t[3]) + 4;
                p.len() == m.len() && m.iter().zip(p).skip(1).filter(|x| fits(*x)).count() * 20 > m.len() * 19
            }) {
                (out.trainers, out.parties) = (m.clone(), p.clone());
            }
        }
        let most = out.trainers.len();
        out.trainer_lines = list.iter().filter(|(_, m)| m.len() == 1 && m[0].len() > 4000 && m[0].len() % 4 == 0).map(|(_, m)| m[0]).find(|d| {
            let who: Vec<usize> = d.chunks_exact(4).map(|e| u16::from_le_bytes([e[0], e[1]]) as usize).collect();
            let kinds = d.chunks_exact(4).all(|e| e[3] == 0 && e[2] < 60);
            // Lines of one trainer follow each other.
            kinds && who.iter().all(|t| *t < most.max(1)) && who.windows(2).filter(|w| w[0] == w[1]).count() * 3 > who.len()
        }).unwrap_or_default();
        out.wild = wild(&list, pair, &rom.code);
        out.scripts = best(&|m| m.len() > 700 && m.iter().filter(|d| is_script(d)).count() * 5 > m.len() * 2 && !m[1].starts_with(b"N"));
        out.events = best(&|m| m.len() > 400 && m.iter().all(|d| d.len() <= 4 || events_fit(d, fifth)));
        if !fifth {
            out.matrices = best(&|m| m.len() > 200 && m.iter().all(|d| matrix_fits(d)));
            out.land = best(&|m| m.len() > 400 && m.iter().all(|d| d.u32_at(0).is_ok_and(|v| v == 0x800)));
            out.map_names = rom.files.iter().position(|f| f.path.ends_with("mapname.bin")).map(|i| rom.data(i)).unwrap_or_default();
        } else {
            out.matrices = best(&|m| {
                let fits = |d: &&[u8]| {
                    let (Ok(zoned), Ok(w), Ok(h)) = (d.u32_at(0), d.u16_at(4), d.u16_at(6)) else { return false };
                    zoned < 2 && d.len() == 8 + 4 * w as usize * h as usize * (1 + zoned as usize)
                };
                m.len() > 200 && m.iter().all(fits)
            });
            out.land = best(&|m| m.len() > 400 && m.iter().all(|d| [&b"WB"[..], b"GC", b"NG", b"RD"].iter().any(|k| d.starts_with(k))));
            let zones = |m: &Members| {
                m.len() == 1 && m[0].len() % 48 == 0 && m[0].len() > 9600 && m[0].chunks_exact(48).take(5).enumerate().all(|(i, z)| z.u16_at(6).ok() == Some(2 * i as u16) && z.u16_at(8).ok() == Some(2 * i as u16 + 1))
            };
            out.zones = list.iter().find(|(_, m)| zones(m)).map(|(_, m)| m[0]).unwrap_or_default();
        }
        out.texts = texts(&list, fifth);
        let checks = [
            ("Pokémon", out.personal.is_empty()), ("Entwicklungen", out.evolutions.is_empty()), ("Attacken nach Level", out.learned.is_empty()),
            ("Attacken", out.moves.is_empty()), ("Items", out.items.is_empty()), ("Trainer", out.trainers.is_empty()), ("wilde Pokémon", out.wild.is_empty()),
            ("Texte", out.texts[0].is_empty()), ("Skripte", out.scripts.is_empty()), ("Personen und Warps", out.events.is_empty()),
        ];
        out.missing = checks.iter().filter(|c| c.1).map(|c| c.0).collect();
        out
    }
}

/// Wild Pokémon. Some games hold those of the other edition as well.
fn wild<'a>(list: &[(&str, Members<'a>)], pair: Pair, code: &str) -> Members<'a> {
    let sizes: &[usize] = match pair {
        DiamondPearl | Platinum => &[424],
        HeartGoldSoulSilver => &[196],
        BlackWhite | Black2White2 => &[232, 928],
    };
    let found: Vec<&(&str, Members)> = list.iter().filter(|(_, m)| m.len() > 80 && sizes.contains(&m[0].len()) && sized(m, sizes)).collect();
    let has = |m: &Members, species: u16| m.iter().filter(|d| d.chunks_exact(2).any(|w| w == species.to_le_bytes())).count();
    let pick = found.iter().max_by_key(|(p, m)| match (pair, code.get(..3)) {
        (Platinum, _) => usize::from(p.contains("pl_")),
        // Seel, Murkrow and Stantler are not in both; Larvitar and Skuntank
        (DiamondPearl, Some("ADA")) => usize::from(p.contains("d_enc")),
        (DiamondPearl, _) => usize::from(p.contains("p_enc")),
        // Spinarak lives in HeartGold, Ledyba in SoulSilver.
        (HeartGoldSoulSilver, Some("IPK")) => has(m, 167),
        (HeartGoldSoulSilver, _) => has(m, 165),
        _ => m.len(),
    });
    pick.map(|(_, m)| m.clone()).unwrap_or_default()
}

fn texts<'a>(list: &[(&str, Members<'a>)], fifth: bool) -> [Members<'a>; 2] {
    if !fifth {
        // The first archive has no name of its own in later games.
        let fits = |m: &Members| {
            m.len() > 500 && m.iter().all(|d| {
                let Ok(n) = d.u16_at(0).map(usize::from) else { return false };
                // The first text follows right behind the table.
                let key = d.u16_at(2).map_or(0, |s| (s as u32).wrapping_mul(0x2FD) & 0xFFFF);
                n > 0 && d.u32_at(4).is_ok_and(|v| (v ^ (key | key << 16)) as usize == 4 + 8 * n)
            })
        };
        let found = list.iter().filter(|(p, m)| fits(m) && !p.starts_with("pbr/")).max_by_key(|(_, m)| m.len());
        return [found.map(|f| f.1.clone()).unwrap_or_default(), Vec::new()];
    }
    let fits = |m: &Members| m.len() > 200 && m.iter().all(|d| d.u16_at(0).is_ok_and(|s| (1..8).contains(&s)) && d.u32_at(8).is_ok_and(|v| v == 0) && d.u32_at(12).is_ok_and(|v| v < 64));
    let mut found = list.iter().filter(|(_, m)| fits(m)).map(|f| f.1.clone());
    [found.next().unwrap_or_default(), found.next().unwrap_or_default()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archives_are_recognized_by_their_layout() {
        // One sign, no people, no warps, no triggers
        let mut d = vec![1, 0, 0, 0];
        d.extend([0; 20 + 12]);
        assert!(events_fit(&d, false) && !events_fit(&d[1..], false));
        let mut d = vec![8 + 20, 0, 0, 0, 1, 0, 0, 0];
        d.extend([0; 20]);
        assert!(events_fit(&d, true) && !events_fit(&d[..20], true));
        // Two cells with the numbers of their maps, named "ab"
        assert!(matrix_fits(&[2, 1, 1, 0, 2, b'a', b'b', 1, 0, 2, 0, 3, 0, 4, 0]) && !matrix_fits(&[2, 1, 1, 0, 0, 1]));
        assert!(is_script(&[2, 0, 0, 0, 0x13, 0xFD, 2, 0]) && !is_script(&[0; 8]));
    }

    #[test]
    fn teams_have_the_size_of_their_kind() {
        assert_eq!([(DiamondPearl, 0), (Platinum, 1), (BlackWhite, 3)].map(|(p, k)| party_size(p, k, 2)), [12, 32, 36]);
    }
}
