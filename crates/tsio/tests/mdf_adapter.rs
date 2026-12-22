//! MDF through the internal model: every generated fixture opened with `tsio::open`, its values
//! and time axes compared with what asammdf read (testdata/generated/mdf/*.json); and files
//! from the MDF crate's writer for the cases asammdf cannot write.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use mdf::writer::*;
use serde_json::Value;
use tsmodel::{
    Confidence, DType, DatasetHandle, GroupKind, MetaValue, Origin, Quantity, SeriesId, TimeData,
    TimeKind,
};

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated/mdf")
}

/// asammdf deviates from the standard for these (see crates/mdf/SPEC_COVERAGE.md).
const KNOWN_DIFFERENCES: &[&str] = &["conv_rtab", "matrix[1][0]", "matrix[1][1]", "matrix[1][2]"];

fn close(a: f64, b: f64) -> bool {
    a == b || (a - b).abs() <= 1e-9 * b.abs().max(1.0)
}

#[test]
fn generated_files_match_asammdf_through_the_model() {
    let mut compared = 0;
    let mut files = 0;
    for e in std::fs::read_dir(dir()).unwrap() {
        let p = e.unwrap().path();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        if !name.ends_with(".json") || name.ends_with(".decoded.json") {
            continue;
        }
        files += 1;
        let want: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        let file = dir().join(want["file"].as_str().unwrap());
        let (h, errors) = tsio::open_and_load(&file, &tsio::OpenOptions::default()).unwrap();
        assert!(errors.is_empty(), "{name}: {errors:?}");
        let ds = h.dataset();
        ds.validate().unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(ds.origin.format, "MDF");
        assert_eq!(ds.origin.format_version.as_deref(), want["version"].as_str());
        let wch: Vec<&Value> = want["groups"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|g| g["channels"].as_array().unwrap())
            .collect();
        assert_eq!(ds.series.len(), wch.len(), "{name}: series");
        for (s, w) in ds.series.iter().zip(&wch) {
            let ctx = format!("{name} / {}", s.name);
            assert_eq!(s.name, w["name"].as_str().unwrap(), "{ctx}");
            assert_eq!(s.is_master, w["is_master"].as_bool().unwrap(), "{ctx}");
            assert_eq!(s.len, w["len"].as_u64().unwrap(), "{ctx}");
            let v = h.series(s.id).unwrap();
            assert_eq!(v.len() as u64, s.len, "{ctx}");
            assert_eq!(v.data.dtype(), s.dtype, "{ctx}: announced type");
            let invalid: Vec<u64> =
                (0..v.len()).filter(|&i| !v.is_valid(i)).map(|i| i as u64).collect();
            if let Some(wi) = w.get("invalid") {
                let wi: Vec<u64> =
                    wi.as_array().unwrap().iter().map(|x| x.as_u64().unwrap()).collect();
                for i in &wi {
                    assert!(invalid.contains(i), "{ctx}: sample {i} should be invalid");
                }
            }
            if KNOWN_DIFFERENCES.contains(&s.name.as_str()) || !s.dtype.is_numeric() {
                continue;
            }
            // Raw values where the series keeps them (enumerations keep raw numbers and a
            // value table), physical ones otherwise.
            let key = if s.value_table.is_some()
                || s.conversion.as_deref().is_some_and(|c| c.contains("raw"))
            {
                "raw"
            } else {
                "phys"
            };
            let Some(wv) = w[key].as_array() else { continue };
            let got = v.data.to_f64().unwrap();
            for (i, x) in wv.iter().enumerate() {
                match x.as_f64() {
                    Some(x) => assert!(close(got[i], x), "{ctx}[{i}]: {} vs {x}", got[i]),
                    None if x.is_null() => assert!(got[i].is_nan() || !v.is_valid(i), "{ctx}[{i}]"),
                    // A text result: invalid here, NaN in asammdf.
                    None => assert!(!v.is_valid(i), "{ctx}[{i}]: text {x} should be invalid"),
                }
            }
            if let Some(t) = w["time"].as_array() {
                let tb = ds.time_base(s.time_base).unwrap();
                assert_eq!(tb.confidence, Confidence::Certain, "{ctx}");
                assert_eq!(tb.quantity, Quantity::Time, "{ctx}");
                let ours = h.time_of(s.id).unwrap().to_vec();
                assert_eq!(ours.len(), t.len(), "{ctx}: time");
                for (i, x) in t.iter().enumerate() {
                    assert!(close(ours[i], x.as_f64().unwrap()), "{ctx}: time[{i}]");
                }
            }
            compared += 1;
        }
        // Every group of a file shares nothing but its own time base.
        let users: usize = ds.time_bases.iter().map(|t| ds.users_of(t.id)).sum();
        assert_eq!(users, ds.series.len());
    }
    assert!(files >= 25, "{files} fixtures");
    assert!(compared >= 250, "only {compared} series compared");
}

#[test]
fn enumerations_compositions_and_bus_groups() {
    let (h, errors) =
        tsio::open_and_load(&dir().join("can_bus_logging.mf4"), &Default::default()).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    let ds = h.dataset();
    let frame = ds.series.iter().find(|s| s.name == "CAN_DataFrame").unwrap();
    assert_eq!(frame.dtype, DType::Bytes);
    let names: Vec<&str> =
        frame.children.iter().map(|c| ds.series(*c).unwrap().name.as_str()).collect();
    assert!(
        names.contains(&"CAN_DataFrame.ID") && names.contains(&"CAN_DataFrame.DataBytes"),
        "{names:?}"
    );
    for c in &frame.children {
        assert_eq!(ds.series(*c).unwrap().parent, Some(frame.id));
    }
    let g = ds.group(frame.group.unwrap()).unwrap();
    assert_eq!(g.kind, GroupKind::Bus);
    let payload = h
        .series(ds.series.iter().find(|s| s.name == "CAN_DataFrame.DataBytes").unwrap().id)
        .unwrap();
    assert_eq!(payload.data.dtype(), DType::Bytes);
    assert!(payload.data.bytes_at(0).is_some_and(|b| !b.is_empty()));
    // The DBC travels with the file.
    let Some(MetaValue::List(at)) = ds.metadata.get("attachments") else {
        panic!("{:?}", ds.metadata)
    };
    assert!(!at.is_empty());

    let (h, _) =
        tsio::open_and_load(&dir().join("v410_conversions.mf4"), &Default::default()).unwrap();
    let ds = h.dataset();
    let vt = ds.series.iter().find(|s| s.name == "conv_value_to_text").unwrap();
    let table = vt.value_table.as_ref().expect("value table");
    assert_eq!(table.lookup(0.0), Some("zero"));
    assert!(vt.dtype.is_integer());
    let partial = ds.series.iter().find(|s| s.name == "conv_value_to_text_partial").unwrap();
    assert_eq!(partial.dtype, DType::F64);
    assert!(partial.has_invalidation);
}

fn handle(spec: &FileSpec) -> Arc<DatasetHandle> {
    let m = mdf::Mdf::from_bytes(write(spec)).unwrap();
    let (ds, src) = tsio::mdf_source::from_mdf(m, Origin::from_path("mem.mf4", "MDF"));
    ds.validate().unwrap();
    DatasetHandle::new(ds, src)
}

/// A count that is nonsense is an error of the series, not a wish for all the memory there is.
#[test]
fn a_group_that_claims_more_records_than_could_be_has_no_samples() {
    let group = GroupSpec {
        data_bytes: 2,
        channels: vec![ChannelSpec::new("a", 0, 0, 8), ChannelSpec::new("b", 0, 8, 8)],
        records: vec![vec![1, 2]; 3],
        cycles: Some(1 << 60),
        ..Default::default()
    };
    let h =
        handle(&FileSpec { data_groups: vec![DataGroupSpec::sorted(group)], ..Default::default() });
    let one = h.series(SeriesId(0)).unwrap_err().to_string();
    assert!(one.contains("the file holds 3"), "{one}");
    let both = h.load_many(&[SeriesId(0), SeriesId(1)]);
    assert_eq!(both.len(), 2, "{both:?}");
}

fn txt(s: &str) -> CcRef {
    CcRef::Text(s.into())
}

#[test]
fn masters_conversions_and_missing_records() {
    // Group 0: an angle master and a mixed conversion. Group 1: no master, fewer records in
    // the data than it claims. Group 2: a virtual time master.
    let mut angle = ChannelSpec::new("crank", 4, 0, 64);
    angle.kind = 2;
    angle.sync = 2;
    angle.unit = "rad".into();
    let mut mixed = ChannelSpec::new("mixed", 0, 8, 8).invalid_bit(0);
    mixed.conversion = Some(Cc::ValueToText(
        vec![(0.0, txt("off")), (255.0, txt("SNA"))],
        CcRef::Conv(Box::new(Cc::Linear { a: 0.5, b: 0.0 })),
    ));
    let mut tt = ChannelSpec::new("word", 7, 9, 24);
    tt.conversion = Some(Cc::TextToText(vec![("ab".into(), Some("AB".into()))], None));
    let mut bits = ChannelSpec::new("status", 0, 12, 8);
    bits.conversion =
        Some(Cc::Bitfield(vec![(1, None, Cc::ValueToText(vec![(1.0, txt("on"))], txt("")))]));
    let recs: Vec<Vec<u8>> = (0..6u8)
        .map(|k| {
            let mut r = vec![0u8; 14];
            r[..8].copy_from_slice(&(k as f64 * 0.1).to_le_bytes());
            r[8] = [0, 255, 4, 6, 255, 0][k as usize];
            r[9..11].copy_from_slice(if k % 2 == 0 { b"ab" } else { b"cd" });
            r[12] = k;
            r[13] = (k == 3) as u8;
            r
        })
        .collect();
    let g0 = GroupSpec {
        name: "Engine".into(),
        record_id: 1,
        data_bytes: 13,
        inval_bytes: 1,
        channels: vec![angle, mixed, tt, bits],
        records: recs,
        ..Default::default()
    };
    let mut g1 = GroupSpec {
        record_id: 2,
        data_bytes: 2,
        channels: vec![ChannelSpec::new("count", 0, 0, 16)],
        records: (0..3u16).map(|k| k.to_le_bytes().to_vec()).collect(),
        ..Default::default()
    };
    g1.cycles = Some(5);
    let mut vt = ChannelSpec::new("t", 0, 0, 0);
    vt.kind = 3;
    vt.sync = 1;
    vt.unit = "s".into();
    vt.conversion = Some(Cc::Linear { a: 0.01, b: 0.0 });
    let g2 = GroupSpec {
        name: "Engine".into(),
        record_id: 3,
        data_bytes: 1,
        channels: vec![vt, ChannelSpec::new("x", 0, 0, 8)],
        records: (0..4u8).map(|k| vec![k]).collect(),
        ..Default::default()
    };
    let spec = FileSpec {
        data_groups: vec![
            DataGroupSpec::sorted(g0),
            DataGroupSpec::sorted(g1),
            DataGroupSpec::sorted(g2),
        ],
        ..Default::default()
    };
    let h = handle(&spec);
    let ds = h.dataset();
    let names: Vec<&str> = ds.groups.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(names, ["Engine #1", "Group 1", "Engine #2"], "unique group names");

    // The angle master: a usable x, but not a time, so it is flagged.
    let t0 = &ds.time_bases[0];
    assert_eq!((t0.quantity, t0.confidence), (Quantity::Angle, Confidence::Guessed));
    assert_eq!(t0.kind, TimeKind::Series(SeriesId(0)));
    assert!(t0.confidence.needs_attention());
    let x = h.time(t0.id).unwrap();
    assert!((x.get(5).unwrap() - 0.5).abs() < 1e-12);

    // Mixed conversion: numbers where the conversion gives numbers, texts invalid.
    let mixed = h.series(SeriesId(1)).unwrap();
    let got = mixed.data.to_f64().unwrap();
    assert_eq!((got[2], got[3]), (2.0, 3.0));
    assert!(!mixed.is_valid(0) && !mixed.is_valid(1) && !mixed.is_valid(4), "texts");
    assert!(!mixed.is_valid(3), "the invalidation bit");
    assert!(ds.series[1].conversion.as_deref().unwrap().contains("invalid"));
    let words = h.series(SeriesId(2)).unwrap();
    assert_eq!(ds.series[2].dtype, DType::Str);
    assert_eq!(words.data.format(0), "AB");
    assert_eq!(words.data.format(1), "cd");
    assert_eq!(ds.series[3].dtype, DType::U8, "bitfields stay raw");

    // No master, records missing: the index stands in, the missing samples are invalid.
    let s = &ds.series[4];
    assert_eq!(s.len, 5);
    let t1 = ds.time_base(s.time_base).unwrap();
    assert_eq!((t1.quantity, t1.confidence), (Quantity::Index, Confidence::Unknown));
    let v = h.series(s.id).unwrap();
    assert_eq!(v.len(), 5);
    assert_eq!((0..5).map(|i| v.is_valid(i)).collect::<Vec<_>>(), [true, true, true, false, false]);
    assert_eq!(h.series_range(s.id, 2..5).unwrap().len(), 3);

    // A virtual master: computed time, certain.
    let t2 = ds.time_base(ds.series[5].time_base).unwrap();
    assert_eq!((t2.quantity, t2.confidence), (Quantity::Time, Confidence::Certain));
    let tv = h.time(t2.id).unwrap();
    assert_eq!(tv, TimeData::Explicit(vec![0.0, 0.01, 0.02, 0.03].into()));
    assert!(ds.series[5].is_master);

    // Channels of one group are read in one pass over its records: a batch a group, in the
    // order they were first asked for; what is cached is not read again.
    let fresh = handle(&spec);
    let ids: Vec<SeriesId> = [4, 0, 3, 5, 1].map(SeriesId).to_vec();
    let batches = fresh.batches(&ids);
    let groups: Vec<Vec<Option<tsmodel::GroupId>>> = batches
        .iter()
        .map(|b| b.iter().map(|&id| ds.series(id).unwrap().group).collect())
        .collect();
    assert_eq!(batches.len(), 3, "{batches:?}");
    assert_eq!(batches[1], [SeriesId(0), SeriesId(3), SeriesId(1)], "group 0, together");
    assert!(groups.iter().all(|g| g.iter().all(|x| *x == g[0])), "{groups:?}");
    assert!(fresh.load_many(&ids).is_empty());
    assert!(ids.iter().all(|&id| fresh.is_cached(id)));
    assert!(fresh.batches(&ids).is_empty());
}

#[test]
#[ignore = "needs the files of tools/fetch_testdata.sh"]
fn external_mdf_files_load_whole() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/external");
    let mut stack = vec![root];
    let mut files = 0;
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            if tsio::sniff(&p).unwrap() != Some(tsio::Format::Mdf) {
                continue;
            }
            files += 1;
            let (h, errors) = tsio::open_and_load(&p, &Default::default()).unwrap();
            let ds = h.dataset();
            ds.validate().unwrap();
            assert!(errors.is_empty(), "{}: {errors:?}", p.display());
            for tb in &ds.time_bases {
                if tb.len > 0 {
                    assert_eq!(h.time(tb.id).unwrap().len(), tb.len);
                }
            }
            eprintln!(
                "{}: {} series, {} groups, {} MiB cached",
                p.display(),
                ds.series.len(),
                ds.groups.len(),
                h.cache_bytes() >> 20
            );
        }
    }
    assert!(files > 0, "run tools/fetch_testdata.sh");
}
