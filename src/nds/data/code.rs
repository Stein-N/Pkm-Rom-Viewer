//! Tables that only the program holds, found by their content.

use crate::bytes::Bytes;
use crate::nds::rom::Rom;

/// The main program and the parts that are loaded when needed
pub struct Code {
    /// Address in memory and content; the first is the main program.
    parts: Vec<(u32, Vec<u8>)>,
}

impl Code {
    pub fn read(rom: &Rom) -> Self {
        let main = (rom.program_base(), rom.program().unwrap_or_default());
        Self { parts: std::iter::once(main).chain(rom.overlays().into_iter().map(|o| (o.address, o.data))).collect() }
    }

    #[cfg(test)]
    pub fn of(data: Vec<u8>) -> Self {
        Self { parts: vec![(0x200_0000, data)] }
    }

    pub fn main(&self) -> &[u8] {
        self.parts.first().map_or(&[], |p| &p.1)
    }

    /// Everything from the first place with these bytes up to the end of its part
    pub fn find(&self, bytes: &[u8]) -> Option<&[u8]> {
        self.parts.iter().find_map(|(_, d)| Some(&d[position(d, bytes)?..]))
    }

    /// Like `find`, for words
    pub fn find_words(&self, words: &[u16]) -> Option<&[u8]> {
        self.find(&words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>())
    }

    /// The longest table with entries of `stride` bytes that all are valid, up
    /// to the end of its part, and the number of entries
    pub fn table(&self, stride: usize, valid: impl Fn(&[u8]) -> bool) -> Option<(&[u8], usize)> {
        let mut best: Option<(&[u8], usize)> = None;
        for (_, d) in &self.parts {
            for shift in (0..stride).step_by(2) {
                let mut run = 0;
                let list = d.get(shift..).unwrap_or(&[]);
                for (i, e) in list.chunks_exact(stride).chain([&[][..]]).enumerate() {
                    if !e.is_empty() && valid(e) {
                        run += 1;
                        continue;
                    }
                    if run > best.map_or(0, |b| b.1) {
                        best = Some((&list[(i - run) * stride..], run));
                    }
                    run = 0;
                }
            }
        }
        best
    }

    /// Zones by the package of commands they load: address of the commands, address and
    /// length of the list of zones, and the one or two parts of the program
    pub fn packages(&self) -> Vec<Vec<u16>> {
        const SIZE: usize = 20;
        let place = |v: u32| (0x200_0000..0x240_0000).contains(&v) && v % 2 == 0;
        let mut best = Vec::new();
        for (base, d) in &self.parts {
            let word = |at: usize| d.u32_at(at).unwrap_or(0);
            let entry = |at: usize| -> Option<Vec<u16>> {
                let (commands, list, count) = (word(at), word(at + 4), word(at + 8) as usize);
                let parts = [word(at + 12), word(at + 16)];
                let fits = place(commands) && place(list) && (1..64).contains(&count) && parts[0] > 0 && parts.iter().all(|p| *p < 1000 || *p == u32::MAX);
                if !fits {
                    return None;
                }
                let zones = words(d.get(list.checked_sub(*base)? as usize..)?, count);
                (zones.len() == count && zones.iter().all(|z| *z < 1000)).then_some(zones)
            };
            let mut at = 0;
            while at + SIZE <= d.len() {
                let run: Vec<Vec<u16>> = (0..).map_while(|i| entry(at + SIZE * i)).collect();
                at += if run.is_empty() { 4 } else { SIZE * run.len() };
                if run.len() > best.len() {
                    best = run;
                }
            }
        }
        best
    }
}

fn position(d: &[u8], bytes: &[u8]) -> Option<usize> {
    let first = *bytes.first()?;
    let mut from = 0;
    while let Some(i) = d.get(from..)?.iter().position(|b| *b == first) {
        if d[from + i..].starts_with(bytes) {
            return Some(from + i);
        }
        from += i + 1;
    }
    None
}

/// `count` words
pub fn words(d: &[u8], count: usize) -> Vec<u16> {
    (0..count).map_while(|i| d.u16_at(2 * i).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packages_name_their_zones() {
        // Two zones behind two entries
        let words = [0x200_1000u32, 0x200_0028, 2, 50, u32::MAX, 0x200_1000, 0x200_002A, 1, 51, 52, 7 | 9 << 16];
        let c = Code::of(words.iter().flat_map(|w| w.to_le_bytes()).collect());
        assert_eq!(c.packages(), [vec![7, 9], vec![9]]);
    }

    #[test]
    fn tables_are_found_by_their_entries() {
        let c = Code::of(vec![9, 9, 9, 9, 1, 0, 5, 0, 2, 0, 5, 0, 9, 9, 1, 0, 5, 0]);
        let (d, n) = c.table(4, |e| e[2] == 5 && e[1] == 0).unwrap();
        assert_eq!((n, d[0]), (2, 1));
        assert_eq!(c.find_words(&[5, 2]).map(|d| words(d, 3)), Some(vec![5, 2, 5]));
        assert!(c.find(&[7]).is_none() && c.packages().is_empty());
    }
}
