//! Typed columns of samples. Every format's native types are kept as they are (a CAN ID
//! stays a u32, a payload stays bytes); conversion to f64 happens only where something is
//! plotted, so nothing is lost on the way in.

use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

use crate::bitmap::Bitmap;
use crate::records::Records;

/// The type of one sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DType {
    Bool,
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
    F32,
    F64,
    /// Complex number of two f32 (re, im).
    C32,
    /// Complex number of two f64 (re, im).
    C64,
    /// UTF-8 text.
    Str,
    /// Raw bytes, fixed or variable length per sample (CAN payloads, MIME samples, …).
    Bytes,
    /// Several values with names, and others within them: see [`crate::records`].
    Record,
}

impl DType {
    /// Has a natural mapping to one real number per sample.
    pub fn is_numeric(self) -> bool {
        !matches!(self, DType::C32 | DType::C64 | DType::Str | DType::Bytes | DType::Record)
    }

    /// Can be drawn as a line. A complex number is two numbers, and nothing says which of them,
    /// or what of both, is meant: a script has to say it.
    pub fn is_plottable(self) -> bool {
        self.is_numeric()
    }

    pub fn is_integer(self) -> bool {
        matches!(
            self,
            DType::I8
                | DType::I16
                | DType::I32
                | DType::I64
                | DType::U8
                | DType::U16
                | DType::U32
                | DType::U64
        )
    }

    pub fn name(self) -> &'static str {
        match self {
            DType::Bool => "bool",
            DType::I8 => "int8",
            DType::I16 => "int16",
            DType::I32 => "int32",
            DType::I64 => "int64",
            DType::U8 => "uint8",
            DType::U16 => "uint16",
            DType::U32 => "uint32",
            DType::U64 => "uint64",
            DType::F32 => "float32",
            DType::F64 => "float64",
            DType::C32 => "complex64",
            DType::C64 => "complex128",
            DType::Str => "string",
            DType::Bytes => "bytes",
            DType::Record => "compound",
        }
    }
}

impl fmt::Display for DType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Variable-length elements stored back to back: element i is `data[offsets[i]..offsets[i+1]]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VarArray {
    offsets: Vec<usize>,
    data: Vec<u8>,
}

impl Default for VarArray {
    fn default() -> Self {
        VarArray { offsets: vec![0], data: Vec::new() }
    }
}

impl VarArray {
    pub fn with_capacity(elements: usize, bytes: usize) -> Self {
        let mut offsets = Vec::with_capacity(elements + 1);
        offsets.push(0);
        VarArray { offsets, data: Vec::with_capacity(bytes) }
    }

    pub fn push(&mut self, element: &[u8]) {
        self.data.extend_from_slice(element);
        self.offsets.push(self.data.len());
    }

    pub fn len(&self) -> usize {
        self.offsets.len() - 1
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, i: usize) -> &[u8] {
        &self.data[self.offsets[i]..self.offsets[i + 1]]
    }

    pub fn iter(&self) -> impl Iterator<Item = &[u8]> + '_ {
        self.offsets.windows(2).map(|w| &self.data[w[0]..w[1]])
    }

    pub fn slice(&self, start: usize, end: usize) -> VarArray {
        let mut out = VarArray::with_capacity(end - start, 0);
        for i in start..end {
            out.push(self.get(i));
        }
        out
    }

    pub fn byte_size(&self) -> usize {
        self.data.len() + self.offsets.len() * std::mem::size_of::<usize>()
    }
}

/// A column of samples of one [`DType`].
#[derive(Clone, Debug, PartialEq)]
pub enum Data {
    Bool(Vec<bool>),
    I8(Vec<i8>),
    I16(Vec<i16>),
    I32(Vec<i32>),
    I64(Vec<i64>),
    U8(Vec<u8>),
    U16(Vec<u16>),
    U32(Vec<u32>),
    U64(Vec<u64>),
    F32(Vec<f32>),
    F64(Vec<f64>),
    C32(Vec<[f32; 2]>),
    C64(Vec<[f64; 2]>),
    /// UTF-8 strings (guaranteed valid by [`Data::push_str`] / constructors).
    Str(VarArray),
    Bytes(VarArray),
    Record(Records),
}

/// Run `$body` with `$v` bound to the inner Vec of every fixed-width variant.
macro_rules! fixed_dispatch {
    ($data:expr, $v:ident => $body:expr, $var:ident => $varbody:expr) => {
        match $data {
            Data::Bool($v) => $body,
            Data::I8($v) => $body,
            Data::I16($v) => $body,
            Data::I32($v) => $body,
            Data::I64($v) => $body,
            Data::U8($v) => $body,
            Data::U16($v) => $body,
            Data::U32($v) => $body,
            Data::U64($v) => $body,
            Data::F32($v) => $body,
            Data::F64($v) => $body,
            Data::C32($v) => $body,
            Data::C64($v) => $body,
            Data::Str($var) => $varbody,
            Data::Bytes($var) => $varbody,
            Data::Record($var) => $varbody,
        }
    };
}

impl Data {
    pub fn empty(dtype: DType) -> Data {
        match dtype {
            DType::Bool => Data::Bool(Vec::new()),
            DType::I8 => Data::I8(Vec::new()),
            DType::I16 => Data::I16(Vec::new()),
            DType::I32 => Data::I32(Vec::new()),
            DType::I64 => Data::I64(Vec::new()),
            DType::U8 => Data::U8(Vec::new()),
            DType::U16 => Data::U16(Vec::new()),
            DType::U32 => Data::U32(Vec::new()),
            DType::U64 => Data::U64(Vec::new()),
            DType::F32 => Data::F32(Vec::new()),
            DType::F64 => Data::F64(Vec::new()),
            DType::C32 => Data::C32(Vec::new()),
            DType::C64 => Data::C64(Vec::new()),
            DType::Str => Data::Str(VarArray::default()),
            DType::Bytes => Data::Bytes(VarArray::default()),
            DType::Record => Data::Record(Records::default()),
        }
    }

    pub fn strings<S: AsRef<str>>(items: impl IntoIterator<Item = S>) -> Data {
        let mut a = VarArray::default();
        for s in items {
            a.push(s.as_ref().as_bytes());
        }
        Data::Str(a)
    }

    pub fn bytes<B: AsRef<[u8]>>(items: impl IntoIterator<Item = B>) -> Data {
        let mut a = VarArray::default();
        for b in items {
            a.push(b.as_ref());
        }
        Data::Bytes(a)
    }

    pub fn dtype(&self) -> DType {
        match self {
            Data::Bool(_) => DType::Bool,
            Data::I8(_) => DType::I8,
            Data::I16(_) => DType::I16,
            Data::I32(_) => DType::I32,
            Data::I64(_) => DType::I64,
            Data::U8(_) => DType::U8,
            Data::U16(_) => DType::U16,
            Data::U32(_) => DType::U32,
            Data::U64(_) => DType::U64,
            Data::F32(_) => DType::F32,
            Data::F64(_) => DType::F64,
            Data::C32(_) => DType::C32,
            Data::C64(_) => DType::C64,
            Data::Str(_) => DType::Str,
            Data::Bytes(_) => DType::Bytes,
            Data::Record(_) => DType::Record,
        }
    }

    pub fn len(&self) -> usize {
        fixed_dispatch!(self, v => v.len(), a => a.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn slice(&self, start: usize, end: usize) -> Data {
        match self {
            Data::Bool(v) => Data::Bool(v[start..end].to_vec()),
            Data::I8(v) => Data::I8(v[start..end].to_vec()),
            Data::I16(v) => Data::I16(v[start..end].to_vec()),
            Data::I32(v) => Data::I32(v[start..end].to_vec()),
            Data::I64(v) => Data::I64(v[start..end].to_vec()),
            Data::U8(v) => Data::U8(v[start..end].to_vec()),
            Data::U16(v) => Data::U16(v[start..end].to_vec()),
            Data::U32(v) => Data::U32(v[start..end].to_vec()),
            Data::U64(v) => Data::U64(v[start..end].to_vec()),
            Data::F32(v) => Data::F32(v[start..end].to_vec()),
            Data::F64(v) => Data::F64(v[start..end].to_vec()),
            Data::C32(v) => Data::C32(v[start..end].to_vec()),
            Data::C64(v) => Data::C64(v[start..end].to_vec()),
            Data::Str(a) => Data::Str(a.slice(start, end)),
            Data::Bytes(a) => Data::Bytes(a.slice(start, end)),
            Data::Record(r) => Data::Record(r.slice(start, end)),
        }
    }

    /// The samples at `which`, in that order.
    pub fn pick(&self, which: &[usize]) -> Data {
        fn of<T: Copy>(v: &[T], which: &[usize]) -> Vec<T> {
            which.iter().map(|&i| v[i]).collect()
        }
        let var = |a: &VarArray| {
            let mut out = VarArray::with_capacity(which.len(), 0);
            which.iter().for_each(|&i| out.push(a.get(i)));
            out
        };
        match self {
            Data::Bool(v) => Data::Bool(of(v, which)),
            Data::I8(v) => Data::I8(of(v, which)),
            Data::I16(v) => Data::I16(of(v, which)),
            Data::I32(v) => Data::I32(of(v, which)),
            Data::I64(v) => Data::I64(of(v, which)),
            Data::U8(v) => Data::U8(of(v, which)),
            Data::U16(v) => Data::U16(of(v, which)),
            Data::U32(v) => Data::U32(of(v, which)),
            Data::U64(v) => Data::U64(of(v, which)),
            Data::F32(v) => Data::F32(of(v, which)),
            Data::F64(v) => Data::F64(of(v, which)),
            Data::C32(v) => Data::C32(of(v, which)),
            Data::C64(v) => Data::C64(of(v, which)),
            Data::Str(a) => Data::Str(var(a)),
            Data::Bytes(a) => Data::Bytes(var(a)),
            Data::Record(r) => Data::Record(r.pick(which)),
        }
    }

    /// Sample i as f64; None for what is not one number, such as text and complex numbers.
    pub fn get_f64(&self, i: usize) -> Option<f64> {
        Some(match self {
            Data::Bool(v) => v[i] as u8 as f64,
            Data::I8(v) => v[i] as f64,
            Data::I16(v) => v[i] as f64,
            Data::I32(v) => v[i] as f64,
            Data::I64(v) => v[i] as f64,
            Data::U8(v) => v[i] as f64,
            Data::U16(v) => v[i] as f64,
            Data::U32(v) => v[i] as f64,
            Data::U64(v) => v[i] as f64,
            Data::F32(v) => v[i] as f64,
            Data::F64(v) => v[i],
            Data::C32(_) | Data::C64(_) | Data::Str(_) | Data::Bytes(_) | Data::Record(_) => {
                return None
            }
        })
    }

    /// The whole column as f64; None where [`Data::get_f64`] is.
    pub fn to_f64(&self) -> Option<Vec<f64>> {
        fn conv<T: Copy>(v: &[T], f: impl Fn(T) -> f64) -> Vec<f64> {
            v.iter().map(|&x| f(x)).collect()
        }
        Some(match self {
            Data::Bool(v) => conv(v, |x| x as u8 as f64),
            Data::I8(v) => conv(v, |x| x as f64),
            Data::I16(v) => conv(v, |x| x as f64),
            Data::I32(v) => conv(v, |x| x as f64),
            Data::I64(v) => conv(v, |x| x as f64),
            Data::U8(v) => conv(v, |x| x as f64),
            Data::U16(v) => conv(v, |x| x as f64),
            Data::U32(v) => conv(v, |x| x as f64),
            Data::U64(v) => conv(v, |x| x as f64),
            Data::F32(v) => conv(v, |x| x as f64),
            Data::F64(v) => v.clone(),
            Data::C32(_) | Data::C64(_) | Data::Str(_) | Data::Bytes(_) | Data::Record(_) => {
                return None
            }
        })
    }

    /// Sample i written for a person.
    pub fn format(&self, i: usize) -> String {
        match self {
            Data::Bool(v) => v[i].to_string(),
            Data::I8(v) => v[i].to_string(),
            Data::I16(v) => v[i].to_string(),
            Data::I32(v) => v[i].to_string(),
            Data::I64(v) => v[i].to_string(),
            Data::U8(v) => v[i].to_string(),
            Data::U16(v) => v[i].to_string(),
            Data::U32(v) => v[i].to_string(),
            Data::U64(v) => v[i].to_string(),
            Data::F32(v) => v[i].to_string(),
            Data::F64(v) => v[i].to_string(),
            Data::C32(v) => format!("{}{:+}i", v[i][0], v[i][1]),
            Data::C64(v) => format!("{}{:+}i", v[i][0], v[i][1]),
            Data::Str(a) => String::from_utf8_lossy(a.get(i)).into_owned(),
            Data::Bytes(a) => {
                a.get(i).iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
            }
            Data::Record(r) => r.format(i),
        }
    }

    pub fn str_at(&self, i: usize) -> Option<&str> {
        match self {
            Data::Str(a) => std::str::from_utf8(a.get(i)).ok(),
            _ => None,
        }
    }

    pub fn bytes_at(&self, i: usize) -> Option<&[u8]> {
        match self {
            Data::Bytes(a) | Data::Str(a) => Some(a.get(i)),
            _ => None,
        }
    }

    /// Approximate heap size, for the cache's accounting.
    pub fn byte_size(&self) -> usize {
        fixed_dispatch!(self, v => std::mem::size_of_val(v.as_slice()), a => a.byte_size())
    }
}

/// A column plus which of its samples are valid.
#[derive(Clone, Debug, PartialEq)]
pub struct Values {
    pub data: Data,
    /// None means every sample is valid.
    pub validity: Option<Bitmap>,
}

impl From<Data> for Values {
    fn from(data: Data) -> Self {
        Values { data, validity: None }
    }
}

impl Values {
    pub fn new(data: Data, validity: Option<Bitmap>) -> Self {
        if let Some(v) = &validity {
            assert_eq!(v.len(), data.len(), "validity length must match data length");
        }
        // A bitmap that marks nothing invalid carries no information.
        let validity = validity.filter(|v| !v.all_set());
        Values { data, validity }
    }

    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn dtype(&self) -> DType {
        self.data.dtype()
    }

    pub fn is_valid(&self, i: usize) -> bool {
        self.validity.as_ref().is_none_or(|v| v.get(i))
    }

    pub fn slice(&self, start: usize, end: usize) -> Values {
        Values::new(
            self.data.slice(start, end),
            self.validity.as_ref().map(|v| v.slice(start, end)),
        )
    }

    /// Which samples have a value: not those that are invalid, or no number.
    pub fn known(&self) -> Vec<usize> {
        let number = |i: &usize| self.data.get_f64(*i).is_none_or(|v| !v.is_nan());
        (0..self.len()).filter(|&i| self.is_valid(i)).filter(number).collect()
    }

    /// The samples at `which`, in that order.
    pub fn pick(&self, which: &[usize]) -> Values {
        let valid =
            |v: &Bitmap| Bitmap::from_bools(&which.iter().map(|&i| v.get(i)).collect::<Vec<_>>());
        Values::new(self.data.pick(which), self.validity.as_ref().map(valid))
    }

    /// The column as f64 for plotting, invalid samples as NaN; None for what is not one number.
    pub fn to_f64(&self) -> Option<Vec<f64>> {
        let mut out = self.data.to_f64()?;
        if let Some(valid) = &self.validity {
            for (i, x) in out.iter_mut().enumerate() {
                if !valid.get(i) {
                    *x = f64::NAN;
                }
            }
        }
        Some(out)
    }

    pub fn format(&self, i: usize) -> String {
        if self.is_valid(i) {
            self.data.format(i)
        } else {
            "<invalid>".to_owned()
        }
    }

    pub fn byte_size(&self) -> usize {
        self.data.byte_size() + self.validity.as_ref().map_or(0, Bitmap::byte_size)
    }

    /// Summary statistics over valid, finite samples; None for what is not one number.
    pub fn stats(&self) -> Option<Stats> {
        if !self.dtype().is_plottable() {
            return None;
        }
        let mut s = Stats {
            count: self.len() as u64,
            valid: 0,
            min: f64::INFINITY,
            max: -f64::INFINITY,
            mean: 0.0,
        };
        // Welford's running mean stays accurate for long columns of large values.
        for i in 0..self.len() {
            if !self.is_valid(i) {
                continue;
            }
            let x = self.data.get_f64(i).unwrap_or(f64::NAN);
            if !x.is_finite() {
                continue;
            }
            s.valid += 1;
            s.min = s.min.min(x);
            s.max = s.max.max(x);
            s.mean += (x - s.mean) / s.valid as f64;
        }
        if s.valid == 0 {
            s.min = f64::NAN;
            s.max = f64::NAN;
            s.mean = f64::NAN;
        }
        Some(s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    /// All samples.
    pub count: u64,
    /// Valid, finite samples, the ones min/max/mean are taken over.
    pub valid: u64,
    pub min: f64,
    pub max: f64,
    pub mean: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_with_a_value_are_picked() {
        let valid = Bitmap::from_bools(&[true, false, true, true]);
        let v = Values::new(Data::F64(vec![1.0, 2.0, f64::NAN, 4.0]), Some(valid.clone()));
        assert_eq!(v.known(), [0, 3]);
        assert_eq!(v.pick(&v.known()), Values::from(Data::F64(vec![1.0, 4.0])));
        assert_eq!(v.pick(&[1, 3]).validity, Some(Bitmap::from_bools(&[false, true])));
        let text = Values::new(Data::strings(["a", "b", "", "d"]), Some(valid));
        assert_eq!(text.known(), [0, 2, 3], "an empty text is one");
        assert_eq!(text.pick(&[3, 0]).data, Data::strings(["d", "a"]));
    }

    #[test]
    fn var_array() {
        let d = Data::strings(["a", "", "héllo"]);
        assert_eq!(d.len(), 3);
        assert_eq!(d.str_at(2), Some("héllo"));
        assert_eq!(d.str_at(1), Some(""));
        assert_eq!(d.slice(1, 3), Data::strings(["", "héllo"]));
        let b = Data::bytes([vec![1u8, 2], vec![0xff]]);
        assert_eq!(b.format(0), "01 02");
        assert_eq!(b.to_f64(), None);
    }

    #[test]
    fn invalid_samples_are_nan_and_skipped_in_stats() {
        let v = Values::new(
            Data::I16(vec![1, -5, 7, 100]),
            Some(Bitmap::from_bools(&[true, true, true, false])),
        );
        let f = v.to_f64().unwrap();
        assert_eq!(&f[..3], &[1.0, -5.0, 7.0]);
        assert!(f[3].is_nan());
        let s = v.stats().unwrap();
        assert_eq!((s.count, s.valid, s.min, s.max), (4, 3, -5.0, 7.0));
        assert!((s.mean - 1.0).abs() < 1e-12);
        assert_eq!(v.format(3), "<invalid>");
    }

    #[test]
    fn all_valid_bitmap_is_dropped() {
        let v = Values::new(Data::U8(vec![1, 2]), Some(Bitmap::new(2, true)));
        assert!(v.validity.is_none());
    }

    #[test]
    fn slicing_keeps_validity() {
        let v = Values::new(
            Data::F64(vec![0.0, 1.0, 2.0, 3.0]),
            Some(Bitmap::from_bools(&[true, false, true, true])),
        );
        let s = v.slice(1, 3);
        assert_eq!(s.data, Data::F64(vec![1.0, 2.0]));
        assert!(!s.is_valid(0) && s.is_valid(1));
        // The remaining slice is fully valid, so the bitmap goes away.
        assert!(v.slice(2, 4).validity.is_none());
    }

    #[test]
    fn a_complex_number_is_not_one_number() {
        let d = Data::C64(vec![[3.0, 4.0]]);
        assert_eq!((d.to_f64(), d.get_f64(0)), (None, None));
        assert_eq!(d.format(0), "3+4i");
        assert!(!DType::C64.is_plottable() && !DType::C64.is_numeric());
        assert!(Values::from(d).stats().is_none());
    }

    #[test]
    fn stats_of_empty_or_all_nan() {
        let s = Values::from(Data::F32(vec![f32::NAN])).stats().unwrap();
        assert_eq!(s.valid, 0);
        assert!(s.min.is_nan());
        assert!(Values::from(Data::strings(["x"])).stats().is_none());
    }
}

/// f64 samples shared rather than copied: a cached series' own when they are f64 and whole
/// already (no sample invalid), else a vector of their own. Plots and time bases hold these,
/// so a series read as f64 is in memory once however many hold it.
#[derive(Clone)]
pub struct F64s(Shared);

#[derive(Clone)]
enum Shared {
    Series(Arc<Values>),
    Own(Arc<Vec<f64>>),
}

impl F64s {
    /// The values as f64, NaN where invalid; None when they are not numbers.
    pub fn of(values: &Arc<Values>) -> Option<F64s> {
        if matches!(values.data, Data::F64(_)) && values.validity.is_none() {
            return Some(F64s(Shared::Series(values.clone())));
        }
        values.to_f64().map(F64s::from)
    }

    /// Whether the two are the same samples in memory, not only equal ones.
    pub fn same(a: &F64s, b: &F64s) -> bool {
        std::ptr::eq(a.as_ptr(), b.as_ptr()) && a.len() == b.len()
    }

    /// Whether these are a cached series' own samples, held by it as well.
    pub fn is_shared(&self) -> bool {
        matches!(self.0, Shared::Series(_))
    }
}

impl From<Vec<f64>> for F64s {
    fn from(v: Vec<f64>) -> F64s {
        F64s(Shared::Own(Arc::new(v)))
    }
}

impl Deref for F64s {
    type Target = [f64];

    fn deref(&self) -> &[f64] {
        match &self.0 {
            Shared::Series(v) => match &v.data {
                Data::F64(x) => x,
                _ => unreachable!("only f64 values are shared"),
            },
            Shared::Own(v) => v,
        }
    }
}

impl PartialEq for F64s {
    fn eq(&self, other: &F64s) -> bool {
        self[..] == other[..]
    }
}

impl fmt::Debug for F64s {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}
