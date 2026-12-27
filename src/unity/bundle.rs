//! UnityFS containers: compressed blocks with a few files inside.

use crate::bytes::Bytes;
use crate::lz4;
use anyhow::{Context, Result, bail, ensure};
use memmap2::Mmap;
use std::fs::File;
use std::path::Path;

/// Larger numbers in a header only come from damaged files.
const MOST: usize = 1 << 20;
/// No game has more in one container.
const LARGEST: usize = 2 << 30;

struct Block {
    /// Place in the unpacked stream and in the file
    at: usize,
    len: usize,
    packed_at: usize,
    packed: usize,
    kind: u16,
}

pub struct Node {
    pub name: String,
    at: usize,
    pub len: usize,
}

pub struct Bundle {
    data: Mmap,
    blocks: Vec<Block>,
    pub nodes: Vec<Node>,
}

/// Big-endian reads, which only the headers use.
fn be32(d: &[u8], at: usize) -> Result<usize> {
    Ok(d.u32_at(at)?.swap_bytes() as usize)
}
fn be64(d: &[u8], at: usize) -> Result<usize> {
    Ok(d.u64_at(at)?.swap_bytes() as usize)
}

/// Text up to the next zero and the place behind it
pub(super) fn text(d: &[u8], at: usize) -> Result<(String, usize)> {
    let rest = d.get(at..).context("text out of range")?;
    let n = rest.iter().position(|b| *b == 0).context("text without end")?;
    Ok((String::from_utf8_lossy(&rest[..n]).into_owned(), at + n + 1))
}

fn unpack(d: &[u8], kind: u16, size: usize) -> Result<Vec<u8>> {
    match kind & 63 {
        0 => Ok(d.sub(0, size)?.to_vec()),
        2 | 3 => lz4::block(d, size),
        k => bail!("Unbekannte Kompression {k} in einem Unity-Archiv"),
    }
}

impl Bundle {
    pub fn is_bundle(d: &[u8]) -> bool {
        d.magic(b"UnityFS\0")
    }

    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        // SAFETY: read-only mapping of a game dump the viewer never writes to.
        Self::new(unsafe { Mmap::map(&file)? })
    }

    fn new(data: Mmap) -> Result<Self> {
        ensure!(Self::is_bundle(&data), "not a Unity bundle");
        let version = be32(&data, 8)?;
        let (_, at) = text(&data, 12)?;
        let (_, at) = text(&data, at)?;
        let (packed, size, flags) = (be32(&data, at + 8)?, be32(&data, at + 12)?, be32(&data, at + 16)?);
        let mut at = at + 20;
        if version >= 7 {
            at = at.next_multiple_of(16);
        }
        ensure!(size <= 64 * MOST, "implausible bundle header");
        let at_end = flags & 0x80 != 0;
        let from = if at_end { data.len().checked_sub(packed).context("bundle header")? } else { at };
        let info = unpack(data.sub(from, packed)?, flags as u16, size)?;
        let mut packed_at = if at_end { at } else { at + packed };
        // Checksum of the unpacked data
        let count = be32(&info, 16)?;
        ensure!(count <= MOST, "implausible number of blocks");
        let (mut blocks, mut total) = (Vec::with_capacity(count), 0);
        for i in 0..count {
            let e = 20 + 10 * i;
            let (len, packed) = (be32(&info, e)?, be32(&info, e + 4)?);
            blocks.push(Block { at: total, len, packed_at, packed, kind: info.u16_at(e + 8)?.swap_bytes() });
            total += len;
            packed_at += packed;
        }
        ensure!(total <= LARGEST, "implausible bundle size");
        let mut at = 20 + 10 * count;
        let count = be32(&info, at)?;
        ensure!(count <= MOST, "implausible number of files");
        at += 4;
        let mut nodes = Vec::with_capacity(count);
        for _ in 0..count {
            let (start, len) = (be64(&info, at)?, be64(&info, at + 8)?);
            ensure!(start.checked_add(len).is_some_and(|end| end <= total), "file outside of the bundle");
            let (name, next) = text(&info, at + 20)?;
            nodes.push(Node { name, at: start, len });
            at = next;
        }
        Ok(Self { data, blocks, nodes })
    }

    pub fn node(&self, name: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.name.eq_ignore_ascii_case(name))
    }

    /// Part of a file; only the blocks that hold it are unpacked.
    pub fn read(&self, node: &Node, start: usize, len: usize) -> Result<Vec<u8>> {
        ensure!(start.checked_add(len).is_some_and(|end| end <= node.len), "read outside of {}", node.name);
        let (from, to) = (node.at + start, node.at + start + len);
        let mut out = Vec::with_capacity(len);
        let first = self.blocks.partition_point(|b| b.at + b.len <= from);
        for b in self.blocks[first..].iter().take_while(|b| b.at < to) {
            let part = unpack(self.data.sub(b.packed_at, b.packed)?, b.kind, b.len)?;
            out.extend_from_slice(part.sub(from.max(b.at) - b.at, to.min(b.at + b.len) - from.max(b.at))?);
        }
        ensure!(out.len() == len, "{} ends early", node.name);
        Ok(out)
    }

    pub fn read_all(&self, node: &Node) -> Result<Vec<u8>> {
        self.read(node, 0, node.len)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A bundle with files that are not compressed
    pub fn wrap(files: &[(&str, &[u8])]) -> Vec<u8> {
        let total: usize = files.iter().map(|f| f.1.len()).sum();
        let mut info = vec![0; 16];
        info.extend(1u32.to_be_bytes());
        info.extend([total as u32, total as u32].iter().flat_map(|n| n.to_be_bytes()));
        info.extend(0u16.to_be_bytes());
        info.extend((files.len() as u32).to_be_bytes());
        let mut at = 0;
        for (name, data) in files {
            info.extend([at as u64, data.len() as u64].iter().flat_map(|n| n.to_be_bytes()));
            info.extend(4u32.to_be_bytes());
            info.extend(name.bytes().chain([0]));
            at += data.len();
        }
        let mut out = b"UnityFS\0".to_vec();
        out.extend(6u32.to_be_bytes());
        out.extend(b"5.x.x\0002019.4.27f1\0");
        out.extend(0u64.to_be_bytes());
        out.extend([info.len() as u32, info.len() as u32, 0].iter().flat_map(|n| n.to_be_bytes()));
        out.extend(info);
        files.iter().for_each(|f| out.extend(f.1));
        out
    }

    fn open(data: &[u8]) -> Result<Bundle> {
        let mut map = memmap2::MmapMut::map_anon(data.len().max(1))?;
        map[..data.len()].copy_from_slice(data);
        Bundle::new(map.make_read_only()?)
    }

    #[test]
    fn files_are_read_in_parts() {
        let data = wrap(&[("CAB-a", b"hello"), ("CAB-a.resS", b"world")]);
        let b = open(&data).unwrap();
        let second = b.node("cab-a.ress").unwrap();
        assert_eq!(b.read_all(&b.nodes[0]).unwrap(), b"hello");
        assert_eq!(b.read(second, 1, 3).unwrap(), b"orl");
        assert!(b.read(second, 3, 3).is_err());
        assert!((0..data.len() - 10).all(|n| open(&data[..n]).is_err()));
        assert!(open(b"UnityFS\0").is_err() && open(b"PK").is_err());
    }
}
