//! Program file of a game (`exefs/main`, NSO), as far as tables only exist there.

use crate::bytes::Bytes;
use crate::lz4;
use anyhow::{Result, bail};
use std::path::Path;

/// The three parts of the program: code, constants and data
pub fn segments(d: &[u8]) -> Result<Vec<Vec<u8>>> {
    if !d.starts_with(b"NSO0") {
        bail!("not a program file");
    }
    let flags = d.u32_at(12)?;
    (0..3)
        .map(|i| {
            let head = 0x10 + 0x10 * i;
            let (at, size, packed) = (d.u32_at(head)? as usize, d.u32_at(head + 8)? as usize, d.u32_at(0x60 + 4 * i)? as usize);
            // A part cannot shrink to less than this.
            if size / 300 > d.len() {
                bail!("program part is too large");
            }
            if flags >> i & 1 != 0 { lz4::block(d.sub(at, packed)?, size) } else { Ok(d.sub(at, size)?.to_vec()) }
        })
        .collect()
}

/// Effects of 18 attacking types on 18 others: none, half, normal, double
pub type Chart = Vec<[f64; 18]>;

/// Finds the type chart: one byte for each pair in quarters, Normal first.
pub fn type_chart(segments: &[Vec<u8>]) -> Option<Chart> {
    const NORMAL: [u8; 18] = [4, 4, 4, 4, 4, 2, 4, 0, 2, 4, 4, 4, 4, 4, 4, 4, 4, 4];
    let valid = |t: &[u8]| t.starts_with(&NORMAL) && t.iter().all(|v| matches!(v, 0 | 2 | 4 | 8));
    let table = segments.iter().find_map(|s| {
        let mut at = 0;
        while let Some(i) = s.get(at..)?.windows(NORMAL.len()).position(|w| w == NORMAL) {
            match s.get(at + i..at + i + 18 * 18) {
                Some(t) if valid(t) => return Some(t),
                _ => at += i + 1,
            }
        }
        None
    })?;
    Some(table.as_chunks::<18>().0.iter().map(|r| r.map(|v| v as f64 / 4.0)).collect())
}

/// The type chart of a game by the folder that holds `exefs` and `romfs`
/// Unpacked parts of the program of a game, none if it is missing
pub fn code_of(game: &Path) -> Vec<Vec<u8>> {
    std::fs::read(game.join("exefs/main")).ok().and_then(|d| segments(&d).ok()).unwrap_or_default()
}

/// A list of numbers in the program by its first ones, up to the first zero or
/// a number that is too large for one of a move
pub fn numbers(segments: &[Vec<u8>], first: &[u32]) -> Vec<i64> {
    let start: Vec<u8> = first.iter().flat_map(|n| n.to_le_bytes()).collect();
    let at = segments.iter().find_map(|s| Some((s, (0..s.len().saturating_sub(start.len())).step_by(4).find(|p| s[*p..].starts_with(&start))?)));
    let Some((s, p)) = at else { return Vec::new() };
    s[p..].as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).take_while(|n| (1..2000).contains(n)).take(32).map(i64::from).collect()
}

pub fn chart_of(game: &Path) -> Option<Chart> {
    type_chart(&segments(&std::fs::read(game.join("exefs/main")).ok()?).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chart_is_found_in_a_part() {
        let mut table = vec![4u8; 18 * 18];
        (table[5], table[7], table[8], table[18]) = (2, 0, 2, 8);
        // The beginning alone is something else.
        let part = [&[1, 2, 3], &table[..18], &[9; 400], &table[..], &[7]].concat();
        let mut d = b"NSO0".to_vec();
        d.resize(0x100, 0);
        d[0x10..0x14].copy_from_slice(&0x100u32.to_le_bytes());
        d[0x18..0x1C].copy_from_slice(&(part.len() as u32).to_le_bytes());
        d.extend(&part);
        let parts = segments(&d).unwrap();
        assert_eq!((parts.len(), parts[0].len(), parts[1].len()), (3, part.len(), 0));
        let chart = type_chart(&parts).unwrap();
        assert_eq!((chart.len(), chart[0][7], chart[0][5], chart[1][0], chart[17][17]), (18, 0.0, 0.5, 2.0, 1.0));
        assert!(segments(&d[..0x110]).is_err() && segments(b"MZ").is_err());
        assert!(type_chart(&[vec![4; 100]]).is_none());
    }
}
