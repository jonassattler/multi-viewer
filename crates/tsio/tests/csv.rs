//! CSV and TSV files as they are written by different programs, read through the model.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

use tsio::csv_source::{open_bytes, Layout};
use tsio::OpenOptions;
use tsmodel::*;

fn open_as(text: &[u8], layout: Layout) -> Arc<DatasetHandle> {
    let (ds, source) = open_bytes(text, "test.csv", &layout).unwrap();
    ds.validate().unwrap();
    DatasetHandle::new(ds, source)
}

fn open(text: &str) -> Arc<DatasetHandle> {
    open_as(text.as_bytes(), Layout::Auto)
}

fn names(h: &DatasetHandle) -> Vec<String> {
    h.dataset().series.iter().map(|s| s.name.clone()).collect()
}

fn id(h: &DatasetHandle, name: &str) -> SeriesId {
    let ds = h.dataset();
    ds.series.iter().find(|s| s.name == name).unwrap_or_else(|| panic!("no {name}")).id
}

fn values(h: &DatasetHandle, name: &str) -> Vec<f64> {
    h.series(id(h, name)).unwrap().to_f64().unwrap()
}

fn texts(h: &DatasetHandle, name: &str) -> Vec<String> {
    let read = h.series(id(h, name)).unwrap();
    (0..read.len()).map(|i| read.format(i)).collect()
}

/// The time the series have, and how sure that is.
fn time(h: &DatasetHandle) -> (Vec<f64>, Confidence, String) {
    let ds = h.dataset();
    let tb = ds.time_base(ds.series[0].time_base).unwrap();
    let time = match h.time(tb.id).unwrap() {
        TimeData::Explicit(t) => t.to_vec(),
        TimeData::Uniform { start, step, len } => {
            (0..len).map(|i| start + step * i as f64).collect()
        }
    };
    (time, tb.confidence, tb.note.clone().unwrap_or_default())
}

fn says(h: &DatasetHandle, key: &str) -> String {
    h.dataset().metadata.get(key).map(|v| v.to_string()).unwrap_or_default()
}

/// Two NaNs are the same here.
fn same(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a == b || (a.is_nan() && b.is_nan()))
}

#[test]
fn a_table_with_names_and_units_is_read() {
    let h = open("time [s],speed [km/h],gear,on,note\n0,10.5,1,true,start\n0.5,11,2,false,\n");
    assert_eq!(names(&h), ["time", "speed", "gear", "on", "note"]);
    assert_eq!(values(&h, "speed"), [10.5, 11.0]);
    let ds = h.dataset();
    let info = |name: &str| ds.series(id(&h, name)).unwrap();
    assert_eq!(info("speed").unit.label(), "km/h");
    let types = ["speed", "gear", "on", "note"].map(|n| info(n).dtype);
    assert_eq!(types, [DType::F64, DType::I64, DType::Bool, DType::Str]);
    assert_eq!(texts(&h, "note"), ["start", ""]);
    let (time, sure, _) = time(&h);
    assert_eq!((time, sure), (vec![0.0, 0.5], Confidence::Guessed));
    assert!(info("time").is_master);
    assert_eq!(ds.origin.format, "CSV");
    assert_eq!([says(&h, "separator"), says(&h, "decimal mark")], ["comma", "point"]);
}

#[test]
fn the_variants_of_the_format_say_the_same() {
    let variants = [
        "time,speed,note\n0,1.5,a\n0.5,-2.25,b\n1,3,c\n",
        "time;speed;note\n0;1,5;a\n0,5;-2,25;b\n1;3;c\n",
        "time\tspeed\tnote\n0\t1.5\ta\n0.5\t-2.25\tb\n1\t3\tc\n",
        "time\tspeed\tnote\n0\t1,5\ta\n0,5\t-2,25\tb\n1\t3,0\tc\n",
        "time|speed|note\r\n0|1.5|a\r\n0.5|-2.25|b\r\n1|3|c",
        "\"time\";\"speed\";\"note\"\n\"0\";\"1,5\";\"a\"\n\"0,5\";\"-2,25\";\"b\"\n\"1\";\"3\";\"c\"\n",
        "sep=;\ntime;speed;note\n0;1.5;a\n0.5;-2.25;b\n1;3;c\n",
        "\u{feff}time, speed, note\n0, 1.5, a\n\n0.5, -2.25, b\n1, 3, c\n\n",
        "time,speed,note\r0,1.5,a\r0.5,-2.25,b\r1,3,c\r",
        "time,speed,note,\n0,1.5,a,\n0.5,-2.25,b,\n1,3,c,\n",
        "# from a logger\n# time,speed,note\n0,1.5,a\n0.5,-2.25,b\n# halfway\n1,3,c\n",
    ];
    for text in variants {
        let h = open(text);
        assert_eq!(names(&h), ["time", "speed", "note"], "{text}");
        assert_eq!(values(&h, "speed"), [1.5, -2.25, 3.0], "{text}");
        assert_eq!(texts(&h, "note"), ["a", "b", "c"], "{text}");
        assert_eq!(time(&h).0, [0.0, 0.5, 1.0], "{text}");
        let is_tsv = text.contains('\t');
        assert_eq!(h.dataset().origin.format, if is_tsv { "TSV" } else { "CSV" });
        // And in UTF-16, as some programs export it.
        for little in [true, false] {
            let units =
                "\u{feff}".encode_utf16().chain(text.trim_start_matches('\u{feff}').encode_utf16());
            let bytes: Vec<u8> = units
                .flat_map(|u| if little { u.to_le_bytes() } else { u.to_be_bytes() })
                .collect();
            let h = open_as(&bytes, Layout::Auto);
            assert_eq!(values(&h, "speed"), [1.5, -2.25, 3.0], "{text}");
            assert_eq!(says(&h, "encoding"), "UTF-16");
        }
    }
}

#[test]
fn columns_without_a_name_are_numbered() {
    let h = open("0,10,5\n1,20,4\n2,15,6\n");
    assert_eq!(names(&h), ["Column 1", "Column 2", "Column 3"]);
    assert_eq!(values(&h, "Column 1"), [0.0, 1.0, 2.0], "the first row has values");
    // The first of them increases, so that it is likely the time.
    let (time, sure, note) = time(&h);
    assert_eq!((time, sure), (vec![0.0, 1.0, 2.0], Confidence::Guessed));
    assert!(note.contains("no names"), "{note}");
    // One that is missing among others has the number of its column.
    let h = open("time,,speed\n0,1,2\n1,2,3\n");
    assert_eq!(names(&h), ["time", "Column 2", "speed"]);
}

#[test]
fn a_first_column_that_does_not_increase_is_no_time() {
    for text in ["1,10\n1,20\n1,15\n", "2,10\n1,20\n3,15\n", "0,10\n,20\n3,15\n"] {
        let (time, sure, _) = time(&open(text));
        assert_eq!((time, sure), (vec![0.0, 1.0, 2.0], Confidence::Unknown), "{text}");
    }
}

#[test]
fn cells_without_a_value_are_gaps() {
    let h = open("t;a;b\n0;1;x\n1;;y\n2;n/a;\n3;4;z\n4;NaN;-\n5;-inf\n");
    let nan = f64::NAN;
    assert!(same(&values(&h, "a"), &[1.0, nan, nan, 4.0, nan, f64::NEG_INFINITY]));
    let read = h.series(id(&h, "a")).unwrap();
    assert!(!read.is_valid(1) && read.is_valid(3));
    assert_eq!(texts(&h, "b"), ["x", "y", "", "z", "-", ""]);
}

#[test]
fn a_few_cells_with_something_else_leave_a_column_its_numbers() {
    let rows: String = (0..40)
        .map(|i| format!("{i},{},{}\n", if i == 7 { "ERR".into() } else { i.to_string() }, i % 2))
        .collect();
    let h = open(&format!("t,v,w\n{rows}"));
    let v = values(&h, "v");
    assert!(v[7].is_nan() && v[8] == 8.0);
    let ds = h.dataset();
    let info = ds.series(id(&h, "v")).unwrap();
    assert_eq!(info.dtype, DType::I64);
    let holds = info.metadata.get("holds").unwrap().to_string();
    assert!(holds.starts_with("whole numbers; 1 cell"), "{holds}");
    // Many of them do not.
    let h = open("t,v\n0,1\n1,off\n2,3\n3,on\n4,5\n");
    assert_eq!(texts(&h, "v"), ["1", "off", "3", "on", "5"]);
}

#[test]
fn timestamps_are_the_time_and_say_when_it_began() {
    let ways = [
        ["2024-01-31 12:30:15.5", "2024-01-31 12:30:16.0", "2024-01-31 12:30:18.5"],
        ["2024-01-31T12:30:15.5Z", "2024-01-31T12:30:16Z", "2024-01-31T12:30:18.500Z"],
        ["31.01.2024 12:30:15,5", "31.01.2024 12:30:16,0", "31.01.2024 12:30:18,5"],
        ["01/31/2024 12:30:15.5", "01/31/2024 12:30:16.0", "01/31/2024 12:30:18.5"],
        ["31/01/2024 12:30:15.5", "31/01/2024 12:30:16.0", "31/01/2024 12:30:18.5"],
    ];
    for way in ways {
        let [a, b, c] = way;
        let h = open(&format!("speed;at\n1;{a}\n2;{b}\n3;{c}\n"));
        let (time, sure, note) = time(&h);
        assert_eq!((time, sure), (vec![0.0, 0.5, 3.0], Confidence::Certain), "{a}");
        assert!(note.contains("holds timestamps"), "{note}");
        assert_eq!(h.dataset().start_time_ns, Some(1_706_704_215_500_000_000), "{a}");
    }
}

#[test]
fn a_date_and_a_time_of_the_day_are_one_time() {
    let text = "Date;Time;speed\n31.01.2024;23:59:59,5;1\n31.01.2024;23:59:59,75;2\n01.02.2024;00:00:00;3\n";
    let h = open(text);
    let (time, sure, _) = time(&h);
    assert_eq!((time, sure), (vec![0.0, 0.25, 0.5], Confidence::Certain));
    assert_eq!(names(&h), ["Date", "Time", "speed", "Date Time"]);
    assert_eq!(values(&h, "speed"), [1.0, 2.0, 3.0]);
    // A time of the day alone is one as well.
    let h = open("Time,speed\n12:00:00.0,1\n12:00:00.5,2\n12:00:01.5,3\n");
    let (time, sure, _) = self::time(&h);
    assert_eq!((time, sure), (vec![43200.0, 43200.5, 43201.5], Confidence::Guessed));
}

#[test]
fn a_date_that_stays_the_same_is_not_the_time() {
    let h = open("day,time,speed\n2024-01-31,0,1\n2024-01-31,0.5,2\n2024-01-31,1,3\n");
    let (time, sure, note) = time(&h);
    assert_eq!((time, sure), (vec![0.0, 0.5, 1.0], Confidence::Guessed), "{note}");
    assert_eq!(h.dataset().start_time_ns, Some(1_706_659_200_000_000_000));
}

#[test]
fn a_long_table_has_a_series_for_each_name() {
    let text =
        "time,signal,value,unit\n0,speed,1.5,m/s\n0,temp,20,°C\n1,speed,2.5,m/s\n3,temp,21,°C\n";
    let h = open(text);
    assert_eq!(names(&h), ["speed", "temp"]);
    assert_eq!(values(&h, "temp"), [20.0, 21.0]);
    let ds = h.dataset();
    let temp = ds.series(id(&h, "temp")).unwrap();
    assert_eq!(temp.unit.label(), "°C");
    let TimeData::Explicit(t) = h.time(temp.time_base).unwrap() else { panic!() };
    assert_eq!(t.to_vec(), [0.0, 3.0]);
}

#[test]
fn the_time_can_be_chosen() {
    let text = "a,b\n0,5\n1,6\n2,8\n";
    let h = open_as(text.as_bytes(), Layout::Wide { time: Some("b".into()) });
    assert_eq!(time(&h).0, [5.0, 6.0, 8.0]);
    assert_eq!(time(&h).1, Confidence::User);
    assert!(open_bytes(text.as_bytes(), "x.csv", &Layout::Wide { time: Some("c".into()) }).is_err());
}

#[test]
fn a_cell_in_quotes_can_have_anything_in_it() {
    let text = "t,note,v\n0,\"a, b\",1\n1,\"say \"\"no\"\"\",2\n2,\"two\nlines\",3\n3,plain,4\n";
    let h = open(text);
    assert_eq!(texts(&h, "note"), ["a, b", "say \"no\"", "two\nlines", "plain"]);
    assert_eq!(values(&h, "v"), [1.0, 2.0, 3.0, 4.0]);
}

/// A file of several blocks: what is read of a part of it is what is there, and a cell of
/// several lines far down does not move the rows after it.
#[test]
fn a_long_file_is_read_in_parts() {
    let n = 200_000;
    for odd in [false, true] {
        let mut text = "time;a;b;c\n".to_owned();
        for i in 0..n {
            let note = if odd && i == 150_000 { "\"two\nlines\"" } else { "x" };
            writeln!(text, "{};{};{note};{}", i as f64 * 0.01, i * 3, -i).unwrap();
        }
        assert!(text.len() > 3 << 20);
        let h = open(&text);
        let ds = h.dataset();
        assert_eq!(ds.series[0].len, n as u64, "{odd}");
        let want: Vec<f64> = (0..n).map(|i| (i * 3) as f64).collect();
        assert!(values(&h, "a") == want);
        // A part, within a block and over several.
        for range in [0..10, 100..100, 70_000..70_005, 1000..199_999, 199_999..200_000] {
            let read = h.series_range(id(&h, "c"), range.clone()).unwrap().to_f64().unwrap();
            let want: Vec<f64> = range.map(|i| -(i as f64)).collect();
            assert!(read == want);
        }
        if odd {
            assert_eq!(texts(&h, "b")[150_000], "two\nlines");
        }
    }
}

/// All of a small file is read in one go, and is the same as column by column.
#[test]
fn columns_read_together_are_those_read_alone() {
    let mut text = "time,a,b,c\n".to_owned();
    for i in 0..500 {
        writeln!(text, "{i},{},{},w{}", i as f64 / 7.0, i % 3 == 0, i % 5).unwrap();
    }
    let (one, all) = (open(&text), open(&text));
    assert!(all.load_all().is_empty());
    for s in &all.dataset().series {
        assert!(all.is_cached(s.id));
        let (a, b) = (one.series(s.id).unwrap(), all.series(s.id).unwrap());
        assert!((0..500).all(|i| a.format(i) == b.format(i)), "{}", s.name);
    }
}

/// In a folder of its own, which is gone when this is.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("tsio-csv-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }

    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn files_are_known_by_what_is_in_them() {
    let folder = Folder::new("known");
    let table = b"t,v\n0,1\n1,2\n2,3\n";
    let is = |name: &str, bytes: &[u8]| tsio::sniff(&folder.file(name, bytes)).unwrap();
    assert_eq!(is("a.csv", table), Some(tsio::Format::Csv));
    assert_eq!(is("a.txt", table), Some(tsio::Format::Csv), "it need not be called so");
    assert_eq!(is("a.CSV", b"name,place\nann,here\n"), Some(tsio::Format::Csv));
    assert_eq!(is("b.txt", b"name,place\nann,here\n"), None, "with no number in it");
    assert_eq!(is("c.csv", b""), None);
    assert_eq!(is("d.csv", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"), None);

    // Opened and read whole, as the viewer does.
    let options = OpenOptions::default();
    let path = folder.file("e.tsv", "Zeit\tT [°C]\n0\t1,5\n1\t2,5\n".as_bytes());
    let (h, errors) = tsio::open_and_load(&path, &options).unwrap();
    assert!(errors.is_empty());
    assert_eq!(values(&h, "T"), [1.5, 2.5]);
    assert_eq!(h.dataset().origin.format, "TSV");
    // In the letters of an older Windows.
    let path = folder.file("f.csv", b"Zeit;T [\xB0C]\n0;1,5\n1;2,5\n");
    let h = tsio::open(&path, &options).unwrap();
    let ds = h.dataset();
    assert_eq!(ds.series(id(&h, "T")).unwrap().unit.label(), "°C");
    assert_eq!(says(&h, "encoding"), "Windows-1252");
    // What the user says a time is called comes before what is known.
    let time_names = Some(regex::Regex::new("clk").unwrap());
    let path = folder.file("g.csv", b"time,clk,v\n0,5,1\n1,6,2\n2,8,3\n");
    let h = tsio::open(&path, &OpenOptions { time_names, ..options }).unwrap();
    assert_eq!(time(&h).0, [5.0, 6.0, 8.0]);
}

proptest::proptest! {
    /// Whatever is in a file, it is opened or it is not; and each series is as long as is said.
    #[test]
    fn anything_is_opened_or_not(text in "([0-9]{1,3}|[a-z]{1,3}|[,;\t\"\n\r .:/#-]){0,120}") {
        if let Ok((ds, source)) = open_bytes(text.as_bytes(), "a.csv", &Layout::Auto) {
            ds.validate().unwrap();
            let h = DatasetHandle::new(ds, source);
            for s in &h.dataset().series {
                proptest::prop_assert_eq!(h.series(s.id).unwrap().len() as u64, s.len);
            }
            proptest::prop_assert!(h.load_all().is_empty());
        }
    }

    /// What is written is what is read, whichever way it is written.
    #[test]
    fn numbers_come_back(
        rows in proptest::collection::vec((-1e6f64..1e6, proptest::num::f64::NORMAL), 3..40),
        way in 0usize..4,
    ) {
        let (delimiter, comma) = [(",", false), (";", true), ("\t", false), ("\t", true)][way];
        let mut text = format!("first{delimiter}second\n");
        for (a, b) in &rows {
            let row = format!("{a:?}{delimiter}{b:?}\n");
            text += &if comma { row.replace('.', ",") } else { row };
        }
        let h = open(&text);
        let (a, b): (Vec<f64>, Vec<f64>) = rows.into_iter().unzip();
        proptest::prop_assert_eq!(values(&h, "first"), a);
        proptest::prop_assert_eq!(values(&h, "second"), b);
    }
}
