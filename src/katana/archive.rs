//! The archive: `*.rdb` lists all files by the hash of their name, `*.rdx`
//! the containers `*.fdata` they are in.

use crate::bytes::Bytes;
use anyhow::{Context, Result, bail, ensure};
use memmap2::Mmap;
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Kinds of files
pub const MODEL: u32 = 0x563B_DEF1;
pub const TEXTURE: u32 = 0xAFBE_C60C;
pub const OBJECTS: u32 = 0x20A6_A0BB;
pub const SOUNDS: u32 = 0xBBD3_9F2D;

const HEAD: usize = 48;
/// Larger files do not occur; protects against damaged sizes.
const LARGEST: usize = 1 << 30;

struct Entry {
    kind: u32,
    container: usize,
    offset: usize,
}

pub struct Archive {
    containers: Vec<Mmap>,
    entries: HashMap<u32, Entry>,
}

impl Archive {
    /// Directory of the archive inside a game directory or its `romfs`.
    pub fn find(dir: &Path) -> Option<PathBuf> {
        ["base/romfs", "romfs", ""].iter().find_map(|sub| {
            let list = std::fs::read_dir(dir.join(sub).join("motor_asset_re")).ok()?;
            list.flatten().map(|e| e.path()).find(|p| p.join("root.rdb").is_file())
        })
    }

    pub fn open(dir: &Path) -> Result<Self> {
        // Additions to the game are in folders of their own.
        let mut paths: HashMap<String, PathBuf> = HashMap::new();
        let mut folders = vec![dir.to_path_buf()];
        folders.extend(std::fs::read_dir(dir)?.flatten().map(|e| e.path()).filter(|p| p.is_dir()));
        for e in folders.iter().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten() {
            paths.insert(e.file_name().to_string_lossy().to_lowercase(), e.path());
        }
        let mut out = Self { containers: Vec::new(), entries: HashMap::new() };
        let mut open: HashMap<String, Option<usize>> = HashMap::new();
        for name in ["root", "system"] {
            let Ok(list) = std::fs::read(dir.join(name).with_extension("rdb")) else { continue };
            let index = std::fs::read(dir.join(name).with_extension("rdx")).with_context(|| format!("{name}.rdx"))?;
            for place in read_list(&list, &index).with_context(|| format!("{name}.rdb"))? {
                let number = open.entry(place.file).or_insert_with_key(|file| {
                    // Parts of the game that were not extracted stay out.
                    let file = File::open(paths.get(file)?).ok()?;
                    // SAFETY: read-only mapping of a game dump the viewer never writes to.
                    out.containers.push(unsafe { Mmap::map(&file).ok()? });
                    Some(out.containers.len() - 1)
                });
                if let Some(container) = *number {
                    out.entries.insert(place.id, Entry { kind: place.kind, container, offset: place.offset });
                }
            }
        }
        ensure!(!out.entries.is_empty(), "Im Archiv wurden keine Dateien gefunden");
        Ok(out)
    }

    pub fn of_kind(&self, kind: u32) -> Vec<u32> {
        self.entries.iter().filter(|(_, e)| e.kind == kind).map(|(id, _)| *id).collect()
    }

    pub fn contains(&self, id: u32) -> bool {
        self.entries.contains_key(&id)
    }

    /// Content of a file as it is stored, its size and whether it is packed
    fn stored(&self, id: u32) -> Result<(&[u8], usize, bool)> {
        let e = self.entries.get(&id).with_context(|| format!("Datei {id:08x} fehlt im Archiv"))?;
        let d = self.containers[e.container].get(e.offset..).context("offset")?;
        ensure!(d.magic(b"IDRK") && d.u32_at(36)? == id, "Datei {id:08x}: falscher Eintrag");
        let (total, packed, size) = (d.u64_at(8)? as usize, d.u64_at(16)? as usize, d.u64_at(24)? as usize);
        ensure!(total >= HEAD && packed <= total - HEAD && size <= LARGEST, "Datei {id:08x}: unplausible Größe");
        let data = d.sub(total - packed, packed)?;
        match d.u32_at(44)? {
            0 => Ok((data, size, false)),
            0x40_0000 => Ok((data, size, true)),
            f => bail!("Datei {id:08x}: unbekannte Kompression {f:#x}"),
        }
    }

    pub fn read(&self, id: u32) -> Result<Vec<u8>> {
        let (data, size, packed) = self.stored(id)?;
        if packed { inflate(data, size) } else { Ok(data.to_vec()) }
    }

    /// A file that is not packed, for those too large to copy.
    pub fn view(&self, id: u32) -> Result<&[u8]> {
        let (data, _, packed) = self.stored(id)?;
        ensure!(!packed, "Datei {id:08x} ist gepackt");
        Ok(data)
    }
}

/// Packed blocks, each with its size and eight more bytes in front.
fn inflate(d: &[u8], size: usize) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(size);
    let mut at = 0;
    while out.len() < size {
        let n = d.u16_at(at)? as usize;
        let before = out.len();
        flate2::read::ZlibDecoder::new(d.sub(at + 10, n)?).take((size - before) as u64).read_to_end(&mut out)?;
        ensure!(out.len() > before, "leerer Block");
        at += 10 + n;
    }
    Ok(out)
}

struct Place {
    id: u32,
    kind: u32,
    file: String,
    offset: usize,
}

fn read_list(list: &[u8], index: &[u8]) -> Result<Vec<Place>> {
    ensure!(list.magic(b"_DRK"), "kein Verzeichnis");
    let containers: HashMap<u16, u32> =
        index.as_chunks::<8>().0.iter().map(|c| Ok((c.u16_at(0)?, c.u32_at(4)?))).collect::<Result<_>>()?;
    let mut at = list.u32_at(8)? as usize;
    let mut out = Vec::new();
    for _ in 0..list.u32_at(16)? {
        at = at.next_multiple_of(4);
        let e = list.get(at..).context("entry")?;
        ensure!(e.magic(b"IDRK"), "beschädigter Eintrag");
        let (total, tail) = (e.u64_at(8)? as usize, e.u64_at(16)? as usize);
        ensure!(total >= HEAD && tail <= total - HEAD, "beschädigter Eintrag");
        let (id, kind) = (e.u32_at(36)?, e.u32_at(40)?);
        let place = e.sub(total - tail, tail)?;
        // Large files have no container but a file of their own.
        let (offset, number) = match (place.u16_at(0)?, tail) {
            (0x0401, 13) => (place.u32_at(2)? as usize, place.u16_at(10)?),
            // The first bit marks the longer form.
            (0x0401, 17) => ((place.u32_at(2)? as usize & 0x7FFF_FFFF) << 32 | place.u32_at(6)? as usize, place.u16_at(14)?),
            _ => (0, u16::MAX),
        };
        at += total;
        let file = match containers.get(&number) {
            Some(c) => format!("0x{c:08x}.fdata"),
            None => format!("0x{id:08x}.file"),
        };
        out.push(Place { id, kind, file, offset });
    }
    Ok(out)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Write;

    /// Header, place in the container and data of one file
    pub fn record(id: u32, kind: u32, flags: u32, size: usize, data: &[u8]) -> Vec<u8> {
        let mut out = b"IDRK0000".to_vec();
        for n in [HEAD + data.len(), data.len(), size] {
            out.extend((n as u64).to_le_bytes());
        }
        [0, id, kind, flags].iter().for_each(|n| out.extend(n.to_le_bytes()));
        out.extend(data);
        out
    }

    /// Writes an archive with a single container.
    pub fn write(dir: &Path, files: &[(u32, u32, &[u8])]) {
        std::fs::create_dir_all(dir.join("MountPoint_1")).unwrap();
        let mut list = [&b"_DRK0000"[..], &32u32.to_le_bytes(), &24u32.to_le_bytes(), &(files.len() as u32).to_le_bytes(), &[0; 12]].concat();
        let mut container = b"PDRK0000\x10\0\0\0\0\0\0\0".to_vec();
        for (id, kind, data) in files {
            list.resize(list.len().next_multiple_of(4), 0);
            let mut place = vec![1, 4];
            place.extend((container.len() as u32).to_le_bytes());
            place.extend([0, 0, 0, 0, 7, 0, 0]);
            list.extend(record(*id, *kind, 0, data.len(), &place));
            let mut packed = Vec::new();
            for block in data.chunks(100) {
                let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
                z.write_all(block).unwrap();
                let z = z.finish().unwrap();
                packed.extend((z.len() as u16).to_le_bytes());
                packed.extend([0; 8]);
                packed.extend(z);
            }
            container.extend(record(*id, *kind, 0x40_0000, data.len(), &packed));
            container.resize(container.len().next_multiple_of(16), 0);
        }
        std::fs::write(dir.join("root.rdb"), list).unwrap();
        std::fs::write(dir.join("root.rdx"), [7, 0, 1, 0xFF, 0xEF, 0xBE, 0xAD, 0xDE]).unwrap();
        std::fs::write(dir.join("MountPoint_1/0xdeadbeef.fdata"), container).unwrap();
    }

    #[test]
    fn files_are_found_and_unpacked() {
        let dir = std::env::temp_dir().join(format!("pkm-katana-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let long: Vec<u8> = (0..250).collect();
        write(&dir, &[(1, MODEL, b"abc"), (2, TEXTURE, &long)]);
        let a = Archive::open(&dir).unwrap();
        assert_eq!((a.read(1).unwrap(), a.read(2).unwrap()), (b"abc".to_vec(), long));
        assert_eq!((a.of_kind(TEXTURE), a.contains(3), a.read(3).is_err()), (vec![2], false, true));
        drop(a);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn damaged_blocks_are_errors() {
        assert!(inflate(&[5, 0, 1], 10).is_err());
        assert!(inflate(&[0; 40], 10).is_err());
        assert!(read_list(b"_DRK0000\x20\0\0\0\x18\0\0\0\x01\0\0\0", &[]).is_err());
    }
}
