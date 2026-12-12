//! Turning record bytes into channel values.

use crate::model::{Channel, ChannelKind, DataType, Storage};
use crate::text::Encoding;
use crate::{Error, Result};

/// The raw values of one channel, in the narrowest native type that holds them.
#[derive(Clone, Debug, PartialEq)]
pub enum Values {
    U8(Vec<u8>),
    U16(Vec<u16>),
    U32(Vec<u32>),
    U64(Vec<u64>),
    I8(Vec<i8>),
    I16(Vec<i16>),
    I32(Vec<i32>),
    I64(Vec<i64>),
    F32(Vec<f32>),
    F64(Vec<f64>),
    C32(Vec<[f32; 2]>),
    C64(Vec<[f64; 2]>),
    /// Byte values of one width.
    Bytes {
        width: usize,
        data: Vec<u8>,
    },
    /// Byte values of varying length: value `i` is `data[offsets[i]..offsets[i + 1]]`.
    VarBytes {
        offsets: Vec<usize>,
        data: Vec<u8>,
    },
    Text(Vec<String>),
}

macro_rules! each_number {
    ($v:expr, $x:ident => $e:expr, $other:expr) => {
        match $v {
            Values::U8($x) => $e,
            Values::U16($x) => $e,
            Values::U32($x) => $e,
            Values::U64($x) => $e,
            Values::I8($x) => $e,
            Values::I16($x) => $e,
            Values::I32($x) => $e,
            Values::I64($x) => $e,
            Values::F32($x) => $e,
            Values::F64($x) => $e,
            #[allow(unreachable_patterns)]
            _ => $other,
        }
    };
}

impl Values {
    pub fn len(&self) -> usize {
        match self {
            Values::C32(v) => v.len(),
            Values::C64(v) => v.len(),
            Values::Bytes { width, data } => {
                if *width == 0 {
                    0
                } else {
                    data.len() / width
                }
            }
            Values::VarBytes { offsets, .. } => offsets.len().saturating_sub(1),
            Values::Text(v) => v.len(),
            other => each_number!(other, v => v.len(), 0),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn value_type(&self) -> crate::ValueType {
        use crate::ValueType as T;
        match self {
            Values::U8(_) => T::U8,
            Values::U16(_) => T::U16,
            Values::U32(_) => T::U32,
            Values::U64(_) => T::U64,
            Values::I8(_) => T::I8,
            Values::I16(_) => T::I16,
            Values::I32(_) => T::I32,
            Values::I64(_) => T::I64,
            Values::F32(_) => T::F32,
            Values::F64(_) => T::F64,
            Values::C32(_) => T::C32,
            Values::C64(_) => T::C64,
            Values::Bytes { .. } | Values::VarBytes { .. } => T::Bytes,
            Values::Text(_) => T::Text,
        }
    }

    pub fn is_integer(&self) -> bool {
        matches!(
            self,
            Values::U8(_)
                | Values::U16(_)
                | Values::U32(_)
                | Values::U64(_)
                | Values::I8(_)
                | Values::I16(_)
                | Values::I32(_)
                | Values::I64(_)
        )
    }

    pub fn is_numeric(&self) -> bool {
        self.is_integer() || matches!(self, Values::F32(_) | Values::F64(_))
    }

    #[allow(clippy::unnecessary_cast)]
    pub fn get_f64(&self, i: usize) -> Option<f64> {
        each_number!(self, v => v.get(i).map(|&x| x as f64), None)
    }

    #[allow(clippy::unnecessary_cast)]
    pub fn to_f64(&self) -> Option<Vec<f64>> {
        each_number!(self, v => Some(v.iter().map(|&x| x as f64).collect()), None)
    }

    /// The bytes of value `i` of a byte channel.
    pub fn bytes_at(&self, i: usize) -> Option<&[u8]> {
        match self {
            Values::Bytes { width, data } => data.get(i * width..(i + 1) * width),
            Values::VarBytes { offsets, data } => data.get(*offsets.get(i)?..*offsets.get(i + 1)?),
            _ => None,
        }
    }

    pub fn text_at(&self, i: usize) -> Option<&str> {
        match self {
            Values::Text(v) => v.get(i).map(String::as_str),
            _ => None,
        }
    }
}

/// Values and which of them are invalid.
#[derive(Clone, Debug, PartialEq)]
pub struct Samples {
    pub values: Values,
    /// `true` marks an invalid sample; `None` when every sample is valid.
    pub invalid: Option<Vec<bool>>,
}

impl Samples {
    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn is_valid(&self, i: usize) -> bool {
        self.invalid.as_ref().is_none_or(|v| !v.get(i).copied().unwrap_or(false))
    }
}

/// How one channel is read from each record.
#[derive(Clone, Debug)]
pub(crate) enum Plan {
    UInt {
        pos: usize,
        bit: u32,
        bits: u32,
        be: bool,
    },
    Int {
        pos: usize,
        bit: u32,
        bits: u32,
        be: bool,
    },
    Float {
        pos: usize,
        bit: u32,
        bits: u32,
        be: bool,
    },
    Complex {
        pos: usize,
        bits: u32,
        be: bool,
    },
    Bytes {
        pos: usize,
        len: usize,
    },
    Text {
        pos: usize,
        len: usize,
        enc: Encoding,
    },
    /// VLSD offsets, MLSD bytes: resolved after the pass.
    Offset {
        pos: usize,
        bit: u32,
        bits: u32,
        be: bool,
    },
    Index,
}

impl Plan {
    /// How to read `ch` from records of `record_len` bytes, or why it cannot be.
    pub fn for_channel(ch: &Channel, record_len: usize, span: Option<usize>) -> Result<Plan> {
        let pos = ch.byte_offset as usize;
        let bit = ch.bit_offset as u32;
        let bits = ch.bit_count;
        let nbytes_of = |bits: u32| (bit as u64 + bits as u64).div_ceil(8) as usize;
        if bit > 7 {
            return Err(Error::Format(format!(
                "channel {:?} has bit offset {bit} (at most 7)",
                ch.name
            )));
        }
        let fits = |nbytes: usize| -> Result<()> {
            if pos.checked_add(nbytes).is_none_or(|end| end > record_len) {
                return Err(Error::Format(format!(
                    "channel {:?} (bytes {pos}..{}) lies outside its {record_len}-byte record",
                    ch.name,
                    pos.saturating_add(nbytes)
                )));
            }
            Ok(())
        };
        if let Some(len) = span {
            fits(len)?;
            return Ok(Plan::Bytes { pos, len });
        }
        match ch.storage {
            Storage::Virtual => return Ok(Plan::Index),
            Storage::SignalData(_) | Storage::VlsdGroup(_) => {
                if !(1..=64).contains(&bits) {
                    return Err(Error::Format(format!(
                        "VLSD channel {:?} has a {bits}-bit offset",
                        ch.name
                    )));
                }
                fits(nbytes_of(bits))?;
                // The offset is an unsigned little-endian integer; the data type describes the values.
                return Ok(Plan::Offset { pos, bit, bits, be: false });
            }
            Storage::Empty => return Ok(Plan::Index),
            Storage::MaxLength(_) | Storage::Record => {}
        }
        if matches!(ch.kind, ChannelKind::VirtualMaster | ChannelKind::VirtualData) {
            return Ok(Plan::Index);
        }
        let nbytes = nbytes_of(bits);
        match ch.data_type {
            DataType::UInt { big_endian } | DataType::Int { big_endian } => {
                if !(1..=64).contains(&bits) {
                    return Err(Error::Format(format!(
                        "integer channel {:?} has {bits} bits",
                        ch.name
                    )));
                }
                fits(nbytes)?;
                let be = big_endian;
                Ok(if matches!(ch.data_type, DataType::UInt { .. }) {
                    Plan::UInt { pos, bit, bits, be }
                } else {
                    Plan::Int { pos, bit, bits, be }
                })
            }
            DataType::Float { big_endian } => {
                if !matches!(bits, 16 | 32 | 64) {
                    return Err(Error::Format(format!(
                        "float channel {:?} has {bits} bits",
                        ch.name
                    )));
                }
                fits(nbytes)?;
                Ok(Plan::Float { pos, bit, bits, be: big_endian })
            }
            DataType::Complex { big_endian } => {
                if !matches!(bits, 32 | 64 | 128) || bit != 0 {
                    return Err(Error::Format(format!(
                        "complex channel {:?} has {bits} bits",
                        ch.name
                    )));
                }
                fits(bits as usize / 8)?;
                Ok(Plan::Complex { pos, bits, be: big_endian })
            }
            DataType::Text(enc) => {
                let len = bits as usize / 8;
                fits(len)?;
                Ok(Plan::Text { pos, len, enc })
            }
            DataType::Bytes
            | DataType::MimeSample
            | DataType::MimeStream
            | DataType::CanOpenDate
            | DataType::CanOpenTime => {
                let len = bits as usize / 8;
                fits(len)?;
                Ok(Plan::Bytes { pos, len })
            }
            DataType::Unsupported(t) => {
                Err(Error::Unsupported(format!("data type {t} of channel {:?}", ch.name)))
            }
        }
    }

    pub fn sink(&self, capacity: usize) -> Values {
        let cap = capacity.min(1 << 24);
        match *self {
            Plan::UInt { bits, .. } => match bits {
                0..=8 => Values::U8(Vec::with_capacity(cap)),
                9..=16 => Values::U16(Vec::with_capacity(cap)),
                17..=32 => Values::U32(Vec::with_capacity(cap)),
                _ => Values::U64(Vec::with_capacity(cap)),
            },
            Plan::Int { bits, .. } => match bits {
                0..=8 => Values::I8(Vec::with_capacity(cap)),
                9..=16 => Values::I16(Vec::with_capacity(cap)),
                17..=32 => Values::I32(Vec::with_capacity(cap)),
                _ => Values::I64(Vec::with_capacity(cap)),
            },
            Plan::Float { bits, .. } => {
                if bits == 64 {
                    Values::F64(Vec::with_capacity(cap))
                } else {
                    Values::F32(Vec::with_capacity(cap))
                }
            }
            Plan::Complex { bits, .. } => {
                if bits == 128 {
                    Values::C64(Vec::with_capacity(cap))
                } else {
                    Values::C32(Vec::with_capacity(cap))
                }
            }
            Plan::Bytes { len: 0, .. } => Values::VarBytes { offsets: vec![0], data: Vec::new() },
            Plan::Bytes { len, .. } => Values::Bytes {
                width: len,
                data: Vec::with_capacity(cap.saturating_mul(len).min(1 << 28)),
            },
            Plan::Text { .. } => Values::Text(Vec::with_capacity(cap)),
            Plan::Offset { .. } | Plan::Index => Values::U64(Vec::with_capacity(cap)),
        }
    }

    /// Append the value in `rec` (the record after its ID) to `out`; `k` is the record index.
    #[inline]
    pub fn push(&self, rec: &[u8], k: u64, out: &mut Values) {
        match (self, out) {
            (&Plan::UInt { pos, bit, bits, be }, out) => {
                let v = extract(rec, pos, bit, bits, be);
                match out {
                    Values::U8(o) => o.push(v as u8),
                    Values::U16(o) => o.push(v as u16),
                    Values::U32(o) => o.push(v as u32),
                    Values::U64(o) => o.push(v),
                    _ => unreachable!("sink matches plan"),
                }
            }
            (&Plan::Int { pos, bit, bits, be }, out) => {
                let mut v = extract(rec, pos, bit, bits, be);
                if bits < 64 && (v >> (bits - 1)) & 1 == 1 {
                    v |= !0u64 << bits;
                }
                let v = v as i64;
                match out {
                    Values::I8(o) => o.push(v as i8),
                    Values::I16(o) => o.push(v as i16),
                    Values::I32(o) => o.push(v as i32),
                    Values::I64(o) => o.push(v),
                    _ => unreachable!("sink matches plan"),
                }
            }
            (&Plan::Float { pos, bit, bits, be }, out) => {
                let v = extract(rec, pos, bit, bits, be);
                match out {
                    Values::F64(o) => o.push(f64::from_bits(v)),
                    Values::F32(o) => o.push(if bits == 16 {
                        f16_to_f32(v as u16)
                    } else {
                        f32::from_bits(v as u32)
                    }),
                    _ => unreachable!("sink matches plan"),
                }
            }
            (&Plan::Complex { pos, bits, be }, out) => {
                let half = bits / 2;
                let hb = half as usize / 8;
                let re = extract(rec, pos, 0, half, be);
                let im = extract(rec, pos + hb, 0, half, be);
                match out {
                    Values::C64(o) => o.push([f64::from_bits(re), f64::from_bits(im)]),
                    Values::C32(o) => o.push(if half == 16 {
                        [f16_to_f32(re as u16), f16_to_f32(im as u16)]
                    } else {
                        [f32::from_bits(re as u32), f32::from_bits(im as u32)]
                    }),
                    _ => unreachable!("sink matches plan"),
                }
            }
            (&Plan::Bytes { pos, len }, Values::Bytes { data, .. }) => {
                data.extend_from_slice(&rec[pos..pos + len]);
            }
            (Plan::Bytes { .. }, Values::VarBytes { offsets, data }) => offsets.push(data.len()),
            (&Plan::Text { pos, len, enc }, Values::Text(o)) => {
                o.push(enc.decode(&rec[pos..pos + len]))
            }
            (&Plan::Offset { pos, bit, bits, be }, Values::U64(o)) => {
                o.push(extract(rec, pos, bit, bits, be))
            }
            (Plan::Index, Values::U64(o)) => o.push(k),
            _ => unreachable!("sink matches plan"),
        }
    }
}

/// Bits `bit .. bit + bits` of the bytes at `pos`, little- or big-endian.
///
/// Big-endian (Motorola) values are read as one big-endian number spanning
/// `ceil((bit + bits) / 8)` bytes, then shifted right by `bit`: the bit offset counts from the
/// least significant bit, which sits in the last byte.
#[inline]
pub(crate) fn extract(rec: &[u8], pos: usize, bit: u32, bits: u32, be: bool) -> u64 {
    if bit == 0 {
        match (bits, be) {
            (8, _) => return rec[pos] as u64,
            (16, false) => return u16::from_le_bytes([rec[pos], rec[pos + 1]]) as u64,
            (16, true) => return u16::from_be_bytes([rec[pos], rec[pos + 1]]) as u64,
            (32, false) => {
                return u32::from_le_bytes(rec[pos..pos + 4].try_into().expect("4 bytes")) as u64
            }
            (32, true) => {
                return u32::from_be_bytes(rec[pos..pos + 4].try_into().expect("4 bytes")) as u64
            }
            (64, false) => {
                return u64::from_le_bytes(rec[pos..pos + 8].try_into().expect("8 bytes"))
            }
            (64, true) => {
                return u64::from_be_bytes(rec[pos..pos + 8].try_into().expect("8 bytes"))
            }
            _ => {}
        }
    }
    let n = (bit + bits).div_ceil(8) as usize;
    let bytes = &rec[pos..pos + n];
    let raw: u128 = if be {
        bytes.iter().fold(0u128, |acc, &b| (acc << 8) | b as u128)
    } else {
        bytes.iter().rev().fold(0u128, |acc, &b| (acc << 8) | b as u128)
    };
    let mask = if bits >= 64 { u64::MAX as u128 } else { (1u128 << bits) - 1 };
    ((raw >> bit) & mask) as u64
}

/// IEEE 754 half precision to single precision.
pub(crate) fn f16_to_f32(h: u16) -> f32 {
    let sign = ((h >> 15) as u32) << 31;
    let exp = ((h >> 10) & 0x1f) as u32;
    let frac = (h & 0x3ff) as u32;
    let bits = match exp {
        0 if frac == 0 => sign,
        0 => {
            // Subnormal: normalise.
            let shift = frac.leading_zeros() - 21;
            let frac = (frac << shift) & 0x3ff;
            let exp = 127 - 15 + 1 - shift;
            sign | (exp << 23) | (frac << 13)
        }
        0x1f => sign | 0x7f80_0000 | (frac << 13),
        _ => sign | ((exp + 127 - 15) << 23) | (frac << 13),
    };
    f32::from_bits(bits)
}

/// Text or bytes of VLSD/MLSD values by data type.
pub(crate) fn var_values(dt: DataType, items: Vec<Vec<u8>>) -> Values {
    match dt {
        DataType::Text(enc) => Values::Text(items.iter().map(|b| enc.decode(b)).collect()),
        _ => {
            let mut offsets = Vec::with_capacity(items.len() + 1);
            let mut data = Vec::new();
            offsets.push(0);
            for it in items {
                data.extend_from_slice(&it);
                offsets.push(data.len());
            }
            Values::VarBytes { offsets, data }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bit_extraction() {
        let rec = [0b1010_1100u8, 0b0101_0011, 0xFF, 0x01, 0, 0, 0, 0, 0x80];
        assert_eq!(extract(&rec, 0, 2, 4, false), 0b1011);
        assert_eq!(extract(&rec, 0, 4, 8, false), 0b0011_1010);
        assert_eq!(extract(&rec, 0, 0, 16, true), 0xAC53);
        // Big endian 12 bits at bit offset 4 of bytes 0..2: (0xAC53 >> 4) & 0xFFF.
        assert_eq!(extract(&rec, 0, 4, 12, true), 0xAC5);
        // 64 bits at bit offset 7 span nine bytes.
        let wide = [0x80u8, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F];
        assert_eq!(extract(&wide, 0, 7, 64, false), u64::MAX);
        assert_eq!(extract(&wide, 0, 7, 64, true), (0x0080_FFFF_FFFF_FFFF_FF7F_u128 >> 7) as u64);
    }

    #[test]
    fn half_floats() {
        assert_eq!(f16_to_f32(0x3C00), 1.0);
        assert_eq!(f16_to_f32(0xC000), -2.0);
        assert_eq!(f16_to_f32(0x7BFF), 65504.0);
        assert_eq!(f16_to_f32(0x0001), 5.960_464_5e-8);
        assert_eq!(f16_to_f32(0x7C00), f32::INFINITY);
        assert!(f16_to_f32(0x7E00).is_nan());
        assert_eq!(f16_to_f32(0x8000).to_bits(), (-0.0f32).to_bits());
    }
}
