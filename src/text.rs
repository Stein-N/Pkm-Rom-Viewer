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

pub fn lines(d: &[u8]) -> Result<Vec<String>> {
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
            let end = units.iter().position(|&u| u == 0 || u == 0xFFFF).unwrap_or(len);
            Ok(String::from_utf16_lossy(&units[..end]).chars().map(plain).collect())
        })
        .collect()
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
