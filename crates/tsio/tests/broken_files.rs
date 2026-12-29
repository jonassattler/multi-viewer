//! Whatever is wrong with a file, it is an error or a file with less in it, and never a panic: files
//! of every format with bytes changed and cut short, opened and read as the viewer does. HDF5 has
//! such a test of its own.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tsio::OpenOptions;
use tsmodel::Item;

/// What panicked in the viewer's own crates. A panic of a reader is an error of the file or of the
/// series that was asked for: it would not be seen otherwise. That is all there is to do about those
/// of a library.
static PANICS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn random(seed: &mut u64, n: usize) -> usize {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    (*seed % n.max(1) as u64) as usize
}

fn damaged(whole: &[u8], seed: &mut u64) -> Vec<u8> {
    let mut bytes = whole.to_vec();
    let mut random = |n: usize| random(seed, n);
    for _ in 0..=random(6) {
        let at = random(bytes.len());
        // The beginning says what the rest is.
        let at = if random(2) == 0 { at % 4096.min(bytes.len().max(1)) } else { at };
        let end = (at + 1 + random(9)).min(bytes.len());
        match random(8) {
            0 => bytes.truncate(at),
            1 => bytes[at..end].fill(0xFF),
            2 => bytes[at..end].fill(0),
            3 => {
                bytes.drain(at..end);
            }
            // Something from another place, and a number that is another one.
            4 => {
                let from = random(bytes.len() - (end - at) + 1);
                bytes.copy_within(from..from + (end - at), at);
            }
            5 => {
                let digits = bytes.iter().skip(at).take(200).position(u8::is_ascii_digit);
                if let Some(n) = digits {
                    let to = *b"9-0.e1 "[..].get(random(7)).unwrap();
                    bytes[at + n] = to;
                }
            }
            6 => {
                let what: &[u8] = [
                    &b"\""[..],
                    b"\n",
                    b"99999999999999999999",
                    b"-",
                    b"1e999",
                    b"\xF0\x9F",
                    b";,\t",
                ][random(7)];
                bytes.splice(at..at, what.iter().copied());
            }
            _ => bytes[at] = random(256) as u8,
        }
        if bytes.is_empty() {
            break;
        }
    }
    bytes
}

/// Open a file, and read all there is in it. Whether it could be opened.
fn exercise(path: &Path, dbc: Option<&Arc<dbc::Database>>) -> bool {
    let options = OpenOptions::default();
    let Ok(h) = tsio::open(path, &options) else { return false };
    if let Err(e) = h.dataset().validate() {
        panic!("{}: {e}", path.display());
    }
    let _ = tsio::can_frames(&h.dataset());
    if let Some(db) = dbc {
        let _ = tsio::apply_dbc(&h, db.clone(), "a.dbc", None);
        for (name, bytes) in tsio::embedded_dbcs(path).unwrap_or_default() {
            if let Ok(db) = dbc::Database::from_bytes(&bytes) {
                let _ = tsio::apply_dbc(&h, Arc::new(db), &name, None);
            }
        }
    }
    let ds = h.dataset();
    for s in &ds.series {
        if let Ok(values) = h.series(s.id) {
            assert_eq!(values.len() as u64, s.len, "{}: {}", path.display(), s.name);
        }
        let _ = h.time_of(s.id);
        let _ = h.metadata(Item::Series(s.id));
        let _ = h.series_range(s.id, s.len / 3..s.len / 2);
        let _ = h.stats(s.id);
    }
    true
}

fn testdata(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated").join(name)
}

/// Tables as programs write them.
fn tables() -> Vec<Vec<u8>> {
    let mut plain = String::from("time;speed;gear;on;note\ns;km/h;;;\n");
    let mut dates = String::from("Run 7\nBy: me\n\nDate,Time,Value,\"A, b\"\n");
    let mut exact = String::new();
    for i in 0..60 {
        plain +=
            &format!("{},{i};{}e-1;{};{};\"a \"\"{i}\"\"\nb\"\n", i / 10, i * 7, i % 5, i % 2 == 0);
        dates += &format!("{:02}/12/2026,{:02}:59:{:02}.25,{i},-\n", i % 28 + 1, i % 24, i);
        exact +=
            &format!("{i}\t2026-12-{:02}T10:00:00.123456789+02:00\t0x{i:x}\tNaN\n", i % 28 + 1);
    }
    let utf16: Vec<u8> =
        "\u{FEFF}".encode_utf16().chain(plain.encode_utf16()).flat_map(u16::to_le_bytes).collect();
    vec![plain.into_bytes(), dates.into_bytes(), exact.into_bytes(), utf16]
}

/// To open one of these waits until somebody writes to it.
#[cfg(unix)]
#[test]
fn a_pipe_is_no_file() {
    let path = std::env::temp_dir().join(format!("tsio pipe {}.csv", std::process::id()));
    assert!(std::process::Command::new("mkfifo").arg(&path).status().unwrap().success());
    let (tell, told) = std::sync::mpsc::channel();
    let to_open = path.clone();
    std::thread::spawn(move || {
        let _ = tell.send(tsio::open(&to_open, &OpenOptions::default()).map(|_| ()));
    });
    let opened = told.recv_timeout(std::time::Duration::from_secs(5));
    std::fs::remove_file(&path).unwrap();
    assert!(opened.expect("it waits").is_err());
}

/// A program that writes its file anew makes it empty first. Where a file is mapped into memory, to
/// read there what it has no more would end the viewer.
#[cfg(unix)]
#[test]
fn a_file_that_is_cut_short_while_it_is_open_is_an_error() {
    let folder = std::env::temp_dir().join(format!("tsio short {}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let mut table = String::from("time,a,b\n");
    for i in 0..200_000 {
        table += &format!("{},{},{}\n", i as f64 * 0.01, i % 77, i * 3);
    }
    let made = folder.join("made.csv");
    std::fs::write(&made, table).unwrap();
    let files = ["mdf/v400_numeric.mf4", "mdf/v310_numeric.mdf", "geo/displacement.rsp"];
    let files = files.into_iter().chain(["geo/bremen.h5", "geo/two_drives.h5"]).map(testdata);
    for whole in files.chain([made]) {
        let bytes = std::fs::read(&whole).unwrap();
        for left in [0, 100, bytes.len() / 3] {
            let name = format!("{left} {}", whole.file_name().unwrap().to_str().unwrap());
            let path = folder.join(name);
            std::fs::write(&path, &bytes).unwrap();
            let h = tsio::open(&path, &OpenOptions::default()).unwrap();
            let other = tsio::open(&whole, &OpenOptions::default()).unwrap();
            std::fs::OpenOptions::new()
                .write(true)
                .open(&path)
                .unwrap()
                .set_len(left as u64)
                .unwrap();
            let ds = h.dataset();
            let errors: Vec<String> = ds
                .series
                .iter()
                .filter_map(|s| h.series(s.id).err())
                .map(|e| e.to_string())
                .collect();
            assert!(!errors.is_empty(), "{}", path.display());
            let says = |e: &String| e.contains("changed while it was open");
            assert!(errors.iter().all(says), "{}: {errors:?}", path.display());
            // It is only that file.
            assert!(ds.series.iter().any(|s| other.series(s.id).is_ok()));
        }
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn damaged_files_are_no_panic() {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if info.location().is_some_and(|at| at.file().starts_with("crates")) {
            PANICS.lock().unwrap_or_else(|e| e.into_inner()).push(info.to_string());
            hook(info);
        }
    }));
    let rounds = std::env::var("DAMAGE_ROUNDS").ok().and_then(|n| n.parse().ok()).unwrap_or(150);
    let folder = std::env::temp_dir().join(format!("tsio damaged {}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for (i, table) in tables().into_iter().enumerate() {
        files.push((format!("table{i}.csv"), table));
    }
    for name in [
        "mdf/can_bus_logging.mf4",
        "mdf/v310_conversions_text.mdf",
        "mdf/v400_arrays_structs.mf4",
        "mdf/v400_conversions.mf4",
        "mdf/v410_text_bytes.mf4",
        "mdf/v420_transposed.mf4",
        "mdf/v430_zstd.mf4",
        "mdf/v430_lz4.mf4",
        "geo/displacement.rsp",
        "geo/no_position.parquet",
    ] {
        files.push((name.replace('/', "_"), std::fs::read(testdata(name)).unwrap()));
    }
    for entry in std::fs::read_dir(testdata("parquet")).unwrap().flatten() {
        let name = entry.file_name().into_string().unwrap();
        if name.ends_with(".parquet") && entry.metadata().unwrap().len() < 200_000 {
            files.push((name, std::fs::read(entry.path()).unwrap()));
        }
    }
    let text = std::fs::read(testdata("mdf/vehicle.dbc")).unwrap();
    std::thread::scope(|s| {
        for (name, whole) in &files {
            let (folder, text) = (&folder, &text);
            s.spawn(move || {
                // Of its name: a folder lists its files in another order on another machine.
                let seed = |seed: u64, b: u8| (seed ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3);
                let mut seed = name.bytes().fold(0xCBF2_9CE4_8422_2325, seed) | 1;
                let path = folder.join(name);
                let can = name.contains("can_bus");
                let mut opened = 0;
                for round in 1..=rounds {
                    std::fs::write(&path, damaged(whole, &mut seed)).unwrap();
                    let db = damaged(text, &mut seed);
                    let db = can.then(|| dbc::Database::from_bytes(&db).ok().map(Arc::new));
                    opened += usize::from(exercise(&path, db.flatten().as_ref()));
                    if !PANICS.lock().unwrap().is_empty() {
                        // It is kept to look at.
                        std::fs::copy(&path, folder.join(format!("bad {name}"))).unwrap();
                        break;
                    }
                    // Those that cannot be opened say nothing of what comes after that.
                    assert!(round < 100 || opened * 50 > round, "{name}: {opened} of {round}");
                }
                println!("{name}: {opened} of {rounds}");
            });
        }
    });
    let panics = std::mem::take(&mut *PANICS.lock().unwrap());
    assert!(panics.is_empty(), "{}: {panics:#?}", folder.display());
    std::fs::remove_dir_all(&folder).unwrap();
}
