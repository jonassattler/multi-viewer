//! A table of columns into the internal model, in either of two layouts:
//!
//! - **wide**: one column per signal, every column sharing one time base (a timestamp
//!   column, a column named like time, or else the row index -- flagged for the user);
//! - **long**: rows of (name, time, value[, unit]); each distinct name becomes a series
//!   with its own time base.
//!
//! The layout is detected from the columns and can be forced. What holds the columns is a
//! [`Table`]: a Parquet file ([`crate::parquet_source`]) or a text file
//! ([`crate::csv_source`]). Of it only the time column is read right away, or the name column of
//! a long table; a series is read when asked.
//!
//! Timestamps become seconds since the earliest timestamp of the file, which becomes the
//! dataset's start time, so files can still be aligned on absolute time.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex};

use arrow_array::cast::AsArray;
use arrow_array::types::{
    Float32Type, Float64Type, Int16Type, Int32Type, Int64Type, Int8Type, UInt16Type, UInt32Type,
    UInt64Type, UInt8Type,
};
use arrow_array::{Array, ArrayRef, UInt32Array};
use arrow_cast::display::{ArrayFormatter, FormatOptions};
use arrow_schema::{DataType, Field, Fields, TimeUnit};
use regex::Regex;
use tsmodel::timeguess::{self, Candidate, Monotonic};
use tsmodel::{
    Bitmap, Confidence, Context, DType, Data, Dataset, Error, GroupKind, MetaValue, Quantity,
    Result, SeriesId, SeriesInfo, Source, TimeBase, TimeBaseId, TimeKind, Unit, Values,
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

pub(crate) fn aerr(e: arrow_schema::ArrowError) -> Error {
    Error::Format(format!("Arrow: {e}"))
}

/// A column of the file: its root index and, inside struct columns, the child path.
#[derive(Clone, Debug)]
struct ColumnRef {
    root: usize,
    path: Vec<usize>,
    field: Field,
}

impl ColumnRef {
    /// This column, of the root column it is in.
    fn within(&self, root: ArrayRef) -> ArrayRef {
        self.path.iter().fold(root, |array, &child| array.as_struct().column(child).clone())
    }
}

struct LongIndex {
    /// Row numbers of each series, in file order.
    rows: Vec<Arc<UInt32Array>>,
    time: ColumnRef,
    value: ColumnRef,
}

/// What a table says itself of which of its columns is the time.
pub(crate) struct Clue {
    /// Its root index.
    pub column: usize,
    pub confidence: Confidence,
    /// Why it is taken for it, after its name: "is named like time".
    pub why: &'static str,
}

/// Columns of the same length, and the way to read them.
pub(crate) trait Table: Send + Sync {
    /// The root columns: a struct column has others in it.
    fn fields(&self) -> &Fields;

    fn rows(&self) -> usize;

    /// Some root columns, whole or a range of their rows, each as one array.
    fn read(&self, roots: &[usize], rows: Option<Range<usize>>) -> Result<Vec<ArrayRef>>;

    /// What is said of a column's type beside its series, and under which name.
    fn type_of(&self, root: usize, field: &Field) -> (&'static str, String);

    /// The column that is the time, where that is known by something else than its name.
    fn time(&self) -> Option<Clue> {
        None
    }

    /// Whether reading several columns is as much work as reading one of them.
    fn at_once(&self) -> bool {
        false
    }

    /// As [`Source::check`].
    fn check(&self) -> Result<()> {
        Ok(())
    }
}

pub(crate) struct TableSource<T> {
    table: T,
    /// For wide tables: the column behind each series.
    columns: Vec<ColumnRef>,
    long: Option<LongIndex>,
    /// Timestamps are seconds after this instant (ns since epoch).
    origin_ns: i64,
    /// Whole columns read for the long layout, by root index.
    cache: Mutex<HashMap<usize, ArrayRef>>,
}

impl<T: Table> TableSource<T> {
    fn read_column(&self, col: &ColumnRef, rows: Option<Range<usize>>) -> Result<ArrayRef> {
        let mut read = self.table.read(&[col.root], rows)?;
        let array = read.pop().ok_or_else(|| Error::format("the table has no such column"))?;
        Ok(col.within(array))
    }

    /// A whole column, kept for the long layout's repeated gathers.
    fn cached_column(&self, col: &ColumnRef) -> Result<ArrayRef> {
        if let Some(a) = self.cache.lock().unwrap_or_else(|e| e.into_inner()).get(&col.root) {
            return Ok(a.clone());
        }
        let a = self.read_column(col, None)?;
        self.cache.lock().unwrap_or_else(|e| e.into_inner()).insert(col.root, a.clone());
        Ok(a)
    }
}

/// The series of a table in `ds`, and what reads them. `names` is what its time may be called
/// besides what is known.
pub(crate) fn series_of<T: Table + 'static>(
    mut ds: Dataset,
    table: T,
    layout: &Layout,
    names: Option<&Regex>,
) -> Result<(Dataset, Arc<dyn Source>)> {
    let mut columns = Vec::new();
    flatten(table.fields(), None, &mut Vec::new(), &mut columns);
    ds.metadata.insert(
        "columns".into(),
        MetaValue::List(columns.iter().map(|c| MetaValue::Text(c.field.name().clone())).collect()),
    );
    let mut source = TableSource {
        table,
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

/// "speed [km/h]" or "speed (km/h)" -> ("speed", "km/h"); field metadata wins. What is in round
/// brackets is a unit only if it is one that is known: "speed (front)" is a name.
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
                let is = |unit: &Unit| !unit.is_none() && (open == '[' || unit.is_known());
                if let Some(unit) = Some(Unit::from_raw(unit)).filter(is) {
                    if !base.is_empty() {
                        return (base.to_owned(), unit);
                    }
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

fn position(columns: &[ColumnRef], name: &str) -> Result<usize> {
    columns
        .iter()
        .position(|c| c.field.name() == name)
        .ok_or_else(|| Error::Format(format!("no column named \"{name}\"")))
}

fn find<'a>(columns: &'a [ColumnRef], name: &str) -> Result<&'a ColumnRef> {
    Ok(&columns[position(columns, name)?])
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

fn build_wide<T: Table>(
    ds: &mut Dataset,
    source: &mut TableSource<T>,
    columns: Vec<ColumnRef>,
    time: Option<&str>,
    auto: bool,
    names: Option<&Regex>,
) -> Result<()> {
    let rows = source.table.rows() as u64;
    ds.metadata.insert("layout".into(), MetaValue::Text("wide".into()));
    let group = ds.add_group("table", GroupKind::Channels, None);

    // Which column is time: the first of these that can be one, each with why it was thought to be.
    let mut likely: Vec<(usize, Confidence, &str)> = Vec::new();
    if let Some(names) = names {
        let own = called(&columns, names).take(OWN_MAX);
        likely.extend(own.map(|(i, sure)| (i, sure, "is called as your search terms have a time")));
    }
    if let Some(clue) = source.table.time().filter(|_| auto) {
        let at = columns.iter().position(|c| c.root == clue.column);
        likely.extend(at.map(|i| (i, clue.confidence, clue.why)));
    }
    if auto {
        let mut candidates: Vec<Candidate> = columns
            .iter()
            .map(|c| Candidate {
                name: c.field.name(),
                is_timestamp_type: is_time_type(c.field.data_type()),
                is_numeric: dtype_of(c.field.data_type()).is_numeric(),
            })
            .collect();
        let first = timeguess::pick(&candidates);
        // And what there is if the timestamps are all the same: the day of a measurement, beside
        // the seconds since it began.
        candidates.iter_mut().for_each(|c| c.is_timestamp_type = false);
        for (i, sure) in first.into_iter().chain(timeguess::pick(&candidates)) {
            if likely.iter().all(|(other, ..)| *other != i) {
                likely.push((i, sure, "is named like time"));
            }
        }
    } else if let Some(name) = time {
        likely.push((position(&columns, name)?, Confidence::User, "is chosen"));
    }

    // Read the time column now: to find the start of timestamps, and to check a guess.
    let mut time_tb = None;
    let mut note = "no column looks like time: the row index stands in".to_owned();
    for (i, confidence, why) in likely {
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
                        "\"{}\" {why} but does not increase: the row index stands in",
                        col.field.name()
                    );
                    false
                }
            },
            Some(v) if confidence == Confidence::Certain && v.len() > 1 => {
                let passes = v.iter().any(|t| *t != v[0]);
                if !passes {
                    note = format!(
                        "\"{}\" holds one timestamp: the row index stands in",
                        col.field.name()
                    );
                }
                passes
            }
            Some(_) => true,
            None => false,
        };
        if ok {
            let repeats = note.ends_with("check it is the time");
            if confidence == Confidence::Guessed && !repeats {
                note = format!("\"{}\" {why} and increases", col.field.name());
            }
            if confidence == Confidence::Certain {
                note = format!("\"{}\" holds timestamps", col.field.name());
            }
            if confidence == Confidence::User {
                note = format!("\"{}\" chosen as the time", col.field.name());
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
        let (key, says) = source.table.type_of(col.root, &col.field);
        s.metadata.insert(key.into(), MetaValue::Text(says));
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

fn build_long<T: Table>(
    ds: &mut Dataset,
    source: &mut TableSource<T>,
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
            sparse: false,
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

impl<T: Table> Source for TableSource<T> {
    fn check(&self) -> Result<()> {
        self.table.check()
    }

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

    fn read_many(&self, ctx: &dyn Context, ids: &[SeriesId]) -> Vec<Result<Values>> {
        if ids.len() < 2 || self.long.is_some() || !self.table.at_once() {
            return ids.iter().map(|&id| self.read_series(ctx, id, None)).collect();
        }
        let column = |id: &SeriesId| self.columns.get(id.0 as usize);
        let mut roots: Vec<usize> = ids.iter().filter_map(column).map(|c| c.root).collect();
        roots.sort_unstable();
        roots.dedup();
        let read = match self.table.read(&roots, None) {
            Ok(read) => read,
            Err(e) => {
                let why = e.to_string();
                return ids.iter().map(|_| Err(Error::format(why.clone()))).collect();
            }
        };
        let values = ids.iter().map(|id| {
            let col = column(id).ok_or(Error::UnknownSeries(id.0))?;
            let at = roots.binary_search(&col.root).map_err(|_| Error::UnknownSeries(id.0))?;
            to_values(&col.within(read[at].clone()), self.origin_ns)
        });
        values.collect()
    }

    fn batch_of(&self, id: SeriesId) -> u64 {
        // What is read at once anyway is one batch, whatever is asked for of it.
        if self.long.is_none() && self.table.at_once() {
            return 0;
        }
        u64::from(id.0)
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
