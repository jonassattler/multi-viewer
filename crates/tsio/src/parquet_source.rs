//! Parquet into the internal model, in either of two layouts:
//!
//! - **wide**: one column per signal, every column sharing one time base (a timestamp
//!   column, a column named like time, or else the row index -- flagged for the user);
//! - **long**: rows of (name, time, value[, unit]); each distinct name becomes a series
//!   with its own time base.
//!
//! The layout is detected from the schema and can be forced. Opening reads only the footer
//! (plus the time column, or the name column of a long file); a series is read when asked,
//! one projected column at a time.
//!
//! Timestamps become seconds since the earliest timestamp of the file, which becomes the
//! dataset's start time, so files can still be aligned on absolute time.

use std::collections::HashMap;
use std::fs::File;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use arrow_array::cast::AsArray;
use arrow_array::types::{
    Float32Type, Float64Type, Int16Type, Int32Type, Int64Type, Int8Type, UInt16Type, UInt32Type,
    UInt64Type, UInt8Type,
};
use arrow_array::{Array, ArrayRef, UInt32Array};
use arrow_cast::display::{ArrayFormatter, FormatOptions};
use arrow_schema::{DataType, Field, Fields, TimeUnit};
use bytes::Bytes;
use parquet::arrow::arrow_reader::{
    ArrowReaderMetadata, ArrowReaderOptions, ParquetRecordBatchReaderBuilder, RowSelection,
};
use parquet::arrow::ProjectionMask;
use regex::Regex;
use tsmodel::timeguess::{self, Candidate, Monotonic};
use tsmodel::{
    Bitmap, Confidence, Context, DType, Data, Dataset, Error, GroupKind, MetaValue, Origin,
    Quantity, Result, SeriesId, SeriesInfo, Source, TimeBase, TimeBaseId, TimeKind, Unit, Values,
};

/// How to read the table; `Auto` decides from the schema.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Layout {
    #[default]
    Auto,
    /// One column per series; `time` names the time column, None for the row index.
    Wide { time: Option<String> },
    /// Rows of (name, time, value[, unit]).
    Long { name: String, time: String, value: String, unit: Option<String> },
}

fn perr(e: parquet::errors::ParquetError) -> Error {
    Error::Format(format!("Parquet: {e}"))
}

fn aerr(e: arrow_schema::ArrowError) -> Error {
    Error::Format(format!("Arrow: {e}"))
}

#[derive(Clone)]
enum Input {
    Path(PathBuf),
    Memory(Bytes),
}

/// A column of the file: its root index and, inside struct columns, the child path.
#[derive(Clone, Debug)]
struct ColumnRef {
    root: usize,
    path: Vec<usize>,
    field: Field,
}

struct LongIndex {
    /// Row numbers of each series, in file order.
    rows: Vec<Arc<UInt32Array>>,
    time: ColumnRef,
    value: ColumnRef,
}

pub struct ParquetSource {
    input: Input,
    meta: ArrowReaderMetadata,
    /// For wide files: the column behind each series.
    columns: Vec<ColumnRef>,
    long: Option<LongIndex>,
    /// Timestamps are seconds after this instant (ns since epoch).
    origin_ns: i64,
    /// Whole columns read for the long layout, by root index.
    cache: Mutex<HashMap<usize, ArrayRef>>,
}

/// `names` is what its time may be called besides what is known.
pub fn open(
    path: &Path,
    layout: &Layout,
    names: Option<&Regex>,
) -> Result<(Dataset, Arc<dyn Source>)> {
    open_input(Input::Path(path.to_owned()), Origin::from_path(path, "Parquet"), layout, names)
}

/// Open Parquet bytes held in memory (tests, embedded files).
pub fn open_bytes(bytes: Bytes, name: &str, layout: &Layout) -> Result<(Dataset, Arc<dyn Source>)> {
    let mut origin = Origin::from_path(name, "Parquet");
    origin.size = bytes.len() as u64;
    open_input(Input::Memory(bytes), origin, layout, None)
}

fn load_meta(input: &Input) -> Result<ArrowReaderMetadata> {
    let options = ArrowReaderOptions::new();
    match input {
        Input::Path(p) => ArrowReaderMetadata::load(&File::open(p)?, options).map_err(perr),
        Input::Memory(b) => ArrowReaderMetadata::load(b, options).map_err(perr),
    }
}

impl ParquetSource {
    /// Read one root column, whole or a row range, as one array.
    fn read_root(&self, root: usize, rows: Option<Range<usize>>) -> Result<ArrayRef> {
        macro_rules! build {
            ($reader:expr) => {{
                let schema = self.meta.parquet_schema().clone();
                let mut builder =
                    ParquetRecordBatchReaderBuilder::new_with_metadata($reader, self.meta.clone())
                        .with_projection(ProjectionMask::roots(&schema, [root]))
                        .with_batch_size(64 * 1024);
                if let Some(r) = rows.clone() {
                    builder = builder.with_row_selection(RowSelection::from_consecutive_ranges(
                        std::iter::once(r),
                        self.rows(),
                    ));
                }
                let reader = builder.build().map_err(perr)?;
                let mut parts = Vec::new();
                for batch in reader {
                    parts.push(batch.map_err(aerr)?.column(0).clone());
                }
                parts
            }};
        }
        let parts = match &self.input {
            Input::Path(p) => build!(File::open(p)?),
            Input::Memory(b) => build!(b.clone()),
        };
        if parts.is_empty() {
            let field = &self.meta.schema().fields()[root];
            return Ok(arrow_array::new_empty_array(field.data_type()));
        }
        let refs: Vec<&dyn Array> = parts.iter().map(|a| a.as_ref()).collect();
        arrow_select::concat::concat(&refs).map_err(aerr)
    }

    fn rows(&self) -> usize {
        self.meta.metadata().file_metadata().num_rows().max(0) as usize
    }

    fn read_column(&self, col: &ColumnRef, rows: Option<Range<usize>>) -> Result<ArrayRef> {
        let mut array = self.read_root(col.root, rows)?;
        for &child in &col.path {
            array = array.as_struct().column(child).clone();
        }
        Ok(array)
    }

    /// A whole column, kept for the long layout's repeated gathers.
    fn cached_column(&self, col: &ColumnRef) -> Result<ArrayRef> {
        if let Some(a) = self.cache.lock().expect("cache").get(&col.root) {
            return Ok(a.clone());
        }
        let a = self.read_root(col.root, None)?;
        self.cache.lock().expect("cache").insert(col.root, a.clone());
        Ok(a)
    }
}

fn open_input(
    input: Input,
    mut origin: Origin,
    layout: &Layout,
    names: Option<&Regex>,
) -> Result<(Dataset, Arc<dyn Source>)> {
    let meta = load_meta(&input)?;
    let file_meta = meta.metadata().file_metadata().clone();
    origin.format_version = Some(format!("{}", file_meta.version()));
    let mut ds = Dataset::new(origin);
    if let Some(kv) = file_meta.key_value_metadata() {
        for entry in kv {
            // Arrow's own serialised schema is noise to a reader.
            if entry.key == "ARROW:schema" {
                continue;
            }
            ds.metadata.insert(
                entry.key.clone(),
                MetaValue::Text(entry.value.clone().unwrap_or_default()),
            );
        }
    }
    if let Some(by) = file_meta.created_by() {
        ds.metadata.insert("created by".into(), MetaValue::Text(by.to_owned()));
    }
    ds.metadata.insert("rows".into(), MetaValue::UInt(file_meta.num_rows().max(0) as u64));
    ds.metadata
        .insert("row groups".into(), MetaValue::UInt(meta.metadata().num_row_groups() as u64));

    let schema = meta.schema().clone();
    let mut columns = Vec::new();
    flatten(schema.fields(), None, &mut Vec::new(), &mut columns);
    ds.metadata.insert(
        "columns".into(),
        MetaValue::List(columns.iter().map(|c| MetaValue::Text(c.field.name().clone())).collect()),
    );

    let mut source = ParquetSource {
        input,
        meta,
        columns: Vec::new(),
        long: None,
        origin_ns: 0,
        cache: Mutex::new(HashMap::new()),
    };

    let chosen = match layout {
        Layout::Auto => detect_long(&columns, names).unwrap_or(Layout::Wide { time: None }),
        other => other.clone(),
    };
    let auto_time = matches!(layout, Layout::Auto);
    match chosen {
        Layout::Long { name, time, value, unit } => {
            build_long(&mut ds, &mut source, &columns, &name, &time, &value, unit.as_deref())?
        }
        Layout::Wide { time } => {
            let names = names.filter(|_| auto_time);
            build_wide(&mut ds, &mut source, columns, time.as_deref(), auto_time, names)?
        }
        Layout::Auto => unreachable!(),
    }
    Ok((ds, Arc::new(source)))
}

/// Every leaf column, struct members flattened to `parent.child`.
fn flatten(fields: &Fields, prefix: Option<&str>, path: &mut Vec<usize>, out: &mut Vec<ColumnRef>) {
    for (i, f) in fields.iter().enumerate() {
        let name = match prefix {
            Some(p) => format!("{p}.{}", f.name()),
            None => f.name().clone(),
        };
        path.push(i);
        match f.data_type() {
            DataType::Struct(children) => flatten(children, Some(&name), path, out),
            _ => {
                let field = Field::new(name, f.data_type().clone(), f.is_nullable())
                    .with_metadata(f.metadata().clone());
                out.push(ColumnRef { root: path[0], path: path[1..].to_vec(), field });
            }
        }
        path.pop();
    }
}

fn is_time_type(t: &DataType) -> bool {
    matches!(t, DataType::Timestamp(..) | DataType::Date32 | DataType::Date64)
}

/// What a column becomes in the model, decided from its type alone.
fn dtype_of(t: &DataType) -> DType {
    match t {
        DataType::Boolean => DType::Bool,
        DataType::Int8 => DType::I8,
        DataType::Int16 => DType::I16,
        DataType::Int32 => DType::I32,
        DataType::Int64 => DType::I64,
        DataType::UInt8 => DType::U8,
        DataType::UInt16 => DType::U16,
        DataType::UInt32 => DType::U32,
        DataType::UInt64 => DType::U64,
        DataType::Float16 | DataType::Float32 => DType::F32,
        DataType::Float64
        | DataType::Decimal32(..)
        | DataType::Decimal64(..)
        | DataType::Decimal128(..)
        | DataType::Decimal256(..)
        | DataType::Timestamp(..)
        | DataType::Date32
        | DataType::Date64
        | DataType::Time32(_)
        | DataType::Time64(_)
        | DataType::Duration(_)
        | DataType::Null => DType::F64,
        DataType::Binary
        | DataType::LargeBinary
        | DataType::BinaryView
        | DataType::FixedSizeBinary(_) => DType::Bytes,
        DataType::Dictionary(_, v) => dtype_of(v),
        _ => DType::Str,
    }
}

/// "speed [km/h]" or "speed (km/h)" -> ("speed", "km/h"); field metadata wins.
fn name_and_unit(field: &Field) -> (String, Unit) {
    let meta = field.metadata();
    if let Some(u) = meta.get("unit").or_else(|| meta.get("units")).or_else(|| meta.get("UNIT")) {
        return (field.name().clone(), Unit::from_raw(u));
    }
    let n = field.name().trim();
    for (open, close) in [('[', ']'), ('(', ')')] {
        if let Some(stripped) = n.strip_suffix(close) {
            if let Some(i) = stripped.rfind(open) {
                let (base, unit) = (stripped[..i].trim(), &stripped[i + 1..]);
                if !base.is_empty() && !unit.is_empty() {
                    return (base.to_owned(), Unit::from_raw(unit));
                }
            }
        }
    }
    (n.to_owned(), Unit::none())
}

/// A long table: a text column named like a signal name, a numeric value column, a time, which is
/// one of `names` before it is what is named like one.
fn detect_long(columns: &[ColumnRef], names: Option<&Regex>) -> Option<Layout> {
    let lower = |c: &ColumnRef| c.field.name().to_lowercase();
    let texty = |t: &DataType| {
        matches!(t, DataType::Utf8 | DataType::LargeUtf8 | DataType::Utf8View)
            || matches!(t, DataType::Dictionary(_, v) if matches!(**v, DataType::Utf8 | DataType::LargeUtf8 | DataType::Utf8View))
    };
    let name = columns.iter().find(|c| {
        texty(c.field.data_type())
            && matches!(
                lower(c).as_str(),
                "name"
                    | "signal"
                    | "signal_name"
                    | "channel"
                    | "channel_name"
                    | "variable"
                    | "sensor"
                    | "tag"
                    | "series"
                    | "measurement"
                    | "key"
                    | "parameter"
            )
    })?;
    let value = columns.iter().find(|c| {
        matches!(
            lower(c).as_str(),
            "value" | "values" | "val" | "reading" | "measurement_value" | "y"
        ) && c.field.name() != name.field.name()
    })?;
    let candidates: Vec<Candidate> = columns
        .iter()
        .map(|c| Candidate {
            name: c.field.name(),
            is_timestamp_type: is_time_type(c.field.data_type()),
            is_numeric: dtype_of(c.field.data_type()).is_numeric(),
        })
        .collect();
    let other = |(i, _): &(usize, Confidence)| columns[*i].field.name() != value.field.name();
    let own = names.and_then(|names| called(columns, names).find(other));
    let (t, _) = own.or_else(|| timeguess::pick(&candidates))?;
    let time = &columns[t];
    if time.field.name() == value.field.name() {
        return None;
    }
    let unit = columns
        .iter()
        .find(|c| texty(c.field.data_type()) && matches!(lower(c).as_str(), "unit" | "units"))
        .map(|c| c.field.name().clone());
    Some(Layout::Long {
        name: name.field.name().clone(),
        time: time.field.name().clone(),
        value: value.field.name().clone(),
        unit,
    })
}

fn find<'a>(columns: &'a [ColumnRef], name: &str) -> Result<&'a ColumnRef> {
    columns
        .iter()
        .find(|c| c.field.name() == name)
        .ok_or_else(|| Error::Format(format!("no column named \"{name}\"")))
}

/// So many columns that are called what the user says a time is are read to see if they are one.
const OWN_MAX: usize = 8;

/// The columns that are called what the user says a time is and that can be one, and how sure
/// that is before their values were looked at.
fn called<'a>(
    columns: &'a [ColumnRef],
    names: &'a Regex,
) -> impl Iterator<Item = (usize, Confidence)> + 'a {
    let is = |c: &&ColumnRef| names.is_match(c.field.name());
    columns.iter().enumerate().filter(move |(_, c)| is(c)).filter_map(|(i, c)| {
        let t = c.field.data_type();
        if is_time_type(t) {
            return Some((i, Confidence::Certain));
        }
        dtype_of(t).is_numeric().then_some((i, Confidence::Guessed))
    })
}

fn build_wide(
    ds: &mut Dataset,
    source: &mut ParquetSource,
    columns: Vec<ColumnRef>,
    time: Option<&str>,
    auto: bool,
    names: Option<&Regex>,
) -> Result<()> {
    let rows = source.rows() as u64;
    ds.metadata.insert("layout".into(), MetaValue::Text("wide".into()));
    let group = ds.add_group("table", GroupKind::Channels, None);

    // Which column is time: the first of these that can be one.
    let own: Vec<(usize, Confidence)> =
        names.map(|names| called(&columns, names).take(OWN_MAX).collect()).unwrap_or_default();
    let pick = if auto {
        let candidates: Vec<Candidate> = columns
            .iter()
            .map(|c| Candidate {
                name: c.field.name(),
                is_timestamp_type: is_time_type(c.field.data_type()),
                is_numeric: dtype_of(c.field.data_type()).is_numeric(),
            })
            .collect();
        timeguess::pick(&candidates)
    } else {
        match time {
            Some(name) => {
                let i = columns
                    .iter()
                    .position(|c| c.field.name() == name)
                    .ok_or_else(|| Error::Format(format!("no column named \"{name}\"")))?;
                Some((i, Confidence::User))
            }
            None => None,
        }
    };

    // Read the time column now: to find the start of timestamps, and to check a guess.
    let mut time_tb = None;
    let mut note = "no column looks like time: the row index stands in".to_owned();
    let known = pick.filter(|(i, _)| own.iter().all(|(o, _)| o != i));
    for (n, (i, mut confidence)) in own.iter().copied().chain(known).enumerate() {
        let named = match n < own.len() {
            true => "is called as your search terms have a time",
            false => "is named like time",
        };
        let col = &columns[i];
        let array = source.read_column(col, None)?;
        if is_time_type(col.field.data_type()) {
            if let Some(min) = min_timestamp_ns(&array)? {
                source.origin_ns = min;
                ds.start_time_ns = Some(min);
            }
        }
        let values = to_values(&array, source.origin_ns)?;
        let ok = match values.to_f64() {
            Some(v) if confidence == Confidence::Guessed => match timeguess::monotonic(&v) {
                Monotonic::Strict => true,
                Monotonic::NonDecreasing => {
                    note = format!("\"{}\" repeats values; check it is the time", col.field.name());
                    true
                }
                Monotonic::No => {
                    note = format!(
                        "\"{}\" {named} but does not increase: the row index stands in",
                        col.field.name()
                    );
                    false
                }
            },
            Some(_) => true,
            None => false,
        };
        if ok {
            let repeats = note.ends_with("check it is the time");
            if confidence == Confidence::Guessed && !repeats {
                note = format!("\"{}\" {named} and increases", col.field.name());
            }
            if confidence == Confidence::Certain {
                note = format!("\"{}\" holds timestamps", col.field.name());
            }
            if confidence == Confidence::User {
                note = format!("\"{}\" chosen as the time", col.field.name());
                confidence = Confidence::User;
            }
            time_tb = Some((i, confidence));
            break;
        }
    }

    let tb = match time_tb {
        Some((_, confidence)) => {
            let mut tb = TimeBase::index(TimeBaseId(0), "time", rows, "");
            tb.quantity = Quantity::Time;
            tb.confidence = confidence;
            tb.note = Some(note);
            ds.add_time_base(tb)
        }
        None => ds.add_time_base(TimeBase::index(TimeBaseId(0), "row", rows, &note)),
    };

    for (i, col) in columns.iter().enumerate() {
        let (name, mut unit) = name_and_unit(&col.field);
        let t = col.field.data_type();
        let mut s = SeriesInfo::new(SeriesId(0), &name, dtype_of(t), rows, tb);
        s.group = Some(group);
        s.has_invalidation = col.field.is_nullable();
        s.metadata.insert("column".into(), MetaValue::Text(col.field.name().clone()));
        s.metadata.insert("parquet type".into(), MetaValue::Text(t.to_string()));
        if is_time_type(t) || matches!(t, DataType::Duration(_)) {
            s.conversion = Some(format!("{t} as seconds after the file's first timestamp"));
            unit = Unit::from_raw("s");
        }
        if matches!(t, DataType::Time32(_) | DataType::Time64(_)) {
            s.conversion = Some(format!("{t} as seconds of the day"));
            unit = Unit::from_raw("s");
        }
        s.unit = unit;
        if dtype_of(t) == DType::Str
            && !matches!(
                t,
                DataType::Utf8
                    | DataType::LargeUtf8
                    | DataType::Utf8View
                    | DataType::Dictionary(..)
            )
        {
            s.conversion = Some(format!("{t} written as text"));
        }
        if let Some((ti, _)) = time_tb {
            s.is_master = ti == i;
        }
        let id = ds.add_series(s);
        if time_tb.is_some_and(|(ti, _)| ti == i) {
            let tb_mut = &mut ds.time_bases[tb.0 as usize];
            tb_mut.kind = TimeKind::Series(id);
            tb_mut.unit = ds.series[id.0 as usize].unit.clone();
            tb_mut.name = name.clone();
        }
    }
    source.columns = columns;
    Ok(())
}

fn build_long(
    ds: &mut Dataset,
    source: &mut ParquetSource,
    columns: &[ColumnRef],
    name_col: &str,
    time_col: &str,
    value_col: &str,
    unit_col: Option<&str>,
) -> Result<()> {
    let name_ref = find(columns, name_col)?.clone();
    let time_ref = find(columns, time_col)?.clone();
    let value_ref = find(columns, value_col)?.clone();
    for c in [&name_ref, &time_ref, &value_ref] {
        if !c.path.is_empty() {
            return Err(Error::Unsupported("long layout columns inside structs".into()));
        }
    }
    ds.metadata.insert(
        "layout".into(),
        MetaValue::Text(format!(
            "long: name \"{name_col}\", time \"{time_col}\", value \"{value_col}\"{}",
            unit_col.map(|u| format!(", unit \"{u}\"")).unwrap_or_default()
        )),
    );

    // Names (and units) decide the series; the time column gives the start.
    let names =
        arrow_cast::cast(&source.read_column(&name_ref, None)?, &DataType::Utf8).map_err(aerr)?;
    let names = names.as_string::<i32>();
    let units = match unit_col {
        Some(u) => {
            let r = find(columns, u)?.clone();
            Some(arrow_cast::cast(&source.read_column(&r, None)?, &DataType::Utf8).map_err(aerr)?)
        }
        None => None,
    };
    let mut order: Vec<String> = Vec::new();
    let mut rows: Vec<Vec<u32>> = Vec::new();
    let mut unit_of: Vec<Option<String>> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for r in 0..names.len() {
        let key = if names.is_null(r) { "<null>" } else { names.value(r) };
        let k = match index.get(key) {
            Some(&k) => k,
            None => {
                index.insert(key.to_owned(), order.len());
                order.push(key.to_owned());
                rows.push(Vec::new());
                unit_of.push(None);
                order.len() - 1
            }
        };
        rows[k].push(r as u32);
        if unit_of[k].is_none() {
            if let Some(u) = &units {
                let u = u.as_string::<i32>();
                if !u.is_null(r) && !u.value(r).is_empty() {
                    unit_of[k] = Some(u.value(r).to_owned());
                }
            }
        }
    }

    let time_type = time_ref.field.data_type().clone();
    let confidence = if is_time_type(&time_type) {
        let all = source.cached_column(&time_ref)?;
        if let Some(min) = min_timestamp_ns(&all)? {
            source.origin_ns = min;
            ds.start_time_ns = Some(min);
        }
        Confidence::Certain
    } else if timeguess::name_score(time_col) > 0 {
        Confidence::Guessed
    } else {
        Confidence::User
    };

    let group = ds.add_group("signals", GroupKind::Channels, None);
    let value_type = value_ref.field.data_type().clone();
    let mut row_arrays = Vec::with_capacity(order.len());
    for (k, name) in order.iter().enumerate() {
        let len = rows[k].len() as u64;
        let tb = ds.add_time_base(TimeBase {
            id: TimeBaseId(0),
            name: format!("{name}: {time_col}"),
            len,
            kind: TimeKind::Source,
            quantity: Quantity::Time,
            unit: Unit::from_raw("s"),
            confidence,
            note: Some(format!("the \"{time_col}\" of the rows named {name}")),
            source: 0,
            original: None,
        });
        let mut s = SeriesInfo::new(SeriesId(0), name, dtype_of(&value_type), len, tb);
        s.group = Some(group);
        s.unit = Unit::from_option(unit_of[k].as_deref());
        s.has_invalidation = value_ref.field.is_nullable();
        s.metadata.insert("rows".into(), MetaValue::UInt(len));
        ds.add_series(s);
        row_arrays.push(Arc::new(UInt32Array::from(std::mem::take(&mut rows[k]))));
    }
    source.long = Some(LongIndex { rows: row_arrays, time: time_ref, value: value_ref });
    Ok(())
}

/// The smallest timestamp of a time-typed column, in ns since the epoch.
fn min_timestamp_ns(array: &ArrayRef) -> Result<Option<i64>> {
    let ns =
        arrow_cast::cast(array, &DataType::Timestamp(TimeUnit::Nanosecond, None)).map_err(aerr)?;
    let ns = ns.as_primitive::<arrow_array::types::TimestampNanosecondType>();
    Ok(ns.iter().flatten().min())
}

fn validity(array: &dyn Array) -> Option<Bitmap> {
    array.logical_nulls().map(|n| Bitmap::from_bools(&n.iter().collect::<Vec<_>>()))
}

/// An Arrow array as a model column (see the module notes for time-typed columns).
fn to_values(array: &ArrayRef, origin_ns: i64) -> Result<Values> {
    let t = array.data_type().clone();
    let valid = validity(array.as_ref());
    macro_rules! prim {
        ($ty:ty, $variant:ident) => {
            Data::$variant(array.as_primitive::<$ty>().values().to_vec())
        };
    }
    let data = match &t {
        DataType::Boolean => {
            let b = array.as_boolean();
            Data::Bool((0..b.len()).map(|i| b.value(i)).collect())
        }
        DataType::Int8 => prim!(Int8Type, I8),
        DataType::Int16 => prim!(Int16Type, I16),
        DataType::Int32 => prim!(Int32Type, I32),
        DataType::Int64 => prim!(Int64Type, I64),
        DataType::UInt8 => prim!(UInt8Type, U8),
        DataType::UInt16 => prim!(UInt16Type, U16),
        DataType::UInt32 => prim!(UInt32Type, U32),
        DataType::UInt64 => prim!(UInt64Type, U64),
        DataType::Float32 => prim!(Float32Type, F32),
        DataType::Float64 => prim!(Float64Type, F64),
        DataType::Float16 => {
            let a = arrow_cast::cast(array, &DataType::Float32).map_err(aerr)?;
            Data::F32(a.as_primitive::<Float32Type>().values().to_vec())
        }
        DataType::Decimal32(..)
        | DataType::Decimal64(..)
        | DataType::Decimal128(..)
        | DataType::Decimal256(..) => {
            let a = arrow_cast::cast(array, &DataType::Float64).map_err(aerr)?;
            Data::F64(a.as_primitive::<Float64Type>().values().to_vec())
        }
        DataType::Timestamp(..) | DataType::Date32 | DataType::Date64 => {
            let a = arrow_cast::cast(array, &DataType::Timestamp(TimeUnit::Nanosecond, None))
                .map_err(aerr)?;
            let a = a.as_primitive::<arrow_array::types::TimestampNanosecondType>();
            Data::F64(a.values().iter().map(|&ns| (ns - origin_ns) as f64 * 1e-9).collect())
        }
        DataType::Time32(_) | DataType::Time64(_) => {
            let a =
                arrow_cast::cast(array, &DataType::Time64(TimeUnit::Nanosecond)).map_err(aerr)?;
            let a = a.as_primitive::<arrow_array::types::Time64NanosecondType>();
            Data::F64(a.values().iter().map(|&ns| ns as f64 * 1e-9).collect())
        }
        DataType::Duration(_) => {
            let a =
                arrow_cast::cast(array, &DataType::Duration(TimeUnit::Nanosecond)).map_err(aerr)?;
            let a = a.as_primitive::<arrow_array::types::DurationNanosecondType>();
            Data::F64(a.values().iter().map(|&ns| ns as f64 * 1e-9).collect())
        }
        DataType::Null => Data::F64(vec![f64::NAN; array.len()]),
        DataType::Utf8 | DataType::LargeUtf8 | DataType::Utf8View => {
            let a = arrow_cast::cast(array, &DataType::Utf8).map_err(aerr)?;
            let s = a.as_string::<i32>();
            Data::strings((0..s.len()).map(|i| if s.is_null(i) { "" } else { s.value(i) }))
        }
        DataType::Binary
        | DataType::LargeBinary
        | DataType::BinaryView
        | DataType::FixedSizeBinary(_) => {
            let a = arrow_cast::cast(array, &DataType::Binary).map_err(aerr)?;
            let b = a.as_binary::<i32>();
            Data::bytes((0..b.len()).map(|i| if b.is_null(i) { &[][..] } else { b.value(i) }))
        }
        DataType::Dictionary(_, v) => {
            let a = arrow_cast::cast(array, v).map_err(aerr)?;
            return to_values(&a, origin_ns).map(|mut x| {
                x.validity = valid.clone().filter(|b| !b.all_set());
                x
            });
        }
        _ => {
            // Lists, maps, unions, …: shown as text.
            let f =
                ArrayFormatter::try_new(array.as_ref(), &FormatOptions::default()).map_err(aerr)?;
            Data::strings((0..array.len()).map(|i| f.value(i).to_string()))
        }
    };
    Ok(Values::new(data, valid))
}

impl Source for ParquetSource {
    fn read_series(
        &self,
        _ctx: &dyn Context,
        id: SeriesId,
        range: Option<Range<u64>>,
    ) -> Result<Values> {
        let rows = range.map(|r| r.start as usize..r.end as usize);
        if let Some(long) = &self.long {
            let idx = long.rows.get(id.0 as usize).ok_or(Error::UnknownSeries(id.0))?;
            let all = self.cached_column(&long.value)?;
            let idx: ArrayRef = match rows {
                Some(r) => Arc::new(idx.slice(r.start, r.end - r.start)),
                None => idx.clone(),
            };
            let picked =
                arrow_select::take::take(all.as_ref(), idx.as_ref(), None).map_err(aerr)?;
            return to_values(&picked, self.origin_ns);
        }
        let col = self.columns.get(id.0 as usize).ok_or(Error::UnknownSeries(id.0))?;
        let array = self.read_column(col, rows)?;
        to_values(&array, self.origin_ns)
    }

    fn read_time(
        &self,
        _ctx: &dyn Context,
        id: TimeBaseId,
        range: Option<Range<u64>>,
    ) -> Result<Vec<f64>> {
        let long = self.long.as_ref().ok_or(Error::UnknownTimeBase(id.0))?;
        // Long layout: time base k belongs to series k.
        let idx = long.rows.get(id.0 as usize).ok_or(Error::UnknownTimeBase(id.0))?;
        let all = self.cached_column(&long.time)?;
        let idx: ArrayRef = match range {
            Some(r) => Arc::new(idx.slice(r.start as usize, (r.end - r.start) as usize)),
            None => idx.clone(),
        };
        let picked = arrow_select::take::take(all.as_ref(), idx.as_ref(), None).map_err(aerr)?;
        to_values(&picked, self.origin_ns)?.to_f64().ok_or_else(|| {
            Error::Format(format!("time column \"{}\" is not numeric", long.time.field.name()))
        })
    }
}
