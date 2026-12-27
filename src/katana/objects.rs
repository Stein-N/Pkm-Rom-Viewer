//! Object databases: records with a type and named properties, which connect
//! models, textures and names.

use crate::bytes::Bytes;
use anyhow::{Result, ensure};

pub struct Object<'a> {
    pub id: u32,
    pub kind: u32,
    /// Type, count and name of every property
    fields: &'a [u8],
    values: &'a [u8],
}

impl Object<'_> {
    /// First value of a property that holds numbers of files or objects.
    pub fn link(&self, name: u32) -> Option<u32> {
        let mut at = 0;
        for f in self.fields.as_chunks::<12>().0 {
            let (kind, count) = (f.u32_at(0).ok()?, f.u32_at(4).ok()? as usize);
            if f.u32_at(8).ok()? == name {
                return (kind == 5 && count > 0).then(|| self.values.u32_at(at).ok())?.filter(|v| *v != 0);
            }
            let size = match kind {
                0 | 1 => 1,
                2 | 3 => 2,
                4 | 5 | 8 => 4,
                12 => 8,
                13 => 12,
                10 => 16,
                _ => return None,
            };
            at += size * count;
        }
        None
    }
}

/// Calls `f` for every object. Records in another form are left out.
pub fn each(d: &[u8], mut f: impl FnMut(Object)) -> Result<()> {
    ensure!(d.magic(b"_DOK"), "keine Objektdatenbank");
    let mut at = d.u32_at(8)? as usize;
    for _ in 0..d.u32_at(16)? {
        let size = d.u32_at(at + 8)? as usize;
        ensure!(size >= 24, "beschädigtes Objekt");
        let o = d.sub(at, size)?;
        let end = (o.u32_at(20)? as usize).saturating_mul(12).saturating_add(24);
        if end <= size {
            f(Object { id: o.u32_at(12)?, kind: o.u32_at(16)?, fields: &o[24..end], values: &o[end..] });
        }
        at += size.next_multiple_of(4);
    }
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A database of objects that only have links.
    pub fn database(objects: &[(u32, u32, &[(u32, u32)])]) -> Vec<u8> {
        let mut out = b"_DOK0000\x1c\0\0\0\x18\0\0\0".to_vec();
        out.extend((objects.len() as u32).to_le_bytes());
        out.extend([0; 8]);
        for (id, kind, links) in objects {
            out.extend(b"IDOK0000");
            let numbers = [24 + 16 * links.len() as u32, *id, *kind, links.len() as u32];
            let fields = links.iter().flat_map(|l| [5, 1, l.0]);
            numbers.into_iter().chain(fields).chain(links.iter().map(|l| l.1)).for_each(|n| out.extend(n.to_le_bytes()));
        }
        out
    }

    #[test]
    fn links_are_found_by_name() {
        let mut found = Vec::new();
        each(&database(&[(1, 2, &[(10, 7), (11, 8)]), (3, 4, &[(10, 0)])]), |o| found.push((o.id, o.link(11), o.link(10)))).unwrap();
        assert_eq!(found, [(1, Some(8), Some(7)), (3, None, None)]);
        assert!(each(b"_DOK0000\x1c\0\0\0\x18\0\0\0\x01\0\0\0", |_| {}).is_err());
    }
}
