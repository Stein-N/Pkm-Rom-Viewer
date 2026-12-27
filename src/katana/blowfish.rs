//! The Blowfish cipher. Streamed sounds are stored with it, together with the
//! key of each file.

use std::sync::OnceLock;

const P: usize = 18;
const WORDS: usize = P + 4 * 256;

pub struct Blowfish(Vec<u32>);

impl Blowfish {
    pub fn new(key: &[u8]) -> Self {
        let mut out = Self(pi().to_vec());
        let mut bytes = key.iter().cycle();
        for w in &mut out.0[..P] {
            *w ^= (0..4).fold(0, |v, _| v << 8 | *bytes.next().unwrap_or(&0) as u32);
        }
        let mut last = [0; 2];
        for i in (0..WORDS).step_by(2) {
            last = out.rounds(last, |i| i);
            out.0[i..i + 2].copy_from_slice(&last);
        }
        out
    }

    fn mix(&self, x: u32) -> u32 {
        let [a, b, c, d] = x.to_be_bytes().map(|b| b as usize);
        let s = |i: usize| self.0[P + i];
        (s(a).wrapping_add(s(256 + b)) ^ s(512 + c)).wrapping_add(s(768 + d))
    }

    /// Both directions only differ in the order of the first words.
    fn rounds(&self, [mut l, mut r]: [u32; 2], order: impl Fn(usize) -> usize) -> [u32; 2] {
        for i in 0..16 {
            l ^= self.0[order(i)];
            r ^= self.mix(l);
            (l, r) = (r, l);
        }
        [r ^ self.0[order(17)], l ^ self.0[order(16)]]
    }

    /// Bytes at the end that do not fill a block stay as they are.
    pub fn decrypt(&self, data: &mut [u8]) {
        for block in data.as_chunks_mut::<8>().0 {
            let n = u64::from_be_bytes(*block);
            let [l, r] = self.rounds([(n >> 32) as u32, n as u32], |i| 17 - i);
            *block = ((l as u64) << 32 | r as u64).to_be_bytes();
        }
    }
}

/// The cipher starts with the digits of pi behind the point.
fn pi() -> &'static [u32] {
    static PI: OnceLock<Vec<u32>> = OnceLock::new();
    PI.get_or_init(|| {
        // pi = 16 atan(1/5) - 4 atan(1/239), with a whole number in front and
        // two words more than needed
        let (a, b) = (arctangent(5), arctangent(239));
        let mut carry = 0i64;
        let mut out: Vec<u32> = (0..a.len())
            .rev()
            .map(|i| {
                let v = 16 * a[i] as i64 - 4 * b[i] as i64 + carry;
                carry = v >> 32;
                v as u32
            })
            .collect();
        out.reverse();
        out[1..=WORDS].to_vec()
    })
}

/// atan(1/x) as a fixed-point number, the highest word first
fn arctangent(x: u64) -> Vec<u32> {
    let divide = |n: &mut [u32], by: u64| {
        n.iter_mut().fold(0, |rest, w| {
            let v = rest << 32 | *w as u64;
            *w = (v / by) as u32;
            v % by
        });
    };
    let mut power = vec![0; WORDS + 3];
    power[0] = 1;
    divide(&mut power, x);
    let mut sum = power.clone();
    for k in 1.. {
        divide(&mut power, x * x);
        let mut term = power.clone();
        divide(&mut term, 2 * k + 1);
        if term.iter().all(|w| *w == 0) {
            break;
        }
        let mut carry = 0;
        for (s, t) in sum.iter_mut().zip(&term).rev() {
            let t = if k % 2 == 1 { -(*t as i64) } else { *t as i64 };
            let v = *s as i64 + t + carry;
            *s = v as u32;
            carry = v >> 32;
        }
    }
    sum
}

#[cfg(test)]
pub mod tests {
    use super::*;

    impl Blowfish {
        pub fn encrypt(&self, data: &mut [u8]) {
            for block in data.as_chunks_mut::<8>().0 {
                let n = u64::from_be_bytes(*block);
                let [l, r] = self.rounds([(n >> 32) as u32, n as u32], |i| i);
                *block = ((l as u64) << 32 | r as u64).to_be_bytes();
            }
        }
    }

    #[test]
    fn known_blocks_are_decrypted() {
        // First and last word of the published tables
        assert_eq!((pi()[0], pi()[WORDS - 1]), (0x243F_6A88, 0x3AC3_72E6));
        // Published test vectors: key, clear and encrypted
        for (key, clear, code) in [
            ([0; 8], [0; 8], 0x4EF9_9745_6198_DD78u64),
            ([0xFF; 8], [0xFF; 8], 0x5186_6FD5_B85E_CB8A),
            ([0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF], [0x11; 8], 0x61F9_C380_2281_B096),
        ] {
            let mut d = [&code.to_be_bytes()[..], b"end"].concat();
            Blowfish::new(&key).decrypt(&mut d);
            assert_eq!(d, [&clear[..], b"end"].concat());
        }
    }
}
