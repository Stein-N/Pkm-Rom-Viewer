//! SARC archives with the layouts of menus. All pictures of a layout are in one
//! texture file inside.

use crate::bytes::Bytes;
use crate::scene::Texture;
use crate::switch::bntx;
use anyhow::{Context, Result, ensure};

/// Name and data of every file
pub fn files(d: &[u8]) -> Result<Vec<(String, &[u8])>> {
    ensure!(d.magic(b"SARC"), "no SARC archive");
    let (table, data) = (d.u16_at(4)? as usize, d.u32_at(12)? as usize);
    ensure!(d.sub(table, 4)? == b"SFAT", "SARC without file table");
    let count = d.u16_at(table + 6)? as usize;
    let nodes = table + 12;
    let names = nodes + 16 * count + 8;
    (0..count)
        .map(|i| {
            let n = nodes + 16 * i;
            let at = names + 4 * (d.u32_at(n + 4)? & 0xFF_FFFF) as usize;
            let rest = d.get(at..).context("file name")?;
            let len = rest.iter().take(1024).position(|&b| b == 0).context("file name without end")?;
            let (start, end) = (d.u32_at(n + 8)? as usize, d.u32_at(n + 12)? as usize);
            let content = d.sub(data + start, end.checked_sub(start).context("file ends before it starts")?)?;
            Ok((String::from_utf8_lossy(&rest[..len]).into_owned(), content))
        })
        .collect()
}

/// Pictures of a layout. Their names end with a mark for the format.
pub fn textures(d: &[u8]) -> Result<Vec<Texture>> {
    let mut out = Vec::new();
    for (_, data) in files(d)?.iter().filter(|(_, d)| d.magic(b"BNTX")) {
        out.extend(bntx::load(data)?);
    }
    out.iter_mut().for_each(|t| t.name.truncate(plain_name(&t.name).len()));
    Ok(out)
}

/// Only the names of the pictures
pub fn texture_names(d: &[u8]) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for (_, data) in files(d)?.iter().filter(|(_, d)| d.magic(b"BNTX")) {
        out.extend(bntx::names(data)?.iter().map(|n| plain_name(n).to_owned()));
    }
    Ok(out)
}

fn plain_name(name: &str) -> &str {
    name.split_once('^').map_or(name, |n| n.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_have_names() {
        let mut d = b"SARC\x14\x00\xFE\xFF\0\0\0\0\x40\0\0\0\0\x01\0\0SFAT\x0C\0\x01\0\x65\0\0\0".to_vec();
        d.extend([1, 2, 3, 4, 0, 0, 0, 1, 0, 0, 0, 0, 3, 0, 0, 0]);
        d.extend(b"SFNT\x08\0\0\0a.b\0");
        d.resize(0x40, 0);
        d.extend(b"xyz");
        assert_eq!(files(&d).unwrap(), [("a.b".to_owned(), &b"xyz"[..])]);
        assert!(files(&d[..0x41]).is_err() && files(&d[..0x20]).is_err());
        assert_eq!(plain_name("item_0001^j"), "item_0001");
    }
}
