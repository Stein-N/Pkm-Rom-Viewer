//! Texts of the cartridge: own character set, ended by 0xFF.

use super::rom::Rom;

/// Accents and signs from 0 on; `_` marks unused ones.
const LOW: &str = " ÀÁÂÇÈÉÊËÌ_ÎÏÒÓÔŒÙÚÛÑßàá_çèéêëì_îïòóôœùúûñºª_&+";
/// Signs from 0xAB on
const SIGNS: &str = "!?.-·…“”‘’♂♀$,×/";

pub fn character(b: u8) -> Option<char> {
    let from = |start: u8, i: u8| Some((start + i) as char);
    match b {
        0x00..=0x2E => LOW.chars().nth(b as usize).filter(|c| *c != '_'),
        0x51 => Some('¿'),
        0x52 => Some('¡'),
        0x5A => Some('Í'),
        0x5B => Some('%'),
        0x5C => Some('('),
        0x5D => Some(')'),
        0x68 => Some('â'),
        0x6F => Some('í'),
        0xA1..=0xAA => from(b'0', b - 0xA1),
        0xAB..=0xBA => SIGNS.chars().nth((b - 0xAB) as usize),
        0xBB..=0xD4 => from(b'A', b - 0xBB),
        0xD5..=0xEE => from(b'a', b - 0xD5),
        0xF0 => Some(':'),
        0xF1..=0xF6 => "ÄÖÜäöü".chars().nth((b - 0xF1) as usize),
        _ => None,
    }
}

/// Decodes a text of at most `longest` bytes. `None` for anything that is
/// not a plain text.
pub fn decode(d: &[u8], longest: usize) -> Option<String> {
    let mut out = String::new();
    let mut p = 0;
    while p < longest {
        let b = *d.get(p)?;
        p += 1;
        match b {
            0xFF => return Some(out.split_whitespace().collect::<Vec<_>>().join(" ")),
            // Formatting with its arguments
            0xFC => {
                out.push(' ');
                p += match d.get(p)? {
                    7 | 9 | 10 | 15 | 21.. => 1,
                    11 | 16 => 3,
                    4 => 4,
                    _ => 2,
                };
            }
            // Words that the program fills in
            0xFD => {
                out.push_str(match d.get(p)? {
                    8 => "AQUA",
                    9 => "MAGMA",
                    _ => "…",
                });
                p += 1;
            }
            // Line breaks
            0xFA | 0xFB | 0xFE => out.push(' '),
            // Signs for "Pokémon"
            0x53 => out.push_str("PK"),
            0x54 => out.push_str("MN"),
            b => out.push(character(b)?),
        }
    }
    None
}

/// Text with a fixed amount of space, which zeros fill behind its end
fn padded(d: &[u8]) -> bool {
    match d.iter().position(|b| *b == 0xFF) {
        None | Some(0) => false,
        Some(end) => d[end + 1..].iter().all(|b| *b == 0) && decode(d, d.len()).is_some(),
    }
}

/// Tables of texts with `size` bytes each, at least `least` in a row
pub fn lists(rom: &Rom, size: usize, least: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut ends = vec![0; size];
    let at = |o: usize| rom.data.get(o..o + size);
    for o in 0x100..rom.data.len() {
        // A table does not start with a space, which looks like padding.
        if o < ends[o % size] || rom.data[o] == 0 || !at(o).is_some_and(padded) {
            continue;
        }
        let count = (0..).take_while(|k| at(o + k * size).is_some_and(padded)).count();
        ends[o % size] = o + count * size;
        if count >= least {
            out.push((o, count));
        }
    }
    out
}

/// "AQUA LEADER" -> "Aqua Leader". Abbreviations and words with digits stay.
pub fn capitalized(text: &str) -> String {
    let word = |w: &str| {
        let letters = || w.chars().filter(|c| c.is_alphabetic());
        let vowels = letters().any(|c| "AEIOUYÄÖÜÉ".contains(c.to_ascii_uppercase()) || c == 'é');
        let title = w.ends_with('.') && letters().count() == 2;
        if w.chars().any(|c| c.is_ascii_digit()) || letters().any(|c| c.is_lowercase() && c != 'é') || !(vowels || title) {
            return w.to_owned();
        }
        let mut start = true;
        w.chars()
            .flat_map(|c| {
                let list: Vec<char> = if start { vec![c] } else { c.to_lowercase().collect() };
                start = !c.is_alphabetic() && c != '’' && c != '\'';
                list
            })
            .collect()
    };
    text.split(' ').map(word).collect::<Vec<String>>().join(" ")
}

#[cfg(test)]
pub mod tests {
    use super::super::rom::tests::cartridge;
    use super::*;

    /// Capital letters and spaces in the character set of the game
    pub fn encode(text: &str) -> Vec<u8> {
        text.bytes().map(|b| if b == b' ' { 0 } else { b - b'A' + 0xBB }).chain([0xFF]).collect()
    }

    #[test]
    fn texts_are_decoded() {
        assert_eq!(decode(&encode("ROUTE A"), 20).as_deref(), Some("ROUTE A"));
        assert_eq!(decode(&[0xCA, 0x1B, 0xFC, 0x13, 9, 0xA2, 0xFF], 20).as_deref(), Some("Pé 1"));
        assert_eq!(decode(&[0x53, 0x54, 0xFE, 0xB6, 0xFF], 20).as_deref(), Some("PKMN ♀"));
        assert_eq!((decode(&[0xBB; 4], 4), decode(&[0xBB], 9), decode(&[0xF8, 0xFF], 4)), (None, None, None));
    }

    #[test]
    fn capitals_become_normal() {
        let list = ["AQUA LEADER", "TM01", "HP UP", "MT. PYRE", "PKMN TRAINER", "S.S. TICKET", "POKé BALL", "FARFETCH’D", "Youngster", "X ATTACK"];
        let good = ["Aqua Leader", "TM01", "HP Up", "Mt. Pyre", "PKMN Trainer", "S.S. Ticket", "Poké Ball", "Farfetch’d", "Youngster", "X Attack"];
        assert_eq!(list.map(capitalized), good);
    }

    #[test]
    fn lists_of_texts_are_found() {
        let mut r = cartridge(&[]);
        for (i, t) in ["ONE", "TWO", "THREE"].iter().enumerate() {
            let t = encode(t);
            r.data[0x202 + 8 * i..][..t.len()].copy_from_slice(&t);
        }
        assert_eq!(lists(&r, 8, 3), [(0x202, 3)]);
        assert!(lists(&r, 8, 4).is_empty());
    }
}
