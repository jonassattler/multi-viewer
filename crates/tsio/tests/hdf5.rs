//! HDF5 files written by h5py (`tools/gen_hdf5_fixtures.py`), against what h5py reads back
//! from them, and how their groups, times and units are mapped.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;
use tsio::OpenOptions;
use tsmodel::records::{Kind, Layout, Number};
use tsmodel::{
    Confidence, DType, Data, Dataset, DatasetHandle, GroupId, Item, MetaValue, Quantity, SeriesId,
    SeriesInfo, TimeKind,
};

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated/hdf5")
}

fn open(name: &str) -> Arc<DatasetHandle> {
    let handle = tsio::open(&folder().join(name), &OpenOptions::default()).unwrap();
    handle.dataset().validate().unwrap();
    assert_eq!(handle.dataset().origin.format, "HDF5");
    handle
}

fn group_path(ds: &Dataset, mut group: Option<GroupId>) -> String {
    let mut path = String::new();
    while let Some(g) = group {
        let g = ds.group(g).unwrap();
        path = format!("/{}{path}", g.name);
        group = g.parent;
    }
    path
}

fn by_path(ds: &Dataset) -> BTreeMap<String, &SeriesInfo> {
    ds.series.iter().map(|s| (format!("{}/{}", group_path(ds, s.group), s.name), s)).collect()
}

fn id(ds: &Dataset, path: &str) -> SeriesId {
    by_path(ds).get(path).unwrap_or_else(|| panic!("no series {path}")).id
}

/// The time dataset a series has, by its path.
fn time_path(ds: &Dataset, path: &str) -> Option<String> {
    let s = ds.series(id(ds, path)).unwrap();
    let base = ds.time_base(s.time_base).unwrap();
    let masters = ds.series.iter().filter(|m| m.is_master && m.time_base == base.id);
    let masters: Vec<SeriesId> = masters.map(|m| m.id).collect();
    assert!(masters.len() <= 1);
    by_path(ds).into_iter().find(|(_, s)| masters.contains(&s.id)).map(|(path, _)| path)
}

fn times(h: &DatasetHandle, path: &str) -> Vec<f64> {
    h.time_of(id(&h.dataset(), path)).unwrap().to_vec()
}

/// Whether the bytes of a value are what h5py reads, a field of a record by its name.
fn equal_to(layout: &Layout, bytes: &[u8], want: &Value) -> bool {
    assert_eq!(bytes.len(), layout.size);
    let bits = |b: &[u8], big: bool| {
        let add = |n: u64, b: &u8| n << 8 | u64::from(*b);
        if big {
            b.iter().fold(0, add)
        } else {
            b.iter().rev().fold(0, add)
        }
    };
    let float = |b: &[u8], big| match b.len() {
        4 => f64::from(f32::from_bits(bits(b, big) as u32)),
        8 => f64::from_bits(bits(b, big)),
        n => panic!("a number of {n} bytes"),
    };
    match &layout.kind {
        Kind::Number { of, big } => match of {
            Number::Bool => want.as_bool() == Some(bytes[0] != 0),
            Number::Float => want.as_f64() == Some(float(bytes, *big)),
            Number::Unsigned => want.as_u64() == Some(bits(bytes, *big)),
            Number::Signed => {
                let unused = 64 - 8 * bytes.len();
                want.as_i64() == Some((bits(bytes, *big) << unused) as i64 >> unused)
            }
            Number::Complex => {
                let (re, im) = bytes.split_at(bytes.len() / 2);
                want == &Value::from(vec![float(re, *big), float(im, *big)])
            }
        },
        Kind::Text => want.as_str().unwrap().as_bytes() == bytes.split(|&b| b == 0).next().unwrap(),
        Kind::Bytes => {
            let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            want.as_str() == Some(&hex)
        }
        Kind::Record(fields) => {
            let read = fields.iter().filter(|f| f.of.size > 0);
            assert_eq!(read.clone().count(), want.as_object().unwrap().len(), "{layout}");
            read.clone().all(|f| equal_to(&f.of, &bytes[f.at..][..f.of.size], &want[&f.name]))
        }
        Kind::Array(sizes, of) => {
            let mut wanted = vec![want];
            for &n in sizes {
                let inner = wanted.into_iter().flat_map(|v| v.as_array().unwrap());
                wanted = inner.collect();
                assert_eq!(wanted.len() % n, 0);
            }
            let got: Vec<&[u8]> = bytes.chunks_exact(of.size).collect();
            got.len() == wanted.len() && got.iter().zip(wanted).all(|(b, w)| equal_to(of, b, w))
        }
        Kind::Elsewhere(_) => panic!("it has no bytes"),
    }
}

fn same(got: &Data, i: usize, want: &Value, what: &str) {
    let number = |v: &Value| match v {
        Value::String(s) => s.parse::<f64>().unwrap(),
        v => v.as_f64().unwrap(),
    };
    let equal = |a: f64, b: f64| a == b || (a.is_nan() && b.is_nan());
    let ok = match got {
        Data::I64(v) => want.as_i64() == Some(v[i]),
        Data::U64(v) => want.as_u64() == Some(v[i]),
        Data::Bool(v) => want.as_bool() == Some(v[i]),
        Data::Str(v) => want.as_str().unwrap().as_bytes() == v.get(i),
        Data::Bytes(v) => {
            let hex: String = v.get(i).iter().map(|b| format!("{b:02x}")).collect();
            want.as_str() == Some(&hex)
        }
        Data::C32(v) => {
            equal(v[i][0].into(), number(&want[0])) && equal(v[i][1].into(), number(&want[1]))
        }
        Data::C64(v) => equal(v[i][0], number(&want[0])) && equal(v[i][1], number(&want[1])),
        Data::Record(r) => equal_to(r.layout(), r.get(i), want),
        other => equal(other.get_f64(i).unwrap(), number(want)),
    };
    assert!(ok, "{what}[{i}]: {} but h5py reads {want}", got.format(i));
}

/// Every series h5py finds is there, no other is, and every value is the one h5py reads.
fn compare(name: &str) -> Arc<DatasetHandle> {
    let handle = open(&format!("{name}.h5"));
    let ds = handle.dataset();
    let json = std::fs::read_to_string(folder().join(format!("{name}.json"))).unwrap();
    let want: BTreeMap<String, Value> = serde_json::from_str(&json).unwrap();
    let got = by_path(&ds);
    assert_eq!(got.keys().collect::<Vec<_>>(), want.keys().collect::<Vec<_>>(), "{name}");
    for (path, s) in got {
        let want = want[&path]["values"].as_array().unwrap();
        assert_eq!(s.len, want.len() as u64, "{path}");
        let values = handle.series(s.id).unwrap_or_else(|e| panic!("{path}: {e}"));
        assert_eq!(values.dtype(), s.dtype, "{path}");
        for (i, w) in want.iter().enumerate() {
            same(&values.data, i, w, &path);
        }
        // And a part of it, read from the file rather than taken from the cache.
        let fresh = open(&format!("{name}.h5"));
        let (from, to) = (s.len / 3, s.len - s.len / 4);
        let part = fresh.series_range(s.id, from..to).unwrap();
        assert!(!fresh.is_cached(s.id));
        for i in from..to {
            same(&part.data, (i - from) as usize, &want[i as usize], &path);
        }
    }
    handle
}

#[test]
fn groups_times_and_units_are_found() {
    for name in ["runs", "runs_latest"] {
        let h = compare(name);
        let ds = h.dataset();
        // Names in their natural order, and groups with nothing to plot left out.
        let top: Vec<&str> =
            ds.groups.iter().filter(|g| g.parent.is_none()).map(|g| g.name.as_str()).collect();
        assert_eq!(top, ["constant", "guess", "misleading", "run_1", "run_2", "run_10", "shapes"]);
        let run = ds.series(id(&ds, "/run_2/speed_1")).unwrap().group;
        let in_run: Vec<&str> =
            ds.series.iter().filter(|s| s.group == run).map(|s| s.name.as_str()).collect();
        assert_eq!(in_run, ["speed_1", "speed_2", "speed_10", "Time"]);

        // The group's own time, the one of the group above, the one at the root, none.
        let time = |path: &str| time_path(&ds, path);
        assert_eq!(time("/run_1/speed_1").as_deref(), Some("/run_1/Time"));
        assert_eq!(time("/run_10/speed_1").as_deref(), Some("/run_10/Time"));
        assert_eq!(time("/run_2/Engine/temperature").as_deref(), Some("/run_2/Time"));
        assert_eq!(time("/run_2/Engine/slow").as_deref(), Some("/TIME"));
        assert_eq!(time("/run_2/Engine/odd"), None);
        assert_eq!(time("/run_2/Time").as_deref(), Some("/run_2/Time"));
        assert_eq!(time("/shapes/column").as_deref(), Some("/shapes/time"));
        assert_eq!(time("/shapes/row").as_deref(), Some("/shapes/time"));
        assert_eq!(time("/misleading/value"), None, "a text is no time, nor a temperature");
        assert_eq!(time("/guess/value").as_deref(), Some("/guess/timestamp_ms"));

        let base = |path: &str| ds.time_base(ds.series(id(&ds, path)).unwrap().time_base).unwrap();
        assert_eq!(base("/run_1/speed_1").confidence, Confidence::Certain);
        assert_eq!(base("/guess/value").confidence, Confidence::Guessed);
        let constant = base("/constant/value");
        assert_eq!(constant.confidence, Confidence::Guessed);
        assert!(constant.note.as_ref().unwrap().contains("does not increase"));
        assert_eq!(ds.start_time_ns, None);
        let odd = base("/run_2/Engine/odd");
        assert_eq!((odd.confidence, odd.quantity), (Confidence::Unknown, Quantity::Index));
        assert!(odd.note.as_ref().unwrap().contains("\"/run_2/Time\" has 20"), "{:?}", odd.note);
        // Seconds already: the dataset itself is the time, and is held once.
        assert!(matches!(base("/run_2/Engine/slow").kind, TimeKind::Series(_)));

        // Milliseconds become seconds, where they are the time; the dataset keeps its own.
        let want: Vec<f64> = (0..20).map(|i| f64::from(i * 5) / 1000.0).collect();
        assert_eq!(times(&h, "/run_1/speed_1"), want);
        assert_eq!(base("/run_1/speed_1").unit.label(), "s");
        assert_eq!(h.series(id(&ds, "/run_1/Time")).unwrap().data.get_f64(1), Some(5.0));
        assert_eq!(times(&h, "/guess/value")[1], 0.01);

        let unit = |path: &str| ds.series(id(&ds, path)).unwrap().unit.clone();
        assert_eq!(unit("/run_1/speed_1").ucum.as_deref(), Some("km/h"));
        assert_eq!(unit("/run_1/Engine/temperature").ucum.as_deref(), Some("Cel"));
        assert_eq!(unit("/shapes/column").ucum.as_deref(), Some("V"));
        assert!(unit("/run_1/Engine/odd").is_none());
        let comment = &ds.series(id(&ds, "/run_1/speed_2")).unwrap().comment;
        assert_eq!(comment.as_deref(), Some("wheel 2"));

        // What is not listed is accounted for.
        let shapes = ds.groups.iter().find(|g| g.name == "shapes").unwrap();
        let MetaValue::Text(text) = &shapes.metadata["not listed"] else { panic!() };
        assert_eq!(text, "3 datasets of several dimensions, 1 single value");
        assert_eq!(ds.metadata["Operator"], MetaValue::Text("tester".into()));
        let gains = MetaValue::List(vec![0.1.into(), 0.5.into()]);
        assert_eq!(ds.metadata["gains"], gains);
        assert!(ds.warnings.is_empty(), "{:?}", ds.warnings);
    }
}

#[test]
fn compounds_are_records_of_their_fields() {
    let h = compare("compounds");
    let ds = h.dataset();
    let of = |path: &str| ds.series(id(&ds, path)).unwrap();
    for path in ["/nested", "/mixed", "/arrays", "/elsewhere", "/virtual"] {
        assert_eq!(of(path).dtype, DType::Record, "{path}");
        assert!(!of(path).dtype.is_plottable());
        assert_eq!(time_path(&ds, path).as_deref(), Some("/time"));
    }
    // A complex number is one of them that has a name of its own, and is not one number either.
    assert_eq!(of("/complex").dtype, DType::C64);
    assert!(!of("/complex").dtype.is_plottable());
    let layout = |path: &str| {
        let values = h.series(id(&ds, path)).unwrap();
        let Data::Record(records) = &values.data else { panic!("{path}") };
        (records.layout().to_string(), records.format(2))
    };
    let (is, third) = layout("/nested");
    assert_eq!(is, "{a: {b: {c: float64, d: int16}, n: uint8}, ok: bool}");
    assert_eq!(third, "{a: {b: {c: 0.5, d: -3}, n: 2}, ok: true}");
    // What numpy has no type for, or another one on other machines, is made one that it has.
    let (is, _) = layout("/mixed");
    assert_eq!(
        is,
        "{tag: text, half: float32, single: float32, double: float64, long: float64, \
         count: uint32, z: complex128, small: complex64, raw: bytes, gear: int16}"
    );
    let (is, third) = layout("/arrays");
    assert_eq!(is, "{list: int32[3], grid: float64[2, 3], points: {x: float32, half: float32}[2]}");
    assert!(third.starts_with("{list: [2, 102, 202], grid: [0, 2, 4, 6, 8, 10], "), "{third}");
    // What is elsewhere in the file is named, and leaves the others as they are.
    let (is, third) = layout("/elsewhere");
    assert_eq!(
        is,
        "{text: text of variable length, value: float64, of: reference, \
         ragged: list of variable length}"
    );
    assert_eq!(
        third,
        "{text: (text of variable length), value: 4, of: (reference), \
         ragged: (list of variable length)}"
    );
    // One of nothing else is no series.
    assert_eq!(ds.metadata["not listed"].to_string(), "1 dataset of another kind");
}

#[test]
fn attributes_are_read_when_asked_for() {
    let h = open("runs.h5");
    let ds = h.dataset();
    let speed = id(&ds, "/run_2/speed_10");
    assert!(ds.series(speed).unwrap().metadata.is_empty());
    let m = h.metadata(Item::Series(speed)).unwrap().unwrap();
    let text = |m: &tsmodel::Metadata, k: &str| m[k].as_str().map(str::to_owned).unwrap();
    assert_eq!(text(&m, "HDF5 path"), "/run_2/speed_10");
    assert_eq!(text(&m, "HDF5 type"), "f32");
    assert_eq!(text(&m, "HDF5 shape"), "20");
    assert_eq!(text(&m, "HDF5 storage"), "contiguous");
    assert_eq!(text(&m, "Description"), "wheel 10");
    assert_eq!(m["limits"], MetaValue::List(vec![0i64.into(), 300i64.into()]));
    let group = ds.series(speed).unwrap().group.unwrap();
    let m = h.metadata(Item::Group(group)).unwrap().unwrap();
    assert_eq!(text(&m, "Weather"), "dry");
    assert_eq!(text(&m, "HDF5 path"), "/run_2");
}

#[test]
fn every_type_is_read_as_h5py_reads_it() {
    let h = compare("types");
    let ds = h.dataset();
    let of = |name: &str| ds.series(id(&ds, name)).unwrap().dtype;
    for (name, want) in [
        ("/f2", DType::F32),
        ("/be_f2", DType::F32),
        ("/f4", DType::F32),
        ("/be_f8", DType::F64),
        ("/i1", DType::I8),
        ("/be_u2", DType::U16),
        ("/u8", DType::U64),
        ("/longdouble", DType::F64),
        ("/bool", DType::Bool),
        ("/enum", DType::I16),
        ("/vlen_text", DType::Str),
        ("/complex64", DType::C32),
        ("/opaque", DType::Bytes),
        ("/bits12", DType::I16),
        ("/bits24", DType::U32),
    ] {
        assert_eq!(of(name), want, "{name}");
    }
    let gear = ds.series(id(&ds, "/enum")).unwrap().value_table.clone().unwrap();
    assert_eq!(gear.lookup(-1.0), Some("P"));
    assert_eq!(gear.lookup(4.0), Some("D"));
    assert!(ds.metadata["not listed"].to_string().contains("2 datasets of other kinds"));
}

#[test]
fn every_storage_is_read_as_h5py_reads_it() {
    for name in ["storage", "storage_v114"] {
        let h = compare(name);
        let storage = |path: &str| {
            let m = h.metadata(Item::Series(id(&h.dataset(), path))).unwrap().unwrap();
            m["HDF5 storage"].to_string()
        };
        assert_eq!(storage("/gzip"), "chunks of 64, deflate(4)");
        assert_eq!(storage("/row"), "chunks of 1 × 64, deflate(4)");
        assert_eq!(storage("/compact"), "compact");
    }
}

#[test]
fn a_block_before_the_file_is_passed_over() {
    let path = folder().join("user_block.h5");
    assert_eq!(tsio::sniff(&path).unwrap(), Some(tsio::Format::Hdf5));
    compare("user_block");
}

#[test]
fn links_are_followed_but_not_in_circles() {
    let h = compare("links");
    let ds = h.dataset();
    // Reached through another group, its time is there too.
    assert_eq!(time_path(&ds, "/b/back/y").as_deref(), Some("/b/back/Time"));
    assert_eq!(time_path(&ds, "/a/same").as_deref(), Some("/a/Time"));
    assert_eq!(time_path(&ds, "/b/z"), None);
    let note = ds.metadata["not listed"].to_string();
    assert_eq!(note, "4 links back to a group above them");
}

#[test]
fn a_time_is_called_what_the_user_says() {
    let open = |names: &str| {
        let time_names = Some(regex::Regex::new(names).unwrap());
        let options = OpenOptions { time_names, ..OpenOptions::default() };
        tsio::open(&folder().join("runs.h5"), &options).unwrap()
    };
    let h = open("^(T|value|column)$");
    let ds = h.dataset();
    ds.validate().unwrap();
    // One that no name says it of, and one that is there beside what is named like a time.
    assert_eq!(time_path(&ds, "/misleading/value").as_deref(), Some("/misleading/T"));
    assert_eq!(times(&h, "/misleading/value")[1], 294.0);
    assert_eq!(time_path(&ds, "/guess/timestamp_ms").as_deref(), Some("/guess/value"));
    let base = |ds: &Dataset, path: &str| {
        ds.time_base(ds.series(id(ds, path)).unwrap().time_base).unwrap().clone()
    };
    let is = base(&ds, "/misleading/value");
    assert_eq!(is.confidence, Confidence::Certain);
    assert!(is.note.as_ref().unwrap().contains("as your search terms"), "{:?}", is.note);
    // Its unit can be another than one of time, which is said.
    assert_eq!(time_path(&ds, "/shapes/row").as_deref(), Some("/shapes/column"));
    let is = base(&ds, "/shapes/row");
    assert_eq!(is.confidence, Confidence::Guessed);
    assert!(is.note.as_ref().unwrap().contains("is not one of time"), "{:?}", is.note);
    // Others are found as ever.
    assert_eq!(time_path(&ds, "/run_2/Engine/slow").as_deref(), Some("/TIME"));

    // One that is called Time as well and stands still is what it is without the terms.
    let ds = open("(?i)time").dataset();
    let constant = base(&ds, "/constant/value");
    assert!(constant.note.as_ref().unwrap().contains("does not increase"), "{:?}", constant.note);
    assert_eq!(time_path(&ds, "/run_1/speed_1").as_deref(), Some("/run_1/Time"));
}

#[test]
fn absolute_times_count_from_the_start_of_the_recording() {
    let h = compare("dates");
    let ds = h.dataset();
    // The climate's days begin first, at midnight.
    let midnight = 19_675 * 86_400_000_000_000i64;
    assert_eq!(ds.start_time_ns, Some(midnight));
    let after = |ns: i64| (ns - midnight) as f64 * 1e-9;
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-6, "{a} {b}");
    let t = times(&h, "/epoch/x");
    near(t[0], after(1_700_000_000_000_000_000));
    near(t[9] - t[0], 4.5);
    let t = times(&h, "/nanoseconds/x");
    near(t[0], after(1_700_000_100_000_000_000));
    near(t[9] - t[0], 9.000009e-3);
    let t = times(&h, "/climate/x");
    assert_eq!(t[0], 0.0);
    near(t[1], 3600.0);
    // One that says nothing of when it was begins where the recording does.
    assert_eq!(times(&h, "/relative/x")[..2], [0.0, 60.0]);
    let confidence =
        |path: &str| ds.time_base(ds.series(id(&ds, path)).unwrap().time_base).unwrap().confidence;
    assert_eq!(confidence("/epoch/x"), Confidence::Certain);
    assert_eq!(confidence("/nanoseconds/x"), Confidence::Guessed);
}

#[test]
fn virtual_datasets_are_read_from_what_they_are_made_of() {
    for name in ["virtual", "virtual_latest"] {
        let h = compare(name);
        let ds = h.dataset();
        // Their parts are files of their own, and one of these is the time of all.
        assert_eq!(time_path(&ds, "/speed").as_deref(), Some("/Time"));
        assert_eq!(times(&h, "/speed")[149], 14.9);
        let speed = ds.series(id(&ds, "/speed")).unwrap();
        assert_eq!(speed.unit.ucum.as_deref(), Some("km/h"));
        assert_eq!(
            ds.metadata["not listed"].to_string(),
            "1 dataset of several dimensions",
            "a virtual one too"
        );

        let m = |path: &str| h.metadata(Item::Series(id(&ds, path))).unwrap().unwrap();
        assert_eq!(m("/speed")["HDF5 storage"].as_str(), Some("virtual"));
        // As long as its part is, not as it was when this was written.
        assert_eq!(m("/growing")["HDF5 shape"].as_str(), Some("51"));
        let lines = |path: &str| match &m(path)["HDF5 parts"] {
            MetaValue::List(l) => l.iter().map(|v| v.as_str().unwrap().to_owned()).collect(),
            other => vec![other.to_string()],
        };
        assert_eq!(
            lines("/lost"),
            [
                "\"speed\" in \"parts/run_0.h5\"",
                "\"speed\" in \"parts/lost.h5\" (missing)",
                "\"lost\" in \"parts/run_2.h5\" (missing)"
            ]
        );
        assert_eq!(lines("/numbered").len(), 3);
        // A value that stands for one that is not there must not be taken for a measured one.
        assert_eq!(ds.warnings.len(), 1, "{:?}", ds.warnings);
        assert!(ds.warnings[0].contains("missing") && ds.warnings[0].contains("parts/lost.h5"));
    }
}

/// The files a virtual dataset is made of are found beside it, wherever both are, also where
/// it has their full path from another place.
#[test]
fn parts_are_found_where_the_files_were_moved_to() {
    let dir = std::env::temp_dir().join(format!("tsio-hdf5-moved-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("parts")).unwrap();
    std::fs::copy(folder().join("virtual.h5"), dir.join("virtual.h5")).unwrap();
    let open = || tsio::open(&dir.join("virtual.h5"), &OpenOptions::default()).unwrap();
    let sum = |h: &DatasetHandle| -> f64 {
        let values = h.series(id(&h.dataset(), "/speed")).unwrap();
        values.data.to_f64().unwrap().iter().sum()
    };
    let h = open();
    assert_eq!((sum(&h), h.dataset().warnings.len()), (0.0, 1));
    assert!(h.dataset().warnings[0].contains("parts/run_2.h5"), "{:?}", h.dataset().warnings);
    for i in 0..3 {
        let part = format!("parts/run_{i}.h5");
        std::fs::copy(folder().join(&part), dir.join(&part)).unwrap();
    }
    assert_eq!(sum(&open()), (0..150).map(|i| f64::from(i * i)).sum::<f64>());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn what_cannot_be_read_says_why() {
    let h = open("unreadable.h5");
    let ds = h.dataset();
    h.series(id(&ds, "/fine")).unwrap();
    for (path, why) in [
        ("/circle", "in a circle"),
        ("/too_much", "its part \"short\": it is smaller than what is taken of it"),
        ("/of_szip", "its part \"szip\": compressed with SZIP"),
        ("/szip", "SZIP"),
        ("/external", "external"),
    ] {
        let e = h.series(id(&ds, path)).unwrap_err().to_string();
        assert!(e.contains(why), "{path}: {e}");
        assert_eq!(time_path(&ds, path).as_deref(), Some("/Time"));
    }
    let h = open("newest.h5");
    let ds = h.dataset();
    h.series(id(&ds, "/plain")).unwrap();
    let e = h.series(id(&ds, "/x")).unwrap_err().to_string();
    assert!(e.contains("HDF5 2.0"), "{e}");
}

#[test]
fn a_file_its_writer_left_open_is_read_with_a_warning() {
    let h = open("left_open.h5");
    let ds = h.dataset();
    assert!(ds.warnings[0].contains("not closed properly"), "{:?}", ds.warnings);
    assert_eq!(h.series(id(&ds, "/x")).unwrap().len(), 10);
}

#[test]
fn opening_can_be_stopped() {
    let progress = tsio::Progress::default();
    progress.cancel();
    let path = folder().join("runs.h5");
    assert!(tsio::open_watched(&path, &OpenOptions::default(), &progress).is_err());
    let progress = tsio::Progress::default();
    tsio::open_watched(&path, &OpenOptions::default(), &progress).unwrap();
    assert!(progress.found() >= 30);
}

#[test]
fn small_files_are_not_read_whole_either() {
    let path = folder().join("runs.h5");
    let (h, errors) = tsio::open_and_load(&path, &OpenOptions::default()).unwrap();
    assert!(errors.is_empty());
    assert_eq!(h.cache_bytes(), 0);
}

/// Whatever is wrong with a file, it is an error, not a crash: every file with bytes changed
/// and cut short, opened and read.
#[test]
fn damaged_files_fail_in_order() {
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut random = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let dir = std::env::temp_dir().join(format!("tsio-hdf5-damaged-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("damaged.h5");
    let rounds = std::env::var("HDF5_DAMAGE_ROUNDS").ok().and_then(|n| n.parse().ok());
    // What the virtual datasets are made of is found by its place beside them.
    std::fs::create_dir_all(dir.join("parts")).unwrap();
    for i in 0..3 {
        let part = format!("parts/run_{i}.h5");
        std::fs::copy(folder().join(&part), dir.join(&part)).unwrap();
    }
    for name in [
        "runs",
        "runs_latest",
        "types",
        "storage",
        "storage_v114",
        "links",
        "dates",
        "virtual",
        "virtual_latest",
        "unreadable",
    ] {
        let whole = std::fs::read(folder().join(format!("{name}.h5"))).unwrap();
        for round in 0..rounds.unwrap_or(40) {
            let mut bytes = whole.clone();
            if round % 5 == 4 {
                bytes.truncate(random(whole.len()));
            } else {
                for _ in 0..=random(12) {
                    let at = random(bytes.len());
                    bytes[at] = random(256) as u8;
                }
            }
            std::fs::write(&path, &bytes).unwrap();
            let Ok(h) = tsio::open(&path, &OpenOptions::default()) else { continue };
            let ds = h.dataset();
            ds.validate().unwrap();
            for s in &ds.series {
                let _ = h.series(s.id);
                let _ = h.time_of(s.id);
                let _ = h.metadata(Item::Series(s.id));
            }
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
