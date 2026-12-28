//! LZ4 block decompression, used by Game Freak's and Unity's archives.

use anyhow::{Context, Result, bail, ensure};

/// Unpacks a raw block without a frame around it.
pub fn block(src: &[u8], size: usize) -> Result<Vec<u8>> {
    unpack(src, size, true)
}

/// Only the first `size` bytes of a longer block.
pub fn start(src: &[u8], size: usize) -> Result<Vec<u8>> {
    unpack(src, size, false)
}

fn unpack(src: &[u8], size: usize, whole: bool) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(size);
    let mut p = 0;
    let next = |p: &mut usize| -> Result<usize> {
        let b = *src.get(*p).context("LZ4 data ends early")?;
        *p += 1;
        Ok(b as usize)
    };
    let length = |p: &mut usize, short: usize| -> Result<usize> {
        let mut n = short;
        if short == 15 {
            loop {
                let b = next(p)?;
                n += b;
                if b != 255 {
                    break;
                }
            }
        }
        Ok(n)
    };
    while p < src.len() && out.len() < size {
        let token = next(&mut p)?;
        let literals = length(&mut p, token >> 4)?;
        out.extend_from_slice(src.get(p..p + literals).context("LZ4 literals out of range")?);
        p += literals;
        // The last sequence has no match.
        if p >= src.len() || out.len() >= size {
            break;
        }
        let back = next(&mut p)? | next(&mut p)? << 8;
        let n = length(&mut p, token & 15)? + 4;
        if back == 0 || back > out.len() {
            bail!("LZ4 match out of range");
        }
        let n = if whole { n } else { n.min(size - out.len()) };
        ensure!(out.len() + n <= size, "LZ4 data is too long");
        let start = out.len() - back;
        if back >= n {
            out.extend_from_within(start..start + n);
        } else {
            (0..n).for_each(|i| out.push(out[start + i]));
        }
    }
    if !whole {
        out.truncate(size);
    }
    ensure!(out.len() == size, "LZ4 data has {} instead of {size} bytes", out.len());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literals_and_overlapping_matches() {
        // "abc", then 9 bytes from 3 back, then "xy"
        assert_eq!(block(&[0x35, b'a', b'b', b'c', 3, 0, 0x20, b'x', b'y'], 14).unwrap(), b"abcabcabcabcxy");
        assert!(block(&[0x30, b'a', b'b', b'c', 9, 0], 9).is_err());
        assert!(block(&[0x20, b'a'], 2).is_err());
    }

    #[test]
    fn the_start_can_end_anywhere() {
        let packed = [0x35, b'a', b'b', b'c', 3, 0, 0x20, b'x', b'y'];
        for n in 0..14 {
            assert_eq!(start(&packed, n).unwrap(), b"abcabcabcabcxy"[..n]);
        }
    }
}
