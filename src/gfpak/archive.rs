//! Game Freak's GFPAK archive. File names are only stored as hashes.

use crate::bytes::Bytes;
use crate::lz4;
use crate::switch::trpfs::hash_path;
use anyhow::{Context, Result, anyhow, bail, ensure};
use memmap2::Mmap;
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

pub struct Gfpak {
    map: Mmap,
    pub entries: Vec<Entry>,
    by_path: HashMap<u64, usize>,
}

pub struct Entry {
    /// Hash of the whole path
    pub path: u64,
    /// Hash of the folder, of the name inside it
    pub folder: u64,
    pub name: u64,
    packing: u16,
    size: usize,
    start: usize,
    packed: usize,
}

impl Entry {
    /// Length after unpacking
    pub fn size(&self) -> usize {
        self.size
    }
}

impl Gfpak {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).with_context(|| path.display().to_string())?;
        // SAFETY: read-only mapping of a game dump the viewer never writes to.
        let map = unsafe { Mmap::map(&file)? };
        let d: &[u8] = &map;
        ensure!(d.magic(b"GFLXPACK"), "no GFPAK archive");
        let (count, folders) = (d.u32_at(0x10)? as usize, d.u32_at(0x14)? as usize);
        let (infos, hashes) = (d.u64_at(0x18)? as usize, d.u64_at(0x20)? as usize);
        // Not reserved in advance, a damaged count would exhaust the memory.
        let mut entries = Vec::new();
        for i in 0..count {
            let e = infos + 24 * i;
            entries.push(Entry {
                path: d.u64_at(hashes + 8 * i)?,
                folder: 0,
                name: 0,
                packing: d.u16_at(e + 2)?,
                size: d.u32_at(e + 4)? as usize,
                packed: d.u32_at(e + 8)? as usize,
                start: d.u64_at(e + 16)? as usize,
            });
        }
        for f in 0..folders {
            let at = d.u64_at(0x28 + 8 * f)? as usize;
            for k in 0..d.u32_at(at + 8)? as usize {
                let e = at + 16 + 16 * k;
                let entry = entries.get_mut(d.u32_at(e + 8)? as usize).context("file index out of range")?;
                (entry.folder, entry.name) = (d.u64_at(at)?, d.u64_at(e)?);
            }
        }
        let by_path = entries.iter().enumerate().map(|(i, e)| (e.path, i)).collect();
        Ok(Self { map, entries, by_path })
    }

    pub fn find(&self, path: &str) -> Option<usize> {
        self.find_hash(hash_path(path))
    }

    pub fn find_hash(&self, path: u64) -> Option<usize> {
        self.by_path.get(&path).copied()
    }

    /// The first file with this name in any folder
    pub fn find_name(&self, name: &str) -> Option<usize> {
        let hash = hash_path(name);
        self.entries.iter().position(|e| e.name == hash)
    }

    /// At most the first `limit` bytes, enough to tell what a file is.
    pub fn head(&self, i: usize, limit: usize) -> Result<Vec<u8>> {
        let e = self.entries.get(i).context("file index")?;
        let raw = self.map.sub(e.start, e.packed)?;
        Ok(match e.packing {
            0 => raw[..limit.min(raw.len())].to_vec(),
            2 => lz4::start(raw, e.size.min(limit))?,
            _ => {
                let mut whole = self.read(i)?;
                whole.truncate(limit);
                whole
            }
        })
    }

    pub fn size(&self, i: usize) -> usize {
        self.entries.get(i).map_or(0, |e| e.size)
    }

    pub fn read(&self, i: usize) -> Result<Vec<u8>> {
        let e = self.entries.get(i).context("file index")?;
        let raw = self.map.sub(e.start, e.packed)?;
        match e.packing {
            0 => Ok(raw.to_vec()),
            1 => {
                let mut out = Vec::new();
                flate2::read::ZlibDecoder::new(raw).take(e.size as u64).read_to_end(&mut out)?;
                Ok(out)
            }
            2 => lz4::block(raw, e.size),
            3 => {
                let mut out = vec![0; e.size];
                oozextract::Extractor::new().read_from_slice(raw, &mut out).map_err(|e| anyhow!("Oodle: {e}"))?;
                Ok(out)
            }
            n => bail!("unknown packing {n}"),
        }
    }
}
