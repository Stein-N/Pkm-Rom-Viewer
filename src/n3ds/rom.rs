//! Nintendo 3DS containers: CIA, CCI (`.3ds`) and CXI with their RomFS, and
//! Game Freak's GARC archives. Only decrypted dumps can be read.

use crate::bytes::Bytes;
use crate::nds::rom::{decompress, unpack_backwards};
use anyhow::{Context, Result, bail};
use memmap2::Mmap;
use std::borrow::Cow;
use std::fs::File;
use std::path::Path;

pub struct Rom {
    map: Mmap,
    /// Product code, e.g. `CTR-P-ECRA`.
    pub code: String,
    /// Title from the icon file.
    pub title: String,
    pub files: Vec<RomFile>,
}

pub struct RomFile {
    pub path: String,
    start: usize,
    len: usize,
}

const UNIT: usize = 0x200;

impl Rom {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        // SAFETY: read-only mapping of a ROM the viewer never writes to.
        let map = unsafe { Mmap::map(&file)? };
        let d: &[u8] = &map;
        let base = ncch_offset(d)?;
        let flags = d.u8_at(base + 0x188 + 7)?;
        if flags & 4 == 0 {
            bail!("Diese 3DS-ROM ist verschlüsselt. Bitte eine entschlüsselte Datei verwenden.");
        }
        let code = d.fixed_str(base + 0x150, 16)?;
        let title = exefs_title(d, base).unwrap_or_default();
        let romfs = base + d.u32_at(base + 0x1B0)? as usize * UNIT;
        let files = romfs_files(d, romfs).context("RomFS")?;
        Ok(Self { code, title, files, map })
    }

    pub fn data(&self, i: usize) -> &[u8] {
        self.files.get(i).and_then(|f| self.map.get(f.start..f.start + f.len)).unwrap_or(&[])
    }

    /// The picture in the menu of the console, 48 pixels wide
    pub fn icon(&self) -> Option<image::RgbaImage> {
        let d: &[u8] = &self.map;
        let (at, _) = exefs_file(d, ncch_offset(d).ok()?, "icon")?;
        if d.get(at..at + 4)? != b"SMDH" {
            return None;
        }
        let pixels = d.sub(at + 0x24C0, 48 * 48 * 2).ok()?;
        Some(image::RgbaImage::from_fn(48, 48, |x, y| {
            // Tiles of 8 x 8 pixels in Z-order
            let z = (0..3).fold(0, |z, b| z | (x >> b & 1) << (2 * b) | (y >> b & 1) << (2 * b + 1));
            let i = (y / 8 * 6 + x / 8) * 64 + z;
            let c = pixels.u16_at(i as usize * 2).unwrap_or(0) as u32;
            let part = |shift: u32, max: u32| ((c >> shift & max) * 255 / max) as u8;
            image::Rgba([part(11, 31), part(5, 63), part(0, 31), 255])
        }))
    }

    /// The main program, unpacked.
    pub fn program(&self) -> Result<Vec<u8>> {
        let d: &[u8] = &self.map;
        let base = ncch_offset(d)?;
        let (at, size) = exefs_file(d, base, ".code").context("no program")?;
        let code = d.sub(at, size)?;
        // The extended header says whether it is packed.
        if d.u8_at(base + 0x200 + 0x0D)? & 1 != 0 { unpack_backwards(code) } else { Ok(code.to_vec()) }
    }

    pub fn find(&self, path: &str) -> Option<usize> {
        self.files.iter().position(|f| f.path == path)
    }
}

/// Product code, or title id if the contents are encrypted, and whether the
/// file can be read.
pub fn identify(path: &Path) -> (String, bool) {
    let read = || -> Result<(String, bool)> {
        let file = File::open(path)?;
        // SAFETY: read-only mapping of a ROM the viewer never writes to.
        let map = unsafe { Mmap::map(&file)? };
        let d: &[u8] = &map;
        match ncch_offset(d) {
            Ok(base) => Ok((d.fixed_str(base + 0x150, 16)?, d.u8_at(base + 0x188 + 7)? & 4 != 0)),
            // The list of contents of a CIA is readable in any case.
            Err(_) => {
                let [certificates, ticket] = [d.u32_at(8)?, d.u32_at(12)?].map(|n| (n as usize).next_multiple_of(64));
                let id = d.sub(0x2040 + certificates + ticket + 0x18C, 8)?;
                Ok((id.iter().map(|b| format!("{b:02X}")).collect(), false))
            }
        }
    };
    read().unwrap_or_default()
}

/// Position of the main program partition.
fn ncch_offset(d: &[u8]) -> Result<usize> {
    if d.get(0x100..0x104) == Some(b"NCCH") {
        return Ok(0);
    }
    if d.get(0x100..0x104) == Some(b"NCSD") {
        return Ok(d.u32_at(0x120)? as usize * UNIT);
    }
    if d.u32_at(0)? == 0x2020 {
        let mut p = 0x2020usize.next_multiple_of(64);
        for i in 0..3 {
            p += (d.u32_at(8 + 4 * i)? as usize).next_multiple_of(64);
        }
        if d.get(p + 0x100..p + 0x104) == Some(b"NCCH") {
            return Ok(p);
        }
        bail!("Diese CIA ist verschlüsselt. Bitte eine entschlüsselte Datei verwenden.");
    }
    bail!("Keine 3DS-ROM")
}

/// Position and size of a system file.
fn exefs_file(d: &[u8], base: usize, name: &str) -> Option<(usize, usize)> {
    let exefs = base + d.u32_at(base + 0x1A0).ok()? as usize * UNIT;
    let entry = (0..10).map(|i| exefs + 16 * i).find(|&e| d.fixed_str(e, 8).is_ok_and(|n| n == name))?;
    Some((exefs + UNIT + d.u32_at(entry + 8).ok()? as usize, d.u32_at(entry + 12).ok()? as usize))
}

/// Reads the title from the SMDH icon, preferring German.
fn exefs_title(d: &[u8], base: usize) -> Option<String> {
    let (icon, _) = exefs_file(d, base, "icon")?;
    if d.get(icon..icon + 4)? != b"SMDH" {
        return None;
    }
    [3usize, 1, 0].iter().find_map(|lang| {
        let at = icon + 8 + 0x200 * lang;
        let units = (0..64).map_while(|i| d.u16_at(at + 2 * i).ok().filter(|&c| c != 0));
        let s = String::from_utf16_lossy(&units.collect::<Vec<_>>());
        (!s.trim().is_empty()).then(|| s.trim().to_owned())
    })
}

fn romfs_files(d: &[u8], base: usize) -> Result<Vec<RomFile>> {
    if d.get(base..base + 4) != Some(b"IVFC") {
        bail!("missing IVFC header");
    }
    let block = 1usize << d.u32_at(base + 0x4C)?.min(20);
    let level3 = base + (0x60 + d.u32_at(base + 8)? as usize).next_multiple_of(block);
    let word = |i: usize| d.u32_at(level3 + 4 * i).map(|v| v as usize);
    let dirs = d.sub(level3 + word(3)?, word(4)?)?;
    let meta = d.sub(level3 + word(7)?, word(8)?)?;
    let data = level3 + word(9)?;
    let name = |t: &[u8], at: usize, len: usize| -> Result<String> {
        let units = t.sub(at, len)?.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]]));
        Ok(String::from_utf16_lossy(&units.collect::<Vec<_>>()))
    };
    const NONE: u32 = u32::MAX;
    let mut files = Vec::new();
    let mut stack = vec![(0usize, String::new())];
    let mut steps = 0;
    while let Some((dir, prefix)) = stack.pop() {
        let mut f = dirs.u32_at(dir + 12)?;
        while f != NONE {
            let e = f as usize;
            let path = prefix.clone() + &name(meta, e + 32, meta.u32_at(e + 28)? as usize)?;
            let (start, len) = (data + meta.u64_at(e + 8)? as usize, meta.u64_at(e + 16)? as usize);
            if start + len <= d.len() {
                files.push(RomFile { path, start, len });
            }
            f = meta.u32_at(e + 4)?;
            steps += 1;
            if steps > 200_000 {
                bail!("file table is cyclic");
            }
        }
        let mut c = dirs.u32_at(dir + 8)?;
        while c != NONE {
            let e = c as usize;
            let n = name(dirs, e + 24, dirs.u32_at(e + 20)? as usize)?;
            stack.push((e, format!("{prefix}{n}/")));
            c = dirs.u32_at(e + 4)?;
            steps += 1;
            if steps > 200_000 {
                bail!("directory table is cyclic");
            }
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// Member table of a GARC archive.
pub struct Garc<'a> {
    data: &'a [u8],
    /// Position and size of the first (usually only) sub-file per member.
    pub members: Vec<(usize, usize)>,
}

impl<'a> Garc<'a> {
    pub fn parse(d: &'a [u8]) -> Result<Self> {
        if !d.magic(b"CRAG") {
            bail!("not a GARC");
        }
        let head = d.u32_at(4)? as usize;
        let body = d.u32_at(16)? as usize;
        let count = d.u16_at(head + 8)? as usize;
        let fatb = head + d.u32_at(head + 4)? as usize;
        let members = (0..count)
            .map(|i| {
                let e = fatb + 12 + d.u32_at(head + 12 + 4 * i)? as usize;
                if d.u32_at(e)? == 0 {
                    return Ok((0, 0));
                }
                Ok((body + d.u32_at(e + 4)? as usize, d.u32_at(e + 12)? as usize))
            })
            .collect::<Result<_>>()?;
        Ok(Self { data: d, members })
    }

    /// Unpacked contents of a member.
    pub fn get(&self, i: usize) -> Cow<'a, [u8]> {
        let raw = self.members.get(i).and_then(|&(o, n)| self.data.get(o..o + n)).unwrap_or(&[]);
        // Packed files name their size after the mark. Entries of a table may start with
        // the same byte, but packing never makes anything much longer.
        let size = raw.u32_at(0).map_or(0, |v| v as usize >> 8);
        if raw.len() > size + size / 8 + 16 { Cow::Borrowed(raw) } else { decompress(raw) }
    }
}

/// Splits Game Freak's two-letter containers ("PC", "MM", "GR", ...).
pub fn package(d: &[u8]) -> Option<(&str, Vec<&[u8]>)> {
    let magic = d.get(..2)?;
    if !magic.iter().all(u8::is_ascii_uppercase) {
        return None;
    }
    let n = d.u16_at(2).ok()? as usize;
    let at = |i: usize| d.u32_at(4 + 4 * i).ok().map(|v| v as usize);
    if n == 0 || n > 4096 || at(0)? < 8 + 4 * n - 4 {
        return None;
    }
    let parts = (0..n).map(|i| d.get(at(i)?..at(i + 1)?)).collect::<Option<_>>()?;
    Some((std::str::from_utf8(magic).ok()?, parts))
}

/// Visits all non-container files inside `d`, however deeply nested.
pub fn leaves<'a>(d: &'a [u8], out: &mut Vec<&'a [u8]>) {
    match package(d) {
        Some((_, parts)) => parts.into_iter().for_each(|p| leaves(p, out)),
        None if !d.is_empty() => out.push(d),
        None => {}
    }
}
