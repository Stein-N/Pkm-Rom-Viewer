//! Games built on Koei Tecmo's Katana engine, like Pokémon Pokopia.

pub mod archive;
pub mod blowfish;
pub mod data;
pub mod g1m;
pub mod g1t;
pub mod g2a;
pub mod ka1a;
pub mod ktsr;
pub mod motions;
pub mod objects;
pub mod plans;
pub mod sounds;
pub mod source;
pub mod tables;
pub mod world;

/// Names only exist as these numbers, for files as well as for objects.
pub fn hash(name: &str) -> u32 {
    let step = |(sum, factor): (u32, u32), b: u8| {
        (sum.wrapping_add(factor.wrapping_mul(b as i8 as u32)), factor.wrapping_mul(31))
    };
    name.bytes().fold((0, 31), step).0
}

#[cfg(test)]
mod tests {
    #[test]
    fn hashes_match_the_game() {
        assert_eq!(super::hash("TypeInfo::Object::3D::Displayset::Model"), 0xD40B_3C8F);
        assert_eq!(super::hash("default"), 0x3057_221F);
        // Bytes above 127 count as negative numbers.
        assert_eq!(super::hash("CE1ResourceModel［BP04011_A02_NATURAL_TABLE00_00］"), 0x2CBB_1BAA);
    }
}
