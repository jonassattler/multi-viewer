//! The RPC III header: 128-byte records of a 32-byte key and a 96-byte value, NUL- or
//! space-padded Latin-1, four records to a 512-byte block. The first three records are
//! fixed: FORMAT, NUM_HEADER_BLOCKS, NUM_PARAMS. Data starts right after the last block.

use std::collections::HashMap;

use crate::{Error, Result};

pub const RECORD: usize = 128;
pub const KEY: usize = 32;
pub const VALUE: usize = 96;
pub const BLOCK: usize = 512;
/// The reference reader allows four times the 256 blocks MTS documents, for large headers.
pub const MAX_HEADER_BLOCKS: usize = 256 * 4;

/// The header's key/value pairs in file order. Keys are unique; a repeated key keeps its
/// last value, as the reference implementation's dictionary does.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Header {
    params: Vec<(String, String)>,
    /// Where each key is in `params`, so a channel lookup is not a scan of the whole header.
    #[doc(hidden)]
    index: HashMap<String, usize>,
}

impl Header {
    pub fn new() -> Header {
        Header::default()
    }

    pub fn params(&self) -> &[(String, String)] {
        &self.params
    }

    pub fn len(&self) -> usize {
        self.params.len()
    }

    pub fn is_empty(&self) -> bool {
        self.params.is_empty()
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        let i = *self.index.get(key)?;
        self.params.get(i).map(|(_, v)| v.as_str())
    }

    /// Set a key, replacing its value where it already is, else appending.
    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        let value = value.into();
        if let Some(&i) = self.index.get(key) {
            self.params[i].1 = value;
        } else {
            self.index.insert(key.to_owned(), self.params.len());
            self.params.push((key.to_owned(), value));
        }
    }

    pub fn remove(&mut self, key: &str) -> Option<String> {
        let i = self.index.remove(key)?;
        let (_, value) = self.params.remove(i);
        for slot in self.index.values_mut() {
            if *slot > i {
                *slot -= 1;
            }
        }
        Some(value)
    }

    fn reindex(&mut self) {
        self.index.clear();
        for (i, (key, _)) in self.params.iter().enumerate() {
            self.index.insert(key.clone(), i);
        }
    }

    /// A number, accepting Fortran's `D` exponent (`4.882812D-03`).
    pub fn number(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(parse_number)
    }

    /// A whole number, which some writers spell as a float ("1.024E+03").
    pub fn integer(&self, key: &str) -> Option<i64> {
        let x = self.number(key)?;
        (x.fract() == 0.0 && x.abs() < 9.0e15).then_some(x as i64)
    }

    pub fn require_number(&self, key: &str) -> Result<f64> {
        match self.get(key) {
            None => Err(Error::Format(format!("missing header key \"{key}\""))),
            Some(v) => parse_number(v)
                .ok_or_else(|| Error::Format(format!("\"{key}\"={v} is not a number"))),
        }
    }

    pub fn require_integer(&self, key: &str) -> Result<i64> {
        let x = self.require_number(key)?;
        if x.fract() != 0.0 || x.abs() >= 9.0e15 {
            return Err(Error::Format(format!("\"{key}\"={x} is not a whole number")));
        }
        Ok(x as i64)
    }

    /// Parse the header at the start of `bytes`. Returns the header and its size in bytes
    /// (NUM_HEADER_BLOCKS * 512), where the data begins.
    pub fn parse(bytes: &[u8]) -> Result<(Header, usize)> {
        let record = |i: usize| -> Result<(String, String)> {
            let start = i * RECORD;
            let rec = bytes.get(start..start + RECORD).ok_or_else(|| {
                Error::Format(format!("header record {} lies past the end of the file", i + 1))
            })?;
            Ok((decode(&rec[..KEY]), decode(&rec[KEY..])))
        };

        let (key, format) = record(0)?;
        if key != "FORMAT" {
            return Err(Error::Format(format!(
                "not an RPC III file: the first header key must be \"FORMAT\", found \"{}\"",
                printable(&key)
            )));
        }
        let (key, value) = record(1)?;
        if key != "NUM_HEADER_BLOCKS" {
            return Err(Error::Format(
                "the second header key must be \"NUM_HEADER_BLOCKS\"".into(),
            ));
        }
        let blocks = parse_count(&value).ok_or_else(|| {
            Error::Format(format!("format error for \"NUM_HEADER_BLOCKS\"={value}"))
        })?;
        if !(1..=MAX_HEADER_BLOCKS).contains(&blocks) {
            return Err(Error::Format(format!(
                "too many header blocks (\"NUM_HEADER_BLOCKS\"={blocks})"
            )));
        }
        let (key, value) = record(2)?;
        if key != "NUM_PARAMS" {
            return Err(Error::Format("the third header key must be \"NUM_PARAMS\"".into()));
        }
        let count = parse_count(&value)
            .ok_or_else(|| Error::Format(format!("format error for \"NUM_PARAMS\"={value}")))?;
        if !(count > 3 && count <= blocks * 4) {
            return Err(Error::Format(format!(
                "wrong number of parameters (\"NUM_PARAMS\"={count})"
            )));
        }
        let size = blocks * BLOCK;
        if bytes.len() < size {
            return Err(Error::Format(format!(
                "file truncated: the header needs {size} bytes, the file has {}",
                bytes.len()
            )));
        }

        let mut header = Header::new();
        header.set("FORMAT", format);
        header.set("NUM_HEADER_BLOCKS", blocks.to_string());
        header.set("NUM_PARAMS", count.to_string());
        for i in 3..count {
            let (key, value) = record(i)?;
            // Unused records are blank; the reference skips empty keys as well.
            if !key.is_empty() {
                header.set(&key, value);
            }
        }
        header.reindex();
        Ok((header, size))
    }

    /// The header as bytes: records in order (FORMAT, NUM_HEADER_BLOCKS and NUM_PARAMS
    /// first, recomputed), NUL-padded to whole blocks.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let rest: Vec<&(String, String)> = self
            .params
            .iter()
            .filter(|(k, _)| !matches!(k.as_str(), "FORMAT" | "NUM_HEADER_BLOCKS" | "NUM_PARAMS"))
            .collect();
        let count = rest.len() + 3;
        let blocks = count.div_ceil(4);
        if blocks > MAX_HEADER_BLOCKS {
            return Err(Error::Format(format!("{count} parameters do not fit in a header")));
        }
        let format = self.get("FORMAT").unwrap_or("BINARY").to_owned();
        let mut out = Vec::with_capacity(blocks * BLOCK);
        let mut put = |key: &str, value: &str| -> Result<()> {
            let k = encode(key, KEY, "key")?;
            let v = encode(value, VALUE, "value")?;
            out.extend_from_slice(&k);
            out.extend_from_slice(&v);
            Ok(())
        };
        put("FORMAT", &format)?;
        put("NUM_HEADER_BLOCKS", &blocks.to_string())?;
        put("NUM_PARAMS", &count.to_string())?;
        for (k, v) in rest {
            put(k, v)?;
        }
        out.resize(blocks * BLOCK, 0);
        Ok(out)
    }
}

/// Latin-1 bytes to text, trimmed of NULs and spaces on both ends (as the reference does).
fn decode(field: &[u8]) -> String {
    // A C writer stops at the first NUL; what follows is garbage from its buffer.
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    let text: String = field[..end].iter().map(|&b| b as char).collect();
    text.trim_matches(|c| c == ' ' || c == '\0').to_owned()
}

fn encode(text: &str, width: usize, what: &str) -> Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(width);
    for c in text.chars() {
        let code = c as u32;
        if code > 0xff {
            return Err(Error::Format(format!("{what} \"{text}\" is not Latin-1")));
        }
        bytes.push(code as u8);
    }
    // Room for the terminating NUL C readers expect.
    if bytes.len() >= width {
        return Err(Error::Format(format!("{what} \"{text}\" is longer than {} bytes", width - 1)));
    }
    bytes.resize(width, 0);
    Ok(bytes)
}

fn printable(s: &str) -> String {
    s.chars().take(32).map(|c| if c.is_control() { '?' } else { c }).collect()
}

/// A number as RPC writers spell it: plain, exponent with `E`/`e` or Fortran `D`/`d`.
pub fn parse_number(text: &str) -> Option<f64> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    t.parse::<f64>().ok().or_else(|| t.replace(['D', 'd'], "E").parse::<f64>().ok())
}

fn parse_count(text: &str) -> Option<usize> {
    let x = parse_number(text)?;
    (x.fract() == 0.0 && (0.0..1e9).contains(&x)).then_some(x as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(key: &str, value: &str) -> Vec<u8> {
        let mut r = vec![0u8; RECORD];
        r[..key.len()].copy_from_slice(key.as_bytes());
        r[KEY..KEY + value.len()].copy_from_slice(value.as_bytes());
        r
    }

    #[test]
    fn numbers() {
        assert_eq!(parse_number("4.882812E-03"), Some(4.882812e-3));
        assert_eq!(parse_number(" 4.882812D-03 "), Some(4.882812e-3));
        assert_eq!(parse_number("1024"), Some(1024.0));
        assert_eq!(parse_number("x"), None);
        assert_eq!(parse_number(""), None);
    }

    #[test]
    fn round_trip() {
        let mut h = Header::new();
        h.set("FORMAT", "BINARY");
        for i in 0..10 {
            h.set(&format!("KEY_{i}"), format!("value {i} äö"));
        }
        let bytes = h.to_bytes().unwrap();
        assert_eq!(bytes.len(), 4 * BLOCK); // 13 records -> 4 blocks
        let (back, size) = Header::parse(&bytes).unwrap();
        assert_eq!(size, 4 * BLOCK);
        assert_eq!(back.get("NUM_PARAMS"), Some("13"));
        assert_eq!(back.get("KEY_7"), Some("value 7 äö"));
        assert_eq!(back.integer("NUM_HEADER_BLOCKS"), Some(4));
    }

    #[test]
    fn space_padding_and_garbage_after_nul() {
        let mut bytes = Vec::new();
        bytes.extend(rec("FORMAT  ", "BINARY   "));
        bytes.extend(rec("NUM_HEADER_BLOCKS", "1"));
        bytes.extend(rec("NUM_PARAMS", "4"));
        let mut r = rec("DESC.CHAN_1", "Left\0junk");
        r[KEY + 20] = b'Z';
        bytes.extend(r);
        let (h, _) = Header::parse(&bytes).unwrap();
        assert_eq!(h.get("FORMAT"), Some("BINARY"));
        assert_eq!(h.get("DESC.CHAN_1"), Some("Left"));
    }

    #[test]
    fn rejects_bad_starts() {
        let mut bytes = vec![0u8; BLOCK];
        assert!(Header::parse(&bytes).is_err());
        bytes[..6].copy_from_slice(b"FORMAT");
        assert!(Header::parse(&bytes).is_err());
        let mut b = Vec::new();
        b.extend(rec("FORMAT", "BINARY"));
        b.extend(rec("NUM_HEADER_BLOCKS", "2"));
        b.extend(rec("NUM_PARAMS", "4"));
        b.extend(rec("X", "1"));
        // Claims two blocks but the file holds one.
        assert!(Header::parse(&b).unwrap_err().to_string().contains("truncated"));
        let mut c = b.clone();
        c[RECORD + KEY] = b'0';
        assert!(Header::parse(&c).is_err());
        let mut d = Vec::new();
        d.extend(rec("FORMAT", "BINARY"));
        d.extend(rec("NUM_HEADER_BLOCKS", "1"));
        d.extend(rec("NUM_PARAMS", "9"));
        d.extend(rec("X", "1"));
        assert!(Header::parse(&d).unwrap_err().to_string().contains("NUM_PARAMS"));
    }

    #[test]
    fn too_long_or_non_latin1_values_are_refused() {
        let mut h = Header::new();
        h.set("DESC.CHAN_1", "x".repeat(96));
        assert!(h.to_bytes().is_err());
        let mut h = Header::new();
        h.set("DESC.CHAN_1", "日本");
        assert!(h.to_bytes().is_err());
    }
}
