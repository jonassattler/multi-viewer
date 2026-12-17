//! HDF5's number types as the model's, and reading them.

use std::ops::Range;
use std::sync::Mutex;

use hdf5_pure::{
    Datatype, DatatypeByteOrder, FixedPointType, FloatingPointLayout, FloatingPointType, Layout,
    MantissaNormalization, VariableLengthType,
};
use tsmodel::{DType, Data, Error, Result, ValueTable, VarArray};

use super::err;

/// How the bytes of a dataset become samples.
#[derive(Clone, Debug, PartialEq)]
pub enum Codec {
    /// What the crate reads as it is.
    Plain(DType),
    /// Integers of odd widths, or that use only some of their bits.
    Int(IntBits),
    /// Floating point that is neither of the two usual ones: half precision, x87, quadruple.
    Float(FloatingPointType),
    /// What h5py writes a bool as: an enumeration of FALSE and TRUE.
    Bool,
    Enum(IntBits, ValueTable),
    Text,
    /// Two numbers, as a complex type or as h5py's record of `r` and `i`.
    Complex {
        part: FloatingPointType,
        re: usize,
        im: usize,
        size: usize,
    },
    /// Anything else of a fixed size, as it is.
    Bytes(usize),
}

/// Why a type makes no series.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoSeries {
    Records,
    /// Each value an array of values.
    Grid,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntBits {
    size: usize,
    big: bool,
    signed: bool,
    offset: u32,
    precision: u32,
}

impl IntBits {
    /// None for integers of more than 64 bits, and byte orders nobody writes any more.
    fn of(t: &FixedPointType) -> Option<IntBits> {
        let l = t.layout();
        let size = t.size().get() as usize;
        let offset = u32::from(l.bit_offset());
        let precision = u32::from(l.bit_precision());
        let fits = size <= 8 && precision >= 1 && offset + precision <= 8 * size as u32;
        (fits && t.byte_order() != DatatypeByteOrder::Vax).then_some(IntBits {
            size,
            big: t.byte_order() == DatatypeByteOrder::BigEndian,
            signed: l.signed(),
            offset,
            precision,
        })
    }

    fn whole(&self) -> bool {
        matches!(self.size, 1 | 2 | 4 | 8)
            && self.offset == 0
            && self.precision == 8 * self.size as u32
    }

    fn dtype(&self) -> DType {
        match (self.size, self.signed) {
            (1, true) => DType::I8,
            (1, false) => DType::U8,
            (2, true) => DType::I16,
            (2, false) => DType::U16,
            (3..=4, true) => DType::I32,
            (3..=4, false) => DType::U32,
            (_, true) => DType::I64,
            (_, false) => DType::U64,
        }
    }

    /// One value, its sign extended to 64 bits.
    fn decode(&self, bytes: &[u8]) -> u64 {
        let bits = gather(bytes, self.big) as u64 >> self.offset;
        let unused = 64 - self.precision;
        if self.signed {
            ((bits << unused) as i64 >> unused) as u64
        } else {
            bits << unused >> unused
        }
    }
}

/// Up to 16 bytes as a number.
fn gather(bytes: &[u8], big: bool) -> u128 {
    let add = |n: u128, b: &u8| n << 8 | u128::from(*b);
    if big {
        bytes.iter().fold(0, add)
    } else {
        bytes.iter().rev().fold(0, add)
    }
}

fn is_single(t: &FloatingPointType) -> bool {
    *t == FloatingPointType::ieee754_binary32(t.byte_order())
}

fn is_double(t: &FloatingPointType) -> bool {
    *t == FloatingPointType::ieee754_binary64(t.byte_order())
}

/// Whether an f32 holds every value of this type.
fn fits_single(t: &FloatingPointType) -> bool {
    t.layout().mantissa_size() <= 23 && t.layout().exponent_size() <= 8
}

fn readable(t: &FloatingPointType) -> bool {
    t.size().get() <= 16 && t.byte_order() != DatatypeByteOrder::Vax
}

impl Codec {
    pub fn of(t: &Datatype) -> std::result::Result<Codec, NoSeries> {
        let size = t.type_size() as usize;
        Ok(match t {
            Datatype::FixedPoint(i) => match IntBits::of(i) {
                Some(bits) if bits.whole() => Codec::Plain(bits.dtype()),
                Some(bits) => Codec::Int(bits),
                None => Codec::Bytes(size),
            },
            Datatype::FloatingPoint(f) if is_single(f) => Codec::Plain(DType::F32),
            Datatype::FloatingPoint(f) if is_double(f) => Codec::Plain(DType::F64),
            Datatype::FloatingPoint(f) if readable(f) => Codec::Float(*f),
            Datatype::String { .. } | Datatype::VariableLength(VariableLengthType::String(_)) => {
                Codec::Text
            }
            Datatype::Enumeration { base_type, members, .. } => {
                let Datatype::FixedPoint(base) = base_type.as_ref() else {
                    return Err(NoSeries::Other);
                };
                let Some(bits) = IntBits::of(base) else { return Ok(Codec::Bytes(size)) };
                let value = |bytes: &[u8]| {
                    let v = bits.decode(bytes);
                    if bits.signed {
                        v as i64 as f64
                    } else {
                        v as f64
                    }
                };
                let mut entries: Vec<(f64, f64, String)> = members
                    .iter()
                    .map(|m| (value(&m.value), value(&m.value), m.name.clone()))
                    .collect();
                entries.sort_by(|a, b| a.0.total_cmp(&b.0));
                let named = |i: usize, v: f64, name: &str| {
                    entries.get(i).is_some_and(|e| e.0 == v && e.2.eq_ignore_ascii_case(name))
                };
                if size == 1
                    && entries.len() == 2
                    && named(0, 0.0, "false")
                    && named(1, 1.0, "true")
                {
                    Codec::Bool
                } else {
                    Codec::Enum(bits, ValueTable { entries, default: None })
                }
            }
            Datatype::Complex(c) if readable(&c.component()) => {
                let part = c.component();
                Codec::Complex { part, re: 0, im: part.size().get() as usize, size }
            }
            Datatype::Compound { members, .. } => {
                let [re, im] = members.as_slice() else { return Err(NoSeries::Records) };
                let names = (re.name.as_str(), im.name.as_str());
                let (Datatype::FloatingPoint(part), true) =
                    (&re.datatype, re.datatype == im.datatype)
                else {
                    return Err(NoSeries::Records);
                };
                // `real` and `imag` are MATLAB's.
                if !matches!(names, ("r", "i") | ("real", "imag")) || !readable(part) {
                    return Err(NoSeries::Records);
                }
                let (re, im) = (re.byte_offset as usize, im.byte_offset as usize);
                let part_size = part.size().get() as usize;
                if re.max(im) + part_size > size {
                    return Err(NoSeries::Other);
                }
                Codec::Complex { part: *part, re, im, size }
            }
            Datatype::Array { .. } => return Err(NoSeries::Grid),
            Datatype::Reference { .. } | Datatype::VariableLength(_) => {
                return Err(NoSeries::Other)
            }
            // Bit fields, opaque data, numbers wider than any here.
            _ => Codec::Bytes(size),
        })
    }

    pub fn dtype(&self) -> DType {
        match self {
            Codec::Plain(t) => *t,
            Codec::Int(bits) | Codec::Enum(bits, _) => bits.dtype(),
            Codec::Float(f) if fits_single(f) => DType::F32,
            Codec::Float(_) => DType::F64,
            Codec::Bool => DType::Bool,
            Codec::Text => DType::Str,
            Codec::Complex { part, .. } if fits_single(part) => DType::C32,
            Codec::Complex { .. } => DType::C64,
            Codec::Bytes(_) => DType::Bytes,
        }
    }

    /// The type of the samples, and the names of their values where they have some.
    pub fn describe(self) -> (DType, Option<ValueTable>) {
        let dtype = self.dtype();
        match self {
            Codec::Enum(_, table) => (dtype, Some(table)),
            _ => (dtype, None),
        }
    }
}

/// `x * 2^e`, in two steps: `2^e` by itself may be out of an f64's reach when the product is
/// not.
fn scaled(x: f64, e: i32) -> f64 {
    let half = e / 2;
    x * 2f64.powi(half) * 2f64.powi(e - half)
}

fn float_of(bits: u128, l: &FloatingPointLayout) -> f64 {
    let field = |at: u8, size: u8| bits >> at & ((1u128 << size) - 1);
    let (ms, es) = (l.mantissa_size(), l.exponent_size());
    let mantissa = field(l.mantissa_location(), ms);
    let exponent = field(l.exponent_location(), es) as i64;
    let negative = bits >> l.sign_location() & 1 == 1;
    // The exponent of the mantissa's last bit.
    let at = |exponent: i64, digits: u8| {
        (exponent - i64::from(l.exponent_bias()) - i64::from(digits)).clamp(-4000, 4000) as i32
    };
    let top = (1i64 << es) - 1;
    let size = match l.mantissa_normalization() {
        MantissaNormalization::ImpliedLeadingOne if exponent == top => {
            if mantissa == 0 {
                f64::INFINITY
            } else {
                f64::NAN
            }
        }
        MantissaNormalization::ImpliedLeadingOne if exponent == 0 => {
            scaled(mantissa as f64, at(1, ms))
        }
        MantissaNormalization::ImpliedLeadingOne => {
            scaled((mantissa | 1 << ms) as f64, at(exponent, ms))
        }
        // x87, which is written as either of the two: the leading one is among the bits, and
        // there for infinity too.
        _ if exponent == top => {
            if mantissa & ((1 << (ms - 1)) - 1) == 0 {
                f64::INFINITY
            } else {
                f64::NAN
            }
        }
        _ => scaled(mantissa as f64, at(exponent.max(1), ms - 1)),
    };
    if negative {
        -size
    } else {
        size
    }
}

/// Reads of at least this many values are shared among threads.
const SHARED_FROM: u64 = 1 << 20;

/// `range` of a dataset, `width` values at each step of it, read in windows, one for each
/// thread, that begin and end with the chunks it is stored in -- unpacking them is what takes
/// the time.
fn windowed<T: Copy + Default + Send>(
    range: &Range<u64>,
    width: u64,
    chunk: u64,
    read: impl Fn(Range<u64>) -> Result<Vec<T>> + Sync,
) -> Result<Vec<T>> {
    let n = range.end - range.start;
    let threads = tsmodel::reader_threads() as u64;
    let step = n.div_ceil(threads).div_ceil(chunk.max(1)).saturating_mul(chunk.max(1));
    if n * width < SHARED_FROM || step >= n {
        return read(range.clone());
    }
    let mut out = vec![T::default(); (n * width) as usize];
    let failed = Mutex::new(None);
    std::thread::scope(|s| {
        let mut rest = out.as_mut_slice();
        let mut at = range.start;
        while at < range.end {
            let end = ((at / chunk.max(1)) * chunk.max(1)).saturating_add(step).min(range.end);
            let (part, after) = rest.split_at_mut(((end - at) * width) as usize);
            let window = at..end;
            (rest, at) = (after, end);
            let (read, failed) = (&read, &failed);
            s.spawn(move || {
                let result = read(window).and_then(|v| match v.len() == part.len() {
                    true => {
                        part.copy_from_slice(&v);
                        Ok(())
                    }
                    false => Err(short()),
                });
                if let Err(e) = result {
                    *failed.lock().expect("no reader panics with it") = Some(e);
                }
            });
        }
    });
    match failed.into_inner().expect("no reader panics with it") {
        Some(e) => Err(e),
        None => Ok(out),
    }
}

fn short() -> Error {
    Error::format("the dataset holds less than its size says")
}

/// The values in a box of a dataset, in the order they are stored in: where it starts and how
/// many there are along each dimension. `size` is how many bytes a value has in the file. The
/// product of `count` must be a size there is memory for.
pub fn read(
    data: &hdf5_pure::Dataset,
    codec: &Codec,
    size: usize,
    start: &[u64],
    count: &[u64],
) -> Result<Data> {
    if count.contains(&0) {
        return Ok(Data::empty(codec.dtype()));
    }
    // Shared among threads along the first dimension that has anything to share.
    let along = count.iter().position(|&n| n > 1).unwrap_or(0);
    let (Some(&first), Some(&rows)) = (start.get(along), count.get(along)) else {
        return Err(Error::format("a single value, not a series"));
    };
    let range = first..first + rows;
    let width: u64 = count[along + 1..].iter().product();
    let chunk = match data.layout() {
        Ok(Layout::Chunked { chunk_shape, .. }) => chunk_shape.get(along).copied().unwrap_or(1),
        _ => 1,
    };
    let region = |r: Range<u64>| {
        let (mut start, mut count) = (start.to_vec(), count.to_vec());
        (start[along], count[along]) = (r.start, r.end - r.start);
        (start, count)
    };
    /// Read with one of the crate's typed reads.
    macro_rules! plain {
        ($variant:ident, $read:ident) => {
            Data::$variant(windowed(&range, width, chunk, |r| {
                let (start, count) = region(r);
                data.$read(&start, &count).map_err(err)
            })?)
        };
    }
    // Read as bytes, each `size` of them made a value by `one`.
    fn raw<T: Copy + Default + Send>(
        (range, width, chunk): (&Range<u64>, u64, u64),
        size: usize,
        read: impl Fn(Range<u64>) -> Result<Vec<u8>> + Sync,
        one: impl Fn(&[u8]) -> T + Sync,
    ) -> Result<Vec<T>> {
        windowed(range, width, chunk, |r| {
            let n = ((r.end - r.start) * width) as usize;
            let bytes = read(r)?;
            let out: Vec<T> = bytes.chunks_exact(size.max(1)).map(&one).collect();
            if out.len() == n {
                Ok(out)
            } else {
                Err(short())
            }
        })
    }
    let bytes = |r: Range<u64>| {
        let (start, count) = region(r);
        data.read_raw_region(&start, &count).map_err(err)
    };
    let window = (&range, width, chunk);
    let ints = |bits: &IntBits| -> Result<Data> {
        macro_rules! int {
            ($variant:ident, $t:ty) => {
                Data::$variant(raw(window, size, bytes, |b| bits.decode(b) as $t)?)
            };
        }
        Ok(match bits.dtype() {
            DType::I8 => int!(I8, i8),
            DType::I16 => int!(I16, i16),
            DType::I32 => int!(I32, i32),
            DType::I64 => int!(I64, i64),
            DType::U8 => int!(U8, u8),
            DType::U16 => int!(U16, u16),
            DType::U32 => int!(U32, u32),
            _ => int!(U64, u64),
        })
    };
    let float = |part: &FloatingPointType, b: &[u8]| {
        float_of(gather(b, part.byte_order() == DatatypeByteOrder::BigEndian), &part.layout())
    };
    Ok(match codec {
        Codec::Plain(t) => match t {
            DType::I8 => plain!(I8, read_i8_region),
            DType::I16 => plain!(I16, read_i16_region),
            DType::I32 => plain!(I32, read_i32_region),
            DType::I64 => plain!(I64, read_i64_region),
            DType::U8 => plain!(U8, read_u8_region),
            DType::U16 => plain!(U16, read_u16_region),
            DType::U32 => plain!(U32, read_u32_region),
            DType::U64 => plain!(U64, read_u64_region),
            DType::F32 => plain!(F32, read_f32_region),
            _ => plain!(F64, read_f64_region),
        },
        Codec::Int(bits) | Codec::Enum(bits, _) => ints(bits)?,
        Codec::Bool => Data::Bool(raw(window, size, bytes, |b| b[0] != 0)?),
        Codec::Float(part) if fits_single(part) => {
            Data::F32(raw(window, size, bytes, |b| float(part, b) as f32)?)
        }
        Codec::Float(part) => Data::F64(raw(window, size, bytes, |b| float(part, b))?),
        Codec::Complex { part, re, im, .. } => {
            let width = part.size().get() as usize;
            let both =
                |b: &[u8]| [float(part, &b[*re..][..width]), float(part, &b[*im..][..width])];
            if fits_single(part) {
                let narrow = |b: &[u8]| both(b).map(|v| v as f32);
                Data::C32(raw(window, size, bytes, narrow)?)
            } else {
                Data::C64(raw(window, size, bytes, both)?)
            }
        }
        Codec::Text => {
            let (start, count) = region(range.clone());
            Data::strings(data.read_string_region(&start, &count).map_err(err)?)
        }
        Codec::Bytes(_) => {
            let all = bytes(range.clone())?;
            let mut out = VarArray::with_capacity(all.len() / size.max(1), all.len());
            all.chunks_exact(size.max(1)).for_each(|b| out.push(b));
            Data::Bytes(out)
        }
    })
}

/// One value from its bytes, for the types whose values are held where they are.
pub fn single(datatype: &Datatype, codec: &Codec, bytes: &[u8]) -> Option<Data> {
    if bytes.len() < datatype.type_size() as usize {
        return None;
    }
    let float = |t: &FloatingPointType, b: &[u8]| {
        let big = t.byte_order() == DatatypeByteOrder::BigEndian;
        float_of(gather(&b[..t.size().get() as usize], big), &t.layout())
    };
    let int = |bits: &IntBits| {
        let v = bits.decode(&bytes[..bits.size]);
        match bits.dtype() {
            DType::I8 => Data::I8(vec![v as i8]),
            DType::I16 => Data::I16(vec![v as i16]),
            DType::I32 => Data::I32(vec![v as i32]),
            DType::I64 => Data::I64(vec![v as i64]),
            DType::U8 => Data::U8(vec![v as u8]),
            DType::U16 => Data::U16(vec![v as u16]),
            DType::U32 => Data::U32(vec![v as u32]),
            _ => Data::U64(vec![v]),
        }
    };
    Some(match (codec, datatype) {
        (Codec::Plain(_), Datatype::FixedPoint(t)) => int(&IntBits::of(t)?),
        (Codec::Plain(DType::F32), Datatype::FloatingPoint(t)) => {
            Data::F32(vec![float(t, bytes) as f32])
        }
        (Codec::Plain(_), Datatype::FloatingPoint(t)) => Data::F64(vec![float(t, bytes)]),
        (Codec::Int(bits) | Codec::Enum(bits, _), _) => int(bits),
        (Codec::Float(t), _) if fits_single(t) => Data::F32(vec![float(t, bytes) as f32]),
        (Codec::Float(t), _) => Data::F64(vec![float(t, bytes)]),
        (Codec::Bool, _) => Data::Bool(vec![bytes[0] != 0]),
        (Codec::Complex { part, re, im, .. }, _) => {
            let both = [float(part, &bytes[*re..]), float(part, &bytes[*im..])];
            match fits_single(part) {
                true => Data::C32(vec![both.map(|v| v as f32)]),
                false => Data::C64(vec![both]),
            }
        }
        (Codec::Text, Datatype::String { .. }) => {
            let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
            Data::strings([String::from_utf8_lossy(&bytes[..end])])
        }
        (Codec::Bytes(size), _) => Data::bytes([&bytes[..*size]]),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_of_any_layout_are_made_out() {
        // The two usual ones, through the general way, against the machine's own.
        let order = DatatypeByteOrder::LittleEndian;
        let single = FloatingPointType::ieee754_binary32(order).layout();
        for v in [0.0f32, -0.0, 1.0, -2.5, 1e-45, 1.2e-38, f32::MAX, f32::INFINITY, 0.1] {
            let got = float_of(u128::from(v.to_bits()), &single);
            assert_eq!(got.to_bits(), f64::from(v).to_bits(), "{v}");
        }
        assert!(float_of(u128::from(f32::NAN.to_bits()), &single).is_nan());
        let double = FloatingPointType::ieee754_binary64(order).layout();
        for v in [1.0f64, -2.5e300, 5e-324, 2.2e-308, f64::MAX, f64::NEG_INFINITY, 0.1] {
            assert_eq!(float_of(u128::from(v.to_bits()), &double), v);
        }
    }

    #[test]
    fn integers_of_any_width_are_made_out() {
        let bits =
            |size, big, signed, offset, precision| IntBits { size, big, signed, offset, precision };
        assert_eq!(bits(3, false, true, 0, 24).decode(&[0xff, 0xff, 0xff]) as i64, -1);
        assert_eq!(bits(3, true, false, 0, 24).decode(&[0x01, 0x02, 0x03]), 0x010203);
        // Twelve bits, four up.
        assert_eq!(bits(2, false, false, 4, 12).decode(&0xabcfu16.to_le_bytes()), 0xabc);
        assert_eq!(bits(2, false, true, 4, 12).decode(&0xfffau16.to_le_bytes()) as i64, -1);
        assert_eq!(bits(8, false, false, 0, 64).decode(&u64::MAX.to_le_bytes()), u64::MAX);
    }

    #[test]
    fn windows_begin_with_chunks_and_miss_nothing() {
        let n = SHARED_FROM * 3 + 17;
        for (range, width, chunk) in
            [(0..n, 1, 1), (5..n, 1, 1000), (0..n, 1, n), (999..n - 1, 1, 65_536), (3..n, 2, 1000)]
        {
            let starts = Mutex::new(Vec::new());
            let got = windowed(&range, width, chunk, |r| {
                starts.lock().unwrap().push(r.start);
                Ok((r.start * width..r.end * width).collect::<Vec<u64>>())
            });
            let want: Vec<u64> = (range.start * width..range.end * width).collect();
            assert_eq!(got.unwrap(), want, "{range:?} {chunk}");
            for s in starts.into_inner().unwrap() {
                assert!(s == range.start || s % chunk == 0, "{s}");
            }
        }
        let failing = windowed::<u8>(&(0..n), 1, 1, |r| match r.start {
            0 => Ok(vec![0; (r.end - r.start) as usize]),
            _ => Err(Error::format("no")),
        });
        assert!(failing.is_err());
    }
}
