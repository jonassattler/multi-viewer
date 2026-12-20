//! Parquet files of both layouts, written with arrow-rs, read back through the model.

use std::collections::HashMap;
use std::sync::Arc;

use arrow_array::builder::{Int32Builder, ListBuilder, StringDictionaryBuilder};
use arrow_array::types::Int32Type;
use arrow_array::*;
use arrow_schema::{DataType, Field, Schema, TimeUnit};
use bytes::Bytes;
use parquet::arrow::ArrowWriter;
use parquet::file::properties::WriterProperties;
use tsio::parquet_source::{open_bytes, Layout};
use tsmodel::*;

fn write(batch: RecordBatch, rows_per_group: usize) -> Bytes {
    let mut out = Vec::new();
    let props =
        WriterProperties::builder().set_max_row_group_row_count(Some(rows_per_group)).build();
    let mut w = ArrowWriter::try_new(&mut out, batch.schema(), Some(props)).unwrap();
    w.write(&batch).unwrap();
    w.close().unwrap();
    Bytes::from(out)
}

fn open(bytes: Bytes, layout: Layout) -> Arc<DatasetHandle> {
    let (ds, src) = open_bytes(bytes, "test.parquet", &layout).unwrap();
    ds.validate().unwrap();
    DatasetHandle::new(ds, src)
}

fn by_name(h: &DatasetHandle, name: &str) -> SeriesId {
    h.dataset().series.iter().find(|s| s.name == name).unwrap_or_else(|| panic!("no {name}")).id
}

const T0: i64 = 1_700_000_000_000_000; // µs

fn wide_batch(n: usize) -> RecordBatch {
    let ts: Vec<i64> = (0..n as i64).map(|i| T0 + i * 10_000).collect(); // 10 ms steps
    let mut unit_meta = HashMap::new();
    unit_meta.insert("unit".to_owned(), "°C".to_owned());
    let mut dict = StringDictionaryBuilder::<Int32Type>::new();
    let mut list = ListBuilder::new(Int32Builder::new());
    for i in 0..n {
        dict.append_value(["low", "mid", "high"][i % 3]);
        list.values().append_value(i as i32);
        list.values().append_value(-(i as i32));
        list.append(true);
    }
    let point = StructArray::from(vec![
        (
            Arc::new(Field::new("x", DataType::Float64, false)),
            Arc::new(Float64Array::from_iter_values((0..n).map(|i| i as f64))) as ArrayRef,
        ),
        (
            Arc::new(Field::new("y", DataType::Int16, false)),
            Arc::new(Int16Array::from_iter_values((0..n).map(|i| i as i16 * 2))) as ArrayRef,
        ),
    ]);
    let schema = Schema::new(vec![
        Field::new("speed [km/h]", DataType::Float32, false),
        Field::new("ts", DataType::Timestamp(TimeUnit::Microsecond, Some("UTC".into())), false),
        Field::new("temp", DataType::Float64, true).with_metadata(unit_meta),
        Field::new("count", DataType::UInt64, false),
        Field::new("flag", DataType::Boolean, false),
        Field::new("label", DataType::Utf8, false),
        Field::new(
            "level",
            DataType::Dictionary(Box::new(DataType::Int32), Box::new(DataType::Utf8)),
            false,
        ),
        Field::new(
            "pair",
            DataType::List(Arc::new(Field::new_list_field(DataType::Int32, true))),
            true,
        ),
        Field::new("point", point.data_type().clone(), false),
    ]);
    RecordBatch::try_new(
        Arc::new(schema),
        vec![
            Arc::new(Float32Array::from_iter_values((0..n).map(|i| i as f32 * 0.5))),
            Arc::new(TimestampMicrosecondArray::from(ts).with_timezone("UTC")),
            Arc::new(Float64Array::from_iter((0..n).map(|i| {
                if i % 4 == 3 {
                    None
                } else {
                    Some(20.0 + i as f64)
                }
            }))),
            Arc::new(UInt64Array::from_iter_values((0..n).map(|i| u64::MAX - i as u64))),
            Arc::new(BooleanArray::from_iter((0..n).map(|i| Some(i % 2 == 0)))),
            Arc::new(StringArray::from_iter_values((0..n).map(|i| format!("row {i}")))),
            Arc::new(dict.finish()),
            Arc::new(list.finish()),
            Arc::new(point),
        ],
    )
    .unwrap()
}

#[test]
fn wide_file_with_a_timestamp_column() {
    let h = open(write(wide_batch(1000), 300), Layout::Auto);
    let ds = h.dataset();
    assert_eq!(ds.metadata["layout"], MetaValue::Text("wide".into()));
    assert_eq!(ds.metadata["row groups"], MetaValue::UInt(4));
    assert_eq!(ds.start_time_ns, Some(T0 * 1000));
    assert_eq!(ds.time_bases.len(), 1);
    let tb = &ds.time_bases[0];
    assert_eq!(tb.confidence, Confidence::Certain);
    let ts = by_name(&h, "ts");
    assert_eq!(tb.kind, TimeKind::Series(ts));
    assert!(ds.series(ts).unwrap().is_master);

    // Timestamps are seconds after the first one.
    let t = h.time(tb.id).unwrap();
    assert_eq!(t.first(), Some(0.0));
    assert!((t.last().unwrap() - 9.99).abs() < 1e-9);

    // Units from the name suffix and from field metadata.
    let speed = ds.series(by_name(&h, "speed")).unwrap();
    assert_eq!(speed.unit.ucum.as_deref(), Some("km/h"));
    assert_eq!(speed.dtype, DType::F32);
    assert_eq!(ds.series(by_name(&h, "temp")).unwrap().unit.ucum.as_deref(), Some("Cel"));

    // Nulls are invalid samples.
    let temp = h.series(by_name(&h, "temp")).unwrap();
    assert!(!temp.is_valid(3) && temp.is_valid(4));
    assert_eq!(temp.data.get_f64(4), Some(24.0));
    let f = temp.to_f64().unwrap();
    assert!(f[7].is_nan());

    // Every type arrives as itself.
    let count = h.series(by_name(&h, "count")).unwrap();
    assert_eq!(count.data, Data::U64((0..1000).map(|i| u64::MAX - i).collect()));
    assert_eq!(h.series(by_name(&h, "flag")).unwrap().data.get_f64(1), Some(0.0));
    let label = h.series(by_name(&h, "label")).unwrap();
    assert_eq!(label.data.str_at(999), Some("row 999"));
    let level = h.series(by_name(&h, "level")).unwrap();
    assert_eq!((level.dtype(), level.data.str_at(2)), (DType::Str, Some("high")));
    let pair = h.series(by_name(&h, "pair")).unwrap();
    assert_eq!(pair.data.str_at(5), Some("[5, -5]"));
    assert!(!ds.series(by_name(&h, "pair")).unwrap().dtype.is_plottable());

    // Struct members are flattened.
    let y = h.series(by_name(&h, "point.y")).unwrap();
    assert_eq!(y.data, Data::I16((0..1000).map(|i| i as i16 * 2).collect()));
}

#[test]
fn ranges_cross_row_groups() {
    let h = open(write(wide_batch(1000), 128), Layout::Auto);
    let id = by_name(&h, "count");
    let whole = h.series(id).unwrap();
    // A fresh handle, so ranges go to the file rather than the cache.
    let h2 = open(write(wide_batch(1000), 128), Layout::Auto);
    for r in [0..1, 127..129, 100..900, 999..1000, 0..1000, 5..5] {
        let part = h2.series_range(id, r.clone()).unwrap();
        assert_eq!(part, whole.slice(r.start as usize, r.end as usize), "{r:?}");
    }
    let s = by_name(&h, "point.x");
    assert_eq!(h2.series_range(s, 300..302).unwrap().data, Data::F64(vec![300.0, 301.0]));
}

fn table(columns: Vec<(&str, ArrayRef)>) -> RecordBatch {
    RecordBatch::try_from_iter(columns).unwrap()
}

#[test]
fn a_time_column_by_name_is_a_guess_and_must_increase() {
    let n = 50;
    let t: ArrayRef = Arc::new(Float64Array::from_iter_values((0..n).map(|i| i as f64 * 0.1)));
    let v: ArrayRef = Arc::new(Int32Array::from_iter_values(0..n));
    let h = open(write(table(vec![("Time [s]", t.clone()), ("v", v.clone())]), 1000), Layout::Auto);
    let tb = h.dataset().time_bases[0].clone();
    assert_eq!(tb.confidence, Confidence::Guessed);
    assert!(tb.confidence.needs_attention());
    assert_eq!(h.time(tb.id).unwrap().last(), Some(4.9));

    let back: ArrayRef = Arc::new(Float64Array::from_iter_values((0..n).map(|i| (n - i) as f64)));
    let h = open(write(table(vec![("time", back), ("v", v.clone())]), 1000), Layout::Auto);
    let tb = h.dataset().time_bases[0].clone();
    assert_eq!(tb.confidence, Confidence::Unknown);
    assert!(tb.note.unwrap().contains("does not increase"));
    assert_eq!(tb.kind, TimeKind::Uniform { start: 0.0, step: 1.0 });

    let h = open(write(table(vec![("a", t), ("v", v)]), 1000), Layout::Auto);
    assert_eq!(h.dataset().time_bases[0].confidence, Confidence::Unknown);
    assert_eq!(h.dataset().time_bases[0].quantity, Quantity::Index);
}

/// A file that is gone with the test: what is opened from it reads it when it is asked.
struct Written(std::path::PathBuf);

impl Written {
    fn new(batch: RecordBatch, name: &str) -> Written {
        let file = format!("multi-viewer-{}-{name}.parquet", std::process::id());
        let path = std::env::temp_dir().join(file);
        std::fs::write(&path, write(batch, 1000)).unwrap();
        Written(path)
    }
}

impl Drop for Written {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Opened with what the user says a time is called.
fn open_named(file: &Written, names: &str) -> Arc<DatasetHandle> {
    let time_names = Some(regex::Regex::new(names).unwrap());
    let options = tsio::OpenOptions { time_names, ..tsio::OpenOptions::default() };
    let (handle, errors) = tsio::open_and_load(&file.0, &options).unwrap();
    assert!(errors.is_empty());
    handle.dataset().validate().unwrap();
    handle
}

#[test]
fn a_time_is_called_what_the_user_says() {
    let n = 20;
    let column =
        |f: fn(i32) -> f64| -> ArrayRef { Arc::new(Float64Array::from_iter_values((0..n).map(f))) };
    let (t, clk) = (column(f64::from), column(|i| f64::from(i) * 0.5));
    let back = column(|i| f64::from(-i));
    let wide = |names: &str, file: &str| {
        let columns =
            vec![("clk_temp", back.clone()), ("time", t.clone()), ("ECU_clk", clk.clone())];
        let file = Written::new(table(columns), file);
        let h = open_named(&file, names);
        let tb = h.dataset().time_bases[0].clone();
        (h.time(tb.id).unwrap().last(), tb.confidence, tb.note.unwrap())
    };
    // Before the one that is named like time, and past one that goes back.
    let (last, confidence, note) = wide("clk", "own");
    assert_eq!((last, confidence), (Some(9.5), Confidence::Guessed));
    assert!(note.contains("\"ECU_clk\" is called as your search terms"), "{note}");
    // Where none of those can be the time, it is the one that is named like it.
    for (names, file) in [("_temp$", "back"), ("nothing", "none")] {
        let (last, _, note) = wide(names, file);
        assert_eq!(last, Some(19.0));
        assert!(note.contains("\"time\" is named like time and increases"), "{note}");
    }
    // In a long table it is what makes it one.
    let long = || {
        let names: ArrayRef = Arc::new(StringArray::from(vec!["a"; n as usize]));
        table(vec![("signal", names), ("clk", clk.clone()), ("value", t.clone())])
    };
    assert_eq!(open(write(long(), 1000), Layout::Auto).dataset().series.len(), 3);
    let file = Written::new(long(), "long");
    let h = open_named(&file, "^clk$");
    assert_eq!(h.dataset().series.len(), 1);
    assert_eq!(h.time_of(SeriesId(0)).unwrap().last(), Some(9.5));
}

#[test]
fn the_user_picks_the_time_column() {
    let t: ArrayRef = Arc::new(Float64Array::from_iter_values((0..10).map(|i| i as f64 * 2.0)));
    let v: ArrayRef = Arc::new(Int32Array::from_iter_values(0..10));
    let bytes = write(table(vec![("a", t), ("v", v)]), 1000);
    let h = open(bytes.clone(), Layout::Wide { time: Some("a".into()) });
    let tb = &h.dataset().time_bases[0];
    assert_eq!(tb.confidence, Confidence::User);
    assert_eq!(h.time(tb.id).unwrap().last(), Some(18.0));
    // Or after opening, through the handle.
    let h = open(bytes, Layout::Auto);
    let a = by_name(&h, "a");
    h.set_time_override(TimeBaseId(0), TimeOverride::Series(a)).unwrap();
    assert_eq!(h.time_of(by_name(&h, "v")).unwrap().last(), Some(18.0));
    assert!(open_bytes(
        write(table(vec![("a", Arc::new(Int8Array::from(vec![1i8])) as ArrayRef)]), 10),
        "x",
        &Layout::Wide { time: Some("nope".into()) }
    )
    .is_err());
}

fn long_batch() -> RecordBatch {
    // Two signals interleaved at different rates, plus a third with one row.
    let mut names = Vec::new();
    let mut times = Vec::new();
    let mut values = Vec::new();
    let mut units = Vec::new();
    for i in 0..100i64 {
        names.push("rpm");
        times.push(T0 + i * 10_000);
        values.push(800.0 + i as f64);
        units.push("1/min");
        if i % 4 == 0 {
            names.push("oil temp");
            times.push(T0 + i * 10_000 + 5_000);
            values.push(90.0 + (i / 4) as f64);
            units.push("degC");
        }
    }
    names.push("event");
    times.push(T0 + 123);
    values.push(1.0);
    units.push("");
    table(vec![
        ("signal", Arc::new(StringArray::from(names)) as ArrayRef),
        ("timestamp", Arc::new(TimestampMicrosecondArray::from(times)) as ArrayRef),
        ("value", Arc::new(Float64Array::from(values)) as ArrayRef),
        ("unit", Arc::new(StringArray::from(units)) as ArrayRef),
    ])
}

#[test]
fn long_files_become_one_series_per_name_each_with_its_own_time() {
    let h = open(write(long_batch(), 37), Layout::Auto);
    let ds = h.dataset();
    assert!(ds.metadata["layout"].to_string().starts_with("long"));
    let names: Vec<&str> = ds.series.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["rpm", "oil temp", "event"]);
    assert_eq!(ds.time_bases.len(), 3);
    let rpm = ds.series(by_name(&h, "rpm")).unwrap();
    let oil = ds.series(by_name(&h, "oil temp")).unwrap();
    assert_eq!((rpm.len, oil.len), (100, 25));
    assert_eq!(rpm.unit.ucum.as_deref(), Some("/min"));
    assert_eq!(oil.unit.ucum.as_deref(), Some("Cel"));
    assert_eq!(ds.series(by_name(&h, "event")).unwrap().unit, Unit::none());
    assert_eq!(ds.start_time_ns, Some(T0 * 1000));

    let v = h.series(oil.id).unwrap();
    assert_eq!(v.data, Data::F64((0..25).map(|i| 90.0 + i as f64).collect()));
    let t = h.time_of(oil.id).unwrap().to_vec();
    assert!((t[0] - 0.005).abs() < 1e-12 && (t[24] - 0.965).abs() < 1e-12, "{t:?}");
    assert_eq!(h.time_of(by_name(&h, "event")).unwrap().to_vec(), vec![0.000123]);
    assert_eq!(h.dataset().time_base(oil.time_base).unwrap().confidence, Confidence::Certain);

    let part = h.series_range(rpm.id, 10..13).unwrap();
    assert_eq!(part.data, Data::F64(vec![810.0, 811.0, 812.0]));
}

#[test]
fn a_long_file_can_be_read_wide_and_vice_versa() {
    let bytes = write(long_batch(), 1000);
    let h = open(bytes.clone(), Layout::Wide { time: None });
    assert_eq!(h.dataset().series.len(), 4);
    let h = open(
        bytes,
        Layout::Long {
            name: "signal".into(),
            time: "timestamp".into(),
            value: "value".into(),
            unit: None,
        },
    );
    assert_eq!(h.dataset().series.len(), 3);
    assert!(h.dataset().series.iter().all(|s| s.unit.is_none()));
}

#[test]
fn empty_and_corrupt_files() {
    let empty = table(vec![("time", Arc::new(Float64Array::from(Vec::<f64>::new())) as ArrayRef)]);
    let h = open(write(empty, 10), Layout::Auto);
    assert_eq!(h.dataset().series[0].len, 0);
    assert_eq!(h.series(SeriesId(0)).unwrap().len(), 0);
    let good = write(wide_batch(40), 16).to_vec();
    assert!(open_bytes(Bytes::from(good[..good.len() / 2].to_vec()), "x", &Layout::Auto).is_err());
    // Any single corrupted byte: errors are fine, panics are not.
    for i in (0..good.len()).step_by(7) {
        let mut bytes = good.clone();
        bytes[i] ^= 0x5a;
        if let Ok((ds, src)) = open_bytes(Bytes::from(bytes), "x", &Layout::Auto) {
            let h = DatasetHandle::new(ds, src);
            let _ = h.load_all();
        }
    }
    assert!(open_bytes(Bytes::from_static(b"PAR1 not really"), "x", &Layout::Auto).is_err());
}
