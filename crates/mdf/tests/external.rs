//! Real-world files in testdata/external/ (fetched by tools/fetch_testdata.sh, not committed),
//! each compared channel by channel with what asammdf reads from it right now.
//!
//! Run with `cargo test -p mdf --test external -- --ignored`; needs tools/.venv.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use mdf::Mdf;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, out);
        } else if let Ok(head) = std::fs::read(&p).map(|b| b[..b.len().min(8)].to_vec()) {
            if mdf::sniff(&head) {
                out.push(p);
            }
        }
    }
}

#[test]
#[ignore = "needs tools/.venv and files in testdata/external"]
fn external_files_match_asammdf() {
    let python = root().join("tools/.venv/bin/python");
    let mut list = Vec::new();
    files(&root().join("testdata/external"), &mut list);
    list.sort();
    assert!(!list.is_empty(), "no MDF files in testdata/external; run tools/fetch_testdata.sh");
    let mut failed = Vec::new();
    for path in &list {
        let out = Command::new(&python)
            .arg("-I")
            .arg(root().join("tools/gen_mdf_fixtures.py"))
            .arg("--dump")
            .arg(path)
            .output()
            .expect("run the asammdf dump");
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if !out.status.success() {
            eprintln!("{name}: asammdf cannot read it; checking that we do not panic");
            let _ = Mdf::open(path);
            continue;
        }
        let want: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let mdf = Mdf::open(path).unwrap_or_else(|e| panic!("{name}: {e}"));
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            common::compare(&name, &mdf, &want, &[])
        }));
        match r {
            Ok(n) => eprintln!("{name}: {n} channels agree"),
            Err(_) => failed.push(name),
        }
    }
    assert!(failed.is_empty(), "differences in {failed:?}");
}
