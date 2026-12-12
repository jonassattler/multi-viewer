//! Files written by asammdf and python-can (tools/gen_mdf_fixtures.py), read here and compared
//! with what asammdf reads from them: every channel, raw and physical, sample by sample.
//!
//! Where asammdf disagrees with the MDF standard, this crate follows the standard; the
//! differences are listed in `KNOWN_DIFFERENCES` and each is checked to be exactly that.

use std::path::{Path, PathBuf};

mod common;

use mdf::{Mdf, Phys};
use serde_json::Value;

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated/mdf")
}

fn fixtures() -> Vec<(String, Value)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir()).unwrap() {
        let p = e.unwrap().path();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        if name.ends_with(".json") && !name.ends_with(".decoded.json") {
            let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
            out.push((name.trim_end_matches(".json").to_string(), v));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    assert!(out.len() >= 20, "fixtures missing: run tools/gen_mdf_fixtures.py");
    out
}

/// Channels where asammdf deviates from the standard (see the tests below for each).
const KNOWN_DIFFERENCES: &[&str] = &[
    // Range-to-value on integers: asammdf matches only at the upper bound of each range.
    "conv_rtab",
    // Elements of a 2×3 array: asammdf reads rows with the wrong stride.
    "matrix[1][0]",
    "matrix[1][1]",
    "matrix[1][2]",
];

#[test]
fn every_channel_matches_asammdf() {
    let mut channels = 0;
    for (name, want) in fixtures() {
        let file = dir().join(want["file"].as_str().unwrap());
        let mdf = Mdf::open(&file).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(mdf.warnings().is_empty(), "{name}: {:?}", mdf.warnings());
        channels += common::compare(&name, &mdf, &want, KNOWN_DIFFERENCES);
    }
    assert!(channels >= 290, "only {channels} channels compared");
}

/// asammdf's range-to-value lookup on integer input matches only where the value equals a
/// range's upper bound; the standard includes the whole range [lower, upper].
#[test]
fn integer_ranges_follow_the_standard() {
    for v in ["400", "410", "420"] {
        let name = format!("v{v}_conversions");
        let want: Value = serde_json::from_str(
            &std::fs::read_to_string(dir().join(format!("{name}.json"))).unwrap(),
        )
        .unwrap();
        let mdf = Mdf::open(dir().join(format!("{name}.mf4"))).unwrap();
        let (g, c) = mdf.find("conv_rtab").unwrap();
        let ch = &mdf.groups()[g].channels[c];
        let s = mdf.read(g, c, None).unwrap();
        let ours = Mdf::physical(ch, &s);
        let theirs = want["groups"][0]["channels"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["name"] == "conv_rtab")
            .unwrap()["phys"]
            .as_array()
            .unwrap()
            .clone();
        let ranges = [(0.0, 4.0, 1.5), (5.0, 9.0, 2.5), (15.0, 18.0, 3.5)];
        let mut differ = 0;
        for i in 0..s.len() {
            let x = s.values.get_f64(i).unwrap();
            let standard = ranges.iter().find(|r| r.0 <= x && x <= r.1).map_or(-1.0, |r| r.2);
            // asammdf: the last range whose lower bound is <= x, if as many upper bounds are <= x,
            // i.e. x in [upper_i, lower_i+1) maps to range i and [lower_i, upper_i) to the default.
            let lo = ranges.iter().filter(|r| r.0 <= x).count();
            let hi = ranges.iter().filter(|r| r.1 <= x).count();
            let asammdf = if lo == hi && lo > 0 { ranges[lo - 1].2 } else { -1.0 };
            assert_eq!(ours[i], Phys::Num(standard), "{name} x={x}");
            assert_eq!(theirs[i].as_f64(), Some(asammdf), "{name} x={x}: asammdf changed; revisit");
            differ += (standard != asammdf) as usize;
        }
        assert!(differ > 0);
    }
}

/// asammdf's element channels of a 2×3 array read row 1 from the offsets of elements 2..4.
#[test]
fn array_elements_follow_the_layout() {
    let mdf = Mdf::open(dir().join("v410_arrays_structs.mf4")).unwrap();
    let (g, c) = mdf.find("matrix[1][0]").unwrap();
    let s = mdf.read(g, c, None).unwrap();
    // Sample k holds 6k .. 6k+5 in row-major order; [1][0] is the fourth.
    for k in 0..s.len() {
        assert_eq!(s.values.get_f64(k), Some(6.0 * k as f64 + 3.0));
    }
}
