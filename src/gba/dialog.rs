//! Texts as people say them, with line breaks and what the game fills in.

use super::rom::Rom;
use super::text::character;

/// Words the game fills in. The six in the middle change with the edition.
fn filled_in(b: u8) -> String {
    match b {
        1 => "{PLAYER}".into(),
        2..=4 => format!("{{STR_VAR_{}}}", b - 1),
        5 => "{KUN}".into(),
        6 => "{RIVAL}".into(),
        7 => "{VERSION}".into(),
        8..=13 => {
            let words = ["EVIL_TEAM", "GOOD_TEAM", "EVIL_LEADER", "GOOD_LEADER", "EVIL_LEGENDARY", "GOOD_LEGENDARY"];
            format!("{{{}}}", words[b as usize - 8])
        }
        _ => format!("{{PLACEHOLDER_{b:02X}}}"),
    }
}

const KEYS: [&str; 13] = [
    "A_BUTTON", "B_BUTTON", "L_BUTTON", "R_BUTTON", "START_BUTTON", "SELECT_BUTTON", "DPAD_UP", "DPAD_DOWN", "DPAD_LEFT", "DPAD_RIGHT",
    "DPAD_UPDOWN", "DPAD_LEFTRIGHT", "DPAD_NONE",
];
const SYMBOLS: [&str; 10] = ["↑", "↓", "←", "→", "+", "Lv", "PP", "ID", "No", "_"];

/// Reads a text up to its end. A page ends with an empty line. `None` for
/// what cannot be one.
pub fn read(rom: &Rom, at: usize) -> Option<String> {
    let d = rom.from(at);
    let mut out = String::new();
    let mut p = 0;
    while p < 2000 {
        let b = *d.get(p)?;
        p += 1;
        match b {
            0xFF => return Some(out),
            0xFE | 0xFA => out.push('\n'),
            0xFB => out.push_str("\n\n"),
            // Colors, pauses and the like, with their arguments
            0xFC => {
                let kind = *d.get(p)?;
                p += match kind {
                    0 | 25.. => return None,
                    7 | 9 | 10 | 15 | 21.. => 1,
                    11 | 16 => 3,
                    4 => 4,
                    _ => 2,
                };
            }
            0xFD => {
                out += &filled_in(*d.get(p)?);
                p += 1;
            }
            // Texts put together by the program
            0xF7 => {
                out += &format!("{{DYNAMIC_{}}}", d.get(p)?);
                p += 1;
            }
            0xF8 => {
                out += &format!("{{{}}}", KEYS.get(*d.get(p)? as usize)?);
                p += 1;
            }
            0xF9 => {
                let k = *d.get(p)?;
                match SYMBOLS.get(k as usize) {
                    Some(s) => out += s,
                    None => out += &format!("{{SYMBOL_{k:02X}}}"),
                }
                p += 1;
            }
            0x34 => out.push_str("Lv"),
            0x35 => out.push('='),
            0x53 => out.push_str("PK"),
            0x54 => out.push_str("MN"),
            0x79..=0x7C => out.push(['↑', '↓', '←', '→'][b as usize - 0x79]),
            0x84 => out.push_str("er"),
            0x85 => out.push('<'),
            0x86 => out.push('>'),
            0xEF => out.push('►'),
            b => out.push(character(b)?),
        }
    }
    None
}

/// Whether data that nothing explains is a text: mostly letters, and in
/// words
pub fn likely(text: &str) -> bool {
    if ["{DYNAMIC", "{PLACEHOLDER", "{SYMBOL"].iter().any(|w| text.contains(w)) {
        return false;
    }
    let mut inside = false;
    let plain: String = text
        .chars()
        .filter(|c| {
            inside = *c == '{' || inside && *c != '}';
            !inside && *c != '}'
        })
        .collect();
    let count = |f: fn(char) -> bool| plain.chars().filter(|c| f(*c)).count();
    let (all, letters) = (plain.chars().count(), count(|c| c.is_ascii_alphabetic()));
    all >= 4 && letters * 10 >= all * 6 && count(|c| "aeiouyAEIOUY".contains(c)) * 7 >= letters
}

#[cfg(test)]
mod tests {
    use super::super::rom::tests::cartridge;
    use super::*;

    #[test]
    fn texts_keep_their_lines() {
        let mut r = cartridge(&[]);
        // "Hi {PLAYER}!", new line, red "A", new page, "B"
        let t = [0xC2, 0xDD, 0, 0xFD, 1, 0xAB, 0xFE, 0xFC, 1, 4, 0xBB, 0xFB, 0xF8, 1, 0xFF];
        r.data[0x100..0x100 + t.len()].copy_from_slice(&t);
        assert_eq!(read(&r, 0x100).as_deref(), Some("Hi {PLAYER}!\nA\n\n{B_BUTTON}"));
        r.data[0x104] = 1;
        r.data[0x105] = 0x70;
        assert_eq!(read(&r, 0x105), None);
        assert!(likely("Hello there") && !likely("Kxrt") && !likely("A1") && !likely("tea{DYNAMIC_28}") && !likely("ÁÎÈÀ"));
    }
}
