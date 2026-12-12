//! Parquet written by pandas/pyarrow (tools/gen_parquet_fixtures.py) against what pyarrow
//! reads back from the same files.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;
use tsio::{open, OpenOptions};
use tsmodel::*;

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated/parquet")
}

fn expected(name: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(dir().join(format!("{name}.json"))).unwrap())
        .unwrap()
}

fn handle(name: &str) -> Arc<DatasetHandle> {
    let h = open(&dir().join(format!("{name}.parquet")), &OpenOptions::default())
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    h.dataset().validate().unwrap();
    h
}

fn series_for_column(h: &DatasetHandle, column: &str) -> SeriesId {
    let ds = h.dataset();
    ds.series
        .iter()
        .find(|s| s.metadata.get("column").and_then(MetaValue::as_str) == Some(column))
        .unwrap_or_else(|| panic!("no series for column {column}"))
        .id
}

/// Compare every column of a wide fixture, value by value.
fn check_wide(name: &str) {
    let h = handle(name);
    let want = expected(name);
    let ds = h.dataset();
    assert_eq!(ds.metadata["rows"], MetaValue::UInt(want["rows"].as_u64().unwrap()), "{name}");
    let start = ds.start_time_ns;
    for (column, spec) in want["columns"].as_object().unwrap() {
        let id = series_for_column(&h, column);
        let values = h.series(id).unwrap();
        let ty = spec["type"].as_str().unwrap();
        let list = spec["values"].as_array().unwrap();
        assert_eq!(values.len(), list.len(), "{name}.{column}");
        for (i, v) in list.iter().enumerate() {
            let ctx = format!("{name}.{column}[{i}] ({ty})");
            if v.is_null() {
                assert!(!values.is_valid(i), "{ctx}: should be invalid");
                continue;
            }
            assert!(values.is_valid(i), "{ctx}: should be valid");
            if ty.starts_with("timestamp") {
                let ns = v.as_i64().unwrap();
                let secs = (ns - start.expect("start time")) as f64 * 1e-9;
                let got = values.data.get_f64(i).unwrap();
                assert!((got - secs).abs() <= 1e-9 * secs.abs().max(1.0), "{ctx}: {got} vs {secs}");
            } else if ty == "binary" {
                let hex: String =
                    values.data.bytes_at(i).unwrap().iter().map(|b| format!("{b:02x}")).collect();
                assert_eq!(hex, v.as_str().unwrap(), "{ctx}");
            } else if let Some(s) = v.as_str() {
                assert_eq!(values.data.str_at(i), Some(s), "{ctx}");
            } else if let Some(b) = v.as_bool() {
                assert_eq!(values.data.get_f64(i), Some(b as u8 as f64), "{ctx}");
            } else {
                assert_eq!(values.data.get_f64(i), v.as_f64(), "{ctx}");
            }
        }
    }
}

#[test]
fn pandas_wide_files_with_a_datetime_index() {
    check_wide("pandas_wide_snappy");
    let h = handle("pandas_wide_snappy");
    let ds = h.dataset();
    let tb = &ds.time_bases[0];
    assert_eq!(tb.confidence, Confidence::Certain);
    assert_eq!(tb.kind, TimeKind::Series(series_for_column(&h, "time")));
    assert_eq!(ds.start_time_ns, Some(1_709_294_400_000_000_000));
    let t = h.time(tb.id).unwrap();
    assert!((t.last().unwrap() - 1999.0 * 0.005).abs() < 1e-9);
    assert!(ds.metadata.contains_key("pandas"), "pandas' own metadata is kept");
}

#[test]
fn pandas_wide_without_time_is_flagged() {
    check_wide("pandas_wide_zstd");
    let h = handle("pandas_wide_zstd");
    assert_eq!(h.dataset().time_bases[0].confidence, Confidence::Unknown);
}

#[test]
fn pyarrow_types_and_a_time_column_by_name() {
    check_wide("pyarrow_types");
    let h = handle("pyarrow_types");
    let ds = h.dataset();
    let t = ds.series(series_for_column(&h, "Time [s]")).unwrap();
    assert_eq!((t.name.as_str(), t.unit.ucum.as_deref()), ("Time", Some("s")));
    assert_eq!(ds.time_bases[0].confidence, Confidence::Guessed);
    assert_eq!(ds.series(series_for_column(&h, "half")).unwrap().dtype, DType::F32);
    assert_eq!(ds.series(series_for_column(&h, "dec")).unwrap().dtype, DType::F64);
}

#[test]
fn pandas_long_file() {
    let h = handle("pandas_long");
    let want = expected("pandas_long");
    let ds = h.dataset();
    let names: Vec<&str> = ds.series.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Engine.Speed", "Coolant.Temp"]);
    let speed = &ds.series[0];
    let temp = &ds.series[1];
    assert_eq!((speed.len, temp.len), (300, 100));
    assert_eq!(speed.unit.ucum.as_deref(), Some("{rev}/min"));
    assert_eq!(temp.unit.ucum.as_deref(), Some("Cel"));
    let cols = &want["columns"];
    let sig = cols["signal"]["values"].as_array().unwrap();
    let val = cols["value"]["values"].as_array().unwrap();
    let ts = cols["timestamp"]["values"].as_array().unwrap();
    let start = ds.start_time_ns.unwrap();
    for (sid, name) in [(speed.id, "Engine.Speed"), (temp.id, "Coolant.Temp")] {
        let rows: Vec<usize> = (0..sig.len()).filter(|&r| sig[r] == name).collect();
        let v = h.series(sid).unwrap().to_f64().unwrap();
        let t = h.time_of(sid).unwrap().to_vec();
        assert_eq!(v.len(), rows.len());
        for (k, &r) in rows.iter().enumerate() {
            assert_eq!(v[k], val[r].as_f64().unwrap(), "{name} value {k}");
            let secs = (ts[r].as_i64().unwrap() - start) as f64 * 1e-9;
            assert!((t[k] - secs).abs() < 1e-12, "{name} time {k}: {} vs {secs}", t[k]);
        }
    }
}
