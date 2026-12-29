//! Colors as they are stored (sRGB) and as amounts of light.

use std::sync::LazyLock;

pub fn to_light(v: f32) -> f32 {
    if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

pub fn to_srgb(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// Light of a stored byte
pub fn decode_srgb(v: u8) -> f32 {
    static LIGHT: LazyLock<[f32; 256]> = LazyLock::new(|| std::array::from_fn(|i| to_light(i as f32 / 255.0)));
    LIGHT[v as usize]
}

fn byte(v: f32) -> u8 {
    (to_srgb(v) * 255.0 + 0.5) as u8
}

/// Stored byte of an amount of light. Pictures have millions of them, so only
/// the borders between the bytes are calculated.
pub fn encode_srgb(v: f32) -> u8 {
    const STEPS: usize = 4096;
    /// Smallest value of each byte, and the byte at the start of each step
    struct Table {
        least: [f32; 256],
        start: [u8; STEPS + 1],
    }
    static TABLE: LazyLock<Table> = LazyLock::new(|| Table {
        least: std::array::from_fn(|k| {
            // Positive numbers are in the order of their bits.
            let (mut lo, mut hi) = (0, 1f32.to_bits());
            while lo < hi {
                let middle = lo + (hi - lo) / 2;
                if usize::from(byte(f32::from_bits(middle))) >= k { hi = middle } else { lo = middle + 1 }
            }
            f32::from_bits(lo)
        }),
        start: std::array::from_fn(|i| byte(i as f32 / STEPS as f32)),
    });
    let v = v.clamp(0.0, 1.0);
    let mut k = usize::from(TABLE.start[(v * STEPS as f32) as usize]);
    while TABLE.least.get(k + 1).is_some_and(|l| *l <= v) {
        k += 1;
    }
    k as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_give_what_the_formula_gives() {
        assert!((0..=255).all(|v| encode_srgb(decode_srgb(v)) == v));
        assert_eq!([encode_srgb(-1.0), encode_srgb(2.0), encode_srgb(f32::NAN)], [0, 255, byte(f32::NAN)]);
        // Every value takes a while, so only some of them
        assert!((0..=1f32.to_bits()).step_by(1009).map(f32::from_bits).all(|v| encode_srgb(v) == byte(v)));
    }

    #[test]
    #[ignore = "takes half a minute"]
    fn tables_are_exact_everywhere() {
        use rayon::prelude::*;
        let wrong = (0..=1f32.to_bits()).into_par_iter().filter(|b| encode_srgb(f32::from_bits(*b)) != byte(f32::from_bits(*b))).count();
        assert_eq!(wrong, 0);
    }
}
