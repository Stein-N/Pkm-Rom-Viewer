//! Bounds-checked little-endian reads. Out-of-range reads return an error
//! instead of panicking, because every input file is untrusted.

use anyhow::{Result, bail};

pub trait Bytes {
    fn sub(&self, off: usize, len: usize) -> Result<&[u8]>;
    fn u8_at(&self, off: usize) -> Result<u8>;
    fn u16_at(&self, off: usize) -> Result<u16>;
    fn u32_at(&self, off: usize) -> Result<u32>;
    fn u64_at(&self, off: usize) -> Result<u64>;
    fn i16_at(&self, off: usize) -> Result<i16> {
        Ok(self.u16_at(off)? as i16)
    }
    fn i32_at(&self, off: usize) -> Result<i32> {
        Ok(self.u32_at(off)? as i32)
    }
    fn f32_at(&self, off: usize) -> Result<f32> {
        Ok(f32::from_bits(self.u32_at(off)?))
    }
    fn magic(&self, m: &[u8]) -> bool;
    /// NUL-padded fixed-size string.
    fn fixed_str(&self, off: usize, len: usize) -> Result<String>;
}

impl Bytes for [u8] {
    fn sub(&self, off: usize, len: usize) -> Result<&[u8]> {
        match off.checked_add(len).and_then(|end| self.get(off..end)) {
            Some(s) => Ok(s),
            None => bail!("read of {len} bytes at {off:#x} exceeds {:#x}", self.len()),
        }
    }
    fn u8_at(&self, off: usize) -> Result<u8> {
        Ok(self.sub(off, 1)?[0])
    }
    fn u16_at(&self, off: usize) -> Result<u16> {
        Ok(u16::from_le_bytes(self.sub(off, 2)?.try_into()?))
    }
    fn u32_at(&self, off: usize) -> Result<u32> {
        Ok(u32::from_le_bytes(self.sub(off, 4)?.try_into()?))
    }
    fn u64_at(&self, off: usize) -> Result<u64> {
        Ok(u64::from_le_bytes(self.sub(off, 8)?.try_into()?))
    }
    fn magic(&self, m: &[u8]) -> bool {
        self.starts_with(m)
    }
    fn fixed_str(&self, off: usize, len: usize) -> Result<String> {
        let s = self.sub(off, len)?;
        let end = s.iter().position(|&b| b == 0).unwrap_or(len);
        Ok(String::from_utf8_lossy(&s[..end]).into_owned())
    }
}
