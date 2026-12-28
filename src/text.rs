//! Game Freak's encrypted message files (same scheme since Generation V).

use crate::bytes::Bytes;
use anyhow::{Result, bail};

/// The fonts of the games have signs in places of their own.
fn plain(c: char) -> char {
    match c {
        '\u{E08E}' | '\u{246D}' => '♂',
        '\u{E08F}' | '\u{246E}' => '♀',
        c => c,
    }
}

/// The lines as UTF-16 with the codes for names, colors and pauses in them
pub fn units(d: &[u8]) -> Result<Vec<Vec<u16>>> {
    let (sections, count) = (d.u16_at(0)?, d.u16_at(2)? as usize);
    if sections == 0 || sections > 16 || count == 0 {
        bail!("not a message file");
    }
    let base = d.u32_at(12)? as usize;
    let mut key = 0x7C89u16;
    (0..count)
        .map(|i| {
            let e = base + 4 + 8 * i;
            let (at, len) = (base + d.u32_at(e)? as usize, d.u16_at(e + 4)? as usize);
            let mut k = key;
            key = key.wrapping_add(0x2983);
            let mut units = Vec::with_capacity(len);
            for c in 0..len {
                units.push(d.u16_at(at + 2 * c)? ^ k);
                k = k.rotate_left(3);
            }
            Ok(units)
        })
        .collect()
}

pub fn lines(d: &[u8]) -> Result<Vec<String>> {
    let line = |units: Vec<u16>| {
        let end = units.iter().position(|&u| u == 0 || u == 0xFFFF).unwrap_or(units.len());
        String::from_utf16_lossy(&units[..end]).chars().map(plain).collect()
    };
    Ok(units(d)?.into_iter().map(line).collect())
}

/// Labels of the lines of a message file, from the table next to it.
pub fn labels(d: &[u8]) -> Result<Vec<String>> {
    if !d.starts_with(b"AHTB") {
        bail!("not a label table");
    }
    let mut at = 8;
    (0..d.u32_at(4)?)
        .map(|_| {
            // Hash, length, text with a closing zero
            let n = d.u16_at(at + 8)? as usize;
            let s = String::from_utf8_lossy(d.sub(at + 10, n)?).trim_end_matches('\0').to_owned();
            at += 10 + n;
            Ok(s)
        })
        .collect()
}

/// A line as the viewer shows it
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub text: String,
    /// Number of the person who says it, for games that store one
    pub speaker: Option<u16>,
}

/// What placeholders stand for, by the number of their code
const CODES: [(u16, &str); 45] = [
    (0x100, "NAME"), (0x101, "POKEMON"), (0x102, "NICKNAME"), (0x103, "TYPE"), (0x104, "PLACE"), (0x105, "PLACE"), (0x106, "ABILITY"),
    (0x107, "MOVE"), (0x108, "ITEM"), (0x109, "ITEM"), (0x10A, "ITEM"), (0x10B, "BOX"), (0x10D, "STAT"), (0x10E, "TRAINER_CLASS"), (0x112, "POCKET"),
    (0x127, "RIBBON"), (0x189, "NICKNAME"), (0x200, "NUMBER"), (0x201, "NUMBER"), (0x202, "NUMBER"), (0x203, "NUMBER"), (0x204, "NUMBER"),
    (0x205, "NUMBER"), (0x206, "NUMBER"), (0x207, "NUMBER"), (0x208, "NUMBER"), (0x209, "NUMBER"), (0x20A, "NUMBER"), (0x20B, "NUMBER"),
    (0x20C, "NUMBER"), (0x20D, "NUMBER"), (0x20E, "NUMBER"), (0x20F, "NUMBER"), (0x210, "NUMBER"), (0x211, "NUMBER"), (0x212, "NUMBER"),
    (0x213, "NUMBER"), (0x214, "NUMBER"), (0x215, "NUMBER"), (0x216, "NUMBER"), (0xBE02, "WAIT"), (0xBE04, "WAIT"), (0xBE05, "SOUND"),
    (0xFF00, "COLOR"), (0xFF01, "READING"),
];

const SPEAKER: u16 = 0x114;

/// Lines with readable placeholders such as `{NAME:0}`
pub fn readable_lines(d: &[u8]) -> Result<Vec<Line>> {
    Ok(units(d)?.iter().map(|u| readable_line(u)).collect())
}

/// Codes with several versions of a word: by gender, number or edition. The
/// lengths of the versions are the bytes behind the first argument, the
/// versions follow the code.
fn versions(code: u16) -> Option<&'static str> {
    Some(match code {
        0x1100 => "GENDER",
        0x1101 => "COUNT",
        0x1107 => "EDITION",
        _ => return None,
    })
}

fn readable_line(units: &[u16]) -> Line {
    let mut out = Line::default();
    let mut i = 0;
    while let Some(&c) = units.get(i).filter(|c| **c != 0 && **c != 0xFFFF) {
        i += 1;
        if c != 0x10 {
            match char::from_u32(c as u32) {
                Some(c) => out.text.push(plain(c)),
                None => {
                    // Rare characters take two units.
                    let pair = units.get(i).and_then(|low| char::decode_utf16([c, *low]).next()?.ok());
                    if let Some(c) = pair {
                        out.text.push(c);
                        i += 1;
                    }
                }
            }
            continue;
        }
        // Length of the code and its arguments, then both
        let n = units.get(i).copied().unwrap_or(0) as usize;
        let code = units.get(i + 1).copied().unwrap_or(0);
        let given = units.get(i + 2..i + 1 + n).unwrap_or(&[]);
        i += 1 + n.max(1);
        if let Some(name) = versions(code) {
            let lengths = given.iter().skip(1).flat_map(|v| v.to_le_bytes()).take(2);
            let mut words = Vec::new();
            for len in lengths {
                let word = units.get(i..i + len as usize).unwrap_or(&[]);
                words.push(readable_line(word).text);
                i += word.len();
            }
            // 255 stands for the player, everything else for a buffer.
            let of = given.first().filter(|b| **b != 0xFF).map_or(String::new(), |b| format!(":{b}"));
            out.text += &format!("{{{name}{of}:{}}}", words.join("|"));
            continue;
        }
        match code {
            SPEAKER => out.speaker = given.first().copied(),
            // Moves the text up; a line break follows.
            0xBE00 => {}
            // Empties the window; a line break follows as well.
            0xBE01 => out.text.push('\n'),
            // Width and alignment
            0xBD02..=0xBD06 | 0xBDFF => {}
            _ => match CODES.iter().find(|k| k.0 == code) {
                Some((_, name)) if given.is_empty() => out.text += &format!("{{{name}}}"),
                // A second argument only says how large numbers are written.
                Some((_, name)) => out.text += &format!("{{{name}:{}}}", given[0]),
                None => {
                    let list: String = given.iter().map(|v| format!(":{v}")).collect();
                    out.text += &format!("{{CODE:{code:X}{list}}}");
                }
            },
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_become_placeholders() {
        let t = |parts: &[&[u16]]| readable_line(&parts.concat());
        let word = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        // A name, a new window, an unknown code and who says it
        let line = t(&[&word("Hi "), &[0x10, 2, 0x100, 1], &[0x10, 1, 0xBE01, 10], &word("é"), &[0x10, 3, 0x9999, 7, 8, 0xE08E, 0x10, 2, 0x114, 9, 0], &word("x")]);
        assert_eq!(line, Line { text: "Hi {NAME:1}\n\né{CODE:9999:7:8}♂".into(), speaker: Some(9) });
        // Versions by the gender of the player, by a number and by edition
        let line = t(&[&[0x10, 3, 0x1100, 0xFF, 0x0302], &word("eraie!"), &[0x10, 3, 0x1101, 2, 0x0100], &word("n")]);
        assert_eq!(line.text, "{GENDER:er|aie}!{COUNT:2:|n}");
        // Characters outside of the usual ones, and a code that is cut off
        assert_eq!(t(&[&word("😀"), &[0x10, 9, 0x100]]).text, "😀{NAME}");
        assert_eq!(t(&[&[0x10]]).text, "{CODE:0}");
    }
}
