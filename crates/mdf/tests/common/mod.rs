//! Comparing what this crate reads with what asammdf reads (as dumped by
//! tools/gen_mdf_fixtures.py).

#![allow(dead_code)]

use mdf::{Channel, Mdf, Phys, Values};
use serde_json::Value;

#[derive(Debug, PartialEq)]
pub enum Num {
    I(i128),
    F(f64),
}

pub fn num_at(v: &Values, i: usize) -> Option<Num> {
    Some(match v {
        Values::U8(x) => Num::I(x[i] as i128),
        Values::U16(x) => Num::I(x[i] as i128),
        Values::U32(x) => Num::I(x[i] as i128),
        Values::U64(x) => Num::I(x[i] as i128),
        Values::I8(x) => Num::I(x[i] as i128),
        Values::I16(x) => Num::I(x[i] as i128),
        Values::I32(x) => Num::I(x[i] as i128),
        Values::I64(x) => Num::I(x[i] as i128),
        Values::F32(x) => Num::F(x[i] as f64),
        Values::F64(x) => Num::F(x[i]),
        _ => return None,
    })
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

/// asammdf strips trailing NULs from byte strings; text values are compared after decoding.
pub fn decode_like(ch: &Channel, bytes: &[u8]) -> String {
    match ch.data_type {
        mdf::DataType::Text(enc) => {
            let mut b = bytes.to_vec();
            if matches!(enc, mdf::Encoding::Utf16Le | mdf::Encoding::Utf16Be) && b.len() % 2 == 1 {
                b.push(0);
            }
            enc.decode(&b)
        }
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

pub fn check_raw(ctx: &str, ch: &Channel, got: &Values, want: &[Value]) {
    assert_eq!(got.len(), want.len(), "{ctx}: length");
    for (i, w) in want.iter().enumerate() {
        let ctx = format!("{ctx}[{i}]");
        if let Some(h) = w.get("hex").and_then(Value::as_str) {
            match got {
                Values::Text(t) => assert_eq!(t[i], decode_like(ch, &unhex(h)), "{ctx}"),
                _ => {
                    let b =
                        got.bytes_at(i).unwrap_or_else(|| panic!("{ctx}: not bytes but {got:?}"));
                    // Fixed-width bytes keep trailing zeros that asammdf strips for strings.
                    if matches!(got, Values::Bytes { .. }) && ch.data_type != mdf::DataType::Bytes {
                        assert_eq!(
                            hex(b).trim_end_matches("00"),
                            h.trim_end_matches("00"),
                            "{ctx}"
                        );
                    } else if matches!(got, Values::VarBytes { .. }) {
                        // asammdf pads variable-length values with zeros to the longest one.
                        let ours = hex(b);
                        assert!(
                            h.starts_with(&ours) && h[ours.len()..].bytes().all(|c| c == b'0'),
                            "{ctx}: {ours} vs {h}"
                        );
                    } else {
                        assert_eq!(hex(b), h, "{ctx}");
                    }
                }
            }
            continue;
        }
        let g = num_at(got, i).unwrap_or_else(|| panic!("{ctx}: expected a number, have {got:?}"));
        match (g, w) {
            (Num::I(g), w) if w.is_i64() || w.is_u64() => {
                let w = w.as_i64().map(i128::from).unwrap_or_else(|| w.as_u64().unwrap() as i128);
                assert_eq!(g, w, "{ctx}");
            }
            (Num::F(g), Value::Null) => assert!(g.is_nan(), "{ctx}: {g} should be NaN"),
            (Num::F(g), w) => {
                let w = w.as_f64().unwrap();
                assert!(g == w || (g - w).abs() <= 1e-9 * w.abs(), "{ctx}: {g} vs {w}");
            }
            (Num::I(g), w) => assert_eq!(g as f64, w.as_f64().unwrap(), "{ctx}"),
        }
    }
}

pub fn check_phys(ctx: &str, ch: &Channel, got: &[Phys], want: &[Value]) {
    assert_eq!(got.len(), want.len(), "{ctx}: length");
    for (i, w) in want.iter().enumerate() {
        let ctx = format!("{ctx}[{i}]");
        match (&got[i], w) {
            // Where a conversion gives numbers and texts, asammdf makes the texts NaN.
            (Phys::Text(_), Value::Null) => {
                assert!(got.iter().any(|p| matches!(p, Phys::Num(_))), "{ctx}")
            }
            (Phys::Text(t), w) => {
                let h = w
                    .get("hex")
                    .and_then(Value::as_str)
                    .unwrap_or_else(|| panic!("{ctx}: text {t:?} vs {w}"));
                let want = decode_like(ch, &unhex(h));
                // Byte values are shown as hex.
                assert!(
                    t == &want || t.trim_end_matches("00") == h.trim_end_matches("00"),
                    "{ctx}: {t:?} vs {want:?}"
                );
            }
            (Phys::Num(g), Value::Null) => assert!(g.is_nan(), "{ctx}"),
            (Phys::Num(g), w) => {
                let w = w.as_f64().unwrap_or_else(|| panic!("{ctx}: number {g} vs {w}"));
                assert!(g == &w || (g - w).abs() <= 1e-12 * w.abs().max(1.0), "{ctx}: {g} vs {w}");
            }
        }
    }
}

/// The elements of an array channel against the whole array as asammdf reads it from the parent.
pub fn check_array(ctx: &str, mdf: &Mdf, g: usize, parent: usize, arr: &[Value]) {
    let grp = &mdf.groups()[g];
    let ch = &grp.channels[parent];
    assert!(!ch.children.is_empty(), "{ctx}: not split into elements");
    for &e in &ch.children {
        let el = &grp.channels[e];
        let index = &el.array.as_ref().unwrap().index;
        let s = mdf.read(g, e, None).unwrap();
        for (k, sample) in arr.iter().enumerate() {
            let mut w = sample;
            for &i in index {
                w = &w[i as usize];
            }
            assert_eq!(s.values.get_f64(k), w.as_f64(), "{ctx}: element {} sample {k}", el.name);
        }
    }
}

/// Compare every channel of `mdf` with asammdf's dump `want`; channels named in `skip` are
/// compared for shape only. Returns how many channels were compared in full.
pub fn compare(name: &str, mdf: &Mdf, want: &Value, skip: &[&str]) -> usize {
    let mut channels = 0;
    assert_eq!(mdf.version().to_string(), want["version"].as_str().unwrap(), "{name}");
    if let (Some(ns), Some(ours)) = (want["start_time_ns"].as_i64(), mdf.header().start_time_ns) {
        if mdf.version().is_v4() {
            assert!((ours - ns).abs() < 1000, "{name}: start {ours} vs {ns}");
        }
    }
    let groups: Vec<usize> =
        (0..mdf.groups().len()).filter(|&g| !mdf.groups()[g].is_vlsd()).collect();
    // asammdf lists VLSD channel groups as groups without channels.
    let wgroups: Vec<&Value> = want["groups"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|g| !g["channels"].as_array().unwrap().is_empty())
        .collect();
    assert_eq!(groups.len(), wgroups.len(), "{name}: groups");
    for (&g, wg) in groups.iter().zip(wgroups) {
        let grp = &mdf.groups()[g];
        if mdf.version().is_v4() {
            assert_eq!(grp.name, wg["acq_name"].as_str().unwrap(), "{name} group {g} name");
        }
        assert_eq!(grp.cycles, wg["cycles"].as_u64().unwrap(), "{name} group {g} cycles");
        let wch = wg["channels"].as_array().unwrap();
        let names: Vec<&str> = grp.channels.iter().map(|c| c.name.as_str()).collect();
        let wnames: Vec<&str> = wch.iter().map(|c| c["name"].as_str().unwrap()).collect();
        assert_eq!(names, wnames, "{name} group {g} channel names");
        let all: Vec<usize> = (0..grp.channels.len()).collect();
        let samples = mdf.read_many(g, &all, None);
        let master = mdf.master_of(g).map(|(mg, mc)| {
            let s = mdf.read(mg, mc, None).unwrap();
            Mdf::physical(&mdf.groups()[mg].channels[mc], &s)
        });
        for (c, wc) in wch.iter().enumerate() {
            let ch = &grp.channels[c];
            let ctx = format!("{name} / {}", ch.name);
            assert!(wc.get("error").is_none(), "{ctx}: asammdf could not read it: {}", wc["error"]);
            assert_eq!(ch.unit, wc["unit"].as_str().unwrap(), "{ctx}: unit");
            assert_eq!(grp.master == Some(c), wc["is_master"].as_bool().unwrap(), "{ctx}: master");
            let s = samples[c].as_ref().unwrap_or_else(|e| panic!("{ctx}: {e}"));
            assert_eq!(ch.value_type(), Some(s.values.value_type()), "{ctx}: value type");
            assert_eq!(s.len() as u64, wc["len"].as_u64().unwrap(), "{ctx}: length");
            let invalid: Vec<usize> = (0..s.len()).filter(|&i| !s.is_valid(i)).collect();
            let winvalid: Vec<usize> = wc
                .get("invalid")
                .map(|v| {
                    v.as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as usize).collect()
                })
                .unwrap_or_default();
            assert_eq!(invalid, winvalid, "{ctx}: invalid samples");
            if skip.contains(&ch.name.as_str()) {
                continue;
            }
            if let Some(raw) = wc.get("raw").and_then(Value::as_array) {
                check_raw(&format!("{ctx} raw"), ch, &s.values, raw);
            }
            if let Some(phys) = wc.get("phys").and_then(Value::as_array) {
                check_phys(&format!("{ctx} phys"), ch, &Mdf::physical(ch, s), phys);
            }
            if let Some(arr) = wc.get("array").and_then(Value::as_array) {
                check_array(&ctx, mdf, g, c, arr);
            }
            if let (Some(t), Some(m)) = (wc.get("time").and_then(Value::as_array), &master) {
                check_phys(&format!("{ctx} time"), ch, m, t);
            }
            channels += 1;
        }
    }
    channels
}
