//! Which script file belongs to a script number.
//!
//! Low numbers count through the scripts of a map. All others belong to files
//! that all maps share; the program knows their ranges.

use super::code::Code;
use super::files::Pair;
use crate::bytes::Bytes;

/// Scripts from one number on, with their file and texts
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub first: u16,
    pub file: usize,
    pub text: usize,
}

/// First numbers of the ranges with a special meaning
pub const TRAINERS: u16 = 3000;
pub const PARTNERS: u16 = 5000;
pub const ITEMS: u16 = 7000;
pub const HIDDEN_ITEMS: u16 = 8000;
/// Numbers below this one belong to the map.
pub const SHARED: u16 = 2000;

/// All ranges, the one with the highest numbers first
pub fn read(code: &Code, pair: Pair) -> Vec<Range> {
    match pair {
        Pair::DiamondPearl | Pair::Platinum => comparisons(code.main()),
        Pair::HeartGoldSoulSilver => table(code, 6, |w| Range { first: w[0], file: w[1] as usize, text: w[2] as usize }),
        // First and last number, file, flags, texts
        _ => table(code, 10, |w| Range { first: w[0], file: w[2] as usize, text: w[4] as usize }),
    }
}

fn table(code: &Code, stride: usize, make: impl Fn(&[u16]) -> Range) -> Vec<Range> {
    let words = |e: &[u8]| -> Vec<u16> { e.chunks_exact(2).map(|w| u16::from_le_bytes([w[0], w[1]])).collect() };
    let valid = |e: &[u8]| {
        let r = make(&words(e));
        (SHARED..11_000).contains(&r.first) && r.file < 2000 && r.text < 1000 && r.first % 5 == 0
    };
    let Some((d, n)) = code.table(stride, valid).filter(|t| t.1 >= 15) else { return Vec::new() };
    let list: Vec<Range> = d.chunks_exact(stride).take(n).map(|e| make(&words(e))).collect();
    if list.windows(2).all(|w| w[0].first > w[1].first) { list } else { Vec::new() }
}

/// The oldest games compare the number with the start of each range one after
/// the other. Follows the constants through such a chain.
fn comparisons(program: &[u8]) -> Vec<Range> {
    let word = |at: usize| program.u16_at(at).unwrap_or(0) as usize;
    let chain = |mut at: usize| -> Vec<Range> {
        let mut r: [Option<u32>; 8] = [None; 8];
        let (mut saved, mut limit) = (r, None);
        let (mut out, mut quiet) = (Vec::<Range>::new(), 0);
        while quiet < 45 && out.len() < 64 {
            let op = word(at);
            quiet += 1;
            let (d, small) = (op >> 8 & 7, (op & 255) as u32);
            let (low, source, amount) = (op & 7, op >> 3 & 7, (op >> 6 & 31) as u32);
            match op {
                // Shifts by a constant
                0..0x0800 => r[low] = r[source].map(|v| v << amount),
                0x0800..0x1000 => r[low] = r[source].map(|v| v >> amount.max(1)),
                0x1C00..0x1E00 => r[low] = r[source].map(|v| v.wrapping_add(amount & 7)),
                0x1E00..0x2000 => r[low] = r[source].map(|v| v.wrapping_sub(amount & 7)),
                0x2000..0x2800 => r[d] = Some(small),
                0x2800..0x3000 => limit = Some(small),
                0x3000..0x3800 => r[d] = r[d].map(|v| v.wrapping_add(small)),
                0x3800..0x4000 => r[d] = r[d].map(|v| v.wrapping_sub(small)),
                0x4280..0x42C0 => limit = r[source].or(r[low]),
                0x4800..0x5000 => r[d] = program.u32_at((at + 4 & !3) + 4 * small as usize).ok(),
                // Below the limit: the next block starts with the same values.
                0xD300..0xD400 => saved = r,
                0xE000..0xE800 => r = saved,
                0xF000..0xF800 => {
                    at += 2;
                    if let (Some(first), Some(file), Some(text)) = (limit.take().filter(|l| (SHARED as u32..11_000).contains(l)), r[2], r[3])
                        && file < 2000 && text < 1000
                    {
                        out.push(Range { first: first as u16, file: file as usize, text: text as usize });
                        quiet = 0;
                    }
                }
                _ => {}
            }
            at += 2;
        }
        out
    };
    let starts = (0..program.len().saturating_sub(64)).step_by(2).filter(|&at| word(at) & 0xFF00 == 0xB500);
    let mut found = starts.map(|at| chain(at + 2)).find(|l| l.len() > 20 && l.windows(2).all(|w| w[0].first >= w[1].first)).unwrap_or_default();
    // Trainers alone and those with a partner share a file.
    if let Some(i) = (1..found.len()).find(|&i| found[i].first == TRAINERS && found[i - 1].file == found[i].file) {
        found[i - 1].first = PARTNERS;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_are_read_from_a_table() {
        let list: Vec<u16> = (0..16).rev().flat_map(|i| [2000 + 100 * i, i, 3]).collect();
        let code = Code::of(list.iter().flat_map(|v| v.to_le_bytes()).collect());
        let r = read(&code, Pair::HeartGoldSoulSilver);
        assert_eq!((r.len(), r[0]), (16, Range { first: 3500, file: 15, text: 3 }));
    }

    #[test]
    fn ranges_are_read_from_comparisons() {
        // push; then blocks of: ldr/sub r1; cmp r4, r1; bcc; mov r2; add r3, r2, #1; bl; b
        let mut c = vec![0xB510u16];
        for i in 0..24u16 {
            c.push(if i == 0 { 0x20FA } else { 0x3864 });
            if i == 0 {
                // 250 << 5 = 8000
                c.push(0x0140);
            }
            c.extend([0x4284, 0xD304, 0x2200 + i, 0x1C53, 0xF000, 0xF800, 0xE000]);
        }
        c.extend([0; 64]);
        let r = comparisons(&c.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>());
        assert_eq!((r.len(), r[0], r[23]), (24, Range { first: 8000, file: 0, text: 1 }, Range { first: 5700, file: 23, text: 24 }));
    }
}
