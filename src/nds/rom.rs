//! NDS file system, NARC archives, LZ compression and simple containers.

use super::roles;
use crate::bytes::Bytes;
use anyhow::{Context, Result, bail};
use memmap2::Mmap;
use std::borrow::Cow;
use std::fs::File;
use std::path::Path;

pub struct Rom {
    map: Mmap,
    pub title: String,
    pub code: String,
    pub files: Vec<RomFile>,
}

pub struct RomFile {
    pub path: String,
    /// Path of the archive with the same purpose in the game that the tables of
    /// the program are made for
    pub role: String,
    start: usize,
    end: usize,
}

impl Rom {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        // SAFETY: read-only mapping of a ROM the viewer never writes to.
        let map = unsafe { Mmap::map(&file)? };
        let d: &[u8] = &map;
        if d.len() < 0x200 {
            bail!("file is too small to be an NDS ROM");
        }
        let title = d.fixed_str(0, 12)?;
        let code = d.fixed_str(12, 4)?;
        let (fnt, fat) = (d.u32_at(0x40)? as usize, d.u32_at(0x48)? as usize);
        let count = d.u32_at(0x4C)? as usize / 8;
        let mut files = Vec::new();
        let mut stack = vec![(0xF000usize, String::new())];
        let mut visited = 0;
        while let Some((dir, prefix)) = stack.pop() {
            visited += 1;
            if visited > 4096 {
                bail!("file name table is cyclic");
            }
            let entry = fnt + (dir & 0xFFF) * 8;
            let mut p = fnt + d.u32_at(entry)? as usize;
            let mut id = d.u16_at(entry + 4)? as usize;
            loop {
                let len = d.u8_at(p)?;
                if len == 0 {
                    break;
                }
                let n = (len & 0x7F) as usize;
                let name = d.fixed_str(p + 1, n)?;
                p += 1 + n;
                if len & 0x80 != 0 {
                    stack.push((d.u16_at(p)? as usize, format!("{prefix}{name}/")));
                    p += 2;
                } else {
                    if id < count {
                        let start = d.u32_at(fat + id * 8)? as usize;
                        let end = d.u32_at(fat + id * 8 + 4)? as usize;
                        if start <= end && end <= d.len() {
                            let path = format!("{prefix}{name}");
                            files.push(RomFile { role: roles::of(&code, &path), path, start, end });
                        }
                    }
                    id += 1;
                }
            }
        }
        if files.is_empty() {
            bail!("no files found; not an NDS ROM?");
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(Self { title, code, files, map })
    }

    /// File with a purpose, see `roles`
    pub fn find_role(&self, role: &str) -> Option<usize> {
        self.files.iter().position(|f| f.role == role)
    }

    pub fn data(&self, i: usize) -> &[u8] {
        self.files.get(i).map_or(&[], |f| &self.map[f.start..f.end])
    }
}

impl Rom {
    /// The picture in the menu of the console, 32 pixels wide
    pub fn icon(&self) -> Option<image::RgbaImage> {
        let at = self.map.u32_at(0x68).ok().filter(|&at| at != 0)? as usize;
        let (tiles, colors) = (self.map.sub(at + 0x20, 0x200).ok()?, self.map.sub(at + 0x220, 0x20).ok()?);
        Some(image::RgbaImage::from_fn(32, 32, |x, y| {
            let i = ((y / 8 * 4 + x / 8) * 64 + y % 8 * 8 + x % 8) as usize;
            let c = tiles[i / 2] >> (i % 2 * 4) & 15;
            let rgb = colors.u16_at(c as usize * 2).unwrap_or(0);
            let part = |shift: u32| ((rgb >> shift & 31) * 255 / 31) as u8;
            image::Rgba([part(0), part(5), part(10), if c == 0 { 0 } else { 255 }])
        }))
    }

    /// Address of the main program in memory
    pub fn program_base(&self) -> u32 {
        self.map.u32_at(0x28).unwrap_or(0)
    }

    /// Parts of the program that are loaded when needed, unpacked. Several share
    /// the same place in memory.
    pub fn overlays(&self) -> Vec<Overlay> {
        let (Ok(at), Ok(size), Ok(fat)) = (self.map.u32_at(0x50), self.map.u32_at(0x54), self.map.u32_at(0x48)) else { return Vec::new() };
        let read = |i: usize| -> Result<Overlay> {
            let e = self.map.sub(at as usize + 32 * i, 32)?;
            let entry = fat as usize + 8 * e.u32_at(24)? as usize;
            let d = self.map.get(self.map.u32_at(entry)? as usize..self.map.u32_at(entry + 4)? as usize).context("overlay")?;
            let packed = e.u32_at(28)?;
            let data = if packed >> 24 & 1 != 0 { unpack_backwards(d.get(..(packed & 0xFF_FFFF) as usize).context("overlay")?)? } else { d.to_vec() };
            Ok(Overlay { address: e.u32_at(4)?, data })
        };
        (0..(size as usize / 32).min(1024)).filter_map(|i| read(i).ok()).collect()
    }

    /// The main program, unpacked.
    pub fn program(&self) -> Result<Vec<u8>> {
        let (at, base, size) = (self.map.u32_at(0x20)?, self.map.u32_at(0x28)?, self.map.u32_at(0x2C)?);
        let d = self.map.sub(at as usize, size as usize)?;
        // Marks the end of a list of addresses in the start-up code.
        const MARK: [u8; 8] = [0x21, 0x06, 0xC0, 0xDE, 0xDE, 0xC0, 0x06, 0x21];
        let mark = d.windows(8).position(|w| w == MARK || w[..4] == MARK[4..] && w[4..] == MARK[..4]);
        let end = match mark.and_then(|m| d.u32_at(m.checked_sub(8)?).ok()) {
            Some(end) if end > base => (end - base) as usize,
            _ => return Ok(d.to_vec()),
        };
        unpack_backwards(d.get(..end).context("program")?)
    }
}

pub struct Overlay {
    pub address: u32,
    pub data: Vec<u8>,
}

/// Unpacks code, which is stored so that it can be unpacked in place, from
/// its end to its start.
pub fn unpack_backwards(d: &[u8]) -> Result<Vec<u8>> {
    let foot = d.len().checked_sub(8).context("packed code")?;
    let (head, extra) = (d.u32_at(foot)?, d.u32_at(foot + 4)? as usize);
    if extra == 0 || extra > 32 << 20 {
        return Ok(d.to_vec());
    }
    let stop = d.len().checked_sub(head as usize & 0xFF_FFFF).context("packed code")?;
    let mut from = d.len().checked_sub(head as usize >> 24).context("packed code")?;
    let mut out = d.to_vec();
    out.resize(d.len() + extra, 0);
    let mut to = out.len();
    let mut take = |out: &[u8]| -> Result<usize> {
        from = from.checked_sub(1).filter(|f| *f >= stop).context("packed code ends early")?;
        Ok(out[from] as usize)
    };
    while to > stop {
        let Ok(flags) = take(&out) else { break };
        for bit in (0..8).rev() {
            if to <= stop {
                break;
            }
            if flags >> bit & 1 == 0 {
                let Ok(b) = take(&out) else { break };
                to -= 1;
                out[to] = b as u8;
                continue;
            }
            let (Ok(high), Ok(low)) = (take(&out), take(&out)) else { break };
            let back = ((high & 15) << 8 | low) + 3;
            for _ in 0..(high >> 4) + 3 {
                to = to.checked_sub(1).context("packed code")?;
                out[to] = *out.get(to + back).context("packed code")?;
            }
        }
    }
    Ok(out)
}

/// Splits a NARC into its member files.
pub fn narc(d: &[u8]) -> Result<Vec<&[u8]>> {
    if !d.magic(b"NARC") {
        bail!("not a NARC");
    }
    let btaf = d.u16_at(12)? as usize;
    let count = d.u32_at(btaf + 8)? as usize;
    let btnf = btaf + d.u32_at(btaf + 4)? as usize;
    let gmif = btnf + d.u32_at(btnf + 4)? as usize + 8;
    (0..count)
        .map(|i| {
            let e = btaf + 12 + 8 * i;
            let (a, b) = (d.u32_at(e)? as usize, d.u32_at(e + 4)? as usize);
            d.get(gmif + a..gmif + b).context("NARC member out of range")
        })
        .collect()
}

/// Unpacks LZ10/LZ11 data; anything else is passed through unchanged.
pub fn decompress(d: &[u8]) -> Cow<'_, [u8]> {
    match d.first() {
        Some(0x10 | 0x11) => lz(d).map_or(Cow::Borrowed(d), Cow::Owned),
        _ => Cow::Borrowed(d),
    }
}

fn lz(d: &[u8]) -> Option<Vec<u8>> {
    let ext = d[0] == 0x11;
    let size = (d.u32_at(0).ok()? >> 8) as usize;
    if size == 0 || size > 32 << 20 {
        return None;
    }
    let mut out = Vec::with_capacity(size);
    let mut p = 4;
    while out.len() < size {
        let flags = *d.get(p)?;
        p += 1;
        // Eight plain bytes in a row
        if flags == 0 && size - out.len() >= 8 {
            out.extend_from_slice(d.get(p..p + 8)?);
            p += 8;
            continue;
        }
        for bit in (0..8).rev() {
            if out.len() >= size {
                break;
            }
            let mut next = || {
                let b = d.get(p).copied();
                p += 1;
                b.map(usize::from)
            };
            let a = next()?;
            if flags >> bit & 1 == 0 {
                out.push(a as u8);
                continue;
            }
            let (len, hi) = match (ext, a >> 4) {
                (false, n) => (n + 3, a),
                (true, 0) => {
                    let b = next()?;
                    (((a & 15) << 4 | b >> 4) + 0x11, b)
                }
                (true, 1) => {
                    let (b, c) = (next()?, next()?);
                    (((a & 15) << 12 | b << 4 | c >> 4) + 0x111, c)
                }
                (true, n) => (n + 1, a),
            };
            let back = ((hi & 15) << 8 | next()?) + 1;
            let start = out.len().checked_sub(back)?;
            let left = size - out.len();
            repeat(&mut out, start, len.min(left));
        }
    }
    Some(out)
}

/// Appends `len` bytes from `start` on, which may reach into what is appended.
pub fn repeat(out: &mut Vec<u8>, start: usize, len: usize) {
    let mut left = len;
    // What is there doubles with every step.
    while left > 0 {
        let n = left.min(out.len() - start);
        out.extend_from_within(start..start + n);
        left -= n;
    }
}

const NITRO: [&[u8; 4]; 8] =
    [b"BMD0", b"BTX0", b"BCA0", b"BTA0", b"BTP0", b"BMA0", b"BVA0", b"NARC"];

pub fn is_nitro(d: &[u8]) -> bool {
    NITRO.iter().any(|m| d.magic(*m))
}

/// Finds Nitro files inside Game Freak's small containers (maps, buildings).
pub fn embedded(d: &[u8]) -> Vec<&[u8]> {
    if is_nitro(d) {
        return vec![d];
    }
    let mut out = Vec::new();
    let mut p = 0;
    while p + 16 <= d.len() {
        if d[p] == b'B' && is_nitro(&d[p..]) && d[p + 4..p + 6] == [0xFF, 0xFE] {
            let size = d.u32_at(p + 8).unwrap_or(0) as usize;
            if size >= 16 && p + size <= d.len() {
                out.push(&d[p..p + size]);
                p += size.next_multiple_of(4);
                continue;
            }
        }
        p += 4;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "abc" over and over
    fn abc(len: usize) -> Vec<u8> {
        b"abc".iter().copied().cycle().take(len).collect()
    }

    #[test]
    fn matches_of_every_form_are_unpacked() {
        // Three plain bytes and what repeats them, up to three bytes back
        for (kind, code, len) in [
            (0x10, &[0x60, 2][..], 9),
            (0x11, &[0x80, 2], 9),
            (0x11, &[0x00, 0x50, 2], 0x11 + 5),
            (0x11, &[0x10, 0x00, 0x10, 2], 0x111 + 1),
        ] {
            let size = (3 + len + 2) as u16;
            let mut d = vec![kind, size as u8, (size >> 8) as u8, 0, 0b0001_0000];
            d.extend(b"abc");
            d.extend(code);
            d.extend(b"xy");
            let mut plain = abc(3 + len);
            plain.extend(b"xy");
            assert_eq!(decompress(&d), plain, "{code:x?}");
            // Without its end it is no packed data.
            assert!(matches!(decompress(&d[..d.len() - 1]), Cow::Borrowed(_)));
        }
    }

    #[test]
    fn plain_bytes_and_damaged_data() {
        assert_eq!(decompress(b"\x10\x09\0\0\x0012345678\x009"), &b"123456789"[..]);
        assert_eq!(decompress(b"text"), &b"text"[..]);
        // Reaches back to before the start
        let d = [0x10, 9, 0, 0, 0b0100_0000, b'a', 0x50, 1];
        assert_eq!(decompress(&d), &d[..]);
    }

    #[test]
    fn code_is_unpacked_from_its_end() {
        // The part in front is not packed. The rest is read from the end: flags, "cba" and
        // what repeats them 18 times.
        let mut d = b"xy\x00\xF0abc\x10".to_vec();
        d.extend((8u32 << 24 | 14).to_le_bytes());
        d.extend(7u32.to_le_bytes());
        let mut plain = b"xy".to_vec();
        plain.extend(abc(21));
        assert_eq!(unpack_backwards(&d).unwrap(), plain);
        // Nothing to add means that it is not packed.
        let foot = d.len() - 4;
        d[foot] = 0;
        assert_eq!(unpack_backwards(&d).unwrap(), d);
        // More packed bytes than there are
        (d[foot], d[foot - 4]) = (7, 200);
        assert!(unpack_backwards(&d).is_err() && unpack_backwards(&[0; 4]).is_err());
    }
}
