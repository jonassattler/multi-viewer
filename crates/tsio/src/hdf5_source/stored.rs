//! Datasets as they are read: one that is stored in the file from there, a virtual one from
//! the datasets it is made of, wherever they are.
//!
//! Where a virtual dataset has no part, or the part's dataset is missing, its values are its
//! fill value, as with the HDF5 library. One made of parts that may grow is as long as they
//! are when it is opened.

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use hdf5_pure::{FilterId, FormatError, Layout};
use tsmodel::{DType, Data, Error, Result, VarArray};

use super::decode::{self, Codec};
use super::file::{Files, Opened};
use super::mapping::{Selection, Spans, Virtual, UNLIMITED};
use super::{err, walk};

/// Virtual datasets made of virtual ones are followed this deep.
const DEPTH_MAX: usize = 16;
/// How many numbered datasets one mapping may go through.
const NUMBERED_MAX: u64 = 1 << 20;
/// Rows of a part that are nearer to each other than this are read together.
const GAP: u64 = 1024;
/// Parts are read in batches of this many, each batch by several threads.
const BATCH: usize = 64;

pub struct Stored {
    pub data: hdf5_pure::Dataset,
    /// Of a virtual dataset as long as its parts are now.
    pub shape: Vec<u64>,
    /// How many bytes the file it is in has.
    file_size: u64,
    parts: Option<Parts>,
}

struct Parts {
    /// The file that names the others.
    at: Opened,
    list: Vec<Part>,
    fill: Option<Vec<u8>>,
}

struct Part {
    file: String,
    dataset: String,
    source: Selection,
    target: Selection,
    /// How far it goes along the dimension where the target has no end.
    extent: Option<(usize, u64)>,
}

impl Part {
    fn describe(&self) -> String {
        match self.file.as_str() {
            "." => format!("\"{}\"", self.dataset),
            file => format!("\"{}\" in \"{file}\"", self.dataset),
        }
    }

    /// Where it goes in a dataset of this shape.
    fn places(&self, shape: &[u64]) -> Result<Spans> {
        let mut shape = shape.to_vec();
        if let Some((d, extent)) = self.extent {
            shape[d] = extent;
        }
        self.target.places(&shape)
    }

    /// The dataset its values are in; None where there is none.
    fn open(&self, files: &Files, at: &Opened, depth: usize) -> Result<Option<Stored>> {
        if depth >= DEPTH_MAX {
            return Err(Error::Unsupported(
                "a virtual dataset made of others in a circle, or too many deep".into(),
            ));
        }
        let Some(at) = files.get(at, &self.file) else { return Ok(None) };
        match at.file.dataset(&self.dataset) {
            Ok(data) => Stored::of(files, &at, &self.dataset, data, depth + 1).map(Some),
            Err(hdf5_pure::Error::Format(FormatError::PathNotFound(_)))
            | Err(hdf5_pure::Error::NotAGroup(_)) => Ok(None),
            Err(e) => Err(err(e)),
        }
    }
}

impl Stored {
    /// The dataset `data`, which is at `path` in the file `at`. `depth` is how many virtual
    /// datasets led here.
    pub fn of(
        files: &Files,
        at: &Opened,
        path: &str,
        data: hdf5_pure::Dataset,
        depth: usize,
    ) -> Result<Stored> {
        let shape = data.shape().map_err(err)?;
        let made = match data.layout() {
            Ok(Layout::Virtual) => Virtual::of(at, path)?,
            // Written down in a way the crate does not know yet, which may be a virtual one.
            Err(_) => Virtual::of(at, path).unwrap_or(None),
            Ok(_) => None,
        };
        let mut out = Stored { data, shape, file_size: at.bytes.size(), parts: None };
        if let Some(made) = made {
            let list = out.settle(files, at, made.mappings, depth)?;
            out.parts = Some(Parts { at: at.clone(), list, fill: made.fill });
        }
        Ok(out)
    }

    /// The parts as they are now, and the shape with them: a mapping without an end goes as
    /// far as its dataset does, or takes one numbered dataset after the other while there are
    /// more.
    fn settle(
        &mut self,
        files: &Files,
        at: &Opened,
        mappings: Vec<super::mapping::Mapping>,
        depth: usize,
    ) -> Result<Vec<Part>> {
        let damaged = || Error::format("the parts of the virtual dataset do not fit together");
        let mut list = Vec::with_capacity(mappings.len());
        let mut least = vec![0; self.shape.len()];
        let mut grown: Vec<Option<u64>> = vec![None; self.shape.len()];
        for m in mappings {
            m.target.least(&mut least);
            let mut part = Part {
                file: m.file.with(0),
                dataset: m.dataset.with(0),
                source: m.source,
                target: m.target,
                extent: None,
            };
            let Some(d) = part.target.unlimited() else {
                list.push(part);
                continue;
            };
            let Selection::Steps(steps) = part.target.clone() else { return Err(damaged()) };
            let end = grown.get_mut(d).ok_or_else(damaged)?;
            let mut reached = 0;
            if let (Some(along), Selection::Steps(from)) = (part.source.unlimited(), &part.source) {
                if let Some(source) = part.open(files, at, depth)? {
                    let extent = *source.shape.get(along).ok_or_else(damaged)?;
                    reached = steps[d].extent_of(from[along].picked(extent)).ok_or_else(damaged)?;
                }
                part.extent = Some((d, reached));
                list.push(part);
            } else {
                let numbered = m.file.is_numbered() || m.dataset.is_numbered();
                if !numbered || steps[d].count != UNLIMITED {
                    return Err(damaged());
                }
                for n in 0..NUMBERED_MAX {
                    let block = steps[d].nth(n).ok_or_else(damaged)?;
                    let mut target = steps.clone();
                    target[d] = block;
                    let part = Part {
                        file: m.file.with(n),
                        dataset: m.dataset.with(n),
                        source: part.source.clone(),
                        target: Selection::Steps(target),
                        extent: None,
                    };
                    if part.open(files, at, depth)?.is_none() {
                        break;
                    }
                    reached = block.extent_of(block.block).ok_or_else(damaged)?;
                    list.push(part);
                }
            }
            *end = Some(end.unwrap_or(0).max(reached));
        }
        for ((n, grown), least) in self.shape.iter_mut().zip(grown).zip(least) {
            *n = grown.map_or(*n, |end| end.max(least));
        }
        Ok(list)
    }

    pub fn is_virtual(&self) -> bool {
        self.parts.is_some()
    }

    /// What a virtual dataset is made of, at most `most` of it, each with whether it is there;
    /// and how many parts there are in all.
    pub fn parts(&self, files: &Files, most: usize) -> (Vec<(String, bool)>, usize) {
        let Some(parts) = &self.parts else { return (Vec::new(), 0) };
        let there = |p: &Part| !matches!(p.open(files, &parts.at, 0), Ok(None));
        let list = parts.list.iter().take(most).map(|p| (p.describe(), there(p))).collect();
        (list, parts.list.len())
    }

    /// The files a virtual dataset has parts in that are not there.
    pub fn missing<'a>(&'a self, files: &'a Files) -> impl Iterator<Item = &'a str> + 'a {
        self.parts.iter().flat_map(move |parts| {
            let names = parts.list.iter().map(|p| p.file.as_str()).filter(|&f| f != ".");
            names.filter(move |f| files.place(&parts.at, f).is_none())
        })
    }

    /// The values of a dataset that is a series, all or a range of them.
    pub fn read(&self, files: &Files, range: Option<Range<u64>>) -> Result<Data> {
        self.read_at(files, range, 0)
    }

    fn read_at(&self, files: &Files, range: Option<Range<u64>>, depth: usize) -> Result<Data> {
        let axis = self.axis()?;
        let range = range.unwrap_or(0..self.shape[axis]);
        tsmodel::check_range(&range, self.shape[axis])?;
        let (mut start, mut count) = (vec![0; self.shape.len()], vec![1; self.shape.len()]);
        (start[axis], count[axis]) = (range.start, range.end - range.start);
        self.area(files, &start, &count, depth)
    }

    fn axis(&self) -> Result<usize> {
        walk::axis(&self.shape).ok_or_else(|| Error::format("not one-dimensional"))
    }

    /// A box of the values.
    fn area(&self, files: &Files, start: &[u64], count: &[u64], depth: usize) -> Result<Data> {
        let datatype = self.data.datatype().map_err(err)?;
        let codec = Codec::of(&datatype).map_err(|_| Error::format("not a type of one value"))?;
        let size = datatype.type_size() as usize;
        let n = count.iter().fold(1, |n: u64, &c| n.saturating_mul(c));
        let bytes = n.saturating_mul(size as u64);
        if bytes > 1 << 30 && bytes > self.most(files) {
            return Err(Error::Unsupported(format!("{n} values, far more than the file can hold")));
        }
        let Some(parts) = &self.parts else {
            return decode::read(&self.data, &codec, size, start, count)
                .map_err(|e| explain(&self.data, e));
        };
        let axis = self.axis().map_err(|_| {
            Error::Unsupported(
                "itself virtual, and of several dimensions, which is not read".into(),
            )
        })?;
        let range = start[axis]..start[axis] + count[axis];
        // A type without a value of its own to begin with is text.
        let fill = parts.fill.as_ref().and_then(|b| decode::single(&datatype, &codec, b));
        let fill = fill.or_else(|| decode::single(&datatype, &codec, &vec![0; size]));
        let mut out = Canvas::new(&fill.unwrap_or_else(|| Data::strings([""])), n as usize);
        for batch in parts.list.chunks(BATCH) {
            let mut read: Vec<(usize, Result<Option<Fitted>>)> = Vec::new();
            let done = Mutex::new(&mut read);
            let items: Vec<(usize, &Part)> = batch.iter().enumerate().collect();
            tsmodel::parallel(&items, |&(i, part)| {
                let values = self
                    .part(files, &parts.at, part, axis, &range, &codec, depth)
                    .map_err(|e| within(part, e));
                done.lock().unwrap_or_else(PoisonError::into_inner).push((i, values));
            });
            // Where two parts have the same place, the later one has it.
            read.sort_by_key(|(i, _)| *i);
            for (_, values) in read {
                if let Some(values) = values? {
                    out.put(values);
                }
            }
        }
        Ok(out.finish())
    }

    /// What one part has of `range`, as values of the type `to`.
    #[allow(clippy::too_many_arguments)]
    fn part(
        &self,
        files: &Files,
        at: &Opened,
        part: &Part,
        axis: usize,
        range: &Range<u64>,
        to: &Codec,
        depth: usize,
    ) -> Result<Option<Fitted>> {
        let target = part.places(&self.shape)?;
        let line = target.line(axis)?;
        let from = line.partition_point(|s| s.1 <= range.start);
        let until = line.partition_point(|s| s.0 < range.end);
        let Some(line) = line.get(from..until).filter(|l| !l.is_empty()) else { return Ok(None) };
        // Where each range of the target begins, its size, and the number of its first value
        // among those of the part.
        let mut places: Vec<(u64, u64, u64)> = line
            .iter()
            .map(|&(start, end, before)| {
                let (a, b) = (start.max(range.start), end.min(range.end));
                (a - range.start, b - a, before + (a - start))
            })
            .collect();
        let Some(source) = part.open(files, at, depth)? else { return Ok(None) };
        let picked = part.source.places(&source.shape)?;
        // One that takes a whole dataset says nothing of how long that must be.
        let too_few = part.extent.is_none() && picked.size < target.size;
        if too_few || !picked.fits(&source.shape) {
            return Err(Error::format("it is smaller than what is taken of it"));
        }
        // Their numbers rise without a gap.
        let first = places[0].2;
        for p in &mut places {
            p.1 = p.1.min(picked.size.saturating_sub(p.2));
            p.2 -= first;
        }
        places.retain(|p| p.1 > 0);
        let Some(last) = places.last().map(|p| first + p.2 + p.1) else { return Ok(None) };
        let chunk = match source.data.layout() {
            Ok(Layout::Chunked { chunk_shape, .. }) => chunk_shape,
            _ => Vec::new(),
        };
        let gap = |d: usize| chunk.get(d).copied().unwrap_or(1).max(GAP);
        let mut values: Option<Data> = None;
        for p in picked.pieces((first, last), &gap) {
            let read = source.area(files, &p.start, &p.count, depth + 1)?;
            match &mut values {
                None if p.keep.is_empty() => values = Some(read),
                values => {
                    let values = values.get_or_insert_with(|| Data::empty(read.dtype()));
                    if p.keep.is_empty() {
                        append(values, &read, 0..read.len());
                    }
                    for (from, to) in p.keep {
                        append(values, &read, from as usize..to as usize);
                    }
                }
            }
        }
        let values = convert(values.unwrap_or_else(|| Data::empty(to.dtype())), to.dtype())?;
        if let (Data::Record(values), Codec::Record(packed)) = (&values, to) {
            if !values.is_empty() && *values.layout() != packed.layout {
                let (from, to) = (values.layout(), &packed.layout);
                return Err(Error::Unsupported(format!("its values are {from}, and not {to}")));
            }
        }
        if values.len() as u64 != last - first {
            return Err(Error::format("it holds less than its size says"));
        }
        Ok(Some(Fitted { places, values }))
    }

    /// The most bytes its values can come to.
    fn most(&self, files: &Files) -> u64 {
        let mut sizes = HashMap::new();
        self.sizes(files, 0, &mut sizes);
        // Deflate packs at most 1032 to 1, so files this small do not hold what a dataset
        // claims: it is damaged, or was made that long and never filled.
        let all = sizes.values().fold(self.file_size, |all, &n| all.saturating_add(n));
        all.saturating_mul(1100).saturating_add(1 << 30)
    }

    /// The sizes of the files its values are in.
    fn sizes(&self, files: &Files, depth: usize, into: &mut HashMap<PathBuf, u64>) {
        for part in self.parts.iter().flat_map(|p| &p.list) {
            let at = &self.parts.as_ref().expect("it has this part").at;
            if let Some(file) = files.get(at, &part.file) {
                let known = into.insert(file.path, file.bytes.size()).is_some();
                if let (false, Ok(Some(source))) = (known, part.open(files, at, depth)) {
                    source.sizes(files, depth + 1, into);
                }
            }
        }
    }
}

/// An error of a part, with which it is.
fn within(part: &Part, e: Error) -> Error {
    let text = |e: String| format!("its part {}: {e}", part.describe());
    match e {
        Error::Unsupported(e) => Error::Unsupported(text(e)),
        e => Error::Format(text(e.to_string())),
    }
}

/// Why a dataset cannot be read, in words of the file rather than of its format, where that
/// is known.
fn explain(data: &hdf5_pure::Dataset, e: Error) -> Error {
    let filters = data.filters().unwrap_or_default();
    let foreign = filters.iter().find_map(|f| match f {
        FilterId::Szip => Some("SZIP".to_owned()),
        FilterId::Custom(id) => Some(match id.get() {
            307 => "bzip2".into(),
            32001 => "Blosc".into(),
            32004 => "LZ4".into(),
            32008 => "Bitshuffle".into(),
            32015 => "Zstandard".into(),
            32026 => "Blosc2".into(),
            id => format!("filter {id}"),
        }),
        FilterId::Zfp => Some("ZFP".into()),
        _ => None,
    });
    if let Some(name) = foreign {
        return Error::Unsupported(format!("compressed with {name}, which cannot be read"));
    }
    match data.layout() {
        Err(l) if l.to_string().contains("data layout version") => Error::Unsupported(
            "compressed in a layout only HDF5 2.0 and later write, which cannot be read yet".into(),
        ),
        _ if e.to_string().contains("external files") => Error::Unsupported(
            "its values are in external files beside this one, which are not read".into(),
        ),
        _ => e,
    }
}

// --- putting values together ----------------------------------------------------------------

/// A part's values, and where they go: the place of each range, its size, and the number of
/// its first value.
struct Fitted {
    places: Vec<(u64, u64, u64)>,
    values: Data,
}

/// `$body` with the vectors of two columns of the same fixed-size type, else `$other`.
macro_rules! both {
    ($a:expr, $b:expr, |$x:ident, $y:ident| $body:expr, $other:expr) => {
        match ($a, $b) {
            (Data::Bool($x), Data::Bool($y)) => $body,
            (Data::I8($x), Data::I8($y)) => $body,
            (Data::I16($x), Data::I16($y)) => $body,
            (Data::I32($x), Data::I32($y)) => $body,
            (Data::I64($x), Data::I64($y)) => $body,
            (Data::U8($x), Data::U8($y)) => $body,
            (Data::U16($x), Data::U16($y)) => $body,
            (Data::U32($x), Data::U32($y)) => $body,
            (Data::U64($x), Data::U64($y)) => $body,
            (Data::F32($x), Data::F32($y)) => $body,
            (Data::F64($x), Data::F64($y)) => $body,
            (Data::C32($x), Data::C32($y)) => $body,
            (Data::C64($x), Data::C64($y)) => $body,
            _ => $other,
        }
    };
}

fn append(out: &mut Data, from: &Data, range: Range<usize>) {
    let var = |a: &mut VarArray, b: &VarArray| range.clone().for_each(|i| a.push(b.get(i)));
    both!(
        &mut *out,
        from,
        |a, b| a.extend_from_slice(&b[range]),
        match (out, from) {
            (Data::Str(a), Data::Str(b)) | (Data::Bytes(a), Data::Bytes(b)) => var(a, b),
            (Data::Record(a), Data::Record(b)) => a.append(b, range),
            _ => unreachable!("every piece of a dataset is of its type"),
        }
    )
}

/// A column that is filled in any order.
enum Canvas {
    Fixed(Data),
    /// Texts cannot be put in their place before all are known: which part each is from.
    Var {
        text: bool,
        fill: Vec<u8>,
        from: Vec<Option<(usize, usize)>>,
        parts: Vec<VarArray>,
    },
}

impl Canvas {
    /// `n` times the one value of `fill`.
    fn new(fill: &Data, n: usize) -> Canvas {
        if let Data::Record(one) = fill {
            return Canvas::Fixed(Data::Record(one.pick(&vec![0; n])));
        }
        let mut out = Data::empty(fill.dtype());
        both!(&mut out, fill, |a, b| a.resize(n, b[0]), {
            let fill = fill.bytes_at(0).or(fill.str_at(0).map(str::as_bytes)).unwrap_or_default();
            let text = out.dtype() == DType::Str;
            return Canvas::Var { text, fill: fill.to_vec(), from: vec![None; n], parts: vec![] };
        });
        Canvas::Fixed(out)
    }

    fn put(&mut self, part: Fitted) {
        let places = part.places.iter();
        let places = places.map(|p| (p.0 as usize, p.1 as usize, p.2 as usize));
        match self {
            Canvas::Fixed(Data::Record(out)) => {
                let Data::Record(values) = &part.values else {
                    unreachable!("a part is converted first")
                };
                places.for_each(|(at, n, first)| out.put(at, values, first..first + n));
            }
            Canvas::Fixed(out) => both!(
                out,
                &part.values,
                |a, b| for (at, n, first) in places {
                    a[at..at + n].copy_from_slice(&b[first..first + n]);
                },
                unreachable!("a part is converted first")
            ),
            Canvas::Var { from, parts, .. } => {
                for (at, n, first) in places {
                    for i in 0..n {
                        from[at + i] = Some((parts.len(), first + i));
                    }
                }
                let (Data::Str(values) | Data::Bytes(values)) = part.values else {
                    unreachable!("a part is converted first")
                };
                parts.push(values);
            }
        }
    }

    fn finish(self) -> Data {
        match self {
            Canvas::Fixed(data) => data,
            Canvas::Var { text, fill, from, parts } => {
                let mut out = VarArray::with_capacity(from.len(), 0);
                for place in from {
                    out.push(place.map_or(&fill, |(part, i)| parts[part].get(i)));
                }
                if text {
                    Data::Str(out)
                } else {
                    Data::Bytes(out)
                }
            }
        }
    }
}

/// A number made another type's as HDF5 does it: what is too large becomes the largest there
/// is, and what is behind the point is cut off for an integer.
trait Number: Sized {
    fn of_int(v: i128) -> Self;
    fn of_float(v: f64) -> Self;
}

macro_rules! numbers {
    ($($t:ty),*) => {$(
        impl Number for $t {
            fn of_int(v: i128) -> $t {
                v.clamp(<$t>::MIN as i128, <$t>::MAX as i128) as $t
            }
            fn of_float(v: f64) -> $t {
                v as $t
            }
        }
    )*};
}
numbers!(i8, i16, i32, i64, u8, u16, u32, u64);

macro_rules! floats {
    ($($t:ty),*) => {$(
        impl Number for $t {
            fn of_int(v: i128) -> $t {
                v as $t
            }
            fn of_float(v: f64) -> $t {
                v as $t
            }
        }
    )*};
}
floats!(f32, f64);

fn numbers<T: Number>(data: &Data) -> Option<Vec<T>> {
    macro_rules! each {
        ($v:expr, $how:ident, $through:ty) => {
            $v.iter().map(|&x| T::$how(x as $through)).collect()
        };
    }
    Some(match data {
        Data::Bool(v) => each!(v, of_int, i128),
        Data::I8(v) => each!(v, of_int, i128),
        Data::I16(v) => each!(v, of_int, i128),
        Data::I32(v) => each!(v, of_int, i128),
        Data::I64(v) => each!(v, of_int, i128),
        Data::U8(v) => each!(v, of_int, i128),
        Data::U16(v) => each!(v, of_int, i128),
        Data::U32(v) => each!(v, of_int, i128),
        Data::U64(v) => each!(v, of_int, i128),
        Data::F32(v) => each!(v, of_float, f64),
        Data::F64(v) => each!(v, of_float, f64),
        Data::C32(_) | Data::C64(_) | Data::Str(_) | Data::Bytes(_) | Data::Record(_) => {
            return None
        }
    })
}

/// The values as those of another type.
fn convert(data: Data, to: DType) -> Result<Data> {
    if data.dtype() == to {
        return Ok(data);
    }
    let converted = match (to, &data) {
        (DType::I8, d) => numbers(d).map(Data::I8),
        (DType::I16, d) => numbers(d).map(Data::I16),
        (DType::I32, d) => numbers(d).map(Data::I32),
        (DType::I64, d) => numbers(d).map(Data::I64),
        (DType::U8, d) => numbers(d).map(Data::U8),
        (DType::U16, d) => numbers(d).map(Data::U16),
        (DType::U32, d) => numbers(d).map(Data::U32),
        (DType::U64, d) => numbers(d).map(Data::U64),
        (DType::F32, d) => numbers(d).map(Data::F32),
        (DType::F64, d) => numbers(d).map(Data::F64),
        (DType::C32, Data::C64(v)) => {
            Some(Data::C32(v.iter().map(|c| c.map(|x| x as f32)).collect()))
        }
        (DType::C64, Data::C32(v)) => Some(Data::C64(v.iter().map(|c| c.map(f64::from)).collect())),
        _ => None,
    };
    converted.ok_or_else(|| {
        Error::Unsupported(format!("its values are {}, which do not become {to}", data.dtype()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_become_those_of_another_type() {
        let big = Data::F64(vec![1.9, -1.9, 1e9, f64::NAN, f64::NEG_INFINITY]);
        assert_eq!(
            convert(big, DType::I16).unwrap(),
            Data::I16(vec![1, -1, i16::MAX, 0, i16::MIN])
        );
        let wide = Data::U64(vec![u64::MAX, 3]);
        assert_eq!(convert(wide, DType::I64).unwrap(), Data::I64(vec![i64::MAX, 3]));
        assert_eq!(convert(Data::I8(vec![-1]), DType::U32).unwrap(), Data::U32(vec![0]));
        assert_eq!(convert(Data::I32(vec![-7]), DType::F32).unwrap(), Data::F32(vec![-7.0]));
        assert!(convert(Data::strings(["a"]), DType::F32).is_err());
        assert!(convert(Data::F32(vec![1.0]), DType::Str).is_err());
    }

    #[test]
    fn a_canvas_keeps_its_fill_where_nothing_is_put() {
        let mut c = Canvas::new(&Data::I16(vec![-1]), 6);
        let values = Data::I16(vec![5, 6, 7]);
        c.put(Fitted { places: vec![(0, 1, 0), (3, 2, 1)], values });
        assert_eq!(c.finish(), Data::I16(vec![5, -1, -1, 6, 7, -1]));
        let mut c = Canvas::new(&Data::strings(["-"]), 4);
        c.put(Fitted { places: vec![(1, 2, 0)], values: Data::strings(["a", "b"]) });
        c.put(Fitted { places: vec![(2, 1, 0)], values: Data::strings(["later"]) });
        assert_eq!(c.finish(), Data::strings(["-", "a", "later", "-"]));
    }
}
