//! Raw CAN frames in an MDF file decoded with a DBC through the model, against cantools'
//! decode of the same frames (testdata/generated/mdf/can_bus_logging.decoded.json).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;
use tsmodel::{GroupKind, TimeKind};

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated/mdf")
}

#[test]
fn signals_match_cantools() {
    let path = dir().join("can_bus_logging.mf4");
    let (h, errors) = tsio::open_and_load(&path, &Default::default()).unwrap();
    assert!(errors.is_empty());
    let before = h.dataset().series.len();

    // The DBC travels inside the file.
    let embedded = tsio::embedded_dbcs(&path).unwrap();
    assert_eq!(embedded.len(), 1, "{:?}", embedded.iter().map(|e| &e.0).collect::<Vec<_>>());
    let (name, bytes) = &embedded[0];
    let db = Arc::new(dbc::Database::from_bytes(bytes).unwrap());
    assert!(db.warnings.is_empty(), "{:?}", db.warnings);

    let report = tsio::apply_dbc(&h, db, name, None).unwrap();
    let ds = h.dataset();
    ds.validate().unwrap();
    assert_eq!(report.messages, 3);
    assert_eq!(report.signals, 21);
    // The log ends with one frame the DBC does not define.
    assert_eq!(report.unknown, [(0x7FF, true, 1)]);
    assert_eq!(ds.series.len(), before + 21);

    let want: BTreeMap<String, Value> = serde_json::from_str(
        &std::fs::read_to_string(dir().join("can_bus_logging.decoded.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(want.len(), 21);
    for (key, rows) in &want {
        let (msg, sig) = key.split_once('.').unwrap();
        let s = ds
            .series
            .iter()
            .find(|s| {
                s.name == sig && s.group.and_then(|g| ds.group(g)).is_some_and(|g| g.name == msg)
            })
            .unwrap_or_else(|| panic!("no series for {key}"));
        assert_eq!(s.source, report.source);
        let rows = rows.as_array().unwrap();
        let v = h.series(s.id).unwrap();
        let t = h.time_of(s.id).unwrap();
        assert_eq!(v.len(), rows.len(), "{key}: samples");
        for (i, r) in rows.iter().enumerate() {
            let (wt, wv) = (r[0].as_f64().unwrap(), r[1].as_f64().unwrap());
            let got = v.data.get_f64(i).unwrap();
            assert!((got - wv).abs() <= 1e-9 * wv.abs().max(1.0), "{key}[{i}]: {got} vs {wv}");
            assert!((t.get(i as u64).unwrap() - wt).abs() < 1e-6, "{key}[{i}]: time");
        }
        // A range read matches the whole read.
        let part = h.series_range(s.id, 1..3).unwrap();
        assert_eq!(part.data.get_f64(0), v.data.get_f64(1));
    }

    // One time base per message for the signals that are in every frame; multiplexed signals
    // get one per multiplexor value.
    let by_name = |m: &str, s: &str| {
        ds.series
            .iter()
            .find(|x| x.name == s && x.group.and_then(|g| ds.group(g)).is_some_and(|g| g.name == m))
            .unwrap()
    };
    let speed = by_name("EngineData", "EngineSpeed");
    assert_eq!(speed.time_base, by_name("EngineData", "GearMode").time_base);
    assert_eq!(ds.users_of(speed.time_base), 4);
    let light = by_name("BodyStatus", "LightLevel");
    let wiper = by_name("BodyStatus", "WiperSpeed");
    assert_ne!(light.time_base, wiper.time_base);
    assert_ne!(light.time_base, by_name("BodyStatus", "Mux").time_base);
    assert_eq!(ds.time_base(light.time_base).unwrap().kind, TimeKind::Source);
    assert!(ds.time_base(light.time_base).unwrap().name.contains("when Mux is 0"));
    // Value tables and units from the DBC.
    let gear = by_name("EngineData", "GearMode");
    assert_eq!(gear.value_table.as_ref().unwrap().lookup(3.0), Some("Drive"));
    assert_eq!(speed.unit.raw.as_deref(), Some("rpm"));
    assert_eq!(speed.comment.as_deref(), Some("Crankshaft speed"));
    // Messages sit under the frames' bus group.
    let g = ds.group(speed.group.unwrap()).unwrap();
    assert_eq!(g.kind, GroupKind::Message);
    assert_eq!(ds.group(g.parent.unwrap()).unwrap().kind, GroupKind::Bus);
    assert!(!g.metadata.contains_key("cycle time [ms]"), "no GenMsgCycleTime in this DBC");
    assert_eq!(g.metadata["identifier"].as_str(), Some("0x100"));
    assert!(ds
        .group(by_name("BatteryFD", "Cell0").group.unwrap())
        .unwrap()
        .metadata
        .contains_key("CAN FD"));
}

#[test]
fn files_without_frames_say_so() {
    let (h, _) = tsio::open_and_load(&dir().join("v410_numeric.mf4"), &Default::default()).unwrap();
    let db = Arc::new(
        dbc::Database::from_bytes(&std::fs::read(dir().join("vehicle.dbc")).unwrap()).unwrap(),
    );
    let e = tsio::apply_dbc(&h, db, "vehicle.dbc", None).unwrap_err();
    assert!(e.to_string().contains("no raw CAN frames"), "{e}");
}

#[test]
fn unknown_identifiers_are_counted() {
    let path = dir().join("can_bus_logging.mf4");
    let (h, _) = tsio::open_and_load(&path, &Default::default()).unwrap();
    let text = std::fs::read_to_string(dir().join("vehicle.dbc")).unwrap();
    // Drop the engine message: its frames become unknown.
    let cut = text.find("BO_ 2566844672").unwrap();
    let start = text.find("BO_ 256 ").unwrap();
    let text = format!("{}{}", &text[..start], &text[cut..]);
    let db = Arc::new(dbc::Database::from_bytes(text.as_bytes()).unwrap());
    let r = tsio::apply_dbc(&h, db, "partial.dbc", None).unwrap();
    assert_eq!(r.messages, 2);
    assert_eq!(r.unknown, [(256, false, 400), (0x7FF, true, 1)], "most frequent first");
    h.dataset().validate().unwrap();
    // Applying a second DBC adds a second overlay.
    let db = Arc::new(
        dbc::Database::from_bytes(&std::fs::read(dir().join("vehicle.dbc")).unwrap()).unwrap(),
    );
    let r2 = tsio::apply_dbc(&h, db, "vehicle.dbc", None).unwrap();
    assert_eq!(r2.source, r.source + 1);
    let ds = h.dataset();
    ds.validate().unwrap();
    let Some(tsmodel::MetaValue::List(files)) = ds.metadata.get("DBC files") else { panic!() };
    assert_eq!(files.len(), 2);
    for s in ds.series.iter().filter(|s| s.source > 0) {
        assert_eq!(h.series(s.id).unwrap().len() as u64, s.len);
    }
}

/// Each (log, DBC) pair of testdata/external decoded here and by asammdf's
/// `extract_bus_logging`: every signal asammdf decodes must be a series here with the same
/// times and values. (asammdf keeps only some J1939 senders; this side keeps them all, apart.)
#[test]
#[ignore = "needs tools/.venv and the files of tools/fetch_testdata.sh"]
fn external_logs_match_asammdf() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let css = root.join("testdata/external/css");
    let mut pairs = vec![(css.join("fw-01-09/00000001.MF4"), css.join("fw-01-09/sample.dbc"))];
    for dev in ["958D2219/00002081.MF4", "958D2219/00002082.MF4", "FCBF0606/00000001-60B621D9.MF4"]
    {
        pairs.push((css.join("LOG").join(dev), css.join("dbc/CSS-Electronics-SAE-J1939-DEMO.dbc")));
    }
    let mut compared = 0;
    for (log, dbc_path) in pairs {
        let out = std::process::Command::new(root.join("tools/.venv/bin/python"))
            .arg("-I")
            .arg(root.join("tools/asammdf_bus_decode.py"))
            .arg(&log)
            .arg(&dbc_path)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let want: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap();
        let (h, _) = tsio::open_and_load(&log, &Default::default()).unwrap();
        let db = Arc::new(dbc::Database::from_bytes(&std::fs::read(&dbc_path).unwrap()).unwrap());
        let r = tsio::apply_dbc(&h, db, "x.dbc", None).unwrap();
        let ds = h.dataset();
        ds.validate().unwrap();
        let ours: Vec<_> = ds.series.iter().filter(|s| s.source == r.source).collect();
        for w in &want {
            let name = w["signal"].as_str().unwrap();
            let t: Vec<f64> =
                w["t"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
            let v: Vec<Option<f64>> =
                w["v"].as_array().unwrap().iter().map(Value::as_f64).collect();
            let found = ours.iter().any(|s| {
                if s.name != name || s.len as usize != t.len() {
                    return false;
                }
                let (Ok(vals), Ok(times)) = (h.series(s.id), h.time_of(s.id)) else { return false };
                (0..t.len()).all(|i| {
                    let tv = times.get(i as u64).unwrap();
                    let x = vals.data.get_f64(i).unwrap();
                    (tv - t[i]).abs() < 1e-6
                        && match v[i] {
                            Some(y) => (x - y).abs() <= 1e-9 * y.abs().max(1.0),
                            None => !x.is_finite(),
                        }
                })
            });
            assert!(
                found,
                "{}: {} / {name} ({} samples) has no match",
                log.display(),
                w["group"],
                t.len()
            );
            compared += 1;
        }
        eprintln!(
            "{}: {} asammdf signals matched among {} here",
            log.display(),
            want.len(),
            ours.len()
        );
    }
    assert!(compared > 10);
}
