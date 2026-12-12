//! Agreement with the reference implementation: files written by `rpc3-file` and the values
//! its reader returned for them (tools/gen_rpc3_fixtures.py), compared bit for bit.

use std::path::{Path, PathBuf};

use rpc3::{ReadOptions, Rpc3File};
use serde_json::Value;

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated/rpc3")
}

fn fixtures() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir())
        .expect("testdata/generated/rpc3 exists")
        .filter_map(|e| {
            let p = e.ok()?.path();
            if p.extension()? != "json" {
                return None;
            }
            Some(p.file_stem()?.to_string_lossy().into_owned())
        })
        .collect();
    names.sort();
    assert!(names.len() >= 9, "fixtures missing: {names:?}");
    names
}

/// The reference keeps one padding value when the last group holds a single real sample;
/// this reader does not (see `padding_tail`). The fixture documents the difference.
const ONE_FEWER_THAN_REFERENCE: &[&str] = &["strip_edge_1025"];

#[test]
fn every_fixture_matches_the_reference_reader() {
    for name in fixtures() {
        let meta: Value = serde_json::from_str(
            &std::fs::read_to_string(dir().join(format!("{name}.json"))).unwrap(),
        )
        .unwrap();
        let strip = meta["strip"].as_bool().unwrap();
        let file =
            Rpc3File::open(dir().join(format!("{name}.rsp")), ReadOptions { strip_padding: strip })
                .unwrap_or_else(|e| panic!("{name}: {e}"));
        let expected: Vec<f32> = std::fs::read(dir().join(format!("{name}.f32")))
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();

        // Header: every key the reference saw, with the same value.
        for (key, value) in meta["params"].as_object().unwrap() {
            let want = value.as_str().unwrap();
            let got = file.header.get(key).unwrap_or_else(|| panic!("{name}: no key {key}"));
            let same = got == want
                || matches!((rpc3::header::parse_number(got), want.parse::<f64>()), (Some(a), Ok(b)) if a == b);
            assert!(same, "{name}: {key} = {got:?}, reference {want:?}");
        }

        let channels = meta["channels"].as_array().unwrap();
        assert_eq!(file.channels.len(), channels.len(), "{name}: channel count");
        let mut offset = 0;
        for (c, ch) in channels.iter().enumerate() {
            let info = &file.channels[c];
            assert_eq!(info.name, ch["name"].as_str().unwrap(), "{name}: name of {c}");
            // The reference turns a numeric unit ("1") into a number.
            let unit = match &ch["unit"] {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            assert_eq!(info.unit, unit, "{name}: unit of {c}");
            assert_eq!(file.delta_t(), ch["dt"].as_f64().unwrap(), "{name}: dt");
            let ref_len = ch["len"].as_u64().unwrap() as usize;
            let want = &expected[offset..offset + ref_len];
            offset += ref_len;
            let got = file.read_all(c).unwrap();
            if ONE_FEWER_THAN_REFERENCE.contains(&name.as_str()) {
                assert_eq!(got.len() + 1, ref_len, "{name}: length of {c}");
                assert_eq!(want[ref_len - 1], want[ref_len - 2], "the extra sample is padding");
            } else {
                assert_eq!(got.len(), ref_len, "{name}: length of {c}");
            }
            for (i, (a, b)) in got.iter().zip(want).enumerate() {
                assert_eq!(a.to_bits(), b.to_bits(), "{name}: channel {c} sample {i}: {a} vs {b}");
            }
            if file.layout.data_type == rpc3::DataType::ShortInteger {
                assert_eq!(info.scale, ch["resolution"].as_f64().unwrap(), "{name}: scale of {c}");
            }
        }
        assert_eq!(offset, expected.len(), "{name}: sample count overall");
    }
}

/// The other direction: files this crate writes, read by the reference reader. Needs the
/// tools venv with rpc3-file (`tools/.venv`), so it is opt-in: `cargo test -- --ignored`.
#[test]
#[ignore = "needs tools/.venv with rpc3-file"]
fn the_reference_reads_what_this_crate_writes() {
    use rpc3::writer::{write, Pad, WriteChannel, WriteOptions};
    use rpc3::{ByteOrder, DataType};

    let python = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/.venv/bin/python");
    let tmp = std::env::temp_dir().join(format!("rpc3-reverse-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let a: Vec<f64> = (0..3000).map(|i| (i as f64 * 0.01).sin() * 100.0).collect();
    let b: Vec<f64> = (0..2500).map(|i| i as f64 * -0.5).collect();
    for (k, (data_type, samples_key)) in [
        (DataType::ShortInteger, true),
        (DataType::FloatingPoint, true),
        (DataType::ShortInteger, false),
    ]
    .into_iter()
    .enumerate()
    {
        let path = tmp.join(format!("f{k}.rsp"));
        let o = WriteOptions {
            data_type,
            byte_order: ByteOrder::Little,
            delta_t: 0.004,
            pts_per_frame: 512,
            pts_per_group: 1024,
            samples_key,
            pad: Pad::LastValue,
            ..Default::default()
        };
        let chans = [
            WriteChannel { name: "Sinus äö", unit: "m/s²", data: &a },
            WriteChannel { name: "Ramp", unit: "N", data: &b },
        ];
        write(std::fs::File::create(&path).unwrap(), &chans, &o).unwrap();
        let script = format!(
            "import rpc3, rpc3.rpc3 as r, sys\nr.progressbar=False\nch,p=rpc3.read({:?})\n\
             import numpy as np\nfor c in ch: sys.stdout.write(f'{{c.name}}|{{c.unit}}|{{float(c.dt)!r}}|{{c.data.size}}|{{float(np.asarray(c.data,dtype=np.float64).sum())!r}}\\n')",
            path.to_str().unwrap()
        );
        let out = std::process::Command::new(&python).arg("-c").arg(&script).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let mine = Rpc3File::open(&path, ReadOptions::default()).unwrap();
        for (c, line) in String::from_utf8(out.stdout).unwrap().lines().enumerate() {
            let f: Vec<&str> = line.split('|').collect();
            assert_eq!(f[0], mine.channels[c].name);
            assert_eq!(f[1], mine.channels[c].unit);
            assert_eq!(f[2].parse::<f64>().unwrap(), 0.004);
            assert_eq!(f[3].parse::<usize>().unwrap(), mine.len());
            let sum: f64 = mine.read_all(c).unwrap().iter().map(|&x| x as f64).sum();
            let theirs: f64 = f[4].parse().unwrap();
            assert!((sum - theirs).abs() <= 1e-9 * sum.abs().max(1.0), "{sum} vs {theirs}");
        }
    }
    std::fs::remove_dir_all(&tmp).ok();
}
