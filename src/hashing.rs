//! Quick hashing for tables whose keys are hashes of the game already.

use std::hash::Hasher;

/// Mixes numbers with a multiplication. Only for keys nobody chooses to do harm.
#[derive(Default)]
pub struct Mixed(u64);

impl Hasher for Mixed {
    fn finish(&self) -> u64 {
        // The tables look at the highest and the lowest bits.
        self.0 ^ self.0 >> 32
    }
    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|b| self.write_u64(u64::from(*b)));
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
    fn write_u32(&mut self, n: u32) {
        self.write_u64(u64::from(n));
    }
    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::hash::{BuildHasher, BuildHasherDefault};

    #[test]
    fn neighbors_get_different_places() {
        let make = BuildHasherDefault::<Mixed>::default();
        let places: HashSet<u64> = (0..4096u64).map(|n| make.hash_one((n % 64, n / 64)) & 0xFFFF).collect();
        assert!(places.len() > 3800);
    }
}
