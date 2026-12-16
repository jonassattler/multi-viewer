//! The post processing scripts, run by a real Python through the app: the examples that come
//! with the viewer, everything a script can do wrong, and when a result is made again.
//!
//! They need a Python with numpy: the one `MULTI_VIEWER_PYTHON` names, else the platform's
//! usual one. Without either they are skipped, and say so.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{Pos2, RawInput, Rect, Vec2};
use multi_viewer::app::{Action, App, Selection, SeriesData};
use multi_viewer::files::{FileId, SeriesKey, Status};
use multi_viewer::post::{self, Derived, PostSettings, Registry};
use multi_viewer::settings::Settings;
use multi_viewer::tree::Row;
use multi_viewer::units::{self, Measure};
use serde_json::{json, Value};
use tsmodel::{Quantity, SeriesId, TimeBaseId, TimeOverride, Unit};

/// A Python with numpy, if there is one.
fn python() -> Option<String> {
    let named = std::env::var("MULTI_VIEWER_PYTHON").ok().filter(|p| !p.is_empty());
    let python = named.clone().unwrap_or_else(|| post::default_python().to_owned());
    let numpy = std::process::Command::new(&python).args(["-c", "import numpy"]).output();
    if numpy.is_ok_and(|o| o.status.success()) {
        return Some(python);
    }
    assert!(named.is_none(), "MULTI_VIEWER_PYTHON names {python}, which has no numpy");
    eprintln!("skipped: {python} is not there or has no numpy");
    None
}

struct Rig {
    ctx: egui::Context,
    app: App,
    folder: PathBuf,
    file: FileId,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Rig {
    /// The app with a file open and these scripts in a folder of its own; None without Python.
    fn new(name: &str, scripts: &[(&str, &str)]) -> Option<Rig> {
        let python = python()?;
        let folder = format!("multi-viewer post {name} {}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        for (name, text) in scripts {
            std::fs::write(folder.join(name), text).unwrap();
        }
        let mut app = App::new();
        let post = PostSettings { python, folder: folder.display().to_string() };
        app.set_settings(Settings { post, ..Settings::default() });
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated");
        let file = app.open(data.join("rpc3/int16_sine_ramp.rsp"));
        let mut rig = Rig { ctx: egui::Context::default(), app, folder, file };
        rig.settle();
        rig.app.want_scripts();
        rig.settle();
        assert!(
            matches!(rig.app.post.registry, Registry::Loaded(_)),
            "{:?}",
            rig.app.post.registry
        );
        Some(rig)
    }

    fn frame(&mut self) {
        let size = Vec2::new(1200.0, 800.0);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            ..RawInput::default()
        };
        let app = &mut self.app;
        self.ctx.run_ui(input, |ui| app.draw(ui)).drop_without_applying_deltas();
    }

    fn settle(&mut self) {
        let start = Instant::now();
        self.frame();
        while self.app.jobs.busy() > 0
            || self.app.post.busy()
            || self.app.files.iter().any(|f| matches!(f.status, Status::Opening | Status::Loading))
            || self.app.data.values().any(|d| matches!(d, SeriesData::Loading))
            || self.app.pane.building()
        {
            self.frame();
            assert!(start.elapsed() < Duration::from_secs(60));
            std::thread::sleep(Duration::from_millis(2));
        }
        for _ in 0..3 {
            self.frame();
        }
    }

    fn act(&mut self, action: Action) {
        self.app.act(action);
        self.settle();
    }

    fn series(&self, n: u32) -> SeriesKey {
        SeriesKey { file: self.file, series: SeriesId(n) }
    }

    /// Process a series with a script; the result's id.
    fn run(&mut self, source: SeriesKey, script: &str) -> FileId {
        self.act(Action::AddResult(source, script.to_owned()));
        let d = self.app.post.results.last().expect("a result");
        assert_eq!((d.source, d.script.as_str()), (source, script));
        d.id
    }

    fn set(&mut self, id: FileId, name: &str, value: Value) {
        self.act(Action::SetResult(id, Some((name.to_owned(), value))));
    }

    fn result(&self, id: FileId) -> &Derived {
        self.app.result(id).expect("a result")
    }

    /// A result's samples and their times, or why there are none.
    fn samples(&self, id: FileId) -> Result<(Vec<f64>, Vec<f64>), String> {
        let d = self.result(id);
        assert_eq!(d.dataset.validate(), Ok(()));
        match (&d.handle, &d.failure) {
            (Some(h), None) => {
                let values = h.series(SeriesId(0)).unwrap().to_f64().unwrap();
                Ok((values, h.time_of(SeriesId(0)).unwrap().to_vec()))
            }
            (None, Some(failure)) => Err(failure.text.clone()),
            other => panic!("{:?}", other.1),
        }
    }

    /// The samples and times of a series of the file.
    fn given(&self, key: SeriesKey) -> (Vec<f64>, Vec<f64>) {
        let h = self.app.handle_of(key.file).unwrap();
        let values = h.series(key.series).unwrap().to_f64().unwrap();
        (values, h.time_of(key.series).unwrap().to_vec())
    }
}

fn close(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 1e-9 * (1.0 + a.abs().max(b.abs())))
}

const DOUBLE: &str = r#"
NAME = "Double"
SETTINGS = {"by": 2.0}

def process(series, by):
    return series.values * by
"#;

#[test]
fn every_example_makes_a_series() {
    let Some(mut rig) = Rig::new("examples", &post::EXAMPLES) else { return };
    let scripts = rig.app.post.scripts().to_vec();
    let names: Vec<&str> = scripts.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Clip", "Derivative", "Integral", "Moving average", "Resample"]);
    assert!(scripts.iter().all(|s| s.error.is_none() && !s.description.is_empty()));
    let key = rig.series(0);
    let (values, time) = rig.given(key);
    let unit = rig.app.unit_of(key).into_owned();

    let clip = rig.run(key, "clip");
    rig.set(clip, "upper", json!(0.5));
    let (clipped, t) = rig.samples(clip).unwrap();
    assert!(close(&clipped, &values.iter().map(|v| v.clamp(-1.0, 0.5)).collect::<Vec<_>>()));
    assert_eq!(t, time);
    assert_eq!(rig.result(clip).label(), "Clip (upper = 0.5)");
    rig.set(clip, "beyond", json!("leave a gap"));
    let (gaps, _) = rig.samples(clip).unwrap();
    let inside = |v: f64| (-1.0..=0.5).contains(&v);
    assert!(values.iter().zip(&gaps).all(|(v, g)| if inside(*v) { v == g } else { g.is_nan() }));

    // Integrated and derived again it is nearly what it was, in the unit it had.
    let integral = rig.run(key, "integral");
    assert!(rig.samples(integral).unwrap().0[0] == 0.0);
    let derivative = rig.run(rig.result(integral).key(), "derivative");
    let (back, _) = rig.samples(derivative).unwrap();
    let middle = values.len() / 2;
    let smooth = (values[middle - 1] + 2.0 * values[middle] + values[middle + 1]) / 4.0;
    assert!((back[middle] - smooth).abs() < 1e-6 * smooth.abs().max(1.0));
    let back = rig.app.unit_of(rig.result(derivative).key()).into_owned();
    assert_eq!(units::classify(&back), units::classify(&unit), "{back:?} of {unit:?}");

    let mean = rig.run(key, "moving_average");
    rig.set(mean, "window", json!(3));
    rig.set(mean, "ends", json!("cut"));
    let (mean, _) = rig.samples(mean).unwrap();
    assert!(mean[0].is_nan() && mean[values.len() - 1].is_nan());
    let want = (values[middle - 1] + values[middle] + values[middle + 1]) / 3.0;
    assert!((mean[middle] - want).abs() < 1e-9 * want.abs().max(1.0));

    // A time of its own.
    let resampled = rig.run(key, "resample");
    for between in ["linear", "previous", "nearest"] {
        rig.set(resampled, "between", json!(between));
        rig.set(resampled, "rate", json!(10.0));
        let (_, t) = rig.samples(resampled).unwrap();
        let expected = ((time[time.len() - 1] - time[0]) * 10.0 + 1e-9).floor() as usize + 1;
        assert_eq!(t.len(), expected, "{between}");
        assert!(t.windows(2).all(|w| (w[1] - w[0] - 0.1).abs() < 1e-9));
    }
    rig.set(resampled, "rate", json!(-1.0));
    assert_eq!(rig.samples(resampled), Err("ValueError: the rate must be above 0".into()));
    let detail = &rig.result(resampled).failure.as_ref().unwrap().detail;
    assert!(detail.contains("resample.py\", line ") && !detail.contains("<string>"), "{detail}");
    rig.act(Action::SetResult(resampled, None));
    assert!(rig.samples(resampled).is_ok() && rig.result(resampled).settings.is_empty());
}

#[test]
fn what_is_made_of_values_in_no_unit_is_in_none() {
    let Some(mut rig) = Rig::new("no unit", &post::EXAMPLES) else { return };
    let key = rig.series(0);
    rig.act(Action::SetUnit(key, Some(Unit::none())));
    for script in ["derivative", "integral"] {
        let id = rig.run(key, script);
        rig.samples(id).unwrap();
        let unit = rig.app.unit_of(rig.result(id).key()).into_owned();
        assert!(unit.is_none(), "{script}: {unit:?}");
    }
}

#[test]
fn what_a_script_returns_wrongly_is_said() {
    // What follows `return`, and what is said of it.
    let wrong = [
        ("None", "returned nothing"),
        ("series.values.max()", "are a single value"),
        ("{'values': 3}", "are a single value"),
        ("np.ones((2, 3))", "one dimension, not the shape (2, 3)"),
        ("(series.time, series.values)", "one dimension"),
        ("np.fft.rfft(series.values)", "are complex"),
        ("['a', 'b']", "are not numbers"),
        ("np.array(['2020-01-01'], dtype='datetime64[s]')", "are not numbers"),
        ("series.values[:-1]", "values on another time need it"),
        ("{'value': series.values}", "returned 'value', which is not one of 'values'"),
        ("{'unit': 'm'}", "returned no 'values'"),
        ("{'values': series.values, 'unit': 3}", "'unit' must be a string"),
        ("{'values': series.values, 'time_unit': 's'}", "a 'time_unit' and no 'time'"),
        ("{'values': [1, 2], 'time': [0]}", "2 values and 1 times"),
        ("{'values': [1, 2], 'time': [0, np.nan]}", "not all finite"),
        ("{'values': [1, 2, 3], 'time': [0, 2, 1]}", "go back, from 2 to 1 at sample 2"),
        ("{'values': [1], 'time': [0], 'time_unit': 'Hz'}", "\"Hz\", which is no unit of time"),
        ("1 / 0", "ZeroDivisionError: division by zero"),
        ("sys.exit(3)", "SystemExit: 3"),
    ];
    let scripts: Vec<(String, String)> = wrong
        .iter()
        .enumerate()
        .map(|(i, (returned, _))| {
            let text = format!(
                "import sys\nimport numpy as np\nNAME = 'Wrong {i}'\ndef process(series):\n    \
                 return {returned}\n"
            );
            (format!("wrong_{i}.py"), text)
        })
        .collect();
    let mut all: Vec<(&str, &str)> =
        scripts.iter().map(|(name, text)| (name.as_str(), text.as_str())).collect();
    all.push(("double.py", DOUBLE));
    let Some(mut rig) = Rig::new("wrong", &all) else { return };
    let key = rig.series(0);
    for (i, (returned, says)) in wrong.iter().enumerate() {
        let id = rig.run(key, &format!("wrong_{i}"));
        let error = rig.samples(id).expect_err(returned);
        assert!(error.contains(says), "{returned}: {error}");
        assert!(!error.contains('\n'), "{returned}: {error}");
        let plot = rig.app.data.get(&rig.result(id).key());
        assert!(matches!(plot, Some(SeriesData::Failed(e)) if *e == error), "{returned}");
    }
    // Python goes on after all of them.
    let id = rig.run(key, "double");
    assert!(rig.samples(id).is_ok());
}

#[test]
fn a_script_that_cannot_be_used_is_listed_with_why() {
    let process = "def process(series):\n    return series.values\n";
    let named = |rest: &str| format!("NAME = 'x'\n{rest}");
    let scripts = [
        ("a.py", process.to_owned(), "needs a NAME"),
        ("b.py", named(""), "needs a function process"),
        ("c.py", named("def process(series) return 1"), "SyntaxError"),
        ("d.py", named("import no_such_module"), "No module named 'no_such_module'"),
        ("e.py", named(&format!("SETTINGS = {{'n': 1}}\n{process}")), "does not fit SETTINGS"),
        ("f.py", named("SETTINGS = {'n': None}\ndef process(s, n): pass"), "SETTINGS['n'] must be"),
        ("g.py", named("SETTINGS = {'a b': 1}\ndef process(s, **k): pass"), "cannot be the name"),
        ("h.py", named("SETTINGS = {'n': []}\ndef process(s, n): pass"), "at least one"),
        ("i.py", named("raise SystemExit"), "SystemExit"),
    ];
    let mut all: Vec<(&str, &str)> = scripts.iter().map(|(n, t, _)| (*n, t.as_str())).collect();
    all.extend([("ok.py", DOUBLE), ("_helper.py", "1 / 0"), ("notes.txt", "no script")]);
    let Some(mut rig) = Rig::new("unusable", &all) else { return };
    let found = rig.app.post.scripts().to_vec();
    let keys: Vec<&str> = found.iter().map(|s| s.key.as_str()).collect();
    assert_eq!(keys, ["a", "b", "c", "d", "e", "f", "g", "h", "i", "ok"]);
    for ((name, _, says), script) in scripts.iter().zip(&found) {
        let error = &script.error.as_ref().expect(name).text;
        assert!(error.contains(says), "{name}: {error}");
    }
    assert!(found[9].error.is_none());
    // One of them makes nothing.
    let key = rig.series(0);
    rig.act(Action::AddResult(key, "a".into()));
    assert!(rig.app.post.results.is_empty());
}

#[test]
fn a_script_is_told_what_the_file_says() {
    let says = r#"
NAME = "Told"
def process(series):
    import json
    told = {k: v for k, v in vars(series).items() if k not in ("values", "time")}
    raise ValueError(json.dumps(told))
"#;
    let Some(mut rig) = Rig::new("told", &[("told.py", says), ("double.py", DOUBLE)]) else {
        return;
    };
    let told = |rig: &Rig, id: FileId| -> Value {
        let error = rig.samples(id).unwrap_err();
        serde_json::from_str(error.strip_prefix("ValueError: ").unwrap()).unwrap()
    };
    let key = rig.series(0);
    let info = rig.app.info(key).unwrap().clone();
    let id = rig.run(key, "told");
    let first = told(&rig, id);
    assert_eq!(first["name"], json!(info.name));
    assert_eq!(first["file"], json!("int16_sine_ramp.rsp"));
    assert_eq!(first["time_unit"], json!("s"));
    assert_eq!(first["unit"], json!(info.unit.ucum.clone().unwrap_or_default()));
    assert_eq!(first["metadata"].as_object().unwrap().len(), info.metadata.len());
    let mut names: Vec<&str> = first.as_object().unwrap().keys().map(String::as_str).collect();
    names.sort_unstable();
    let want = ["comment", "file", "groups", "metadata", "name", "start_time", "time_unit", "unit"];
    assert_eq!(names, want);
    // A unit set by hand is the one it is told, and telling it makes the result anew.
    rig.act(Action::SetUnit(key, Some(Unit::from_raw("km/h"))));
    assert_eq!(told(&rig, id)["unit"], json!("km/h"));
    // Of what a script made it is told the file's, but for its name and its unit.
    let double = rig.run(key, "double");
    let second = rig.run(rig.result(double).key(), "told");
    let second = told(&rig, second);
    assert_eq!(second["name"], json!(format!("{} › Double", info.name)));
    assert_eq!((&second["file"], &second["unit"]), (&first["file"], &json!("km/h")));
}

#[test]
fn a_result_is_made_again_when_what_it_depends_on_changes() {
    let Some(mut rig) = Rig::new("again", &post::EXAMPLES) else { return };
    std::fs::write(rig.folder.join("double.py"), DOUBLE).unwrap();
    rig.app.want_scripts();
    rig.settle();
    assert!(rig.app.post.script("double").is_some(), "a script added to the folder is read");
    let key = rig.series(0);
    let (values, time) = rig.given(key);
    let times = |by: f64| values.iter().map(|v| v * by).collect::<Vec<_>>();

    let double = rig.run(key, "double");
    let four = rig.run(rig.result(double).key(), "double");
    let derivative = rig.run(key, "derivative");
    assert!(close(&rig.samples(four).unwrap().0, &times(4.0)));
    let slope = rig.samples(derivative).unwrap().0;

    // A setting: the result, and the one made from it.
    rig.set(double, "by", json!(5.0));
    assert!(close(&rig.samples(double).unwrap().0, &times(5.0)));
    assert!(close(&rig.samples(four).unwrap().0, &times(10.0)));
    let name = rig.app.info(key).unwrap().name.clone();
    let shown = &rig.result(four).dataset.series[0].name;
    assert_eq!(*shown, format!("{name} › Double (by = 5.0) › Double"));
    // What does not fit a setting changes nothing.
    rig.set(double, "by", json!("three"));
    rig.set(double, "no such setting", json!(1));
    assert_eq!(rig.result(double).settings, [("by".to_owned(), json!(5.0))].into());

    // The time of the source.
    let tb = rig.app.info(key).unwrap().time_base;
    let step = time[1] - time[0];
    let change = TimeOverride::Uniform { start: 7.0, step: step * 2.0 };
    rig.act(Action::SetTime(rig.file, tb, change));
    let (slower, t) = rig.samples(derivative).unwrap();
    assert_eq!(t[0], 7.0);
    assert!(close(&slower, &slope.iter().map(|s| s / 2.0).collect::<Vec<_>>()));
    assert_eq!(rig.samples(four).unwrap().1[0], 7.0);

    // The script.
    std::fs::write(rig.folder.join("double.py"), DOUBLE.replace("* by", "* by + 1")).unwrap();
    rig.act(Action::ReloadScripts);
    assert!(close(
        &rig.samples(double).unwrap().0,
        &values.iter().map(|v| v * 5.0 + 1.0).collect::<Vec<_>>()
    ));
    std::fs::remove_file(rig.folder.join("double.py")).unwrap();
    // The row of a result stays as it is while they are read: no icon comes or goes.
    rig.frame();
    let icons = |rig: &Rig| (rig.app.post.last.gears.clone(), rig.app.post.last.closes.clone());
    let before = icons(&rig);
    rig.app.act(Action::ReloadScripts);
    rig.frame();
    rig.frame();
    assert_eq!(rig.app.post.registry, Registry::Loading);
    assert!(!before.0.is_empty() && icons(&rig) == before);
    rig.settle();
    assert!(rig.samples(double).unwrap_err().contains("no script double.py any more"));
    assert!(rig.samples(four).is_err() && rig.samples(derivative).is_ok());

    // What Transform Data does to the plot is not the script's.
    let before = rig.samples(derivative).unwrap();
    let t = multi_viewer::app::Transform { scale: 3.0, ..Default::default() };
    rig.act(Action::SetTransform(key, t));
    assert_eq!(rig.samples(derivative).unwrap(), before);
}

#[test]
fn a_script_that_never_ends_is_stopped() {
    let forever = "NAME = 'Forever'\ndef process(series):\n    while True: pass\n";
    let Some(mut rig) = Rig::new("stop", &[("forever.py", forever), ("double.py", DOUBLE)]) else {
        return;
    };
    let key = rig.series(0);
    for script in ["forever", "double"] {
        rig.app.act(Action::AddResult(key, script.into()));
        for _ in 0..30 {
            rig.frame();
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    assert!(rig.app.python_does().unwrap().starts_with("Running Forever on "));
    let [forever, double] = [0, 1].map(|i| rig.app.post.results[i].id);
    assert!(rig.result(forever).keeps_waiting() && rig.app.post.last.stop.is_some());
    // Both: the one waited for the other.
    rig.act(Action::StopScripts);
    assert_eq!(rig.samples(forever), Err("stopped".into()));
    assert_eq!(rig.samples(double), Err("stopped".into()));
    rig.act(Action::RunResult(double));
    assert!(rig.samples(double).is_ok());
    // Reading the scripts again does not wait for one either.
    rig.app.act(Action::RunResult(forever));
    for _ in 0..10 {
        rig.frame();
        std::thread::sleep(Duration::from_millis(10));
    }
    std::fs::write(rig.folder.join("forever.py"), DOUBLE).unwrap();
    rig.act(Action::ReloadScripts);
    assert!(rig.samples(forever).is_ok());
}

#[test]
fn scripts_do_not_get_in_the_way_of_python_or_of_the_answers() {
    // Called like modules of Python's own, which numpy imports; one that uses a module beside
    // it; one that prints, reads its input, and changes what it was given.
    let of = |name: &str| DOUBLE.replace("Double", name);
    let noisy = r#"
import os, subprocess, sys
import signal, random, json
import _beside
NAME = "Noisy"
print("imported")
def process(series):
    print("a line", flush=True)
    os.write(1, b"straight to the pipe\n")
    subprocess.run([sys.executable, "-c", "print('from a child')"])
    assert sys.stdin.read() == "" and os.read(0, 10) == b""
    assert hasattr(signal, "SIGTERM") and hasattr(random, "gauss") and hasattr(json, "dumps")
    series.values[:] = 1
    series.time[:] = 0
    return series.values * _beside.FACTOR
"#;
    let scripts = [
        ("signal.py", of("Signal")),
        ("random.py", of("Random")),
        ("json.py", of("Json")),
        ("_beside.py", "FACTOR = 3\n".to_owned()),
        ("noisy.py", noisy.to_owned()),
    ];
    let all: Vec<(&str, &str)> = scripts.iter().map(|(n, t)| (*n, t.as_str())).collect();
    let Some(mut rig) = Rig::new("names", &all) else { return };
    assert!(rig.app.post.scripts().iter().all(|s| s.error.is_none()));
    let key = rig.series(0);
    let before = rig.given(key);
    for script in ["signal", "random", "json"] {
        let id = rig.run(key, script);
        assert!(rig.samples(id).is_ok(), "{script}");
    }
    let id = rig.run(key, "noisy");
    let (values, time) = rig.samples(id).unwrap();
    assert!(values.iter().all(|v| *v == 3.0));
    assert_eq!((&time, rig.given(key)), (&before.1, before.clone()), "the file's are its own");
}

#[test]
fn a_python_that_dies_says_what_it_said_last() {
    let dies = "import os, sys\nNAME = 'Dies'\ndef process(series):\n    \
                print('the last words')\n    os._exit(7)\n";
    let Some(mut rig) = Rig::new("dies", &[("dies.py", dies), ("double.py", DOUBLE)]) else {
        return;
    };
    let key = rig.series(0);
    let id = rig.run(key, "dies");
    assert_eq!(rig.samples(id), Err("Python ended while it ran the script".into()));
    assert!(rig.result(id).failure.as_ref().unwrap().detail.contains("the last words"));
    let id = rig.run(key, "double");
    assert!(rig.samples(id).is_ok());
}

#[test]
fn a_result_goes_with_what_it_was_made_from() {
    let Some(mut rig) = Rig::new("goes", &[("double.py", DOUBLE)]) else { return };
    let (a, b) = (rig.series(0), rig.series(1));
    let first = rig.run(a, "double");
    let second = rig.run(rig.result(first).key(), "double");
    let other = rig.run(b, "double");
    let plotted = |rig: &Rig| rig.app.pane.model.plotted().map(|k| k.file).collect::<Vec<_>>();
    assert_eq!(plotted(&rig), [first, second, other]);
    assert_eq!(rig.app.root(second), rig.file);

    // Each is listed below its source, a level deeper.
    let rows: Vec<(SeriesKey, usize)> = rig
        .app
        .tree
        .rows
        .iter()
        .filter_map(|r| match r {
            Row::Series { key, depth, .. } => Some((*key, *depth)),
            _ => None,
        })
        .collect();
    let at = rows.iter().position(|(k, _)| *k == a).unwrap();
    let depth = rows[at].1;
    let key = |id| SeriesKey { file: id, series: SeriesId(0) };
    assert_eq!(
        rows[at..at + 5],
        [
            (a, depth),
            (key(first), depth + 1),
            (key(second), depth + 2),
            (b, depth),
            (key(other), depth + 1)
        ]
    );

    // A search that finds only a result shows where it belongs, and Select All takes only it.
    let count =
        |rig: &Rig| rig.app.tree.rows.iter().filter(|r| matches!(r, Row::Series { .. })).count();
    rig.set(second, "by", json!(8.0));
    rig.app.tree.search = "8.0".into();
    rig.settle();
    assert_eq!((rig.app.tree.matches, count(&rig)), (1, 3));
    assert_eq!(rig.app.tree.selectable, [key(second)]);
    // One for the source finds what was made from it too.
    rig.app.tree.search = rig.app.info(b).unwrap().name.clone();
    rig.settle();
    assert!(rig.app.tree.selectable.contains(&b) && rig.app.tree.selectable.contains(&key(other)));
    rig.app.tree.search.clear();

    rig.act(Action::Select(Selection::Series(key(second))));
    rig.act(Action::RemoveResult(first));
    assert_eq!(plotted(&rig), [other]);
    assert_eq!(rig.app.selection, Selection::None);
    assert!(rig.app.result(second).is_none() && rig.app.result(other).is_some());
    rig.act(Action::CloseFile(rig.file));
    assert!(rig.app.post.results.is_empty() && rig.app.pane.model.is_empty());
}

#[test]
fn a_result_moves_with_its_file_and_can_have_a_time_of_its_own() {
    let late = r#"
import numpy as np
NAME = "Late"
def process(series):
    return {"values": [1.0, np.nan, np.inf, 4.0], "time": [0, 500, 500, 2000], "time_unit": "ms",
            "unit": "m/s2"}
"#;
    let Some(mut rig) = Rig::new("time", &[("late.py", late)]) else { return };
    let key = rig.series(0);
    let id = rig.run(key, "late");
    assert_eq!(rig.samples(id).unwrap().1, [0.0, 0.5, 0.5, 2.0]);
    let result = rig.result(id).key();
    assert_eq!(rig.app.measure(result), Some(Measure::Acceleration));
    let tb = rig.result(id).dataset.time_base(TimeBaseId(0)).unwrap().clone();
    assert_eq!((tb.quantity, tb.unit.label()), (Quantity::Time, "s"));
    // Drawn, gap and infinity and all.
    let (row, _) = rig.app.pane.line_of(result).expect("a line");
    assert!(rig.app.pane.scene(row).is_some_and(|s| !s.lines.is_empty()));
    let offsets = rig.app.file_offsets(true);
    assert_eq!(offsets.get(&id), offsets.get(&rig.file));
}

#[test]
fn a_python_without_numpy_or_none_at_all_is_said() {
    let Some(mut rig) = Rig::new("python", &[("double.py", DOUBLE)]) else { return };
    let key = rig.series(0);
    let id = rig.run(key, "double");
    let before = rig.samples(id).unwrap();
    let mut s = rig.app.settings.clone();
    let nowhere = rig.folder.join("no such python").display().to_string();
    let good = std::mem::replace(&mut s.post.python, nowhere.clone());
    rig.app.set_settings(s.clone());
    rig.settle();
    let Registry::Failed(failure) = &rig.app.post.registry else { panic!("it was read") };
    assert!(failure.text.contains(&nowhere), "{failure:?}");
    // What was made stays until it has to be made again.
    assert_eq!(rig.samples(id).unwrap(), before);
    s.post.python = good;
    rig.app.set_settings(s);
    rig.settle();
    assert!(matches!(rig.app.post.registry, Registry::Loaded(_)));
    assert_eq!(rig.samples(id).unwrap(), before);
}
