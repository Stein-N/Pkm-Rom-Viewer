//! All texts of a game with line breaks and readable placeholders.
//!
//! Both generations encrypt their texts, but differ in characters and codes.
//! `gen4::lines` and `text::lines` read the same files for names, without
//! codes and compressed texts.

use super::files::Files;
use crate::bytes::Bytes;
use crate::gamedata::{Dataset, Users, used_by};
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Archive, file and line of a text. The first archive holds menus and lists,
/// and in the fourth generation all others as well.
pub type Place = (usize, usize, usize);

pub struct Texts {
    fifth: bool,
    lists: [Vec<Vec<String>>; 2],
    /// Map, and person, sign or the like
    users: BTreeMap<Place, Users>,
    /// What scripts put into the placeholders of a text
    filled: BTreeMap<Place, BTreeMap<u8, Option<&'static str>>>,
}

impl Texts {
    pub fn read(files: &Files, fifth: bool) -> Self {
        let read = |m: &Vec<&[u8]>| m.iter().map(|d| if fifth { fifth_lines(d) } else { fourth_lines(d) }.unwrap_or_default()).collect();
        Self { fifth, lists: files.texts.each_ref().map(read), users: BTreeMap::new(), filled: BTreeMap::new() }
    }

    pub fn get(&self, (archive, file, line): Place) -> Option<&str> {
        Some(self.lists[archive & 1].get(file)?.get(line)?.as_str())
    }

    pub fn file(&self, archive: usize, file: usize) -> &[String] {
        self.lists[archive & 1].get(file).map_or(&[], Vec::as_slice)
    }

    /// Archive with the texts that scripts show
    pub fn story(&self) -> usize {
        usize::from(self.fifth)
    }

    pub fn id(&self, (archive, file, line): Place) -> Value {
        // Empty lines have no record.
        if self.get((archive, file, line)).is_none_or(|t| t.trim().is_empty()) {
            return Value::Null;
        }
        json!(self.name((archive, file, line)))
    }

    fn name(&self, (archive, file, line): Place) -> String {
        match (self.fifth, archive) {
            (false, _) => format!("text/{file}.{line}"),
            (true, 0) => format!("text/system/{file}.{line}"),
            (true, _) => format!("text/story/{file}.{line}"),
        }
    }

    /// Notes who uses a text and returns its id.
    pub fn used(&mut self, place: Place, map: &str, who: &str) -> Value {
        let id = self.id(place);
        if !id.is_null() && !map.is_empty() {
            let users = self.users.entry(place).or_default();
            let user = (map.to_owned(), who.to_owned());
            if !users.contains(&user) {
                users.push(user);
            }
        }
        id
    }

    /// Notes what a script puts into a placeholder. Different scripts may use
    /// the same text differently.
    pub fn fill(&mut self, place: Place, buffer: u8, with: &'static str) {
        let known = self.filled.entry(place).or_default().entry(buffer).or_insert(Some(with));
        if *known != Some(with) {
            *known = None;
        }
    }

    /// Number of the first file whose lines fit
    pub fn find(&self, fits: impl Fn(&[String]) -> bool) -> Option<usize> {
        self.lists[0].iter().position(|l| fits(l))
    }

    /// The list with one of these words at a place
    pub fn list(&self, at: usize, least: usize, words: &[&str]) -> Option<usize> {
        self.find(|l| l.len() >= least && l.get(at).is_some_and(|w| words.contains(&w.as_str())))
    }

    /// Writes a record for every text that is not empty.
    pub fn finish(self, out: &mut Dataset) {
        for (archive, files) in self.lists.iter().enumerate() {
            for (file, lines) in files.iter().enumerate() {
                for (line, text) in lines.iter().enumerate().filter(|(_, t)| !t.trim().is_empty()) {
                    let place = (archive, file, line);
                    let mut text = text.clone();
                    for (buffer, with) in self.filled.get(&place).into_iter().flatten() {
                        if let Some(with) = with {
                            text = text.replace(&format!("{{NAME:{buffer}}}"), &format!("{{{with}}}"));
                        }
                    }
                    let title = text.split('\n').next().unwrap_or_default().to_owned();
                    out.add("texts", self.name(place), title, json!({"text": text, "used_by": self.users.get(&place).map_or(json!([]), used_by)}));
                }
            }
        }
    }
}

/// Unpacks text that is stored with nine bits for each character.
fn unpack(units: &[u16], width: u32) -> Vec<u16> {
    let (mut out, mut bits, mut have) = (Vec::new(), 0u32, 0);
    for u in units {
        bits |= (*u as u32 & ((1 << width) - 1)) << have;
        have += width;
        while have >= 9 {
            let c = (bits & 0x1FF) as u16;
            bits >>= 9;
            have -= 9;
            if c == 0x1FF {
                return out;
            }
            out.push(c);
        }
    }
    out
}

const PACKED: u16 = 0xF100;

pub fn fourth_lines(d: &[u8]) -> Result<Vec<String>> {
    let (count, seed) = (d.u16_at(0)? as usize, d.u16_at(2)? as u32);
    if count == 0 || d.len() < 4 + 8 * count {
        bail!("no texts");
    }
    let line = |i: usize| -> Result<String> {
        let n = i as u32 + 1;
        let key = seed.wrapping_mul(0x2FD).wrapping_mul(n) & 0xFFFF;
        let key = key | key << 16;
        let (at, len) = ((d.u32_at(4 + 8 * i)? ^ key) as usize, (d.u32_at(8 + 8 * i)? ^ key) as usize);
        let mut key = 0x91BD3u32.wrapping_mul(n) as u16;
        let mut units = Vec::new();
        for c in d.sub(at, len.saturating_mul(2))?.chunks_exact(2) {
            units.push(u16::from_le_bytes([c[0], c[1]]) ^ key);
            key = key.wrapping_add(0x493D);
        }
        if units.first() == Some(&PACKED) {
            units = unpack(&units[1..], 15);
        }
        Ok(fourth(&units))
    };
    (0..count).map(line).collect()
}

fn fifth_lines(d: &[u8]) -> Result<Vec<String>> {
    let (sections, count) = (d.u16_at(0)?, d.u16_at(2)? as usize);
    if sections == 0 || sections > 16 || count == 0 {
        bail!("not a message file");
    }
    let base = d.u32_at(12)? as usize;
    let mut key = 0x7C89u16;
    let mut line = |i: usize| -> Result<String> {
        let e = base + 4 + 8 * i;
        let (at, len) = (base + d.u32_at(e)? as usize, d.u16_at(e + 4)? as usize);
        let mut k = key;
        key = key.wrapping_add(0x2983);
        let mut units = Vec::with_capacity(len);
        for c in d.sub(at, 2 * len)?.chunks_exact(2) {
            units.push(u16::from_le_bytes([c[0], c[1]]) ^ k);
            k = k.rotate_left(3);
        }
        if units.first() == Some(&PACKED) {
            units = unpack(&units[1..], 16);
        }
        Ok(fifth(&units))
    };
    (0..count).map(&mut line).collect()
}

/// What placeholders stand for, by the number of their code
const FOURTH: [(u16, &str); 48] = [
    (0x100, "POKEMON"), (0x101, "NICKNAME"), (0x103, "NAME"), (0x104, "PLACE"), (0x105, "ABILITY"), (0x106, "MOVE"), (0x107, "NATURE"),
    (0x108, "ITEM"), (0x109, "POFFIN"), (0x10A, "GIFT"), (0x10B, "BOX"), (0x10D, "STAT"), (0x10E, "TRAINER_CLASS"), (0x10F, "TYPE"), (0x110, "FLAVOR"),
    (0x111, "CONDITION"), (0x112, "POCKET"), (0x118, "POKETCH_APP"), (0x119, "TREASURE"), (0x11A, "RULES"), (0x11B, "POCKET"),
    (0x11C, "WORD"), (0x11D, "WORD"), (0x11E, "WORD"), (0x11F, "ACCESSORY"), (0x124, "COUNTRY"), (0x125, "REGION"), (0x127, "BACKDROP"),
    (0x132, "NUMBER"), (0x133, "NUMBER"), (0x134, "NUMBER"), (0x135, "NUMBER"), (0x136, "NUMBER"), (0x137, "NUMBER"), (0x138, "NUMBER"), (0x139, "NUMBER"),
    (0x13B, "NUMBER"), (0x13D, "GROUP"), (0x14A, "MONTH"), (0x200, "CURSOR"), (0x201, "WAIT"), (0x202, "SOUND"), (0x203, "X"), (0x3403, "GROUP"),
    (0x3410, "MONTH"), (0x3412, "PASSWORD"), (0xFF00, "COLOR"), (0xFF01, "SIZE"),
];
const FIFTH: [(u16, &str); 39] = [
    (0x100, "NAME"), (0x101, "POKEMON"), (0x102, "NICKNAME"), (0x103, "TYPE"), (0x105, "PLACE"), (0x106, "ABILITY"), (0x107, "MOVE"),
    (0x109, "ITEM"), (0x10A, "PROP"), (0x10B, "BOX"), (0x10D, "STAT"), (0x10E, "TRAINER_CLASS"), (0x110, "PASS_POWER"), (0x112, "POCKET"),
    (0x11C, "WORD"), (0x122, "MUSICAL"), (0x124, "COUNTRY"), (0x125, "REGION"), (0x128, "HOBBY"), (0x135, "MEDAL"), (0x13F, "FILM"), (0x140, "MISSION"),
    (0x180, "MONTH"), (0x200, "NUMBER"), (0x201, "NUMBER"), (0x202, "NUMBER"), (0x203, "NUMBER"), (0x204, "NUMBER"), (0x205, "NUMBER"),
    (0x206, "NUMBER"), (0x207, "NUMBER"), (0x208, "NUMBER"), (0xBD03, "X"), (0xBD04, "X"), (0xBD05, "X"), (0xBE02, "WAIT"), (0xBE05, "SOUND"),
    (0xBE09, "SPEED"), (0xFF00, "COLOR"),
];

/// "{ITEM:1}", or "{CODE:BD00:5,6,0}" for a code without a known meaning
fn placeholder(table: &[(u16, &str)], code: u16, arguments: &[u16]) -> String {
    let name = table.iter().find(|t| t.0 == code).map(|t| t.1);
    // The second argument of the fourth generation is always zero.
    let used = match name {
        Some(_) => arguments.get(..1).unwrap_or(&[]),
        None => arguments,
    };
    let list = used.iter().map(u16::to_string).collect::<Vec<_>>().join(",");
    match (name, used.is_empty()) {
        (Some(n), true) => format!("{{{n}}}"),
        (Some(n), false) => format!("{{{n}:{list}}}"),
        (None, true) => format!("{{CODE:{code:X}}}"),
        (None, false) => format!("{{CODE:{code:X}:{list}}}"),
    }
}

fn fourth(units: &[u16]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while let Some(&c) = units.get(i).filter(|c| **c != 0xFFFF) {
        i += 1;
        match c {
            0xE000 | 0x25BD => out.push('\n'),
            // Waits for a button and empties the window
            0x25BC => out.push_str("\n\n"),
            0xFFFE => {
                let (code, n) = (units.get(i).copied().unwrap_or(0), units.get(i + 1).copied().unwrap_or(0) as usize);
                let arguments = units.get(i + 2..i + 2 + n).unwrap_or(&[]);
                i += 2 + n;
                match code {
                    // Marks and alignment inside of menus
                    0x204..=0x206 => {}
                    _ => out.push_str(&placeholder(&FOURTH, code, arguments)),
                }
            }
            0x1E0 => out.push_str("PK"),
            0x1E1 => out.push_str("MN"),
            c => match letter(c) {
                Some(c) => out.push(c),
                None => out.push_str(&format!("{{CHAR:{c:X}}}")),
            },
        }
    }
    out
}

/// Characters of the fourth generation, first those of the Japanese games
fn letter(v: u16) -> Option<char> {
    const JAPANESE: &str = "！？、。…・／「」『』（）♂♀＋ー×÷＝～：；．，♠♣♥♦★◎○□△◇＠♪％☀☁☂☃";
    const SIGNS: &str = "ŒœŞşªº";
    const MORE: &str = "$¡¿!?,.…·/‘’“”„«»()♂♀+-*#=&~:;♠♣♥♦★◎○□△◇@♪%☀☁☂☃";
    let from = |start: char, i: u16| char::from_u32(start as u32 + i as u32);
    match v {
        0x01 => Some('\u{3000}'),
        // Hiragana and katakana, without a rare small one each
        0x02..=0x4E => from('ぁ', v - 0x02),
        0x4F => Some('わ'),
        0x50 => Some('を'),
        0x51 => Some('ん'),
        0x52..=0x9E => from('ァ', v - 0x52),
        0x9F => Some('ワ'),
        0xA0 => Some('ヲ'),
        0xA1 => Some('ン'),
        0xA2..=0xAB => from('０', v - 0xA2),
        0xAC..=0xC5 => from('Ａ', v - 0xAC),
        0xC6..=0xDF => from('ａ', v - 0xC6),
        0xE1..=0x10A => JAPANESE.chars().nth((v - 0xE1) as usize),
        0x11B..=0x11E => Some(['←', '↑', '↓', '→'][(v - 0x11B) as usize]),
        0x121..=0x12A => from('0', v - 0x121),
        0x12B..=0x144 => from('A', v - 0x12B),
        0x145..=0x15E => from('a', v - 0x145),
        0x15F..=0x19E => from('À', v - 0x15F),
        0x19F..=0x1A4 => SIGNS.chars().nth((v - 0x19F) as usize),
        0x1A8..=0x1D6 => MORE.chars().nth((v - 0x1A8) as usize),
        // Spaces of different widths
        0x1DE | 0x1E2 => Some(' '),
        0x1E8 => Some('°'),
        _ => None,
    }
}

fn fifth(units: &[u16]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while let Some(&c) = units.get(i).filter(|c| **c != 0xFFFF && **c != 0) {
        i += 1;
        match c {
            0xFFFE => out.push('\n'),
            0xF000 => {
                let (code, n) = (units.get(i).copied().unwrap_or(0), units.get(i + 1).copied().unwrap_or(0) as usize);
                let arguments = units.get(i + 2..i + 2 + n).unwrap_or(&[]);
                i += 2 + n;
                match code {
                    // Moves the text up; a line break follows.
                    0xBE00 => {}
                    // Empties the window; a line break follows as well.
                    0xBE01 => out.push('\n'),
                    // Centered line
                    0xBD02 => {}
                    _ => out.push_str(&placeholder(&FIFTH, code, arguments)),
                }
            }
            0x246D | 0xE08E => out.push('♂'),
            0x246E | 0xE08F => out.push('♀'),
            0x2486 => out.push_str("PK"),
            0x2487 => out.push_str("MN"),
            c => match char::from_u32(c as u32) {
                Some(c) => out.push(c),
                None => out.push_str(&format!("{{CHAR:{c:X}}}")),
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
        // "A", item in buffer 1, new window, "é!", then a code nobody knows
        let t = [0x12B, 0xFFFE, 0x108, 2, 1, 0, 0x25BC, 0x188, 0x1AB, 0xFFFE, 0x9999, 1, 7, 0xFFFF, 0x12B];
        assert_eq!(fourth(&t), "A{ITEM:1}\n\né!{CODE:9999:7}");
        let t = ['H' as u16, 0xF000, 0xBE01, 0, 0xFFFE, 0xF000, 0x100, 1, 0, 0x246D, 0xFFFF];
        assert_eq!(fifth(&t), "H\n\n{NAME:0}♂");
        assert_eq!(fourth(&[0xFFFE]), "{CODE:0}");
    }

    #[test]
    fn packed_names_are_unpacked() {
        // Three characters of nine bits in units of fifteen
        let bits: u64 = 0x12B | 0x145 << 9 | 0x1FF << 18;
        let units = [(bits & 0x7FFF) as u16, (bits >> 15 & 0x7FFF) as u16];
        assert_eq!(unpack(&units, 15), [0x12B, 0x145]);
    }

    #[test]
    fn scripts_say_who_is_meant() {
        let mut t = Texts { fifth: false, lists: [vec![vec!["Hi {NAME:0}, {NAME:1}!".into(), " ".into()]], Vec::new()], users: BTreeMap::new(), filled: BTreeMap::new() };
        t.fill((0, 0, 0), 0, "PLAYER");
        t.fill((0, 0, 0), 1, "RIVAL");
        t.fill((0, 0, 0), 1, "PLAYER");
        assert_eq!(t.used((0, 0, 0), "map/1", "person/0"), json!("text/0.0"));
        assert_eq!(t.used((0, 0, 9), "map/1", "person/0"), Value::Null);
        let mut out = Dataset::default();
        t.finish(&mut out);
        let r = &out.get("text/0.0").unwrap().value;
        assert_eq!((&r["text"], &r["used_by"][0]["by"]), (&json!("Hi {PLAYER}, {NAME:1}!"), &json!("person/0")));
        assert_eq!(out.table("texts").len(), 1);
    }
}
