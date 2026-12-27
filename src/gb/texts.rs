//! Texts with their line breaks and readable placeholders.

use super::rom::{BANK, Rom, character};
use crate::bytes::Bytes;

/// Longest text that is believed to be one
const LIMIT: usize = 4000;

/// How a text ended
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum End {
    /// As intended
    Done,
    /// Goes on in the program of the game
    Program,
    /// Makes no sense
    Broken,
}

/// Letters from `at` on up to their end mark. Returns the position behind it
/// and whether the whole text ends here.
fn letters(rom: &Rom, mut at: usize, out: &mut String) -> Option<(usize, bool)> {
    for _ in 0..LIMIT {
        let b = rom.byte(at)?;
        at += 1;
        match b {
            0x50 => return Some((at, false)),
            0x57 | 0x58 | 0x5F => return Some((at, true)),
            // Next line, scrolling to the next line, and lines of lists
            0x4F | 0x55 | 0x4E | 0x4C => out.push('\n'),
            0x51 | 0x49 if b == 0x51 || !rom.second => out.push_str("\n\n"),
            0x49 => out.push_str("{MOM}"),
            0x4B => out.push('\n'),
            0x52 => out.push_str("{PLAYER}"),
            0x53 => out.push_str("{RIVAL}"),
            0x59 => out.push_str("{TARGET}"),
            0x5A => out.push_str("{USER}"),
            0x14 if rom.second => out.push_str("{PLAYER_CALLED}"),
            0x3F if rom.second => out.push_str("{ENEMY}"),
            0x38 if rom.second => out.push_str("{RED}"),
            0x39 if rom.second => out.push_str("{GREEN}"),
            0x35 if rom.second => out.push_str("{DAY}"),
            b => match character(b, rom.second) {
                Some(c) => out.push_str(c),
                None => out.push_str(&format!("{{{b:02X}}}")),
            },
        }
    }
    None
}

/// A text with its commands from `at` on
pub fn dialog(rom: &Rom, at: usize) -> (String, End) {
    let (text, end, _) = read(rom, at);
    (text, end)
}

/// The same with the position at which it ended
pub fn read(rom: &Rom, mut at: usize) -> (String, End, usize) {
    let mut out = String::new();
    for _ in 0..200 {
        let Some(command) = rom.byte(at) else { return (out, End::Broken, at) };
        let word = |k: usize| rom.data.u16_at(at + k).unwrap_or(0);
        match command {
            0x00 => match letters(rom, at + 1, &mut out) {
                Some((_, true)) => return (out, End::Done, at),
                Some((next, false)) => {
                    at = next;
                    continue;
                }
                None => return (out, End::Broken, at),
            },
            // Text and number out of the memory
            0x01 => {
                out.push_str(&format!("{{TEXT:{:04X}}}", word(1)));
                at += 3;
            }
            0x02 => {
                out.push_str(&format!("{{NUMBER:{:04X}}}", word(1)));
                at += 4;
            }
            0x03 => at += 3,
            0x04 => at += 5,
            0x05 => {
                out.push('\n');
                at += 1;
            }
            0x06 => at += 1,
            0x07 => {
                out.push('\n');
                at += 1;
            }
            0x08 => return (out, End::Program, at + 1),
            0x09 => {
                out.push_str(&format!("{{NUMBER:{:04X}}}", word(1)));
                at += 4;
            }
            // Pause, sounds and waiting for a button
            0x0A | 0x0B | 0x0D | 0x0E..=0x13 => at += 1,
            0x0C => {
                out.push_str("……");
                at += 2;
            }
            0x14 if rom.second => {
                out.push_str(&format!("{{BUFFER:{}}}", rom.byte(at + 1).unwrap_or(0)));
                at += 2;
            }
            0x14 | 0x15 if !rom.second => at += 1,
            0x15 => {
                out.push_str("{WEEKDAY}");
                at += 1;
            }
            // Goes on in another bank
            0x16 | 0x17 => {
                if (command == 0x16) != rom.second {
                    return (out, End::Broken, at);
                }
                let (Some(p), Some(bank)) = (rom.pointer(at + 1), rom.byte(at + 3)) else { return (out, End::Broken, at) };
                if bank as usize >= rom.data.len() / BANK {
                    return (out, End::Broken, at);
                }
                let far = rom.at(bank as usize, p);
                let (more, end) = if rom.byte(far) == Some(0x17) { (String::new(), End::Broken) } else { dialog(rom, far) };
                out += &more;
                if end == End::Broken {
                    return (out, end, at);
                }
                at += 4;
                // Behind it are at most a pause or the end.
                if rom.byte(at) == Some(0x50) || end == End::Done && !matches!(rom.byte(at), Some(0x01..=0x15)) {
                    return (out, End::Done, at);
                }
            }
            0x50 => return (out, End::Done, at),
            _ => return (out, End::Broken, at),
        }
    }
    (out, End::Broken, at)
}

/// A text without commands, or one that starts with a command for another bank
pub fn lines(rom: &Rom, at: usize) -> String {
    if matches!(rom.byte(at), Some(0x00..=0x17)) {
        return dialog(rom, at).0;
    }
    pages(rom, at, 1)
}

/// Several texts that end one after the other
pub fn pages(rom: &Rom, mut at: usize, count: usize) -> String {
    let mut out = String::new();
    for i in 0..count {
        if i > 0 {
            out.push_str("\n\n");
        }
        match letters(rom, at, &mut out) {
            Some((next, _)) => at = next,
            None => break,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rom(code: &[u8], second: bool) -> Rom {
        let mut d = vec![0; 3 * BANK];
        d[0x4000..0x4000 + code.len()].copy_from_slice(code);
        // "AB" in the third bank
        d[0x8000..0x8005].copy_from_slice(&[0, 0x80, 0x81, 0x57, 0]);
        let mut r = Rom::new(d).unwrap();
        r.second = second;
        r
    }

    #[test]
    fn lines_and_placeholders() {
        let r = rom(&[0, 0x52, 0x7F, 0x80, 0x4F, 0x81, 0x51, 0x82, 0x57], false);
        assert_eq!(dialog(&r, 0x4000), ("{PLAYER} A\nB\n\nC".into(), End::Done));
        assert_eq!(dialog(&rom(&[0, 0x80, 0x50, 1, 0x34, 0xD1, 0x50], false), 0x4000), ("A{TEXT:D134}".into(), End::Done));
        assert_eq!(dialog(&rom(&[0, 0x80, 0x50, 8, 0xCD], false), 0x4000), ("A".into(), End::Program));
    }

    #[test]
    fn texts_go_on_in_other_banks() {
        assert_eq!(dialog(&rom(&[0x17, 0, 0x40, 2, 0x50], false), 0x4000), ("AB".into(), End::Done));
        assert_eq!(dialog(&rom(&[0x16, 0, 0x40, 2], true), 0x4000), ("AB".into(), End::Done));
        assert_eq!(dialog(&rom(&[0x17, 0, 0x40, 9], false), 0x4000).1, End::Broken);
        assert_eq!(dialog(&rom(&[0xAA], false), 0x4000).1, End::Broken);
    }
}
