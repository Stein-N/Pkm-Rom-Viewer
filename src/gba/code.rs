//! Follows the program just far enough to see which data it hands to which
//! function.

use super::rom::Rom;
use crate::bytes::Bytes;
use rayon::prelude::*;
use std::collections::BTreeMap;

/// Longest distance searched for the start of a function
const REACH: usize = 0x1000;

/// What a function does with its data, as far as the values are constant
#[derive(Default, Debug)]
pub struct Function {
    /// Places it refers to, in order
    pub data: Vec<usize>,
    /// First four arguments of each call
    pub calls: Vec<[Option<u32>; 4]>,
}

/// All functions that refer to `wanted` places, by their start
pub fn functions(rom: &Rom, wanted: impl Fn(usize) -> bool + Sync) -> BTreeMap<usize, Function> {
    let half = |o: usize| rom.data.u16_at(o).unwrap_or(0);
    // Instructions refer to addresses up to 1020 bytes behind them.
    let loads: Vec<(usize, usize)> = (0x100..rom.data.len() / 2)
        .into_par_iter()
        .map(|i| 2 * i)
        .filter_map(|o| {
            let op = half(o);
            if op >> 11 != 0b01001 {
                return None;
            }
            let target = rom.place(literal(rom, o, op)?)?;
            wanted(target).then_some((o, target))
        })
        .collect();
    let mut out: BTreeMap<usize, Function> = BTreeMap::new();
    for (o, target) in loads {
        // Functions start by saving registers.
        let start = (0..REACH / 2).map(|k| o.saturating_sub(2 * k)).find(|p| half(*p) >> 8 == 0xB5).unwrap_or(o);
        let list = &mut out.entry(start).or_default().data;
        if !list.contains(&target) {
            list.push(target);
        }
    }
    out.par_iter_mut().for_each(|(start, f)| f.calls = calls(rom, *start));
    out
}

/// The constant that the instruction at `o` loads
fn literal(rom: &Rom, o: usize, op: u16) -> Option<u32> {
    rom.data.u32_at((o & !3) + 4 + 4 * (op & 0xFF) as usize).ok()
}

/// Calls of the function at `start`. Goes through the instructions one after
/// the other without regard to jumps, which is enough for loading data.
fn calls(rom: &Rom, start: usize) -> Vec<[Option<u32>; 4]> {
    let mut r: [Option<u32>; 16] = [None; 16];
    let mut out = Vec::new();
    let mut o = start;
    while o < start + REACH {
        let Ok(op) = rom.data.u16_at(o) else { break };
        // The next function
        if o > start && op >> 8 == 0xB5 {
            break;
        }
        let (d, s, imm) = ((op & 7) as usize, (op >> 3 & 7) as usize, (op & 0xFF) as u32);
        let big = (op >> 8 & 7) as usize;
        let five = (op >> 6 & 31) as u32;
        match op >> 11 {
            0b00000 => r[d] = r[s].map(|v| v << five),
            0b00001 => r[d] = r[s].map(|v| v >> if five == 0 { 31 } else { five }),
            0b00010 => r[d] = r[s].map(|v| ((v as i32) >> if five == 0 { 31 } else { five }) as u32),
            0b00011 => {
                let n = (op >> 6 & 7) as u32;
                let other = if op & 0x400 != 0 { Some(n) } else { r[n as usize] };
                r[d] = r[s].zip(other).map(|(a, b)| if op & 0x200 != 0 { a.wrapping_sub(b) } else { a.wrapping_add(b) });
            }
            0b00100 => r[big] = Some(imm),
            0b00110 => r[big] = r[big].map(|v| v.wrapping_add(imm)),
            0b00111 => r[big] = r[big].map(|v| v.wrapping_sub(imm)),
            0b01001 => r[big] = literal(rom, o, op),
            0b01000 if op >> 8 == 0x46 => r[d | (op >> 4 & 8) as usize] = r[(op >> 3 & 15) as usize],
            0b01000 if op >> 10 == 0b010000 => r[d] = None,
            // Values from memory
            0b01010 | 0b01011 | 0b01101 | 0b01111 | 0b10001 if op >> 9 != 0b0101000 => r[d] = None,
            0b10011 | 0b10100 | 0b10101 => r[big] = None,
            0b11001 => (0..8).filter(|i| op >> i & 1 != 0).for_each(|i| r[i] = None),
            0b11110 => {
                out.push([r[0], r[1], r[2], r[3]]);
                r[..4].fill(None);
                o += 2;
            }
            _ => {}
        }
        o += 2;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::rom::tests::cartridge;
    use super::*;

    #[test]
    fn arguments_of_calls_are_known() {
        let mut r = cartridge(&[]);
        // push {lr}; ldr r0, =data; movs r1, #0xE0; lsls r2, r1, #1; mov r3, r1; bl
        let code: [u16; 8] = [0xB500, 0x4803, 0x21E0, 0x004A, 0x460B, 0xF000, 0xF800, 0xBD00];
        code.iter().enumerate().for_each(|(i, v)| r.data[0x240 + 2 * i..][..2].copy_from_slice(&v.to_le_bytes()));
        r.data[0x250..0x254].copy_from_slice(&0x0800_0300u32.to_le_bytes());
        let f = functions(&r, |a| a == 0x300);
        assert_eq!(f.keys().copied().collect::<Vec<_>>(), [0x240]);
        assert_eq!(f[&0x240].data, [0x300]);
        assert_eq!(f[&0x240].calls, [[Some(0x0800_0300), Some(0xE0), Some(0x1C0), Some(0xE0)]]);
        assert!(functions(&r, |a| a == 0x301).is_empty());
    }
}
