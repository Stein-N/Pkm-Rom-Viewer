//! Tables and texts of the game: a numbered list of files in `LD_C0_R.BIN`
//! with the index `LI_C0_R.IDX`.

use crate::bytes::Bytes;
use anyhow::{Context, Result, ensure};
use memmap2::Mmap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

const LARGEST: u64 = 1 << 28;
/// Where the rows of a table start
const ROWS: usize = 0x40;

pub struct Tables {
    index: Vec<u8>,
    data: Mmap,
}

impl Tables {
    pub fn open(romfs: &Path) -> Result<Self> {
        let index = std::fs::read(romfs.join("LI_C0_R.IDX")).context("LI_C0_R.IDX")?;
        let file = File::open(romfs.join("LD_C0_R.BIN")).context("LD_C0_R.BIN")?;
        // SAFETY: read-only mapping of a game dump the viewer never writes to.
        Ok(Self { index, data: unsafe { Mmap::map(&file)? } })
    }

    pub fn count(&self) -> usize {
        self.index.len() / 32
    }

    /// Size of a file when it is unpacked
    pub fn size(&self, i: usize) -> Option<usize> {
        self.index.u64_at(i * 32 + 8).ok().map(|n| n as usize)
    }

    pub fn read(&self, i: usize) -> Result<Vec<u8>> {
        self.start(i, usize::MAX)
    }

    /// At least the first `wanted` bytes, or the whole file if it is shorter.
    pub fn start(&self, i: usize, wanted: usize) -> Result<Vec<u8>> {
        let e = self.index.sub(i * 32, 32)?;
        let (at, size, packed) = (e.u64_at(0)? as usize, e.u64_at(8)?, e.u64_at(16)? as usize);
        ensure!(size <= LARGEST, "unplausible Größe");
        if e.u64_at(24)? == 0 {
            return Ok(self.data.sub(at, (size as usize).min(wanted))?.to_vec());
        }
        let d = self.data.sub(at, packed)?;
        let blocks = d.u32_at(4)? as usize;
        let mut at = blocks.saturating_mul(4).saturating_add(12).next_multiple_of(128);
        let mut out = Vec::new();
        for k in 0..blocks {
            if out.len() >= wanted {
                break;
            }
            let length = d.u32_at(12 + 4 * k)? as usize;
            let block = d.sub(at, length)?;
            let most = size.saturating_sub(out.len() as u64);
            let inner = block.u32_at(0).ok().and_then(|n| block.get(4..4 + n as usize)).unwrap_or(&[]);
            let mut plain = Vec::new();
            // Blocks that did not get smaller are stored as they are.
            match flate2::read::ZlibDecoder::new(inner).take(most).read_to_end(&mut plain) {
                Ok(n) if n > 0 => out.extend(plain),
                _ if length as u64 <= most => out.extend(block),
                e => _ = e?,
            }
            at = (at + length).next_multiple_of(128);
        }
        Ok(out)
    }

    /// One column of texts from a table with `cells` cells of four bytes in
    /// each row.
    pub fn texts(&self, i: usize, cells: usize, column: usize) -> Result<Vec<String>> {
        texts(&self.read(i)?, cells, column)
    }
}

fn texts(d: &[u8], cells: usize, column: usize) -> Result<Vec<String>> {
    let rows = d.u32_at(0)? as usize;
    ensure!(rows.saturating_mul(4 * cells).saturating_add(ROWS) <= d.len(), "andere Tabelle als erwartet");
    let text = |row: usize| {
        // Cells hold the distance to their text.
        let cell = ROWS + 4 * (row * cells + column);
        let rest = d.get(cell + d.u32_at(cell)? as usize..).unwrap_or(&[]);
        Ok(String::from_utf8_lossy(rest.split(|b| *b == 0).next().unwrap_or(&[])).into_owned())
    };
    (0..rows).map(text).collect()
}

/// Removes control codes and the readings of Japanese characters.
pub fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, tail)) = rest.split_once('<') {
        out += before;
        let (code, after) = tail.split_once('>').unwrap_or((tail, ""));
        // "<水力:すいりょく>"
        if let Some((word, _)) = code.split_once(':') {
            out += word;
        }
        rest = after;
    }
    (out + rest).trim().to_owned()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Writes the files as they are, by their number.
    pub fn write(romfs: &Path, files: &[(usize, Vec<u8>)]) {
        let count = files.iter().map(|f| f.0 + 1).max().unwrap_or(0);
        let (mut index, mut data) = (vec![0u8; count * 32], Vec::new());
        for (i, d) in files {
            index[i * 32..i * 32 + 8].copy_from_slice(&(data.len() as u64).to_le_bytes());
            index[i * 32 + 8..i * 32 + 16].copy_from_slice(&(d.len() as u64).to_le_bytes());
            data.extend(d);
        }
        std::fs::create_dir_all(romfs).unwrap();
        std::fs::write(romfs.join("LI_C0_R.IDX"), index).unwrap();
        std::fs::write(romfs.join("LD_C0_R.BIN"), data).unwrap();
    }

    #[test]
    fn cells_point_to_their_texts() {
        let mut d = vec![0; ROWS];
        d[0] = 2;
        [16u32, 0, 11, 0].iter().for_each(|n| d.extend(n.to_le_bytes()));
        d.extend(b"ab\0cd\0");
        assert_eq!(texts(&d, 2, 0).unwrap(), ["ab", "cd"]);
        assert!(texts(&d[..ROWS + 8], 2, 0).is_err());
    }

    #[test]
    fn codes_are_removed() {
        assert_eq!(plain("<水力:すいりょく>はつでん<br>"), "水力はつでん");
        assert_eq!(plain("Holzbett"), "Holzbett");
        assert_eq!(plain("a<b"), "a");
    }
}
