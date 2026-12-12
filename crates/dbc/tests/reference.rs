//! The parser and decoder against cantools (testdata/generated/dbc, written by
//! tools/gen_dbc_fixtures.py): every definition, and 1000 random frames decoded raw and
//! physical.

use std::path::Path;

use dbc::{ByteOrder, Database, Message, Multiplex, Signal, ValueType};
use serde_json::Value;

fn load() -> (Database, Value) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated/dbc");
    let db = Database::from_bytes(&std::fs::read(dir.join("layouts.dbc")).unwrap()).unwrap();
    let want: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("layouts.json")).unwrap()).unwrap();
    (db, want)
}

fn opt_str(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| !s.is_empty())
}

/// The multiplexor values (and multiplexor name) for which a signal is present, the way
/// cantools lists them.
fn mux_of(msg: &Message, s: &Signal) -> (Option<Vec<u64>>, Option<String>) {
    if let Some((switch, ranges)) = &s.mux_ranges {
        let ids = ranges.iter().flat_map(|&(lo, hi)| lo..=hi).collect();
        return (Some(ids), Some(switch.clone()));
    }
    match s.multiplex {
        Multiplex::Multiplexed(k) | Multiplex::MultiplexedMultiplexor(k) => {
            (Some(vec![k]), msg.multiplexor().map(|i| msg.signals[i].name.clone()))
        }
        _ => (None, None),
    }
}

pub fn compare_definitions(db: &Database, want: &Value, ctx: &str) -> usize {
    let wm = want["messages"].as_array().unwrap();
    assert_eq!(db.messages.len(), wm.len(), "{ctx}: messages");
    let mut signals = 0;
    for (m, w) in db.messages.iter().zip(wm) {
        let c = format!("{ctx} / {}", m.name);
        assert_eq!(m.name, w["name"].as_str().unwrap(), "{c}");
        assert_eq!(m.id as u64, w["frame_id"].as_u64().unwrap(), "{c}");
        assert_eq!(m.extended, w["is_extended_frame"].as_bool().unwrap(), "{c}");
        assert_eq!(m.size as u64, w["length"].as_u64().unwrap(), "{c}");
        assert_eq!(db.is_fd(m), w["is_fd"].as_bool().unwrap(), "{c}: FD");
        assert_eq!(
            db.cycle_time_ms(m),
            w["cycle_time"].as_f64().filter(|&t| t > 0.0),
            "{c}: cycle"
        );
        assert_eq!(m.comment.as_deref(), opt_str(&w["comment"]), "{c}: comment");
        let senders: Vec<&str> =
            w["senders"].as_array().unwrap().iter().map(|s| s.as_str().unwrap()).collect();
        if !senders.is_empty() {
            assert_eq!(senders, [m.transmitter.as_str()], "{c}: sender");
        }
        let ws = w["signals"].as_array().unwrap();
        assert_eq!(m.signals.len(), ws.len(), "{c}: signals");
        // cantools orders signals by start bit.
        for w in ws {
            let name = w["name"].as_str().unwrap();
            let s = m
                .signals
                .iter()
                .find(|s| s.name == name)
                .unwrap_or_else(|| panic!("{c}: no {name}"));
            let c = format!("{c}.{}", s.name);
            assert_eq!(s.start_bit as u64, w["start"].as_u64().unwrap(), "{c}");
            assert_eq!(s.size as u64, w["length"].as_u64().unwrap(), "{c}");
            let order = match s.byte_order {
                ByteOrder::LittleEndian => "little_endian",
                ByteOrder::BigEndian => "big_endian",
            };
            assert_eq!(order, w["byte_order"].as_str().unwrap(), "{c}");
            assert_eq!(s.signed, w["is_signed"].as_bool().unwrap(), "{c}");
            assert_eq!(s.value_type != ValueType::Integer, w["is_float"].as_bool().unwrap(), "{c}");
            assert_eq!(s.factor, w["scale"].as_f64().unwrap(), "{c}");
            assert_eq!(s.offset, w["offset"].as_f64().unwrap(), "{c}");
            assert_eq!(s.unit, w["unit"].as_str().unwrap(), "{c}");
            assert_eq!(s.comment.as_deref(), opt_str(&w["comment"]), "{c}: comment");
            let choices: Vec<(i64, String)> = w["choices"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (k.parse().unwrap(), v.as_str().unwrap().to_owned()))
                .collect();
            let mut ours = s.value_table.clone();
            ours.sort();
            let mut theirs = choices;
            theirs.sort();
            assert_eq!(ours, theirs, "{c}: value table");
            let (ids, switch) = mux_of(m, s);
            let wids: Option<Vec<u64>> = w["multiplexer_ids"].as_array().map(|a| {
                let mut v: Vec<u64> = a.iter().map(|x| x.as_u64().unwrap()).collect();
                v.sort();
                v
            });
            let ids = ids.map(|mut v| {
                v.sort();
                v
            });
            assert_eq!(ids, wids, "{c}: multiplexer values");
            assert_eq!(switch.as_deref(), w["multiplexer_signal"].as_str(), "{c}: multiplexor");
            let is_mux = matches!(
                s.multiplex,
                Multiplex::Multiplexor | Multiplex::MultiplexedMultiplexor(_)
            );
            assert_eq!(is_mux, w["is_multiplexer"].as_bool().unwrap(), "{c}");
            let recv: Vec<&str> =
                w["receivers"].as_array().unwrap().iter().map(|s| s.as_str().unwrap()).collect();
            let ours: Vec<&str> =
                s.receivers.iter().map(String::as_str).filter(|r| *r != "Vector__XXX").collect();
            assert_eq!(ours, recv, "{c}: receivers");
            signals += 1;
        }
    }
    signals
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

#[test]
fn definitions_match_cantools() {
    let (db, want) = load();
    assert!(db.warnings.is_empty(), "{:?}", db.warnings);
    let n = compare_definitions(&db, &want, "layouts.dbc");
    assert!(n > 140);
    assert!(db.messages.iter().any(|m| m.signals.iter().any(|s| s.mux_ranges.is_some())));
}

#[test]
fn frames_decode_like_cantools() {
    let (db, want) = load();
    let mut checked = 0;
    for m in &db.messages {
        for (k, row) in want["frames"][&m.name].as_array().unwrap().iter().enumerate() {
            let data = unhex(row["data"].as_str().unwrap());
            let c = format!("{} frame {k} ({})", m.name, row["data"]);
            if row.get("error").is_some() {
                // cantools refuses a frame with an undefined multiplexor value; here only the
                // signals that depend on it are absent.
                continue;
            }
            let raw = row["raw"].as_object().unwrap();
            let phys = row["phys"].as_object().unwrap();
            let decoded = m.decode(&data);
            for (i, s) in m.signals.iter().enumerate() {
                let c = format!("{c} {}", s.name);
                let Some(w) = raw.get(&s.name) else {
                    assert_eq!(decoded[i], None, "{c}: should be absent");
                    continue;
                };
                assert!(m.is_present(i, &data), "{c}: should be present");
                match s.value_type {
                    ValueType::Integer => {
                        let bits = s.raw_bits(&data).unwrap();
                        if s.signed {
                            let v = ((bits << (64 - s.size)) as i64) >> (64 - s.size);
                            assert_eq!(Some(v), w.as_i64(), "{c}: raw");
                        } else {
                            assert_eq!(Some(bits), w.as_u64(), "{c}: raw");
                        }
                    }
                    _ => {
                        let v = s.raw(&data).unwrap();
                        match w.as_f64() {
                            Some(x) => assert!(v == x, "{c}: raw {v} vs {x}"),
                            None => assert!(!v.is_finite(), "{c}: raw {v} vs null"),
                        }
                    }
                }
                let p = decoded[i].unwrap();
                match phys[&s.name].as_f64() {
                    Some(x) => assert!(
                        p == x || (p - x).abs() <= 1e-9 * x.abs().max(1.0),
                        "{c}: {p} vs {x}"
                    ),
                    None => assert!(!p.is_finite(), "{c}: {p} vs null"),
                }
                checked += 1;
            }
            // Nothing cantools decodes is missing here.
            for name in raw.keys() {
                assert!(m.signals.iter().any(|s| &s.name == name), "{c}: unknown {name}");
            }
        }
    }
    assert!(checked > 2000, "{checked}");
}

#[test]
#[ignore = "needs tools/.venv and the files of tools/fetch_testdata.sh"]
fn external_files_match_cantools() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut stack = vec![root.join("testdata/external")];
    let mut files = 0;
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            if !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("dbc")) {
                continue;
            }
            let out = std::process::Command::new(root.join("tools/.venv/bin/python"))
                .arg("-I")
                .arg(root.join("tools/gen_dbc_fixtures.py"))
                .arg("--dump")
                .arg(&p)
                .output()
                .unwrap();
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            let db = Database::from_bytes(&std::fs::read(&p).unwrap()).unwrap();
            if !out.status.success() {
                eprintln!("{name}: cantools cannot read it ({} warnings here)", db.warnings.len());
                continue;
            }
            let want: Value = serde_json::from_slice(&out.stdout).unwrap();
            let n = compare_definitions(&db, &want, &name);
            eprintln!(
                "{name}: {} messages, {n} signals agree; warnings {:?}",
                db.messages.len(),
                db.warnings
            );
            files += 1;
        }
    }
    assert!(files > 0);
}
