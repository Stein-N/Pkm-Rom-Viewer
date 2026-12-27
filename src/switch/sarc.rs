//! SARC archives with the layouts of menus. Their pictures share one BNTX file.

use super::bntx;
use crate::bytes::Bytes;
use crate::scene::Texture;
use anyhow::{Result, bail};

/// Contents of all files inside
fn files(d: &[u8]) -> Result<Vec<&[u8]>> {
    if !d.magic(b"SARC") {
        bail!("not a SARC archive");
    }
    let (data, table) = (d.u32_at(12)? as usize, d.u16_at(4)? as usize);
    (0..d.u16_at(table + 6)? as usize)
        .map(|i| {
            let e = table + 12 + 16 * i;
            let (start, end) = (d.u32_at(e + 8)? as usize, d.u32_at(e + 12)? as usize);
            d.sub(data.saturating_add(start), end.saturating_sub(start))
        })
        .collect()
}

/// Whether a menu is made for another language. They exist once per language,
/// and once without pictures of text.
pub fn is_foreign(path: &str) -> bool {
    let stem = path.trim_end_matches(".arc");
    ["_eng", "_fre", "_ita", "_kor", "_sch", "_tch", "_spa", "_jpn", "_ltm"].iter().any(|l| stem.ends_with(l))
}

pub fn has_pictures(d: &[u8]) -> bool {
    files(d).is_ok_and(|f| f.iter().any(|f| f.starts_with(b"BNTX")))
}

pub fn pictures(d: &[u8]) -> Result<Vec<Texture>> {
    let mut out = Vec::new();
    for file in files(d)?.into_iter().filter(|f| f.starts_with(b"BNTX")) {
        out.extend(bntx::load_visible(file)?);
    }
    if out.is_empty() {
        bail!("Das Menü enthält keine Bilder.");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_cut_out() {
        let mut d = b"SARC\x14\0\xFF\xFE\0\0\0\0\x30\0\0\0\0\x01\0\0SFAT\x0C\0\x01\0e\0\0\0".to_vec();
        d.extend([1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0]);
        d.extend(b"abc");
        assert_eq!(files(&d).unwrap(), [b"abc"]);
        assert!(!has_pictures(&d));
        d.truncate(49);
        assert!(files(&d).is_err());
    }
}
