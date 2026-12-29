//! File storage and bounds-checked little-endian reads. Nothing here panics on bad input.

use std::ops::Deref;

use crate::{Error, Result};

/// The bytes of an opened file: memory-mapped, or owned when read from memory.
pub(crate) enum FileBytes {
    Map(mapped::Mapped),
    Owned(Vec<u8>),
}

impl Deref for FileBytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            FileBytes::Map(m) => m,
            FileBytes::Owned(v) => v,
        }
    }
}

/// `file[start .. start + len]`, or an error naming what was being read.
pub(crate) fn slice<'a>(file: &'a [u8], start: u64, len: u64, what: &str) -> Result<&'a [u8]> {
    let end = start.checked_add(len).filter(|&e| e <= file.len() as u64);
    match end {
        Some(end) => Ok(&file[start as usize..end as usize]),
        None => Err(Error::Format(format!(
            "{what} at {start:#x}+{len} lies outside the file ({} bytes)",
            file.len()
        ))),
    }
}

/// A forward cursor over a block's bytes.
#[derive(Clone)]
pub(crate) struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
    what: &'static str,
}

macro_rules! reader {
    ($name:ident, $t:ty) => {
        pub(crate) fn $name(&mut self) -> Result<$t> {
            Ok(<$t>::from_le_bytes(*self.array()?))
        }
    };
}

impl<'a> Cursor<'a> {
    pub(crate) fn new(bytes: &'a [u8], what: &'static str) -> Self {
        Cursor { bytes, pos: 0, what }
    }

    pub(crate) fn pos(&self) -> usize {
        self.pos
    }

    pub(crate) fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.pos)
    }

    pub(crate) fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).filter(|&e| e <= self.bytes.len()).ok_or_else(|| {
            Error::Format(format!(
                "{} is too short: needs {} more bytes at offset {}, has {}",
                self.what,
                n,
                self.pos,
                self.remaining()
            ))
        })?;
        let s = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    pub(crate) fn skip(&mut self, n: usize) -> Result<()> {
        self.take(n).map(|_| ())
    }

    fn array<const N: usize>(&mut self) -> Result<&'a [u8; N]> {
        Ok(self.take(N)?.try_into().expect("take returns exactly N bytes"))
    }

    reader!(u16, u16);
    reader!(u32, u32);
    reader!(u64, u64);
    reader!(i16, i16);
    reader!(i32, i32);
    reader!(i64, i64);
    reader!(f64, f64);

    pub(crate) fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    /// Read only when the bytes are there: trailing fields that older versions lack.
    pub(crate) fn opt<T>(&mut self, n: usize, f: impl FnOnce(&mut Self) -> Result<T>) -> Option<T> {
        if self.remaining() >= n {
            f(self).ok()
        } else {
            None
        }
    }
}

/// Read up to 8 bytes as an unsigned little-endian number.
pub(crate) fn le_uint(b: &[u8]) -> u64 {
    let mut v = [0u8; 8];
    let n = b.len().min(8);
    v[..n].copy_from_slice(&b[..n]);
    u64::from_le_bytes(v)
}
