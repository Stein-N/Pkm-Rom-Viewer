//! SARC archives with the layouts of menus. Their pictures share one BNTX file.

use super::bntx;
use crate::bytes::Bytes;
use crate::scene::Texture;
use anyhow::{Result, bail};

/// Name and content of all files inside. Names that cannot be read are empty.
pub fn files(d: &[u8]) -> Result<Vec<(String, &[u8])>> {
    if !d.magic(b"SARC") {
        bail!("not a SARC archive");
    }
    let (data, table) = (d.u32_at(12)? as usize, d.u16_at(4)? as usize);
    let count = d.u16_at(table + 6)? as usize;
    let names = table + 12 + 16 * count + 8;
    (0..count)
        .map(|i| {
            let e = table + 12 + 16 * i;
            let (start, end) = (d.u32_at(e + 8)? as usize, d.u32_at(e + 12)? as usize);
            let name = d.get(names + 4 * (d.u32_at(e + 4)? & 0xFF_FFFF) as usize..).unwrap_or_default();
            let len = name.iter().take(1024).position(|b| *b == 0).unwrap_or(0);
            let content = d.sub(data.saturating_add(start), end.saturating_sub(start))?;
            Ok((String::from_utf8_lossy(&name[..len]).into_owned(), content))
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
    files(d).is_ok_and(|f| f.iter().any(|f| f.1.starts_with(b"BNTX")))
}

pub fn pictures(d: &[u8]) -> Result<Vec<Texture>> {
    let mut out = Vec::new();
    for (_, file) in files(d)?.into_iter().filter(|f| f.1.starts_with(b"BNTX")) {
        out.extend(bntx::load(file)?);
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
        assert_eq!(files(&d).unwrap(), [(String::new(), &b"abc"[..])]);
        assert!(!has_pictures(&d));
        d.truncate(49);
        assert!(files(&d).is_err());
    }
}
