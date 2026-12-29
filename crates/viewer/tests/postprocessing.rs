//! The post processing scripts, run by a real Python through the app: the examples that come
//! with the viewer, everything a script can do wrong, and when a result is made again.
//!
//! They need a Python with numpy: the one `MULTI_VIEWER_PYTHON` names, else the platform's
//! usual one. Without either they are skipped, and say so.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{Pos2, RawInput, Rect, Vec2};
use multi_viewer::ai::{label, AiSettings};
use multi_viewer::app::{Action, App, LineColour, Selection, SeriesData, Transform};
use multi_viewer::carbon;
use multi_viewer::export::{Board, Look, Studio};
use multi_viewer::files::{FileId, SeriesKey, Status};
use multi_viewer::geo::{guess::guess, Kind};
use multi_viewer::i18n::{Lang, Pick};
use multi_viewer::layout::GroupMode;
use multi_viewer::names::Named;
use multi_viewer::post::{
    self, Derived, Input, MadeOf, PostSettings, Range, Registry, ScriptKind, Shape, Span,
};
use multi_viewer::settings::Settings;
use multi_viewer::tab::Tab;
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

/// A KPI: its name, its value and its unit.
type Said<'a> = (&'a str, Option<f64>, &'a str);

impl Rig {
    /// The app with a file open and these scripts in a folder of its own; None without Python.
    fn new(name: &str, scripts: &[(&str, &str)]) -> Option<Rig> {
        let python = python()?;
        let folder = format!("multi-viewer post {name} {}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        for kind in ScriptKind::ALL {
            std::fs::create_dir_all(folder.join(kind.folder()).join(post::STANDARD_TOOLS)).unwrap();
        }
        for (name, text) in scripts {
            std::fs::write(folder.join(placed(name)), text).unwrap();
        }
        let mut app = App::new();
        let post =
            PostSettings { python, folder: folder.display().to_string(), ..Default::default() };
        // Nor is anything read that the AI wrote for the person at this computer.
        let ai = AiSettings {
            folder: folder.join("llm").display().to_string(),
            ..AiSettings::default()
        };
        app.set_settings(Settings { post, ai, ..Settings::default() });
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
        self.frame_with(Vec::new());
    }

    /// Have the pointer there, for as long as it takes to be seen.
    fn hover(&mut self, at: Pos2) {
        self.frame_with(vec![egui::Event::PointerMoved(at)]);
        self.frame();
        self.frame();
    }

    fn click(&mut self, at: Pos2) {
        self.click_with(at, egui::PointerButton::Primary);
    }

    fn click_with(&mut self, at: Pos2, button: egui::PointerButton) {
        self.hover(at);
        for pressed in [true, false] {
            let modifiers = egui::Modifiers::NONE;
            let event = egui::Event::PointerButton { pos: at, button, pressed, modifiers };
            self.frame_with(vec![event]);
        }
        self.settle();
    }

    fn frame_with(&mut self, events: Vec<egui::Event>) {
        let size = Vec2::new(1200.0, 800.0);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            events,
            ..RawInput::default()
        };
        let app = &mut self.app;
        self.ctx.run_ui(input, |ui| app.draw(ui)).drop_without_applying_deltas();
    }

    /// All that is written in the window.
    fn written(&mut self) -> Vec<String> {
        fn texts(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
                egui::Shape::Vec(all) => all.iter().for_each(|shape| texts(shape, out)),
                _ => {}
            }
        }
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 800.0));
        let input = RawInput { screen_rect: Some(screen), ..RawInput::default() };
        let app = &mut self.app;
        let out = self.ctx.run_ui(input, |ui| app.draw(ui));
        let mut all = Vec::new();
        out.shapes.iter().for_each(|clipped| texts(&clipped.shape, &mut all));
        out.drop_without_applying_deltas();
        all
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

    /// Open another of the files that are made for the tests, which is the file from then on.
    fn open(&mut self, name: &str) {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated");
        self.file = self.app.open(data.join(name));
        self.settle();
    }

    /// The series of the file that is called so.
    fn named(&self, name: &str) -> SeriesKey {
        let ds = self.app.dataset(self.file).unwrap();
        let s = ds.series.iter().find(|s| s.name == name);
        SeriesKey { file: self.file, series: s.unwrap_or_else(|| panic!("no {name}")).id }
    }

    /// Process a series with a script; the result's id.
    fn run(&mut self, source: impl Into<MadeOf>, script: &str) -> FileId {
        let (source, script) = (source.into(), placed(script));
        self.act(Action::AddResult(source, script.clone()));
        let d = self.app.post.results.last().expect("a result");
        assert_eq!((d.source, &d.script), (source, &script));
        let id = d.id;
        if d.kind == ScriptKind::Kpi {
            self.act(Action::Select(Selection::Series(self.result(id).key())));
        }
        id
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

    /// What a KPI script found, with the units, or why it did not.
    fn kpis(&self, id: FileId) -> Result<Vec<Said<'_>>, &str> {
        let d = self.result(id);
        match (d.kpis(), &d.failure) {
            (Some(all), None) => {
                Ok(all.iter().map(|k| (k.name.as_str(), k.value, k.unit.label())).collect())
            }
            (None, Some(failure)) => Err(&failure.text),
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

/// A script's place in the folder, or its key: a time series script's, unless it says more.
fn placed(name: &str) -> String {
    match name.contains('/') || name.ends_with(".md") {
        true => name.to_owned(),
        false => format!("timeseries/{name}"),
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
fn every_standard_tool_of_a_time_series_makes_one() {
    let Some(mut rig) = Rig::new("examples", &post::STANDARD) else { return };
    let scripts = rig.app.post.scripts().to_vec();
    let of = |kind: ScriptKind| scripts.iter().filter(move |s| s.kind == kind);
    let names: Vec<&str> = of(ScriptKind::TimeSeries).map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Clean",
            "Derivative",
            "Expression",
            "Formula",
            "Frequency filter",
            "HDF5 extract compound",
            "Integral",
            "Moving window",
            "Resample"
        ]
    );
    assert!(scripts.iter().all(|s| s.error.is_none() && !s.description.is_empty()));
    let key = rig.series(0);
    let (values, time) = rig.given(key);
    let unit = rig.app.unit_of(key).into_owned();

    let clip = rig.run(key, "timeseries/Standard Tools/clean");
    rig.set(clip, "take_out", json!("beyond the limits"));
    rig.set(clip, "instead", json!("the limit"));
    rig.set(clip, "upper", json!(0.5));
    let (clipped, t) = rig.samples(clip).unwrap();
    assert!(close(&clipped, &values.iter().map(|v| v.clamp(-1.0, 0.5)).collect::<Vec<_>>()));
    assert_eq!(t, time);
    let label = rig.result(clip).label();
    assert!(label.starts_with("Clean (") && label.contains("Upper = 0.5"), "{label}");
    rig.set(clip, "instead", json!("a gap"));
    let (gaps, _) = rig.samples(clip).unwrap();
    let inside = |v: f64| (-1.0..=0.5).contains(&v);
    assert!(values.iter().zip(&gaps).all(|(v, g)| if inside(*v) { v == g } else { g.is_nan() }));

    // Integrated and derived again it is nearly what it was, in the unit it had.
    let integral = rig.run(key, "timeseries/Standard Tools/integral");
    assert!(rig.samples(integral).unwrap().0[0] == 0.0);
    let derivative = rig.run(rig.result(integral).key(), "timeseries/Standard Tools/derivative");
    let (back, _) = rig.samples(derivative).unwrap();
    let middle = values.len() / 2;
    let smooth = (values[middle - 1] + 2.0 * values[middle] + values[middle + 1]) / 4.0;
    assert!((back[middle] - smooth).abs() < 1e-6 * smooth.abs().max(1.0));
    let back = rig.app.unit_of(rig.result(derivative).key()).into_owned();
    assert_eq!(units::classify(&back), units::classify(&unit), "{back:?} of {unit:?}");

    let mean = rig.run(key, "timeseries/Standard Tools/moving_window");
    rig.set(mean, "window", json!(3));
    rig.set(mean, "ends", json!("cut"));
    let (mean, _) = rig.samples(mean).unwrap();
    assert!(mean[0].is_nan() && mean[values.len() - 1].is_nan());
    let want = (values[middle - 1] + values[middle] + values[middle + 1]) / 3.0;
    assert!((mean[middle] - want).abs() < 1e-9 * want.abs().max(1.0));

    // A time of its own.
    let resampled = rig.run(key, "timeseries/Standard Tools/resample");
    for between in ["linear", "previous", "nearest"] {
        rig.set(resampled, "take", json!(between));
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

    // A formula finds the others by their names, and says which it does not find.
    let other = rig.series(1);
    let name = rig.app.info(other).unwrap().name.clone();
    let formula = rig.run(key, "timeseries/Standard Tools/formula");
    rig.set(formula, "formula", json!(format!("2 * x + [{name}]")));
    rig.set(formula, "unit", json!("kW"));
    let sum: Vec<f64> = values.iter().zip(rig.given(other).0).map(|(a, b)| 2.0 * a + b).collect();
    assert!(close(&rig.samples(formula).unwrap().0, &sum));
    assert_eq!(rig.app.unit_of(rig.result(formula).key()).label(), "kW");
    rig.set(formula, "formula", json!("x * [Nothing]"));
    let none = "ValueError: no series is called Nothing";
    assert_eq!(rig.samples(formula), Err(none.into()));
    let filter = rig.run(key, "timeseries/Standard Tools/frequency_filter");
    assert_eq!(rig.samples(filter).unwrap().1, time);
}

/// What the tools that take a series are called, but for their folder.
fn offered(rig: &Rig, key: SeriesKey) -> Vec<String> {
    let all = rig.app.scripts_for(key);
    all.iter().map(|s| s.key.rsplit('/').next().unwrap().to_owned()).collect()
}

#[test]
fn a_field_of_a_compound_is_made_a_series() {
    let Some(mut rig) = Rig::new("compound", &post::STANDARD) else { return };
    rig.open("hdf5/compounds.h5");
    let tool = "timeseries/Standard Tools/hdf5_extract_compound";
    let n = 30;
    let (_, time) = rig.given(rig.named("value"));
    // Neither a compound nor a complex number can be plotted, and nothing else takes one but what
    // takes anything.
    for name in ["nested", "complex"] {
        let key = rig.named(name);
        let takes = ["expression", "hdf5_extract_compound", "expression"];
        assert_eq!(offered(&rig, key), takes, "{name}");
        rig.act(Action::Select(Selection::Series(key)));
        rig.act(Action::Plot(key));
        assert!(rig.app.pane.line_of(key).is_none(), "{name}");
        let is = if name == "nested" { "compound" } else { "complex128" };
        assert!(rig.written().iter().any(|text| text == is), "the panel says that it is {is}");
    }
    assert!(!offered(&rig, rig.named("value")).contains(&"hdf5_extract_compound".to_owned()));

    let field = |rig: &mut Rig, of: &str, path: &str| {
        let id = rig.run(rig.named(of), tool);
        rig.set(id, "path", json!(path));
        let made = rig.samples(id);
        assert!(made.as_ref().map_or(true, |(_, t)| *t == time), "{path}");
        made.map(|(values, _)| values)
    };
    let of = |f: fn(f64) -> f64| (0..n).map(|i| f(f64::from(i))).collect::<Vec<f64>>();
    // As a list of names, and with dots.
    for path in [r#"["a", "b", "c"]"#, "a.b.c", "('a', 'b', 'c')", " a . b . c "] {
        assert_eq!(field(&mut rig, "nested", path).unwrap(), of(|i| i * 0.25), "{path}");
    }
    assert_eq!(field(&mut rig, "nested", "a.n").unwrap(), of(|i| i));
    assert_eq!(field(&mut rig, "nested", "ok").unwrap(), of(|i| f64::from(i % 2.0 == 0.0)));
    // Out of a file in which one half of them is put together from another dataset, and the rest is
    // what stands for nothing.
    let half = of(|i| if (10.0..20.0).contains(&i) { 0.0 } else { i - 5.0 });
    assert_eq!(field(&mut rig, "virtual", "a.b.d").unwrap(), half);
    // Numbers of every size and order, and one of an array.
    for (path, f) in [
        ("half", (|i| i * 0.5) as fn(f64) -> f64),
        ("single", |i| i * 1.5),
        ("double", |i| i / 3.0),
        ("long", |i| i - 0.5),
        ("count", |i| i * 1000.0),
        ("z.i", |i| i * -2.0),
        ("small.imag", |i| i),
        ("gear", |i| [-1.0, 0.0, 4.0][i as usize % 3]),
    ] {
        assert_eq!(field(&mut rig, "mixed", path).unwrap(), of(f), "{path}");
    }
    for (path, f) in [
        ("list.1", (|i| i + 100.0) as fn(f64) -> f64),
        (r#"["grid", 1, 2]"#, |i| i * 5.0),
        ("points.1.x", |i| i + 0.5),
        ("points.half.1", |i| -i),
    ] {
        assert_eq!(field(&mut rig, "arrays", path).unwrap(), of(f), "{path}");
    }
    assert_eq!(field(&mut rig, "complex", r#"["i"]"#).unwrap(), of(|i| i * 4.0));
    assert_eq!(field(&mut rig, "elsewhere", "value").unwrap(), of(|i| i * 2.0));

    // What is not there is answered with what is.
    let there = "There are: a.b.c (float64), a.b.d (int16), a.n (uint8), ok (bool)";
    for (path, says) in [
        ("", "the path is empty: say which field is meant."),
        ("a.x", "a has no 'x'."),
        ("speed", "the compound has no 'speed'."),
        ("a.b", "a.b is a compound of its own, and no number."),
        ("a.n.0", "a.n has no '0'."),
    ] {
        let said = field(&mut rig, "nested", path).unwrap_err();
        assert_eq!(said, format!("ValueError: {says} {there}"));
    }
    let said = field(&mut rig, "mixed", "tag").unwrap_err();
    assert!(said.contains("tag is a text, and no number. There are: tag (text), half ("), "{said}");
    let said = field(&mut rig, "arrays", "grid.1").unwrap_err();
    assert_eq!(said, "ValueError: grid.1 is an array: add a number from 0 to 2 to the path");
    let said = field(&mut rig, "arrays", "list.3").unwrap_err();
    assert!(said.contains("list has no '3'. There are: list (int32[3]), grid ("), "{said}");
    let said = field(&mut rig, "elsewhere", "of").unwrap_err();
    assert!(said.contains("of (reference, which is not read)"), "{said}");

    // It is a series like any other, in the unit it is given.
    let id = rig.run(rig.named("nested"), tool);
    rig.set(id, "path", json!("a.b.c"));
    rig.set(id, "unit", json!("km/h"));
    let key = rig.result(id).key();
    assert_eq!(rig.app.unit_of(key).label(), "km/h");
    assert!(offered(&rig, key).contains(&"moving_window".to_owned()));
    rig.act(Action::Plot(key));
    assert!(rig.app.pane.line_of(key).is_some());
}

/// What a user writes for a series of texts: what is not in the viewer.
const STATES: &str = r#"
import numpy as np

NAME = "Number of the state"
TAKES = "text"
SETTINGS = {"states": "idle, drive"}

def process(series, states):
    known = [state.strip() for state in states.split(",")]
    number = {state: float(i) for i, state in enumerate(known)}
    return {"values": [number.get(state, np.nan) for state in series.values], "unit": "1"}
"#;

const WHERE: &str = r#"
import numpy as np

NAME = "Where it is"
TAKES = ["text", "numbers"]
SETTINGS = {"state": "drive", "wrong": False}

def process(series, state, wrong):
    if not series.is_number:
        assert series.holds == "text" and series.values.dtype == object
    there = series.values == state
    found = [{"x": t, "label": state} for t in series.time[there]]
    return found if not wrong else [{"x": 1.0, "y": 1.0}]
"#;

#[test]
fn texts_are_what_the_user_s_own_scripts_make_of_them() {
    let scripts = [("states.py", STATES), ("highlights/where.py", WHERE), ("double.py", DOUBLE)];
    let Some(mut rig) = Rig::new("texts", &scripts) else { return };
    rig.open("hdf5/compounds.h5");
    let key = rig.named("text");
    assert_eq!(offered(&rig, key), ["states", "where"]);
    assert_eq!(offered(&rig, rig.named("value")), ["double", "where"]);
    // Numbers of them, which are plotted.
    let id = rig.run(key, "states");
    let (values, time) = rig.samples(id).unwrap();
    assert_eq!((values[0], values[1], values[2].is_nan()), (0.0, 1.0, true));
    assert_eq!(time[..3], [0.0, 0.5, 1.0]);
    // What was made of them is of numbers, and its script is told so.
    assert_eq!(offered(&rig, rig.result(id).key()), ["double", "where"]);
    let of_it = rig.run(rig.result(id).key(), "highlights/where");
    assert_eq!(rig.result(of_it).failure, None);

    // A text has no plot for its highlights: they are on that of any other series over time, and
    // cannot be taken from there.
    let other = rig.named("value");
    rig.act(Action::Plot(other));
    let marks = rig.run(key, "highlights/where");
    assert_eq!(rig.result(marks).highlights().len(), 10);
    assert!(rig.result(marks).attached());
    assert!(!rig.labels(other).is_empty());
    rig.act(Action::AttachHighlights(marks, false));
    assert!(rig.result(marks).attached());
    // Nor is it at a value of one of these.
    rig.set(marks, "wrong", json!(true));
    let said = &rig.result(marks).failure.as_ref().unwrap().text;
    assert!(said.contains("has a 'y'"), "{said}");
}

#[test]
fn what_no_script_takes_is_said_with_how_one_would() {
    let Some(mut rig) = Rig::new("takes none", &[("double.py", DOUBLE)]) else { return };
    rig.open("hdf5/compounds.h5");
    let key = rig.named("text");
    assert!(offered(&rig, key).is_empty());
    rig.act(Action::DeriveDialog(key.into(), None));
    let written = rig.written();
    let says = "No script here takes texts. One that does says so with TAKES = \"text\".";
    assert!(written.iter().any(|line| line == says), "{written:?}");
    // What a script says it takes is checked.
    for (takes, right) in [
        ("'text'", true),
        ("['records', 'bytes']", true),
        ("'anything'", true),
        ("'words'", false),
        ("[]", false),
        ("3", false),
    ] {
        let text = format!("TAKES = {takes}\n{DOUBLE}");
        std::fs::write(rig.folder.join("timeseries/double.py"), text).unwrap();
        rig.app.want_scripts();
        rig.settle();
        let error = rig.app.post.scripts()[0].error.clone();
        assert_eq!(error.is_none(), right, "{takes}: {error:?}");
        assert!(error.is_none_or(|e| e.text.starts_with("TAKES must be one of 'numbers', ")));
    }
}

#[test]
fn what_is_made_of_values_in_no_unit_is_in_none() {
    let Some(mut rig) = Rig::new("no unit", &post::STANDARD) else { return };
    let key = rig.series(0);
    rig.act(Action::SetUnit(key, Some(Unit::none())));
    for script in ["derivative", "integral"] {
        let id = rig.run(key, &format!("timeseries/Standard Tools/{script}"));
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
        ("i.py", "NAME = str(1)\nraise SystemExit".to_owned(), "SystemExit"),
    ];
    let mut all: Vec<(&str, &str)> = scripts.iter().map(|(n, t, _)| (*n, t.as_str())).collect();
    all.extend([("ok.py", DOUBLE), ("_helper.py", "1 / 0"), ("notes.txt", "no script")]);
    let Some(mut rig) = Rig::new("unusable", &all) else { return };
    let found = rig.app.post.scripts().to_vec();
    let keys: Vec<&str> = found.iter().map(|s| s.key.as_str()).collect();
    let named = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "ok"].map(placed);
    assert_eq!(keys, named);
    for ((name, _, says), script) in scripts.iter().zip(&found) {
        let error = &script.error.as_ref().expect(name).text;
        assert!(error.contains(says), "{name}: {error}");
    }
    assert!(found[9].error.is_none());
    // One of them makes nothing.
    let key = rig.series(0);
    rig.act(Action::AddResult(key.into(), placed("a")));
    assert!(rig.app.post.results.is_empty());
}

#[test]
fn a_script_is_told_what_the_file_says() {
    let says = r#"
NAME = "Told"
def process(series):
    import json
    names = "comment file groups metadata name start_time time_unit unit alias kind"
    told = {k: getattr(series, k) for k in names.split()}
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
    assert_eq!((&first["alias"], &first["kind"]), (&json!(""), &json!("series")));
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
    let Some(mut rig) = Rig::new("again", &post::STANDARD) else { return };
    std::fs::write(rig.folder.join("timeseries/double.py"), DOUBLE).unwrap();
    rig.app.want_scripts();
    rig.settle();
    assert!(
        rig.app.post.script("timeseries/double").is_some(),
        "a script added to the folder is read"
    );
    let key = rig.series(0);
    let (values, time) = rig.given(key);
    let times = |by: f64| values.iter().map(|v| v * by).collect::<Vec<_>>();

    let double = rig.run(key, "double");
    let four = rig.run(rig.result(double).key(), "double");
    let derivative = rig.run(key, "timeseries/Standard Tools/derivative");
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
    std::fs::write(rig.folder.join("timeseries/double.py"), DOUBLE.replace("* by", "* by + 1"))
        .unwrap();
    rig.act(Action::ReloadScripts);
    assert!(close(
        &rig.samples(double).unwrap().0,
        &values.iter().map(|v| v * 5.0 + 1.0).collect::<Vec<_>>()
    ));
    std::fs::remove_file(rig.folder.join("timeseries/double.py")).unwrap();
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
    assert!(rig.samples(double).unwrap_err().contains("no script timeseries/double.py any more"));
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
        rig.app.act(Action::AddResult(key.into(), placed(script)));
        for _ in 0..30 {
            rig.frame();
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    let does = rig.app.python_does().unwrap();
    assert!(does.starts_with("1 of 2 · Forever on "), "{does}");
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
    std::fs::write(rig.folder.join("timeseries/forever.py"), DOUBLE).unwrap();
    rig.act(Action::ReloadScripts);
    assert!(rig.samples(forever).is_ok());
}

/// The next one is not to wait for the user to notice.
#[test]
fn a_script_that_takes_longer_than_its_limit_makes_way_for_the_next() {
    let endless = "NAME = 'Endless'\ndef process(series):\n    while True: pass\n";
    let twice = "NAME = 'Twice'\ndef process(series):\n    return 2 * series.values\n";
    let scripts = [("endless.py", endless), ("twice.py", twice)];
    let Some(mut rig) = Rig::new("limit", &scripts) else { return };
    let post = PostSettings { limit: 1, ..rig.app.settings.post.clone() };
    rig.app.set_settings(Settings { post, ..rig.app.settings.clone() });
    assert!(matches!(rig.app.post.registry, Registry::Loaded(_)), "the scripts are the same");
    let source = rig.series(0);
    for script in ["endless", "twice"] {
        rig.app.act(Action::AddResult(source.into(), format!("timeseries/{script}")));
    }
    rig.settle();
    let [endless, twice] = &rig.app.post.results[..] else { panic!("two results") };
    let failed = endless.failure.as_ref().expect("it was ended");
    assert!(failed.text.starts_with("stopped after 1 s, the time limit"), "{failed:?}");
    assert!(twice.failure.is_none() && twice.handle.is_some(), "{:?}", twice.failure);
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

// --- analyses, highlights and KPIs -----------------------------------------------------------

/// Four seconds of a sine of 5 Hz and an amplitude of 2, a thousand samples a second, whatever it
/// is made of.
const SINE: &str = r#"
import numpy as np
NAME = "Sine"
def process(series):
    time = np.arange(4000) / 1000
    return {"values": 2 * np.sin(2 * np.pi * 5 * time), "time": time, "unit": "m/s2"}
"#;

impl Rig {
    /// What an analysis made: its values, its x, and what it says of itself.
    fn analysis(&self, id: FileId) -> (Vec<f64>, Vec<f64>, &post::Analysis) {
        let (values, x) = self.samples(id).unwrap();
        (values, x, self.result(id).analysis().expect("an analysis"))
    }

    /// Everything Python did since this was asked last.
    fn since(&self, before: &mut post::python::Counted) -> [u64; 3] {
        let now = self.app.post.counted();
        let was = std::mem::replace(before, now);
        [now.starts - was.starts, now.scripts - was.scripts, now.samples - was.samples]
    }
}

#[test]
fn every_standard_tool_of_an_analysis_and_of_highlights_says_what_is_there() {
    let mut scripts = post::STANDARD.to_vec();
    scripts.push(("sine.py", SINE));
    let Some(mut rig) = Rig::new("analyses", &scripts) else { return };
    let source = rig.series(0);
    let sine = rig.run(source, "sine");
    let sine_key = rig.result(sine).key();
    let most = |y: &[f64], x: &[f64]| {
        let i = (0..y.len()).max_by(|&a, &b| y[a].total_cmp(&y[b])).unwrap();
        (x[i], y[i])
    };

    // The amplitude of a sine is its own, whatever the window and the segment.
    let spectrum = rig.run(sine_key, "analysis/Standard Tools/spectrum");
    for (window, segment) in [("Hann", 0.0), ("flat top", 0.0), ("none", 0.0), ("Hann", 1.0)] {
        rig.set(spectrum, "window", json!(window));
        rig.set(spectrum, "segment", json!(segment));
        let (y, x, says) = rig.analysis(spectrum);
        let (at, high) = most(&y, &x);
        assert!((at - 5.0).abs() < 1e-9 && (high - 2.0).abs() < 1e-3, "{window}: {high} at {at}");
        assert_eq!((says.x_label.as_str(), says.label.as_str()), ("Frequency", "Amplitude"));
    }
    let ds = &rig.result(spectrum).dataset;
    assert_eq!((ds.time_bases[0].unit.label(), ds.series[0].unit.label()), ("Hz", "m/s²"));
    // An analysis has no place among the plots over time.
    assert!(!rig.app.pane.model.contains(rig.result(spectrum).key()));
    rig.set(spectrum, "show", json!("power density"));
    let (y, x, says) = rig.analysis(spectrum);
    let step = x[1] - x[0];
    assert!((y.iter().sum::<f64>() * step - 2.0).abs() < 0.05, "the power of the sine is 2");
    assert_eq!(says.log, [false, true]);
    assert!(rig.result(spectrum).dataset.series[0].unit.is_known());

    // Highlights on an analysis, with what one wants to have beside them.
    let peaks = rig.run(rig.result(spectrum).key(), "highlights/Standard Tools/peaks");
    rig.set(peaks, "count", json!(1));
    let marks = rig.result(peaks).highlights();
    assert_eq!((marks.len(), marks[0].label.as_str()), (1, "5 Hz"));
    rig.set(peaks, "label", json!("{at:.1f} {x_unit}, no. {n}"));
    assert_eq!(rig.result(peaks).highlights()[0].label.as_str(), "5.0 Hz, no. 1");

    // A histogram has every sample in one of its bins.
    let histogram = rig.run(sine_key, "analysis/Standard Tools/histogram");
    let (counts, middles, says) = rig.analysis(histogram);
    assert_eq!((counts.len(), counts.iter().sum::<f64>()), (50, 4000.0));
    let Shape::Bins { edges } = &says.shape else { panic!("{says:?}") };
    assert!((edges[0] + 2.0).abs() < 1e-6 && edges.len() == 51 && middles.len() == 50);
    for (show, sum) in [("share", 100.0), ("time", 3.999)] {
        rig.set(histogram, "show", json!(show));
        let sums = rig.analysis(histogram).0.iter().sum::<f64>();
        assert!((sums - sum).abs() < 1e-9, "{show}: {sums}");
    }

    // A heat map is strongest where the sine is.
    let spectrogram = rig.run(sine_key, "analysis/Standard Tools/spectrogram");
    rig.set(spectrogram, "segment", json!(1.0));
    let (z, _, says) = rig.analysis(spectrogram);
    let Shape::Grid { x, y, y_unit, .. } = &says.shape else { panic!("{says:?}") };
    assert_eq!((z.len(), y_unit.label()), (x.len() * y.len(), "Hz"));
    let row = (0..z.len()).max_by(|&a, &b| z[a].total_cmp(&z[b])).unwrap() / x.len();
    assert!(close(&[y[row], x[0]], &[5.0, 0.5]), "{} at {}", y[row], x[0]);

    // Over another series of the file.
    let over = rig.run(source, "analysis/Standard Tools/over_another");
    let error = rig.samples(over).unwrap_err();
    assert_eq!(error, "choose a series for over; no series is called 'speed'");
    let other = rig.series(1);
    let name = rig.app.info(other).unwrap().name.clone();
    rig.set(over, "over", post::channel(other.series, &name));
    let (y, x, says) = rig.analysis(over);
    assert_eq!((y, x), (rig.given(source).0, rig.given(other).0));
    assert_eq!((&says.x_label, &says.shape), (&name.as_str().into(), &Shape::Line));

    let extremes = rig.run(sine_key, "highlights/Standard Tools/extremes");
    let marks = rig.result(extremes).highlights();
    let high = (marks[0].x, marks[0].y);
    assert_eq!((marks.len(), high), (2, (Some(Span::At(0.05)), Some(Span::At(2.0)))));
    assert_eq!(marks[0].label.as_str(), "Max 2 m/s²");
    rig.set(extremes, "mean", json!(true));
    assert_eq!(rig.result(extremes).highlights()[2].x, None);
    let beyond = rig.run(sine_key, "highlights/Standard Tools/beyond_limit");
    let marks = rig.result(beyond).highlights();
    let regions = marks.iter().filter(|m| matches!(m.x, Some(Span::From(a, b)) if a < b)).count();
    assert_eq!((marks[0].y, regions), (Some(Span::At(1.0)), 20), "one for each turn");
    rig.set(beyond, "pause", json!(0.2));
    assert_eq!(rig.result(beyond).highlights().len(), 2, "all of them are one");
    let gaps = rig.run(sine_key, "highlights/Standard Tools/gaps");
    assert!(rig.result(gaps).failure.is_none() && rig.result(gaps).highlights().is_empty());
    assert!(rig.app.post.script("highlights/Standard Tools/gaps").is_some_and(|s| s.attach));
}

const MANY: &str = r#"
NAME = "Many"
SETTINGS = {"n": 10_000, "fail": False}

def process(series, n, fail):
    if fail:
        raise ValueError("no luck")
    named = [{"x": 1.5, "y": 2.0, "label": "First", "note": "It is\nthe first"}, {"x": [1, 2]}]
    return named + [{"x": i / 100, "label": f"No. {i}"} for i in range(n - 2)]
"#;

#[test]
fn the_panel_says_of_highlights_what_they_are_and_no_more() {
    let Some(mut rig) = Rig::new("panel", &[("highlights/many.py", MANY)]) else { return };
    let key = rig.series(0);
    let id = rig.run(key, "highlights/many");
    let marks = rig.result(id).key();
    rig.act(Action::Select(Selection::Series(marks)));
    let written = rig.written();
    let has = |written: &[String], text: &str| written.iter().any(|line| line == text);
    for text in ["Information", "Name", "Alias", "File", "Made from", "Found", "10000"] {
        assert!(has(&written, text), "{text}: {written:?}");
    }
    assert!(has(&written, "Highlights (10000)") && has(&written, "Post Processing"));
    // No unit, nothing to move or convert, no samples and no time of its own.
    let not = ["Transform Data", "Unit", "UCUM", "Type", "Samples", "Statistics", "Time", "Issues"];
    for text in not {
        assert!(!has(&written, text), "{text}: {written:?}");
    }
    assert!(rig.app.inspector.transform.is_none() && rig.app.inspector.convert.is_none());
    // The list says where each is, in the unit of the series, and only draws those in sight.
    let (row, list) = rig.app.inspector.highlights.unwrap();
    assert_eq!(list, None, "it is folded at first");
    rig.click(row.center());
    assert!(rig.app.inspector.highlights.unwrap().1.is_some());
    let unit = units::shown(rig.app.unit_of(key).label());
    let written = rig.written();
    let value = format!("2 {unit}");
    for text in ["1.5 s", value.as_str(), "1 s … 2 s", "First · It is the first", "No. 0"] {
        assert!(has(&written, text), "{text}: {written:?}");
    }
    assert!(!has(&written, "No. 500"), "{written:?}");
    // As it is drawn: moved with the series and in the unit that is in.
    rig.act(Action::SetTransform(key, Transform { shift: 10.0, offset: 0.0, scale: 3.0 }));
    let (written, value) = (rig.written(), format!("6 {unit}"));
    assert!(has(&written, "11.5 s") && has(&written, &value), "{written:?}");

    // Nothing else sets on them what they do not have.
    rig.act(Action::SetTransform(marks, Transform { shift: 1.0, offset: 1.0, scale: 2.0 }));
    rig.act(Action::SetUnit(marks, Some(Unit::from_raw("m"))));
    let convert = units::UnitConvert { enabled: true, pick: units::UnitPick::default() };
    rig.act(Action::SetConvert(marks, convert));
    assert!(rig.app.transform(marks).is_identity());
    assert!(rig.app.unit_overrides.is_empty() && rig.app.unit_picks.is_empty());

    // Why there are none is said there as well.
    rig.set(id, "fail", json!(true));
    let written = rig.written();
    assert!(has(&written, "Issues") && has(&written, "The script failed"), "{written:?}");
    assert!(rig.app.inspector.highlights.is_none());
    rig.set(id, "fail", json!(false));
    rig.set(id, "n", json!(2));
    assert!(has(&rig.written(), "Highlights (2)"));
}

#[test]
fn what_an_analysis_or_highlights_return_wrongly_is_said() {
    let analysis = [
        ("series.values", "returned ndarray: an analysis returns {'x', 'y'}"),
        ("{'x': [1, 2]}", "returned no 'y'"),
        ("{'x': [1, 2], 'y': [1]}", "2 values of 'x' and 1 of 'y'"),
        ("{'x': [np.nan], 'y': [1]}", "none of the values of 'x' is finite"),
        ("{'x': [1], 'y': [1j]}", "are complex"),
        ("{'x': [1], 'y': [1], 'colour': 'red'}", "'colour', which is not one of 'x', 'y'"),
        ("{'x': [1], 'y': [1], 'x_scale': 'dB'}", "'x_scale' must be 'linear' or 'log'"),
        ("{'x': [1], 'y': [1], 'x_unit': 3}", "'x_unit' must be a string"),
        ("{'edges': [0, 1], 'counts': [1, 2]}", "one edge more than counts"),
        ("{'edges': [0, 2, 2], 'counts': [1, 2]}", "must rise, and do not from 2 to 2 at 2"),
        ("{'x': [1, 2], 'y': [1, 2, 3], 'z': np.ones((2, 3))}", ", (3, 2): return z.T"),
        ("{'x': [1, 2], 'y': [1, 2, 3], 'z': [1, 2]}", "two dimensions"),
        ("{'x': [], 'y': [], 'z': np.ones((0, 0))}", "no cells"),
    ];
    let highlights = [
        ("None", "returned nothing"),
        ("{'x': 1}", "returned a dict: a highlight script returns a list"),
        ("[3]", "highlight 0 is 3"),
        ("[{'x': 1}, {'label': 'a'}]", "highlight 1 has neither 'x' nor 'y'"),
        ("[{'x': (1, 2, 3)}]", "a number, or two from which to which"),
        ("[{'x': np.nan}]", "'x' must be finite"),
        ("[{'x': 'soon'}]", "must be a number, not 'soon'"),
        ("[{'x': (1, 2), 'y': 1}]", "both numbers, or both two"),
        (
            "[{'x': 1, 'colour': 1}]",
            "'colour', which is not one of 'x', 'y', 'label', 'note', 'color'",
        ),
        (
            "[{'x': 1, 'color': 'rosy'}]",
            "highlight 0: there is no color 'rosy'. There are Teal, Green",
        ),
        ("[{'x': 1, 'color': '#12345'}]", "any other as '#RRGGBB'"),
        ("[{'x': 1}, {'x': 1, 'color': 1.5}]", "highlight 1: 'color' is a whole number, the name"),
        ("[{'x': 1, 'color': True}]", "and not True"),
        ("[{'x': 1, 'color': (1, 2)}]", "three whole numbers from 0 to 255, or three decimals"),
        ("[{'x': 1, 'color': (0, 256, 0)}]", "and not (0, 256, 0)"),
        ("[{'x': 1, 'color': (0.5, 1.2, 0)}]", "and not (0.5, 1.2, 0)"),
        ("[{'x': i} for i in range(10_001)]", "10001 highlights"),
    ];
    let text = |returned: &str| {
        format!("import numpy as np\nNAME = 'Wrong'\ndef process(series):\n    return {returned}\n")
    };
    let all = analysis.iter().map(|w| ("analysis", w));
    let all: Vec<_> = all.chain(highlights.iter().map(|w| ("highlights", w))).collect();
    let mut scripts: Vec<(String, String)> = Vec::new();
    for (i, (folder, (returned, _))) in all.iter().enumerate() {
        scripts.push((format!("{folder}/wrong_{i}.py"), text(returned)));
    }
    // One in the wrong folder.
    scripts.push(("timeseries/spectrum.py".into(), text("{'x': [1], 'y': [1]}")));
    let refs: Vec<(&str, &str)> = scripts.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
    let Some(mut rig) = Rig::new("wrong analyses", &refs) else { return };
    let key = rig.series(0);
    for (i, (folder, (returned, says))) in all.iter().enumerate() {
        let id = rig.run(key, &format!("{folder}/wrong_{i}"));
        let error = rig.samples(id).expect_err(returned);
        assert!(error.contains(says), "{returned}: {error}");
    }
    let id = rig.run(key, "spectrum");
    assert!(rig.samples(id).unwrap_err().contains("belongs in the folder analysis"));
}

#[test]
fn what_a_script_says_of_itself_is_checked() {
    let of = |more: &str| format!("NAME = 'x'\n{more}\ndef process(series): pass\n");
    let scripts = [
        (
            "analysis/a.py",
            of("INPUT = 'files'"),
            "INPUT must be one of 'series', 'group', 'file', 'group or file', 'series, group or file'",
        ),
        ("timeseries/b.py", of("INPUT = 'any'"), "a time series script cannot be of what an analysis"),
        ("analysis/c.py", of("ATTACH = 'time'"), "only for highlights"),
        ("highlights/d.py", of("ATTACH = 'x'"), "ATTACH = \"time\" is all there is"),
        ("analysis/e.py", of("SETTINGS = {'dataset': 1}"), "'dataset' is the file"),
    ];
    let mut all: Vec<(&str, &str)> = scripts.iter().map(|(n, t, _)| (*n, t.as_str())).collect();
    // What the text alone does not say is asked of the script itself.
    let odd =
        "import math\nNAME = 'Od' + 'd'\nLIMIT = 2 * math.sqrt(4)\nSETTINGS = {'limit': LIMIT}\n\
               def process(series, limit): return series.values * limit\n";
    let plain = "\"\"\"Said first.\n\nAnd more.\"\"\"\nfrom multi_viewer import Channel\n\
                 import multi_viewer as mv\nNAME = 'Plain'\n\
                 SETTINGS = {'a': Channel('sp*'), 'b': mv.Channel(), 'n': -1, 'c': ('x', 'y')}\n\
                 def process(series, a: 'Series', b, n=2, *, c, dataset): pass\n";
    all.extend([("odd.py", odd), ("kpi/plain.py", plain), ("kpi/README.md", "")]);
    let Some(rig) = Rig::new("says", &all) else { return };
    for (name, _, says) in &scripts {
        let script = rig.app.post.script(name.trim_end_matches(".py")).expect(name);
        let error = &script.error.as_ref().expect(name).text;
        assert!(error.contains(says), "{name}: {error}");
    }
    let odd = rig.app.post.script("timeseries/odd").unwrap().clone();
    assert_eq!((odd.name.as_str(), odd.settings[0].default.as_f64()), ("Odd", Some(4.0)));
    let plain = rig.app.post.script("kpi/plain").unwrap().clone();
    assert_eq!((plain.error, plain.description.as_str()), (None, "Said first."));
    assert!(plain.dataset && plain.kind == ScriptKind::Kpi);
    let kinds: Vec<_> = plain.settings.iter().map(|s| s.kind.clone()).collect();
    let channel = |find: &str| post::Kind::Channel(find.into());
    let choice = post::Kind::Choice(vec!["x".into(), "y".into()]);
    assert_eq!(kinds, [channel("sp*"), channel(""), post::Kind::Int, choice]);
}

/// The app in a language, with everything made that this asks for.
fn speak(rig: &mut Rig, lang: Lang) {
    let mut settings = rig.app.settings.clone();
    settings.locale.language = Pick::Of(lang);
    rig.app.set_settings(settings);
    rig.settle();
}

#[test]
fn every_standard_tool_says_in_german_all_that_it_says() {
    let Some(mut rig) = Rig::new("german examples", &post::STANDARD) else { return };
    speak(&mut rig, Lang::GERMAN);
    let scripts = rig.app.post.scripts().to_vec();
    assert_eq!(scripts.len(), 27);
    for s in &scripts {
        let mut all = vec![&s.title, &s.description];
        all.extend((!s.notes.is_empty()).then_some(&s.notes));
        for setting in s.settings.iter() {
            // What it is for is what somebody goes by who sets it, and the AI as well.
            assert!(!setting.description.is_empty(), "{}: {}", s.key, setting.name);
            all.extend([&setting.title, &setting.description]);
            if let post::Kind::Choice(choices) = &setting.kind {
                all.extend(choices);
            }
        }
        for text in all {
            assert!(text.translated().is_some(), "{}: {:?}", s.key, text.original());
        }
    }
    // Under both names it is found, and it is what it is called in the menus.
    let mean = rig.app.post.script("timeseries/Standard Tools/moving_window").unwrap();
    assert_eq!((&*mean.name, mean.name.original()), ("Gleitendes Fenster", "Moving window"));
}

#[test]
fn what_a_script_made_is_called_as_the_language_has_it() {
    use multi_viewer::names::Named;
    let named = r#"
NAME = "Named"
SETTINGS = {"way": ["up", "down"], "n": 1}
def process(series, way, n):
    return {"values": series.values * n, "alias": "Going %s" % way}
TRANSLATIONS = {
    "de": {
        "name": "Benannt",
        "settings": {"way": {"name": "Richtung", "choices": {"up": "aufwärts"}}},
        "results": {"Going up": "Aufwärts", "Going {}": "Richtung {}"},
    },
}
"#;
    let mut all = post::STANDARD.to_vec();
    all.push(("timeseries/named.py", named));
    let Some(mut rig) = Rig::new("german results", &all) else { return };
    let key = rig.series(0);
    let ids = [
        "named",
        "analysis/Standard Tools/spectrum",
        "highlights/Standard Tools/extremes",
        "kpi/Standard Tools/statistics",
    ]
    .map(|script| rig.run(key, script));
    let [line, spectrum, marks, kpis] = ids;
    let of = Named::Series(rig.result(line).key());
    let stamps = |rig: &Rig| ids.map(|id| rig.result(id).handle.clone().map(|h| Arc::as_ptr(&h)));
    let seen = |rig: &Rig| {
        let along = rig.app.x_axis(rig.result(spectrum).key());
        let first = rig.result(marks).highlights()[0].label.to_string();
        let kpis: Vec<_> =
            rig.result(kpis).kpis().unwrap().iter().map(|k| k.name.to_string()).collect();
        let file = &rig.result(line).dataset.series[0].name;
        let after = file.split(" › ").last().unwrap().to_owned();
        (after, along.name(), first.split(' ').next().unwrap().to_owned(), kpis[3].clone())
    };
    let texts = |a: &str, b: &str, c: &str, d: &str| (a.into(), b.into(), c.into(), d.into());
    let english = texts("Named", "Frequency [Hz]", "Max", "Standard deviation");
    let german = texts("Benannt", "Frequenz [Hz]", "Max.", "Standardabweichung");
    let made = stamps(&rig);
    assert_eq!((seen(&rig), rig.app.aliases.of(of)), (english.clone(), Some("Going up")));
    speak(&mut rig, Lang::GERMAN);
    assert_eq!((seen(&rig), rig.app.aliases.of(of)), (german, Some("Aufwärts")));
    // What is set is what the script knows.
    rig.set(line, "way", json!("down"));
    assert_eq!(rig.app.aliases.of(of), Some("Richtung down"));
    assert_eq!(rig.result(line).label(), "Benannt (Richtung = down)");
    rig.set(line, "way", json!("up"));
    rig.act(Action::SetAlias(of, "Mine".into()));
    speak(&mut rig, Lang::ENGLISH);
    // Nothing was run again for a language, and the user's name stays.
    assert_eq!((seen(&rig), rig.app.aliases.of(of)), (english, Some("Mine")));
    assert_eq!(stamps(&rig)[1..], made[1..]);
}

#[test]
fn what_is_wrong_with_translations_is_said() {
    let of = |says: &str| {
        format!(
            "NAME = 'x'\nSETTINGS = {{'way': ['up', 'down'], 'n': 1}}\nTRANSLATIONS = {says}\n\
             def process(series, way, n): return series.values\n"
        )
    };
    let wrong = [
        ("a", "['de']", "TRANSLATIONS must be a dict of languages"),
        ("b", "{1: {}}", "TRANSLATIONS: 1 is no language"),
        ("c", "{'de': 'Name'}", "TRANSLATIONS['de'] must be a dict"),
        ("d", "{'de': {'title': 'X'}}", "TRANSLATIONS['de']: there is no entry 'title'"),
        ("e", "{'de': {'name': 3}}", "TRANSLATIONS['de']['name'] must be a string"),
        ("f", "{'de': {'settings': {'m': 'M'}}}", "['settings']: there is no setting 'm'"),
        (
            "g",
            "{'de': {'settings': {'way': {'choices': {'left': 'links'}}}}}",
            "['way']['choices']: there is no choice 'left': there is 'up', 'down'",
        ),
        ("h", "{'de': {'settings': {'n': {'choices': {'1': 'eins'}}}}}", "there is no choice '1'"),
        ("i", "{'de': {'results': {'Below {}': 'Unter'}}}", "has not as many {} in it"),
    ];
    let right = [
        ("j", "{}", ("x", "Way")),
        ("k", "{'de': {}, 'fr': {'name': 'Nom'}}", ("x", "Way")),
        ("l", "{'de': {'settings': {'way': 'Richtung'}}}", ("x", "Richtung")),
        ("m", "{'de-CH': {'name': 'Ixe'}}", ("Ixe", "Way")),
        ("n", "dict(de=dict(name='Ix'))", ("Ix", "Way")),
    ];
    let every = wrong.iter().map(|w| (w.0, w.1)).chain(right.iter().map(|r| (r.0, r.1)));
    let written: Vec<(String, String)> =
        every.map(|(name, says)| (format!("timeseries/{name}.py"), of(says))).collect();
    let all: Vec<(&str, &str)> = written.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
    let Some(mut rig) = Rig::new("wrong translations", &all) else { return };
    speak(&mut rig, Lang::GERMAN);
    let script = |name: &str| rig.app.post.script(&format!("timeseries/{name}")).unwrap();
    for (name, says, why) in wrong {
        let error = &script(name).error.as_ref().expect(says).text;
        assert!(error.contains(why), "{says}: {error}");
    }
    for (name, says, (title, way)) in right {
        let s = script(name);
        assert_eq!(s.error, None, "{says}");
        assert_eq!((&*s.name, &*s.settings[0].title), (title, way), "{says}");
    }
}

#[test]
fn a_kpi_script_s_numbers_are_checked() {
    let there = "{'Most': (3, 'km/h'), 'Count': 7, 'Not there': None}";
    let wrong = [
        ("3", "returned int: a KPI script returns {name: number}"),
        ("{'a': 'b'}", "the KPI 'a' must be a number"),
        ("{'a': (1, 2)}", "the unit of 'a' must be a string"),
        ("{3: 1}", "3 cannot be the name of a KPI"),
        ("{'a': float('inf')}", "must be finite"),
    ];
    let returned = [there].into_iter().chain(wrong.iter().map(|(text, _)| *text));
    let text = |text: &str| format!("NAME = 'K'\ndef process(series): return {text}\n");
    let texts: Vec<_> =
        returned.enumerate().map(|(n, t)| (format!("kpi/k{n}.py"), text(t))).collect();
    let all: Vec<(&str, &str)> = texts.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
    let Some(mut rig) = Rig::new("kpi", &all) else { return };
    let key = rig.series(0);
    let id = rig.run(key, "kpi/k0");
    let found = [("Most", Some(3.0), "km/h"), ("Count", Some(7.0), ""), ("Not there", None, "")];
    assert_eq!(rig.kpis(id), Ok(found.to_vec()));
    // It is no series, and nothing is made of it.
    let made = rig.result(id).key();
    assert!(!rig.app.can_process(made) && rig.app.scripts_for(made).is_empty());
    for (n, (returned, says)) in wrong.iter().enumerate() {
        let id = rig.run(key, &format!("kpi/k{}", n + 1));
        let error = rig.kpis(id).unwrap_err();
        assert!(error.contains(says), "{returned}: {error}");
    }
}

/// What it was given, in numbers.
const GIVEN: &str = r#"
NAME = "Given"
INPUT = "%"

def process(given):
    series = given.find("*") if "%" != "series" else [given]
    return {"Series": len(series), "Samples": sum(len(s.values) for s in series if s.is_number)}
"#;

#[test]
fn kpis_are_of_a_series_a_group_or_a_file() {
    let given = ["series", "group", "file"].map(|of| GIVEN.replace('%', of));
    let within = "NAME = 'Within'\nINPUT = 'group'\ndef process(group, dataset):\n    \
                  return {'Groups': len(group.groups), 'Direct': len(group.series),\n            \
                  'All': len(dataset.series), 'Odd': len(group['odd'].values),\n            \
                  'Missing': int('nothing' in group)}\n";
    let wrong = "NAME = 'Wrong'\nINPUT = 'any'\ndef process(series): return {}\n";
    let old = "NAME = 'Old'\ndef process(dataset): return {}\n";
    let all = [
        ("kpi/series.py", given[0].as_str()),
        ("kpi/group.py", &given[1]),
        ("kpi/file.py", &given[2]),
        ("kpi/within.py", within),
        ("kpi/wrong.py", wrong),
        ("kpi/old.py", old),
    ];
    let Some(mut rig) = Rig::new("kpi of", &all) else { return };
    for (key, says) in
        [("kpi/wrong", "cannot be of what an analysis made"), ("kpi/old", "INPUT = \"file\"")]
    {
        let error = &rig.app.post.script(key).unwrap().error.as_ref().expect(key).text;
        assert!(error.contains(says), "{key}: {error}");
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    rig.file = rig.app.open(root.join("testdata/generated/hdf5/runs.h5"));
    rig.settle();
    let ds = rig.app.dataset(rig.file).unwrap().clone();
    let run = ds.groups.iter().find(|g| g.name == "run_1").unwrap();
    let engine = ds.groups.iter().find(|g| g.parent == Some(run.id)).unwrap();
    let odd = ds.series.iter().find(|s| s.name == "odd" && s.group == Some(engine.id)).unwrap();
    let of_run = MadeOf::Group(rig.file, run.id);
    let names = |rig: &Rig, of: MadeOf| -> Vec<String> {
        rig.app.scripts_for(of).iter().map(|s| s.name.to_string()).collect()
    };
    let key = SeriesKey { file: rig.file, series: odd.id };
    assert_eq!(names(&rig, of_run), ["Given", "Within"]);
    assert_eq!(names(&rig, MadeOf::File(rig.file)), ["Given"]);
    // What cannot be used is listed with those of a series, to say why.
    assert!(names(&rig, key.into()).contains(&"Given".to_owned()));

    let id = rig.run(key, "kpi/series");
    assert_eq!(rig.kpis(id).unwrap()[1], ("Samples", Some(odd.len as f64), ""));
    // All that is in the group, also what is in another one within it.
    let above = |g: tsmodel::GroupId| ds.group(g).and_then(|g| g.parent);
    let within = |s: &&tsmodel::SeriesInfo| {
        std::iter::successors(s.group, |g| above(*g)).any(|g| g == run.id)
    };
    let there = ds.series.iter().filter(within).count();
    let id = rig.run(of_run, "kpi/group");
    assert_eq!(rig.kpis(id).unwrap()[0], ("Series", Some(there as f64), ""));
    assert_eq!(rig.result(id).dataset.series[0].name, "run_1 › Given");
    let id = rig.run(MadeOf::Group(rig.file, run.id), "kpi/within");
    let groups = ds.groups.iter().filter(|g| g.parent == Some(run.id)).count();
    let direct = ds.series.iter().filter(|s| s.group == Some(run.id)).count();
    let values: Vec<f64> = rig.kpis(id).unwrap().iter().filter_map(|k| k.1).collect();
    assert_eq!(values, [groups, direct, ds.series.len(), odd.len as usize, 0].map(|n| n as f64));
    let id = rig.run(MadeOf::File(rig.file), "kpi/file");
    assert_eq!(rig.kpis(id).unwrap()[0], ("Series", Some(ds.series.len() as f64), ""));
    // A script of one is not run on the other.
    let before = rig.app.post.results.len();
    rig.act(Action::AddResult(of_run, "kpi/series".into()));
    rig.act(Action::AddResult(key.into(), "kpi/file".into()));
    assert_eq!(rig.app.post.results.len(), before);
    // The file takes all of them with it.
    rig.act(Action::CloseFile(rig.file));
    assert!(rig.app.post.results.is_empty());
}

/// The scripts that a page of the guide has, by the names it gives them.
fn written_in(page: &str) -> Vec<(String, String)> {
    let blocks = page.split("```python\n").skip(1).map(|b| b.split("```").next().unwrap());
    let named = |block: &str| {
        let name = block.lines().next()?.strip_prefix("# ")?.to_owned();
        name.ends_with(".py").then(|| (name, block.to_owned()))
    };
    blocks.filter_map(named).collect()
}

#[test]
fn every_script_in_the_guide_runs() {
    let pages = post::STANDARD.iter().filter(|(name, _)| name.ends_with(".md"));
    let written: Vec<(String, String)> = pages.flat_map(|(_, page)| written_in(page)).collect();
    assert_eq!(written.len(), 18);
    let all: Vec<(&str, &str)> = written.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
    let Some(mut rig) = Rig::new("guide", &all) else { return };
    // A file with several series that have something to do with one another.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    rig.file = rig.app.open(root.join("testdata/generated/geo/decimal_degrees.mf4"));
    rig.settle();
    let handle = rig.app.handle_of(rig.file).unwrap();
    let ds = handle.dataset();
    let speed = ds.series.iter().find(|s| s.name == "VehicleSpeed").unwrap().id;
    let speed = SeriesKey { file: rig.file, series: speed };
    let group = ds.series(speed.series).unwrap().group.unwrap();
    for (name, _) in &all {
        let key = name.trim_end_matches(".py");
        let script = rig.app.post.script(key).expect(key).clone();
        assert_eq!(script.error, None, "{name}");
        assert!(!script.description.is_empty(), "{name}");
        let source = match script.input {
            Input::File | Input::GroupOrFile => MadeOf::File(rig.file),
            Input::Group => MadeOf::Group(rig.file, group),
            _ => speed.into(),
        };
        let made = rig.run(source, key);
        if key == "highlights/standstill" {
            // It stands still only for a moment.
            rig.set(made, "at_least", json!(0.0));
        }
        let d = rig.result(made);
        assert!(d.failure.is_none() && !d.busy(), "{name}: {:?}", d.failure);
        if script.kind == ScriptKind::Kpi {
            assert!(d.kpis().is_some_and(|all| !all.is_empty()), "{name} found nothing");
        }
        if script.kind == ScriptKind::Highlight {
            assert!(!d.highlights().is_empty(), "{name} found nothing");
        }
    }
}

#[test]
fn a_script_reads_of_the_file_only_what_it_looks_at() {
    let looks = r#"
import json
NAME = "Looks"
def process(series, dataset):
    other = dataset.series[1]
    told = {
        "name": dataset.name, "count": len(dataset), "has": other.name in dataset,
        "found": [s.name for s in dataset.find(other.name[:3] + "*")],
        "unit": dataset[other.name].unit, "alias": other.alias, "groups": len(dataset.groups),
        "at": other.at([other.time[2], -1e9]).tolist(), "third": other.values[2],
        "nearest": other.at([other.time[2] * 1.0001], "nearest").tolist(),
        "missing": None,
    }
    told["at"] = [None if v != v else v for v in told["at"]]
    try:
        dataset["no such series"]
    except KeyError as e:
        told["missing"] = str(e)
    raise ValueError(json.dumps(told))
"#;
    let names = "NAME = 'Names'\nSETTINGS = {'n': 1}\ndef process(series, dataset, n):\n    \
                 return [len(dataset.series) * n] * len(series.values)\n";
    let Some(mut rig) = Rig::new("looks", &[("looks.py", looks), ("names.py", names)]) else {
        return;
    };
    let (key, other) = (rig.series(0), rig.series(1));
    rig.act(Action::SetAlias(multi_viewer::names::Named::Series(other), "Mine".into()));
    rig.act(Action::SetUnit(other, Some(Unit::from_raw("km/h"))));
    let mut counted = rig.app.post.counted();
    let id = rig.run(key, "looks");
    // The one it looked at, and not its own.
    assert_eq!(rig.since(&mut counted), [0, 1, 1]);
    let error = rig.samples(id).unwrap_err();
    let told: Value = serde_json::from_str(error.strip_prefix("ValueError: ").unwrap()).unwrap();
    let info = rig.app.info(other).unwrap();
    let ds = rig.app.dataset(rig.file).unwrap();
    assert_eq!((&told["name"], &told["has"]), (&json!("int16_sine_ramp.rsp"), &json!(true)));
    assert_eq!(told["count"], json!(ds.series.len()));
    assert!(told["found"].as_array().unwrap().contains(&json!(info.name)));
    assert_eq!((&told["unit"], &told["alias"]), (&json!("km/h"), &json!("Mine")));
    let third = rig.given(other).0[2];
    assert_eq!(told["at"], json!([third, null]));
    assert_eq!((&told["third"], &told["nearest"]), (&json!(third), &json!([third])));
    assert!(told["missing"].as_str().unwrap().contains("no series called 'no such series'"));

    // It may have looked at any of them: another time or unit in the file makes it again.
    let id = rig.run(key, "names");
    rig.samples(id).unwrap();
    rig.act(Action::RemoveResult(rig.app.post.results[0].id));
    let _ = rig.since(&mut counted);
    rig.act(Action::SetUnit(other, None));
    assert_eq!(rig.since(&mut counted)[1], 1);
}

#[test]
fn what_a_file_keeps_beside_its_series_is_read_when_a_script_wants_it() {
    let Some(mut rig) = Rig::new("attributes", &[]) else { return };
    let script = r#"
import json
NAME = "Attributes"
def process(series, dataset):
    raise ValueError(json.dumps({
        "own": series.metadata, "groups": [[g.name, g.path, g.metadata] for g in dataset.groups],
        "in": [[s.name for s in g.series] for g in dataset.groups],
        "parents": [g.parent.name if g.parent else None for g in dataset.groups],
        "file": dataset.metadata, "format": dataset.format,
    }))
"#;
    std::fs::write(rig.folder.join("timeseries/attributes.py"), script).unwrap();
    rig.app.want_scripts();
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated");
    let file = rig.app.open(data.join("hdf5/runs.h5"));
    rig.settle();
    let ds = rig.app.dataset(file).unwrap().clone();
    let handle = rig.app.handle_of(file).unwrap();
    let kept = |id| handle.metadata(tsmodel::Item::Series(id)).unwrap().unwrap_or_default();
    let s = ds.series.iter().find(|s| s.dtype.is_plottable() && !kept(s.id).is_empty());
    let s = s.expect("a series with attributes of its own");
    let id = rig.run(SeriesKey { file, series: s.id }, "attributes");
    let error = rig.samples(id).unwrap_err();
    let told: Value = serde_json::from_str(error.strip_prefix("ValueError: ").unwrap()).unwrap();
    for name in kept(s.id).keys() {
        assert!(told["own"].get(name).is_some(), "{name} is not in {}", told["own"]);
    }
    let groups = told["groups"].as_array().unwrap();
    assert_eq!((groups.len(), &told["format"]), (ds.groups.len(), &json!(ds.origin.format)));
    let s = ds.series.iter().find(|s| s.group.is_some()).expect("a series in a group");
    let within = s.group.unwrap().0 as usize;
    assert!(told["in"][within].as_array().unwrap().contains(&json!(s.name)));
    for (g, parent) in ds.groups.iter().zip(told["parents"].as_array().unwrap()) {
        let name = g.parent.map(|p| ds.group(p).unwrap().name.clone());
        assert_eq!(*parent, json!(name));
    }
}

#[test]
fn a_setting_can_be_another_series_of_the_file() {
    let Some(rig) = Rig::new("channel names", &[]) else { return };
    let (own, other) = (rig.series(0), rig.series(1));
    let name = rig.app.info(other).unwrap().name.clone();
    drop(rig);
    let minus = format!(
        "from multi_viewer import Channel\nNAME = 'Minus'\nSETTINGS = {{'other': Channel({name:?})}}\n\
         def process(series, other):\n    return series.values - other.at(series.time)\n"
    );
    let mut rig = Rig::new("channel", &[("minus.py", &minus)]).expect("a Python, as before");
    let id = rig.run(own, "minus");
    let (a, b) = (rig.given(own).0, rig.given(other).0);
    let difference = |k: f64| a.iter().zip(&b).map(|(a, b)| a - k * b).collect::<Vec<_>>();
    assert!(close(&rig.samples(id).unwrap().0, &difference(1.0)));
    assert_eq!(rig.result(id).label(), format!("Minus (other = {name})"));
    // Itself is none of the others: what the search finds first is.
    let back = rig.run(other, "minus");
    assert!(rig.samples(back).unwrap_err().starts_with("choose a series for other"));
    rig.set(back, "other", post::channel(own.series, "own"));
    assert!(rig.samples(back).is_ok());
    // It is made again when that series is another.
    let tb = rig.app.info(other).unwrap().time_base;
    let mut counted = rig.app.post.counted();
    rig.act(Action::SetTime(rig.file, tb, TimeOverride::Uniform { start: 1e6, step: 1.0 }));
    assert!(rig.since(&mut counted)[1] >= 1);
    if rig.app.info(own).unwrap().time_base != tb {
        assert!(rig.samples(id).unwrap().0.iter().all(|v| v.is_nan()), "never at the same time");
    }
    // Back to the defaults is back to what was searched for.
    rig.act(Action::SetResult(back, None));
    assert!(rig.samples(back).is_err() && rig.result(back).settings.is_empty());
}

#[test]
fn an_analysis_can_be_of_the_times_that_are_shown() {
    let ends = r#"
NAME = "Ends"
def process(series):
    return {"x": [0, 1], "y": [series.time[0], series.time[-1]]}
"#;
    let marks = r#"
NAME = "Marks"
def process(series):
    return [{"x": t, "label": "here"} for t in series.time[::100]]
"#;
    let scripts =
        [("analysis/ends.py", ends), ("double.py", DOUBLE), ("highlights/marks.py", marks)];
    let Some(mut rig) = Rig::new("window", &scripts) else { return };
    let key = rig.series(0);
    let time = rig.given(key).1;
    let (first, last) = (time[0], time[time.len() - 1]);
    rig.act(Action::Plot(key));
    let id = rig.run(key, "analysis/ends");
    assert_eq!(rig.samples(id).unwrap().0, [first, last]);
    let mut counted = rig.app.post.counted();
    let quarter = (last - first) / 4.0;
    let window = [first + quarter, last - quarter];
    (rig.app.pane.x_view, rig.app.pane.x_follow) = (Some(window), false);
    rig.settle();
    assert_eq!(rig.since(&mut counted), [0, 0, 0], "it is of all of them");
    rig.act(Action::SetRange(id, Range::Window));
    let within = |y: &[f64]| y[0] >= window[0] && y[1] <= window[1] && y[1] > y[0];
    let y = rig.samples(id).unwrap().0;
    assert!(within(&y), "{y:?} in {window:?}, shown {:?}", rig.app.pane.x_view);
    assert_eq!(rig.result(id).label(), "Ends (time window)");
    let _ = rig.since(&mut counted);
    // While it is dragged nothing is made; once it stays, one is.
    for i in 1..=5 {
        rig.app.pane.x_view =
            Some([first + quarter, last - quarter - f64::from(i) * quarter / 10.0]);
        rig.frame();
    }
    assert_eq!(rig.since(&mut counted), [0, 0, 0]);
    rig.settle();
    assert_eq!(rig.since(&mut counted), [0, 1, 0], "and Python has the samples already");
    assert!(rig.samples(id).unwrap().0[1] <= last - 1.5 * quarter);
    // The plot moved by a shift: the same window shows other samples.
    let shift = multi_viewer::app::Transform { shift: quarter, ..Default::default() };
    rig.act(Action::SetTransform(key, shift));
    let y = rig.samples(id).unwrap().0;
    assert!(y[0] < first + 0.1 * quarter + 1e-9 && y[1] <= last - 2.5 * quarter, "{y:?}");
    // Times of its own stay what they are, whatever the plots show.
    rig.act(Action::SetTransform(key, Default::default()));
    let own = [first + 0.5 * quarter, first + 1.5 * quarter];
    rig.act(Action::SetRange(id, Range::Times(own)));
    let of_own = |y: &[f64]| y[0] >= own[0] && y[1] <= own[1] && y[1] - y[0] > 0.9 * quarter;
    let y = rig.samples(id).unwrap().0;
    assert!(of_own(&y), "{y:?} in {own:?}");
    let label = rig.result(id).label();
    assert!(label.starts_with("Ends (") && label.contains(" – "), "{label}");
    let _ = rig.since(&mut counted);
    rig.app.pane.x_view = Some([first + 2.0 * quarter, last]);
    rig.settle();
    assert_eq!(rig.since(&mut counted), [0, 0, 0], "nothing is made again");
    assert_eq!(rig.samples(id).unwrap().0, y);
    // So are highlights, and time series are not.
    let marks = rig.run(key, "highlights/marks");
    let count = |rig: &Rig| rig.result(marks).highlights().len();
    let whole = count(&rig);
    rig.act(Action::SetRange(marks, Range::Times(own)));
    assert!(rig.result(marks).failure.is_none() && (1..whole).contains(&count(&rig)));
    let double = rig.run(key, "double");
    rig.act(Action::SetRange(double, Range::Window));
    assert_eq!(rig.result(double).range, Range::Whole);
}

#[test]
fn only_what_a_change_concerns_is_done_again() {
    let helped = |name: &str| {
        format!(
            "import _factor\nNAME = {name:?}\nSETTINGS = {{'by': 1.0}}\n\
             def process(series, by):\n    return series.values * by * _factor.FACTOR\n"
        )
    };
    let (a, b) = (helped("A"), helped("B"));
    // Beside the scripts of a kind, and for all of them.
    let scripts = [
        ("a.py", a.as_str()),
        ("analysis/_factor.py", "FACTOR = 1 / 0\n"),
        ("double.py", DOUBLE),
        ("_unused.py", "1 / 0"),
    ];
    let Some(mut rig) = Rig::new("concerns", &scripts) else { return };
    std::fs::write(rig.folder.join("_factor.py"), "FACTOR = 2.0\n").unwrap();
    rig.act(Action::ReloadScripts);
    let key = rig.series(0);
    let values = rig.given(key).0;
    let times = |by: f64| values.iter().map(|v| v * by).collect::<Vec<_>>();
    let mut counted = rig.app.post.counted();
    assert_eq!(counted.starts, 1, "one Python reads the scripts, and reads them again");
    let of_a = rig.run(key, "a");
    let double = rig.run(key, "double");
    assert!(close(&rig.samples(of_a).unwrap().0, &times(2.0)));
    assert_eq!(rig.since(&mut counted), [0, 2, 1], "the samples are sent once");
    // A setting: the script on the samples Python has.
    rig.set(of_a, "by", json!(3.0));
    assert_eq!(rig.since(&mut counted), [0, 1, 0]);

    // Nothing changed.
    rig.act(Action::ReloadScripts);
    assert_eq!(rig.since(&mut counted), [0, 0, 0]);
    // What one of them imports did, in the same second and of the same length.
    std::fs::write(rig.folder.join("_factor.py"), "FACTOR = 4.0\n").unwrap();
    rig.act(Action::ReloadScripts);
    assert_eq!(rig.since(&mut counted), [0, 1, 0]);
    assert!(close(&rig.samples(of_a).unwrap().0, &times(12.0)));
    // Another script, which has a module of the same name beside it.
    std::fs::write(rig.folder.join("timeseries/_factor.py"), "FACTOR = 5.0\n").unwrap();
    std::fs::write(rig.folder.join("timeseries/b.py"), &b).unwrap();
    rig.act(Action::ReloadScripts);
    assert_eq!(rig.since(&mut counted), [0, 1, 0], "the one it imports now is another");
    let of_b = rig.run(key, "b");
    assert!(close(&rig.samples(of_b).unwrap().0, &times(5.0)));
    assert!(close(&rig.samples(of_a).unwrap().0, &times(15.0)));

    // What nobody looks at waits until somebody does.
    let _ = rig.since(&mut counted);
    rig.act(Action::Unplot(rig.result(double).key()));
    rig.set(double, "by", json!(7.0));
    assert_eq!(rig.since(&mut counted), [0, 0, 0]);
    let made_of_it = rig.run(rig.result(double).key(), "a");
    assert_eq!(rig.since(&mut counted)[1], 2, "it, and what is made of it");
    assert!(close(&rig.samples(made_of_it).unwrap().0, &times(35.0)));

    // A Python started afresh makes everything that is looked at anew.
    rig.act(Action::RestartPython);
    assert_eq!(rig.since(&mut counted), [1, 4, 2], "and the samples of the two sources are sent");
}

#[test]
fn a_script_can_name_what_it_makes() {
    use multi_viewer::names::Named;
    let named = "NAME = 'Named'\nSETTINGS = {'n': 1}\ndef process(series, n):\n    \
                 return {'values': series.values, 'alias': 'Number %d' % n if n else None}\n";
    let Some(mut rig) = Rig::new("alias", &[("named.py", named)]) else { return };
    let key = rig.series(0);
    let id = rig.run(key, "named");
    let of = Named::Series(rig.result(id).key());
    assert_eq!(rig.app.aliases.of(of), Some("Number 1"));
    rig.set(id, "n", json!(2));
    assert_eq!(rig.app.aliases.of(of), Some("Number 2"));
    // The user's stays, whatever the script says.
    rig.act(Action::SetAlias(of, "Mine".into()));
    rig.set(id, "n", json!(3));
    assert_eq!(rig.app.aliases.of(of), Some("Mine"));
}

#[test]
fn a_script_says_how_far_it_is() {
    let slow = "import time\nfrom multi_viewer import progress\nNAME = 'Slow'\n\
                def process(series):\n    progress(0.4, 'half way')\n    time.sleep(1)\n    \
                return series.values\n";
    let Some(mut rig) = Rig::new("progress", &[("slow.py", slow)]) else { return };
    let key = rig.series(0);
    rig.app.act(Action::AddResult(key.into(), placed("slow")));
    let start = Instant::now();
    loop {
        rig.frame();
        let does = rig.app.python_does().unwrap_or_default();
        if does.contains(" · 40 %, half way") {
            assert!(does.starts_with("Slow on "), "{does}");
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(30), "{does}");
        std::thread::sleep(Duration::from_millis(5));
    }
    rig.settle();
    assert_eq!(rig.app.python_does(), None);
}

// --- highlights on the plots ------------------------------------------------------------------

const MARKS: &str = r#"
NAME = "Marks"

def process(series):
    return [
        {"x": 0.05, "y": 2.0, "label": "Top", "note": "The first of them"},
        {"x": 1.0, "label": "Moment"},
        {"x": (2.0, 3.0), "label": "Stretch"},
        {"y": 1.0, "label": "Limit"},
    ]
"#;

impl Rig {
    /// What is written over the lines of the plot of a series: the labels, and where each is.
    fn labels(&self, key: SeriesKey) -> Vec<(String, Pos2)> {
        let (row, _) = self.app.pane.line_of(key).expect("a plot");
        let scene = self.app.pane.scene(row).expect("a scene");
        let texts = scene
            .over
            .iter()
            .filter(|m| m.layer == plotcore::Layer::Data && m.kind == plotcore::MarkKind::Text);
        texts.map(|m| (m.text.clone(), Pos2::new(m.x0 as f32, m.y0 as f32))).collect()
    }

    fn label_names(&self, key: SeriesKey) -> Vec<String> {
        let mut names: Vec<String> = self.labels(key).into_iter().map(|(name, _)| name).collect();
        names.sort();
        names
    }

    /// Where the ring of a point is, from the corner of the figure of a series.
    fn ring(&self, key: SeriesKey) -> Pos2 {
        let (row, _) = self.app.pane.line_of(key).expect("a plot");
        let scene = self.app.pane.scene(row).expect("a scene");
        let rings = scene.over.iter().filter(|m| m.kind == plotcore::MarkKind::Marker);
        let rings: Vec<_> = rings.map(|m| Pos2::new(m.x0 as f32, m.y0 as f32)).collect();
        // It has something of the ground around it.
        assert!(rings.len() == 2 && rings[0] == rings[1], "{rings:?}");
        rings[0]
    }

    /// Where a time and a value are in the figure of a series, on the axes of its line.
    fn place(&mut self, key: SeriesKey, x: f64, y: f64) -> Pos2 {
        let [lo, hi] = self.app.pane.axis_of(key).expect("a plot");
        let (row, _) = self.app.pane.line_of(key).unwrap();
        let [x0, x1, ..] = self.app.pane.figure(row).unwrap().view();
        let a = self.app.pane.scene(row).unwrap().area;
        let (x, y) = ((x - x0) / (x1 - x0), (y - lo) / (hi - lo));
        Pos2::new((a.x + x * a.width) as f32, (a.y + (1.0 - y) * a.height) as f32)
    }
}

#[test]
fn highlights_are_on_the_plots_of_their_series_and_go_where_that_does() {
    let scripts = [("sine.py", SINE), ("highlights/marks.py", MARKS)];
    let Some(mut rig) = Rig::new("marks", &scripts) else { return };
    let (source, other) = (rig.series(0), rig.series(1));
    let sine = rig.run(source, "sine");
    let key = rig.result(sine).key();
    rig.act(Action::Plot(other));
    let marks = rig.run(key, "highlights/marks");
    let all = ["Limit", "Moment", "Stretch", "The first of them", "Top"];
    assert_eq!(rig.label_names(key), all);
    assert!(rig.label_names(other).is_empty() && rig.app.pane.last.highlights.is_empty());
    let near = |a: Pos2, b: Pos2| assert!(a.distance(b) < 1.5, "{a:?} and {b:?}");
    near(rig.ring(key), rig.place(key, 0.05, 2.0));

    // Moved, made larger and in another unit.
    let t = Transform { shift: 0.5, offset: 1.0, scale: 3.0 };
    rig.act(Action::SetTransform(key, t));
    near(rig.ring(key), rig.place(key, 0.55, 9.0));
    rig.act(Action::SetTransform(key, Transform::default()));

    // In a group with an axis for each they are on that of their own.
    rig.act(Action::RemoveAll);
    rig.act(Action::PlotGroup(vec![other, key], GroupMode::Shared));
    near(rig.ring(key), rig.place(key, 0.05, 2.0));
    assert_eq!(rig.label_names(other), all, "it is the same figure");
    rig.act(Action::Unplot(key));
    assert!(rig.label_names(other).is_empty());

    // Attached to time those at some time are everywhere, and on the timeline.
    rig.act(Action::AttachHighlights(marks, true));
    let timed = ["Moment", "Stretch", "The first of them", "Top"];
    assert_eq!(rig.label_names(other), timed);
    let on_bar = &rig.app.pane.last.highlights;
    assert_eq!(on_bar.len(), 3);
    let wide = on_bar.iter().filter(|r| r.width() > 3.0).count();
    assert!(wide == 1 && on_bar.iter().all(|r| rig.app.pane.last.track.contains_rect(*r)));
    rig.act(Action::ShowHighlights(marks, false));
    assert!(rig.label_names(other).is_empty() && rig.app.pane.last.highlights.is_empty());
    rig.act(Action::ShowHighlights(marks, true));
    assert_eq!(rig.label_names(other), timed);
    rig.act(Action::RemoveResult(marks));
    assert!(rig.label_names(other).is_empty());
}

#[test]
fn all_highlights_have_a_colour_of_their_own_which_their_menu_changes() {
    let scripts = [("sine.py", SINE), ("highlights/marks.py", MARKS)];
    let Some(mut rig) = Rig::new("colours", &scripts) else { return };
    let sine = rig.run(rig.series(0), "sine");
    let key = rig.result(sine).key();
    // On a light ground the line is in the teal that is the first of the highlights' colours.
    rig.act(Action::SetColour(key, LineColour::Place(2)));
    let marks: Vec<SeriesKey> = (0..6)
        .map(|_| {
            let id = rig.run(key, "highlights/marks");
            rig.result(id).key()
        })
        .collect();
    let all = |rig: &Rig, dark: bool| -> Vec<egui::Color32> {
        marks.iter().map(|key| rig.app.colour_in(*key, dark)).collect()
    };
    let was = [false, true].map(|dark| all(&rig, dark));
    for (dark, inks) in [false, true].into_iter().zip(&was) {
        let line = rig.app.colour_in(key, dark);
        for (i, ink) in inks.iter().enumerate() {
            assert!(carbon::HIGHLIGHTS[usize::from(dark)].iter().any(|mark| mark.ink == *ink));
            assert!(carbon::apart(*ink, line) >= 12.0, "{ink:?} on {line:?}");
            assert!(!inks[..i].contains(ink), "{inks:?}");
        }
    }
    // They keep it, hidden or not, and whichever others go.
    rig.act(Action::ShowHighlights(marks[1].file, false));
    rig.act(Action::RemoveResult(marks[0].file));
    rig.act(Action::ShowHighlights(marks[1].file, true));
    assert_eq!(all(&rig, true)[1..], was[1][1..]);

    // What their labels are on in a picture of the plot is of that colour, and of no other's.
    let plot = key;
    let grounds = |rig: &mut Rig, key: SeriesKey| {
        let look = rig.app.colour_in(key, false);
        let mark = carbon::HIGHLIGHTS[0].iter().find(|mark| mark.ink == look);
        let tag = mark.map_or(carbon::Mark::custom(look, false), |mark| *mark).tag;
        let item = rig.app.pane.model.item_of(plot).expect("a plot");
        let subject = rig.app.pane.subject(&rig.app, &[item]);
        rig.act(Action::Export(item));
        let page = rig.app.export.window.take().expect("the window").page(0);
        let look = Look { dark: false, ..page.look };
        let sheet = Studio::default().draw(&subject, &subject.plots, None, &look).unwrap();
        let tag = [tag.r(), tag.g(), tag.b()];
        sheet.pixels().unwrap().data().chunks(4).filter(|p| p[..3] == tag).count()
    };
    for other in &marks[2..] {
        rig.act(Action::ShowHighlights(other.file, false));
    }
    assert!(grounds(&mut rig, marks[1]) > 1000);
    assert_eq!(grounds(&mut rig, marks[2]), 0);

    // Their menu in the tree: another colour, one of those there are, and one of one's own.
    let of = marks[1];
    let row = |rig: &Rig| {
        let mut rows = rig.app.tree.drawn.series.iter();
        rows.find(|(key, ..)| *key == of).expect("a row").1.right_center() + Vec2::new(40.0, 0.0)
    };
    let item = |rig: &Rig, name: &str| {
        let mut menu = rig.app.tree.drawn.menu.iter();
        menu.find(|(text, _)| text == name).unwrap_or_else(|| panic!("no {name}")).1.center()
    };
    let at = row(&rig);
    rig.click_with(at, egui::PointerButton::Secondary);
    let before = rig.app.colour_of(of);
    let at = item(&rig, "Different Color");
    rig.click(at);
    let other = rig.app.colour_of(of);
    assert!(other != before && !all(&rig, rig.app.dark)[2..].contains(&other.unwrap()));
    let at = item(&rig, "Choose Color");
    rig.click(at);
    let choices = rig.app.choices_for(of);
    assert_eq!(choices.len(), carbon::HIGHLIGHTS[0].len());
    let (name, _, want) = choices[3].clone();
    let at = item(&rig, &name);
    rig.click(at);
    assert_eq!(rig.app.colour_of(of), Some(want), "{name}");
    let own = egui::Color32::from_rgb(0x12, 0x80, 0xff);
    rig.act(Action::SetColour(of, LineColour::Custom(own)));
    assert_eq!([false, true].map(|dark| rig.app.colour_in(of, dark)), [own; 2]);
    assert!(grounds(&mut rig, of) > 1000);
    // The line is what it was.
    assert_eq!(rig.app.colour_in(key, false), carbon::CATEGORICAL[0][2]);
}

#[test]
fn there_are_more_highlights_than_colours() {
    let scripts = [("sine.py", SINE), ("highlights/marks.py", MARKS)];
    let Some(mut rig) = Rig::new("many colours", &scripts) else { return };
    let sine = rig.run(rig.series(0), "sine");
    let key = rig.result(sine).key();
    let n = carbon::HIGHLIGHTS[0].len();
    let marks: Vec<FileId> = (0..2 * n).map(|_| rig.run(key, "highlights/marks")).collect();
    // None is in what cannot be told from the line, and the others are had as often as one another.
    let line = [false, true].map(|dark| rig.app.colour_in(key, dark));
    let alike = |i: &usize| {
        let of = carbon::HIGHLIGHTS.map(|all| all[*i].ink);
        line.iter().zip(of).any(|(line, ink)| carbon::apart(*line, ink) < 12.0)
    };
    let had: Vec<usize> = (0..n)
        .map(|i| {
            let ink = carbon::HIGHLIGHTS[1][i].ink;
            let is =
                |id: &&FileId| rig.app.colour_in(rig.app.result(**id).unwrap().key(), true) == ink;
            marks.iter().filter(is).count()
        })
        .collect();
    let (on_it, off): (Vec<usize>, Vec<usize>) = (0..n).partition(alike);
    assert!(on_it.iter().all(|i| had[*i] == 0), "{had:?}");
    let [least, most] = [off.iter().map(|i| had[*i]).min(), off.iter().map(|i| had[*i]).max()];
    assert!(most.unwrap() - least.unwrap() <= 1, "{had:?}");
}

/// What it gives its highlights as their colours is a setting.
const IN_COLOURS: &str = r##"
import numpy as np
from multi_viewer import colors

NAME = "In colors"
SETTINGS = {"by": ["number", "name", "parts", "some", "none"], "named": colors()}


def process(series, by, named):
    given = {
        "number": [4, np.int64(7), 4.0],
        "name": [colors()[1], "dark red", named],
        "parts": ["#102030", (200, 0, 100), (0.0, 0.5, 1.0)],
        "some": [None, 4, 4],
        "none": [None, None, None],
    }[by]
    return [{"x": 1.0 + i, "label": "Mark %d" % i, "color": c} for i, c in enumerate(given)]
"##;

#[test]
fn a_script_says_what_colours_its_highlights_have() {
    let scripts = [("sine.py", SINE), ("highlights/in_colours.py", IN_COLOURS)];
    let Some(mut rig) = Rig::new("in colours", &scripts) else { return };
    let script = rig.app.post.script("highlights/in_colours").unwrap();
    assert_eq!(script.error, None);
    // It can offer all the names there are.
    let post::Kind::Choice(names) = &script.settings[1].kind else { panic!("{script:?}") };
    let names: Vec<&str> = names.iter().map(|name| name.original()).collect();
    assert_eq!(names, carbon::HIGHLIGHT_NAMES);
    let sine = rig.run(rig.series(0), "sine");
    let line = rig.result(sine).key();
    let id = rig.run(line, "highlights/in_colours");
    let key = rig.result(id).key();
    let inks = |place: usize| carbon::HIGHLIGHTS.map(|marks| marks[place].ink);
    let place = |name: &str| names_at(name);
    fn names_at(name: &str) -> usize {
        carbon::HIGHLIGHT_NAMES.iter().position(|n| *n == name).expect(name)
    }
    let all = |rig: &Rig| [false, true].map(|dark| rig.app.script_colours(key, dark));
    let of =
        |inks: &[[egui::Color32; 2]]| [0, 1].map(|dark| inks.iter().map(|i| i[dark]).collect());

    // The same number is the same colour, which goes with the theme; and so is a name.
    let both: [Vec<_>; 2] = of(&[inks(4), inks(7)]);
    assert_eq!(all(&rig), both);
    assert!(both[0] != both[1] && rig.app.coloured_by_script(key));
    let shown = rig.app.swatch(key).expect("a dot");
    assert_eq!(shown.colours(), both[usize::from(rig.app.dark)]);
    rig.set(id, "by", json!("name"));
    let mut named = [place("Green"), place("Dark Red"), place("Teal")];
    named.sort_unstable();
    assert_eq!(all(&rig), of(&named.map(inks)));
    // What is made of red, green and blue stays as it is.
    rig.set(id, "by", json!("parts"));
    let own = [(0x10, 0x20, 0x30), (200, 0, 100), (0, 128, 255)];
    let own = own.map(|(r, g, b)| egui::Color32::from_rgb(r, g, b));
    assert_eq!(all(&rig), [own.to_vec(), own.to_vec()]);

    // In a picture each label is on the ground of its colour, and on no other's.
    let pixels = |rig: &mut Rig, dark: bool, of: &[LineColour]| -> Vec<usize> {
        let item = rig.app.pane.model.item_of(line).expect("a plot");
        let subject = rig.app.pane.subject(&rig.app, &[item]);
        rig.act(Action::Export(item));
        let page = rig.app.export.window.take().expect("the window").page(0);
        let look = Look { dark, ..page.look };
        let sheet = Studio::default().draw(&subject, &subject.plots, None, &look).unwrap();
        let sheet = sheet.pixels().unwrap();
        let count = |colour: &LineColour| {
            let tag = match colour {
                LineColour::Mark(i) => carbon::HIGHLIGHTS[usize::from(dark)][*i],
                LineColour::Custom(c) => carbon::Mark::custom(*c, dark),
                LineColour::Place(_) => unreachable!("that is a line's"),
            };
            let tag = [tag.tag.r(), tag.tag.g(), tag.tag.b()];
            sheet.data().chunks(4).filter(|p| p[..3] == tag).count()
        };
        of.iter().map(count).collect()
    };
    for dark in [false, true] {
        let seen = pixels(&mut rig, dark, &own.map(LineColour::Custom));
        assert!(seen.iter().all(|n| *n > 300), "{seen:?}");
    }
    rig.set(id, "by", json!("number"));
    for dark in [false, true] {
        let seen = pixels(&mut rig, dark, &[4, 7, 3, 8].map(LineColour::Mark));
        assert!(seen[0] > 300 && seen[1] > 300 && seen[2..] == [0, 0], "{seen:?}");
    }

    // Nobody else says it: their menu has what does that, and it does nothing.
    let menu = |rig: &mut Rig| {
        let mut rows = rig.app.tree.drawn.series.iter();
        let row = rows.find(|(of, ..)| *of == key).expect("a row").1;
        rig.click_with(row.right_center() + Vec2::new(40.0, 0.0), egui::PointerButton::Secondary);
    };
    let item = |rig: &Rig, name: &str| {
        let mut menu = rig.app.tree.drawn.menu.iter();
        menu.find(|(text, _)| text == name).unwrap_or_else(|| panic!("no {name}")).1.center()
    };
    menu(&mut rig);
    let before = all(&rig);
    for name in ["Different Color", "Choose Color"] {
        let at = item(&rig, name);
        rig.click(at);
        assert!(!rig.app.tree.drawn.menu.iter().any(|(name, _)| name == "Custom"), "{name}");
    }
    rig.act(Action::SetColour(key, LineColour::Custom(own[0])));
    rig.act(Action::OtherColour(key));
    assert_eq!(all(&rig), before);

    // Those it says nothing of have the colour of the result, which is still the script's to say.
    rig.set(id, "by", json!("some"));
    let first = [false, true].map(|dark| rig.app.colour_in(key, dark));
    assert_eq!(all(&rig), of(&[first, inks(4)]));
    assert!(!own.contains(&first[0]), "what was asked for before is not kept for later");
    // Once it says nothing at all it is the user's.
    rig.set(id, "by", json!("none"));
    assert!(!rig.app.coloured_by_script(key) && all(&rig)[0].is_empty());
    rig.act(Action::SetColour(key, LineColour::Custom(own[0])));
    assert_eq!(rig.app.swatch(key).unwrap().colours(), [own[0]]);
}

#[test]
fn the_gaps_of_a_group_or_a_file_are_found_at_once() {
    let tool = "highlights/Standard Tools/gaps_in_all";
    let Some(mut rig) = Rig::new("all gaps", &post::STANDARD) else { return };
    let script = rig.app.post.script(tool).expect("it is there").clone();
    assert_eq!((script.error, script.input), (None, Input::GroupOrFile));
    // Two groups with a time each, of which one has a hole. In the other a value is none, and a
    // series that is also in the first.
    let hole: Vec<f64> = (0..100).map(|i| f64::from(i) * 0.1 + f64::from(i / 50) * 7.0).collect();
    let whole: Vec<f64> = (0..100).map(|i| f64::from(i) * 0.1).collect();
    let mut odd = whole.clone();
    odd[40..43].fill(f64::NAN);
    odd[60] = f64::INFINITY;
    let mut file = hdf5_pure::FileBuilder::new();
    for (name, time, torque) in [("run_1", &hole, &hole), ("run_2", &whole, &odd)] {
        let mut group = file.create_group(name);
        group.create_dataset("time").with_f64_data(time);
        group.create_dataset("speed").with_f64_data(time);
        group.create_dataset("torque").with_f64_data(torque);
        file.add_group(group.finish());
    }
    // One value has nothing to have a gap between.
    file.create_dataset("limit").with_f64_data(&[1.0]);
    let path = rig.folder.join("gaps.h5");
    std::fs::write(&path, file.finish().unwrap()).unwrap();
    let file = rig.app.open(path);
    rig.settle();
    let ds = rig.app.dataset(file).unwrap().clone();
    let group = |name: &str| ds.groups.iter().find(|g| g.name == name).expect(name).id;
    let marks = |rig: &Rig, id| -> Vec<(Option<Span>, String)> {
        let d = rig.result(id);
        assert!(d.failure.is_none(), "{:?}", d.failure);
        d.highlights().iter().map(|m| (m.x, m.label.to_string())).collect()
    };
    let hole = Some(Span::From(hole[49], hole[50]));
    // It takes the file, and either group, and names what it found it in.
    let of_file = rig.run(MadeOf::File(file), tool);
    let all = "run_1 › speed, run_1 › torque: Gap".to_owned();
    assert_eq!(marks(&rig, of_file), [(hole, all)]);
    let first = rig.run(MadeOf::Group(file, group("run_1")), tool);
    assert_eq!(marks(&rig, first), [(hole, "speed, torque: Gap".to_owned())]);
    rig.set(first, "at_once_as_one", json!(false));
    let each = ["speed: Gap", "torque: Gap"].map(|label| (hole, label.to_owned()));
    assert_eq!(marks(&rig, first), each);
    // In the other the samples without a value are too few for a gap, and are what is looked for
    // instead.
    let second = rig.run(MadeOf::Group(file, group("run_2")), tool);
    assert_eq!(marks(&rig, second), []);
    let nan = (Some(Span::From(whole[40], whole[42])), "torque: NaN".to_owned());
    let endless = (Some(Span::At(whole[60])), "torque: Infinite".to_owned());
    for (what, want) in [
        ("NaN", vec![nan.clone()]),
        ("infinite values", vec![endless.clone()]),
        ("NaN and infinite values", vec![nan, endless]),
    ] {
        rig.set(second, "look_for", json!(what));
        assert_eq!(marks(&rig, second), want, "{what}");
    }
}

/// A file with two groups that have a series of the same name each, at other times, and one beside
/// them.
fn two_runs(rig: &mut Rig) -> [MadeOf; 3] {
    let time = |n: u32, step: f64| -> Vec<f64> { (0..n).map(|i| f64::from(i) * step).collect() };
    let mut file = hdf5_pure::FileBuilder::new();
    for (name, time, by) in [("run_1", time(11, 1.0), 1.0), ("run_2", time(21, 0.5), 2.0)] {
        let mut group = file.create_group(name);
        group.create_dataset("time").with_f64_data(&time);
        let of = |f: &dyn Fn(f64) -> f64| time.iter().map(|t| f(*t)).collect::<Vec<f64>>();
        group.create_dataset("speed").with_f64_data(&of(&|t| by * t));
        group.create_dataset("torque").with_f64_data(&of(&|t| 100.0 - by * t));
        file.add_group(group.finish());
    }
    let path = rig.folder.join("two runs.h5");
    std::fs::write(&path, file.finish().unwrap()).unwrap();
    rig.file = rig.app.open(path);
    rig.settle();
    let ds = rig.app.dataset(rig.file).unwrap().clone();
    let group = |name: &str| ds.groups.iter().find(|g| g.name == name).expect(name).id;
    let [a, b] = ["run_1", "run_2"].map(|name| MadeOf::Group(rig.file, group(name)));
    [a, b, MadeOf::File(rig.file)]
}

impl Rig {
    /// A series of the file by the names of its group and its own.
    fn within(&self, group: &str, name: &str) -> SeriesKey {
        let ds = self.app.dataset(self.file).unwrap();
        let id = ds.groups.iter().find(|g| g.name == group).expect(group).id;
        let s = ds.series.iter().find(|s| s.group == Some(id) && s.name == name).expect(name);
        SeriesKey { file: self.file, series: s.id }
    }

    /// Where the dialog of a script, or the menu of a result's settings, drew what has this name.
    fn drawn(&self, name: &str) -> Pos2 {
        let last = &self.app.post.last;
        let options = last.derive.as_ref().map_or(&last.options, |geom| &geom.options);
        let at = options.iter().find(|(drawn, _)| drawn == name);
        at.unwrap_or_else(|| panic!("no {name}: {options:?}")).1.center()
    }

    fn click_on(&mut self, name: &str) {
        self.click(self.drawn(name));
    }

    /// An entry of a list with this series, which is `name` in the list to choose from.
    fn choose(&mut self, i: usize, name: &str) {
        self.click_on(&format!("series {i}"));
        self.click_on(name);
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.hover(from);
        self.frame_with(vec![button(from, true)]);
        for k in 1..=4 {
            self.frame_with(vec![egui::Event::PointerMoved(from + (to - from) * k as f32 / 4.0)]);
        }
        self.frame_with(vec![button(to, false)]);
        self.settle();
    }

    /// What a list of series in the dialog has: the alias and the name of each, or none.
    fn entries(&self, of: &serde_json::Value) -> Vec<(String, Option<String>)> {
        let one = |one: &post::chosen::Entry| {
            (one.alias().to_owned(), one.listed().map(|one| one.name.clone()))
        };
        post::chosen::entries(of).iter().map(one).collect()
    }

    fn write(&mut self, text: &str) {
        self.frame_with(vec![egui::Event::Text(text.to_owned())]);
        self.frame();
    }
}

const EXPRESSION: &str = "timeseries/Standard Tools/expression";

#[test]
fn series_of_a_group_are_chosen_for_an_expression() {
    let Some(mut rig) = Rig::new("expression", &post::STANDARD) else { return };
    let [run, other, file] = two_runs(&mut rig);
    let speed = rig.within("run_1", "speed");
    rig.act(Action::SetAlias(Named::Series(speed), "v".into()));

    // Which series are meant nobody knows before they are chosen: the menu opens the dialog.
    let script = rig.app.post.script(EXPRESSION).unwrap().clone();
    assert!(rig.app.has_to_choose(run, &script) && rig.app.has_to_choose(file, &script));
    assert!(!rig.app.has_to_choose(speed.into(), &script));
    rig.act(Action::DeriveDialogWith(run, EXPRESSION.into()));
    // There is nothing in the list at first. What is added to it is empty, and has to be filled.
    let can_add = |rig: &mut Rig| {
        let at = rig.app.post.last.derive.clone().unwrap().add.center();
        rig.click(at);
        rig.app.post.derive.is_none()
    };
    rig.click_on("add");
    let written = rig.written();
    let says = "[0] has no series: choose one, or take it out.";
    assert!(written.iter().any(|line| line == says), "{written:?}");
    assert!(!can_add(&mut rig), "nothing is made of an entry without a series");
    rig.click_on("series 0");
    // Those of the group are called by their names, those outside of it with a / before all of it.
    let geom = rig.app.post.last.derive.clone().unwrap();
    let names: Vec<&str> = geom.options.iter().map(|(name, _)| name.as_str()).collect();
    let series: Vec<&str> = names
        .into_iter()
        .filter(|name| name.contains("speed") || name.contains("torque"))
        .collect();
    assert_eq!(series, ["speed", "torque", "/run_2/speed", "/run_2/torque"]);
    rig.click_on("torque");
    rig.click_on("add");
    rig.click_on("series 1");
    // One that is in the list already is not there again.
    let geom = rig.app.post.last.derive.clone().unwrap();
    assert!(!geom.options.iter().any(|(name, _)| name == "torque"));
    rig.click_on("speed");
    // The alias is that of the series, and there is none where it has none.
    let written = rig.written();
    for text in ["[0]", "torque", "[1]", "v", "speed"] {
        assert!(written.iter().any(|line| line == text), "{text}: {written:?}");
    }
    assert!(!written.iter().any(|line| line.contains("no series")), "{written:?}");
    // Its handle takes the second one over the first.
    let over = rig.drawn("grip 0") - Vec2::new(0.0, 12.0);
    rig.drag(rig.drawn("grip 1"), over);
    rig.click_on("alias 1");
    rig.write("m");
    let geom = rig.app.post.last.derive.clone().unwrap();
    let field = geom.fields.iter().find(|(name, _)| name == "expression").unwrap().1;
    rig.click(field.right_center() - Vec2::new(30.0, 0.0));
    let all = egui::Event::Key {
        key: egui::Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    };
    let modified = egui::Event::ModifiersChanged(egui::Modifiers::COMMAND);
    let not_any_more = egui::Event::ModifiersChanged(egui::Modifiers::NONE);
    rig.frame_with(vec![modified, all, not_any_more]);
    rig.write("series[0] * m + series['torque']");
    rig.click(rig.app.post.last.derive.clone().unwrap().alias.right_center() - Vec2::new(9.0, 0.0));
    rig.click(rig.app.post.last.derive.clone().unwrap().add.center());
    let d = rig.app.post.results.last().expect("a result").clone();
    assert_eq!((d.source, d.failure.as_ref()), (run, None));
    let listed = post::chosen::list_of(&d.settings["series"]).unwrap();
    let listed: Vec<_> = listed.iter().map(|one| (&*one.alias, &*one.name)).collect();
    assert_eq!(listed, [("v", "speed"), ("m", "torque")]);
    let (values, time) = rig.samples(d.id).unwrap();
    let want: Vec<f64> = time.iter().map(|t| t * (100.0 - t) + 100.0 - t).collect();
    assert!(close(&values, &want) && time.len() == 11, "{values:?}");
    assert!(d.label().contains("v, m"), "{}", d.label());

    // It is in its group, over the time of that, plotted, and a series like any other.
    let key = d.key();
    assert!(rig.app.pane.line_of(key).is_some());
    assert_eq!(rig.app.root_of(key.into()), run);
    assert_eq!(rig.app.info(key).unwrap().unit, Unit::none());
    let base = d.dataset.time_bases[0].clone();
    assert_eq!((base.quantity, base.unit.label()), (Quantity::Time, "s"));
    let twice = rig.run(key, EXPRESSION);
    rig.set(twice, "expression", json!("2 * series[0]"));
    let doubled: Vec<f64> = want.iter().map(|v| 2.0 * v).collect();
    assert!(close(&rig.samples(twice).unwrap().0, &doubled));

    // The same of the other group is of what is called so there.
    let order = post::Order { settings: d.settings.clone(), ..post::Order::new(run, EXPRESSION) };
    let orders = rig.app.orders_beside(&order, vec![other]);
    let listed = post::chosen::list_of(&orders[1].settings["series"]).unwrap();
    let ids: Vec<_> = listed.iter().map(|one| one.series.unwrap()).collect();
    let there = ["speed", "torque"].map(|name| rig.within("run_2", name).series);
    assert_eq!((orders[1].source, &ids[..]), (other, &there[..]));

    // It goes with its file, and not with the other group.
    rig.act(Action::CloseFile(rig.file));
    assert!(rig.app.post.results.is_empty());
}

/// A result keeps what it was made of while its list is not finished: an entry that was added is empty
/// at first. Another series in an entry brings its alias with it, if it has one.
#[test]
fn the_list_of_a_result_is_changed_entry_by_entry() {
    let Some(mut rig) = Rig::new("entries", &post::STANDARD) else { return };
    let [_, _, _] = two_runs(&mut rig);
    let speed = rig.within("run_1", "speed");
    rig.act(Action::SetAlias(Named::Series(speed), "v".into()));
    let id = rig.run(speed, EXPRESSION);
    let settings = |rig: &Rig| rig.app.result(id).unwrap().settings["series"].clone();
    let is = |rig: &Rig| rig.entries(&settings(rig));
    let entry = |alias: &str, name: &str| (alias.to_owned(), Some(name.to_owned()));
    assert_eq!(is(&rig), [entry("v", "run_1/speed")]);

    let gear = rig.app.post.last.gears.iter().find(|(of, _)| *of == id).expect("a gear").1;
    rig.click(gear.center());
    let before = (settings(&rig), rig.samples(id).unwrap());
    rig.click_on("add");
    rig.click_on("alias 1");
    rig.write("m");
    rig.click_on("grip 0");
    assert_eq!((settings(&rig), rig.samples(id).unwrap()), before, "it is not finished");
    // It is at the end, and what adds the next one is below it.
    let [first, second, add] = ["grip 0", "grip 1", "add"].map(|name| rig.drawn(name).y);
    assert!(first < second && second < add, "{first}, {second}, {add}");
    // What was written stays with a series that has no alias, and goes with one that has.
    rig.choose(1, "run_1/torque");
    assert_eq!(is(&rig), [entry("v", "run_1/speed"), entry("m", "run_1/torque")]);
    rig.act(Action::SetAlias(Named::Series(rig.within("run_2", "torque")), "other".into()));
    rig.choose(1, "run_2/torque");
    assert_eq!(is(&rig)[1], entry("other", "run_2/torque"));
    rig.choose(1, "run_2/speed");
    assert_eq!(is(&rig)[1], entry("other", "run_2/speed"));
    rig.set(id, "times", json!("shared points only"));
    rig.set(id, "expression", json!("series[1]"));
    let second = rig.samples(id).unwrap().0;

    // Dropped where it was it stays; below the other one it is the second, and so is what is made.
    let [first, last] = ["grip 0", "grip 1"].map(|name| rig.drawn(name));
    rig.drag(first, first + Vec2::new(0.0, 14.0));
    assert_eq!(is(&rig)[0], entry("v", "run_1/speed"));
    rig.drag(first, last + Vec2::new(0.0, 12.0));
    assert_eq!(is(&rig), [entry("other", "run_2/speed"), entry("v", "run_1/speed")]);
    assert_ne!(rig.samples(id).unwrap().0, second);
    // The same from the keyboard: before the first alias is the handle of the first one.
    let key = |key, modifiers| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    rig.click_on("alias 0");
    rig.frame_with(vec![key(egui::Key::Tab, egui::Modifiers::SHIFT)]);
    rig.settle();
    rig.frame_with(vec![key(egui::Key::ArrowDown, egui::Modifiers::NONE)]);
    rig.settle();
    assert_eq!(is(&rig), [entry("v", "run_1/speed"), entry("other", "run_2/speed")]);
    // It is still the one that is held.
    rig.frame_with(vec![key(egui::Key::ArrowUp, egui::Modifiers::NONE)]);
    rig.settle();
    assert_eq!(is(&rig), [entry("other", "run_2/speed"), entry("v", "run_1/speed")]);
    rig.click_on("take 1");
    assert_eq!(is(&rig), [entry("other", "run_2/speed")]);
}

/// Whoever has a scripts folder from before has *Add Standard Tools* put in what is new, and what is
/// there is not written over: so a new tool needs nothing that is new in an older file.
#[test]
fn the_new_tools_work_in_a_folder_from_before() {
    let older = |(name, text): &&(&str, &str)| {
        !name.ends_with("_times.py")
            && !text.contains("import Channels")
            && !name.ends_with("hdf5_extract_compound.py")
    };
    let older: Vec<_> = post::STANDARD.iter().filter(older).copied().collect();
    let Some(mut rig) = Rig::new("older", &older) else { return };
    two_runs(&mut rig);
    assert!(rig.app.post.script(EXPRESSION).is_none());
    rig.act(Action::AddStandard);
    let script = rig.app.post.script(EXPRESSION).expect("it is there now");
    assert!(script.error.is_none(), "{:?}", script.error);
    let id = rig.run(rig.within("run_1", "speed"), EXPRESSION);
    assert!(rig.samples(id).is_ok());
}

#[test]
fn an_expression_is_told_apart_from_others_and_brought_to_one_time() {
    let Some(mut rig) = Rig::new("times", &post::STANDARD) else { return };
    let [run, _, file] = two_runs(&mut rig);
    let (one, two) = (rig.within("run_1", "speed"), rig.within("run_2", "speed"));
    let listed = |rig: &Rig, of: MadeOf, keys: &[(SeriesKey, &str)]| {
        let one = |(key, alias): &(SeriesKey, &str)| {
            let name = rig.app.qualified(of, key.series, false).unwrap();
            let alias = (*alias).to_owned();
            post::chosen::Listed { series: Some(key.series), name, alias }
        };
        post::chosen::list(&keys.iter().map(one).collect::<Vec<_>>())
    };
    let id = rig.run(file, EXPRESSION);
    let nothing = "Mistake: choose at least one series for series";
    assert!(nothing.ends_with(&rig.samples(id).unwrap_err()));
    let both = listed(&rig, file, &[(one, ""), (two, "b")]);
    rig.set(id, "series", both.clone());
    rig.set(id, "expression", json!("series['run_1/speed'] + b"));
    let error = rig.samples(id).unwrap_err();
    let says = "[0] run_1/speed has 11 samples from 0 to 10, and [1] run_2/speed has 21";
    assert!(error.contains(says), "{error}");
    for (times, n) in [
        ("shared points only", 11),
        ("interpolate", 11),
        ("previous value", 11),
        ("nearest value", 11),
        ("interpolate at all points", 21),
    ] {
        rig.set(id, "times", json!(times));
        let (values, time) = rig.samples(id).unwrap();
        let want: Vec<f64> = time.iter().map(|t| 3.0 * t).collect();
        assert!(close(&values, &want) && time.len() == n, "{times}: {values:?}");
    }
    // Two are called speed, of which none is meant by that alone.
    rig.set(id, "expression", json!("series['speed']"));
    let error = rig.samples(id).unwrap_err();
    let says = "'speed' can be [0] run_1/speed and [1] run_2/speed";
    assert!(error.contains(says), "{error}");
    // From within a group its own is that, and the other has a path that begins with a /.
    let id = rig.run(run, EXPRESSION);
    let both = listed(&rig, run, &[(one, ""), (two, "")]);
    rig.set(id, "series", both);
    rig.set(id, "times", json!("interpolate"));
    for (expression, by) in [
        ("series['speed']", 1.0),
        ("series['/run_1/speed']", 1.0),
        ("series['/run_2/speed']", 2.0),
        ("series['run_2/speed'] - series[0]", 1.0),
    ] {
        rig.set(id, "expression", json!(expression));
        let (values, time) = rig.samples(id).unwrap();
        let want: Vec<f64> = time.iter().map(|t| by * t).collect();
        assert!(close(&values, &want), "{expression}: {values:?}");
    }
    // It is made again when one of them is not what it was, also where it is of one series alone.
    let id = rig.run(one, EXPRESSION);
    rig.set(id, "series", listed(&rig, one.into(), &[(two, "")]));
    assert_eq!(rig.samples(id).unwrap().1[..3], [0.0, 0.5, 1.0]);
    let base = rig.app.info(two).unwrap().time_base;
    let other = TimeOverride::Uniform { start: 10.0, step: 2.0 };
    rig.act(Action::SetTime(rig.file, base, other));
    assert_eq!(rig.samples(id).unwrap().1[..3], [10.0, 12.0, 14.0]);
}

#[test]
fn an_analysis_of_a_file_has_an_x_of_its_own() {
    let Some(mut rig) = Rig::new("own x", &post::STANDARD) else { return };
    let [run, _, _] = two_runs(&mut rig);
    rig.act(Action::ShowTab(Tab::Analysis));
    let id = rig.run(run, "analysis/Standard Tools/expression");
    let series = ["speed", "torque"].map(|name| {
        let of = rig.within("run_1", name).series;
        post::chosen::Listed { series: Some(of), name: name.into(), alias: name[..1].into() }
    });
    rig.set(id, "series", post::chosen::list(&series));
    rig.set(id, "x", json!("s"));
    // `t` is the time, whatever else is called so.
    rig.set(id, "y", json!("series['t'] * s"));
    rig.set(id, "x_unit", json!("km/h"));
    let (values, over, made) = rig.analysis(id);
    let want: Vec<f64> = over.iter().map(|v| v * (100.0 - v)).collect();
    assert!(close(&values, &want) && over.len() == 11);
    assert_eq!((made.shape.clone(), made.x_label.as_str()), (Shape::Line, "s"));
    let key = rig.result(id).key();
    assert!(rig.app.is_plotted(key));
    // The points alone: each is marked, and no line joins them.
    rig.set(id, "show", json!("points"));
    assert_eq!(rig.analysis(id).2.shape, Shape::Points);
    let marked = |rig: &Rig| {
        let row = rig.app.analysis.row_of(&rig.app, key).expect("a plot");
        let scene = rig.app.analysis.scene(row).expect("a scene");
        let line = scene.lines.iter().find(|l| !l.casing).expect("points");
        (line.markers.len(), line.runs.len())
    };
    assert_eq!(marked(&rig), (11, 0));
    // So it is in a picture, where a line would be of far more ink.
    let mut ink = |show: &str| {
        rig.set(id, "show", json!(show));
        rig.app.export.board = Arc::new(Mutex::new(Board::Own(None)));
        rig.act(Action::CopyAll);
        let board = rig.app.export.board.lock().unwrap();
        let Board::Own(Some((_, bytes))) = &*board else { panic!("nothing was copied") };
        let ink = rig.app.colour_in(key, rig.app.dark);
        bytes.chunks(4).filter(|p| p[..3] == [ink.r(), ink.g(), ink.b()]).count()
    };
    let (line, points) = (ink("line"), ink("points"));
    assert!(points > 11 * 4 && line > 2 * points, "{line}, {points}");
    // Of the times that are shown it is of those of all its series.
    rig.act(Action::SetRange(id, Range::Times([2.0, 5.0])));
    assert_eq!(rig.analysis(id).1, [2.0, 3.0, 4.0, 5.0]);
}

/// Where each group, or the file, begins and ends: what `%` is.
const ENDS: &str = r#"
NAME = "Ends"
INPUT = "%"


def process(given):
    times = [s.time for s in given.find("*") if s.is_number and not s.is_time and len(s)]
    first, last = min(t[0] for t in times), max(t[-1] for t in times)
    return [
        {"x": float(last), "label": "Ends"},
        {"x": (float(first), float(last)), "label": "Goes on", "color": 2},
    ]
"#;

#[test]
fn highlights_of_a_group_or_a_file_are_at_the_time_that_all_of_it_has() {
    let of = ["group", "file"].map(|of| ENDS.replace('%', of));
    let wrong = |found: &str| {
        format!("NAME = 'Wrong'\nINPUT = 'file'\ndef process(dataset): return [{found}]\n")
    };
    let wrong = [wrong("{'y': 3}"), wrong("{'x': 1, 'y': 3}")];
    let old = "NAME = 'Old'\ndef process(dataset): return []\n";
    let scripts = [
        ("highlights/group.py", of[0].as_str()),
        ("highlights/file.py", &of[1]),
        ("highlights/no_time.py", &wrong[0]),
        ("highlights/value.py", &wrong[1]),
        ("highlights/old.py", old),
    ];
    let Some(mut rig) = Rig::new("ends", &scripts) else { return };
    let error = &rig.app.post.script("highlights/old").unwrap().error.as_ref().expect("one").text;
    assert!(error.contains("INPUT = \"file\""), "{error}");

    // A file with one time for all of it, but for what is only numbered; one with two, which are
    // in a group each; and one that has nothing to do with it.
    let time: Vec<f64> = (0..100).map(|i| 2.0 + f64::from(i) * 0.1).collect();
    let later: Vec<f64> = (0..50).map(|i| 5.0 + f64::from(i) * 0.1).collect();
    let write = |rig: &mut Rig, name: &str, groups: &[(&str, &[f64])]| {
        let mut file = hdf5_pure::FileBuilder::new();
        for (group, time) in groups {
            let mut group = file.create_group(group);
            group.create_dataset("time").with_f64_data(time);
            group.create_dataset("speed").with_f64_data(time);
            group.create_dataset("torque").with_f64_data(time);
            file.add_group(group.finish());
        }
        // This has no time, and is not in the way of what the others have in common.
        file.create_dataset("limits").with_f64_data(&[1.0, 2.0, 3.0]);
        let path = rig.folder.join(name);
        std::fs::write(&path, file.finish().unwrap()).unwrap();
        let file = rig.app.open(path);
        rig.settle();
        file
    };
    let one = write(&mut rig, "one.h5", &[("run", &time)]);
    let two = write(&mut rig, "two.h5", &[("a", &time), ("b", &later)]);
    let find = |rig: &Rig, file: FileId, group: &str, name: &str| {
        let ds = rig.app.dataset(file).unwrap();
        let group = ds.groups.iter().find(|g| g.name == group).expect(group).id;
        let mut all = ds.series.iter().filter(|s| s.group == Some(group));
        let series = all.find(|s| s.name == name).expect(name).id;
        (SeriesKey { file, series }, MadeOf::Group(file, group))
    };
    let (speed, run) = find(&rig, one, "run", "speed");
    let (torque, _) = find(&rig, one, "run", "torque");
    let (in_a, a) = find(&rig, two, "a", "speed");
    let (in_b, b) = find(&rig, two, "b", "speed");
    let other = rig.series(0);
    // A plot with room for it has the labels of both.
    rig.act(Action::Plot(speed));
    for (source, script) in [(run, "highlights/group"), (MadeOf::File(one), "highlights/file")] {
        let id = rig.run(source, script);
        assert_eq!(rig.label_names(speed), ["Ends", "Goes on"], "{source:?}");
        rig.act(Action::RemoveResult(id));
    }
    for key in [torque, in_a, in_b, other] {
        rig.act(Action::Plot(key));
    }
    let keys = [speed, torque, in_a, in_b, other];
    let on = |rig: &Rig| keys.map(|key| !rig.label_names(key).is_empty());

    // There is a time that all have in common: they are on every plot over time, and the timeline.
    for source in [run, MadeOf::File(one), a, b] {
        let script = match source {
            MadeOf::File(_) => "highlights/file",
            _ => "highlights/group",
        };
        let id = rig.run(source, script);
        assert!(rig.app.common_time(source).is_some() && rig.result(id).attached(), "{source:?}");
        assert_eq!(rig.result(id).failure, None);
        assert!(rig.label_names(speed).contains(&"Ends".to_owned()), "{source:?}");
        assert_eq!((on(&rig), rig.app.pane.last.highlights.len()), ([true; 5], 2));
        // Off that they are on the plots of what they are of.
        rig.act(Action::AttachHighlights(id, false));
        let own = match source {
            _ if source == a => [false, false, true, false, false],
            _ if source == b => [false, false, false, true, false],
            _ => [true, true, false, false, false],
        };
        assert_eq!((on(&rig), rig.app.pane.last.highlights.len()), (own, 0), "{source:?}");
        rig.act(Action::RemoveResult(id));
    }
    // The other file has two times, and which of them is meant nobody knows.
    let both = MadeOf::File(two);
    let id = rig.run(both, "highlights/file");
    assert!(rig.app.common_time(both).is_none() && !rig.result(id).attached());
    assert_eq!(on(&rig), [false, false, true, true, false]);
    // It is called after the file, wherever that is said, and has two colours beside its name.
    let key = rig.result(id).key();
    assert_eq!(rig.app.swatch(key).unwrap().colours().len(), 2);
    assert_eq!(rig.result(id).dataset.series[0].name, "two.h5 › Ends");
    // Its menu attaches it all the same.
    let mut rows = rig.app.tree.drawn.series.iter();
    let row = rows.find(|(of, ..)| *of == key).expect("a row").1;
    rig.click_with(row.right_center() + Vec2::new(40.0, 0.0), egui::PointerButton::Secondary);
    let mut menu = rig.app.tree.drawn.menu.iter();
    let attach = menu.find(|(text, _)| text == "Attach to Time").expect("the item").1.center();
    rig.click(attach);
    assert!(rig.result(id).attached());
    assert_eq!(on(&rig), [true; 5]);

    // They can be of the times that are shown alone.
    rig.act(Action::SetWindow([4.0, 8.0]));
    rig.act(Action::SetRange(id, Range::Window));
    std::thread::sleep(Duration::from_millis(300));
    rig.settle();
    let first = rig.result(id).highlights()[1].x;
    assert_eq!(first, Some(Span::From(4.0, 8.0)));
    rig.act(Action::RemoveResult(id));

    // What is in there is at some time, and at no value of anything.
    for (script, says) in [("no_time", "has no 'x'"), ("value", "has a 'y'")] {
        let id = rig.run(MadeOf::File(one), &format!("highlights/{script}"));
        let error = rig.result(id).failure.clone().expect("it fails").text;
        assert!(error.contains(says) && error.contains("a group or a file"), "{error}");
    }

    // Under the row of a group or of a file is what adds them; in the KPIs tab what is of there.
    for of in [Selection::File(one), run_selected(run)] {
        use ScriptKind::{Analysis, Highlight, Kpi, TimeSeries};
        for (tab, kinds) in [
            (Tab::TimeSeries, vec![TimeSeries, Highlight]),
            (Tab::Analysis, vec![TimeSeries, Analysis, Highlight]),
            (Tab::Kpi, vec![Kpi]),
        ] {
            rig.act(Action::ShowTab(tab));
            rig.act(Action::Select(of));
            let adds: Vec<_> = rig.app.post.last.adds.iter().map(|(kind, _)| *kind).collect();
            assert_eq!(adds, kinds, "{of:?} in {tab:?}");
        }
    }
}

#[test]
fn in_the_inverted_tree_the_top_is_the_file_and_the_bottom_the_series() {
    let of = ["group", "file"].map(|of| ENDS.replace('%', of));
    let kpis = "NAME = 'Mean'\nINPUT = 'file'\ndef process(dataset): return {'Mean': 1.0}\n";
    let scripts = [
        ("double.py", DOUBLE),
        ("highlights/group.py", of[0].as_str()),
        ("highlights/file.py", &of[1]),
        ("kpi/mean.py", kpis),
    ];
    let Some(mut rig) = Rig::new("inverted", &scripts) else { return };
    // Two files with the same in them but for one group, and a third that has none of the names.
    let time: Vec<f64> = (0..100).map(|i| f64::from(i) * 0.1).collect();
    let [one, two] = [("one.h5", &["a", "b"][..]), ("two.h5", &["a"])].map(|(name, groups)| {
        let mut file = hdf5_pure::FileBuilder::new();
        for group in groups {
            let mut group = file.create_group(group);
            group.create_dataset("time").with_f64_data(&time);
            group.create_dataset("speed").with_f64_data(&time);
            file.add_group(group.finish());
        }
        let path = rig.folder.join(name);
        std::fs::write(&path, file.finish().unwrap()).unwrap();
        let file = rig.app.open(path);
        rig.settle();
        file
    });
    let group = |rig: &Rig, file: FileId, name: &str| {
        let ds = rig.app.dataset(file).unwrap();
        MadeOf::Group(file, ds.groups.iter().find(|g| g.name == name).expect(name).id)
    };
    let [one_a, two_a, one_b] =
        [(one, "a"), (two, "a"), (one, "b")].map(|(file, name)| group(&rig, file, name));
    rig.app.tree.filters.inverted = true;
    rig.app.tree.filters.sort_by_name = true;
    rig.app.tree.search = "speed".into();
    rig.settle();
    let named = |rig: &Rig, name: &str, depth: usize| {
        let mut rows = rig.app.tree.drawn.named.iter();
        let row = rows.find(|(is, deep, _)| (is.as_str(), *deep) == (name, depth));
        row.unwrap_or_else(|| panic!("no {name}")).2.center()
    };
    let adds = |rig: &Rig| -> Vec<ScriptKind> {
        rig.app.post.last.adds.iter().map(|(kind, _)| *kind).collect()
    };
    // Add something with the line under the row that is selected; what all the new ones are of.
    let add = |rig: &mut Rig, kind: ScriptKind, script: &str| -> Vec<MadeOf> {
        let before = rig.app.post.results.len();
        let all = rig.app.post.last.adds.clone();
        rig.click(all.iter().find(|(is, _)| *is == kind).expect("a line").1.center());
        let items = rig.app.post.last.items.clone();
        let item = items.iter().find(|(name, _)| name == script);
        rig.click(item.unwrap_or_else(|| panic!("{script}: {items:?}")).1.center());
        rig.app.post.results[before..].iter().map(|d| d.source).collect()
    };

    // At the top it is as if it were added to the file, of which each has its own.
    let at = named(&rig, "speed", 0);
    rig.click(at);
    assert_eq!(adds(&rig), [ScriptKind::TimeSeries, ScriptKind::Highlight]);
    let files = [MadeOf::File(one), MadeOf::File(two)];
    assert_eq!(add(&mut rig, ScriptKind::Highlight, "Ends"), files);
    assert!(rig.app.post.results.iter().all(|d| d.script == "highlights/file"));
    // Below that to the groups on the way: those that are called the same in either file.
    let at = named(&rig, "a", 1);
    rig.click(at);
    assert_eq!(add(&mut rig, ScriptKind::Highlight, "Ends"), [one_a, two_a]);
    let at = named(&rig, "b", 1);
    rig.click(at);
    assert_eq!(add(&mut rig, ScriptKind::Highlight, "Ends"), [one_b]);
    // And at the bottom, where the files are, to the one series there.
    let ds = rig.app.dataset(two).unwrap();
    let speed = ds.series.iter().find(|s| s.name == "speed").unwrap().id;
    let speed = SeriesKey { file: two, series: speed };
    let mut rows = rig.app.tree.drawn.rows.iter();
    let at = rows.find(|(of, _)| *of == speed.into()).expect("in sight").1.center();
    rig.click(at);
    assert_eq!(rig.app.selection, Selection::Series(speed));
    assert_eq!(adds(&rig), [ScriptKind::TimeSeries, ScriptKind::Highlight]);
    assert_eq!(add(&mut rig, ScriptKind::TimeSeries, "Double"), [speed.into()]);

    // What was made of a file or a group is a name of its own, at the top, and what was made of a
    // series is under that.
    rig.app.tree.search.clear();
    rig.app.tree.filters.file = Some(two);
    rig.settle();
    let results: Vec<(FileId, MadeOf)> =
        rig.app.post.results.iter().map(|d| (d.id, d.source)).collect();
    let made = |of: MadeOf| {
        let (id, _) = results.iter().find(|(_, source)| *source == of).unwrap();
        SeriesKey { file: *id, series: SeriesId(0) }
    };
    let rows = |rig: &Rig| -> Vec<(usize, Result<SeriesKey, String>)> {
        let row = |row: &Row| match row {
            Row::Named { called, depth, .. } => Some((*depth, Err(rig.app.called(*called).0))),
            Row::Series { key, depth, .. } => Some((*depth, Ok(*key))),
            _ => None,
        };
        rig.app.tree.rows.iter().filter_map(row).collect()
    };
    let name = |depth: usize, name: &str| (depth, Err(name.to_owned()));
    let listed = rows(&rig);
    assert_eq!(
        listed[..4],
        [name(0, "Ends"), (1, Ok(made(files[1]))), name(1, "a"), (2, Ok(made(two_a)))]
    );
    let at = listed.iter().position(|row| *row == name(0, "speed")).expect("the name");
    assert_eq!(
        listed[at..at + 4],
        [name(0, "speed"), name(1, "a"), (2, Ok(speed)), (3, Ok(made(speed.into())))]
    );
    // Nothing can be added to what a script made of a file by its name.
    let at = named(&rig, "Ends", 0);
    rig.click(at);
    assert!(rig.app.tree.picked.is_some() && adds(&rig).is_empty());

    // With the dialog it is the same.
    rig.app.tree.filters.file = None;
    rig.settle();
    let before = rig.app.post.results.len();
    let at = named(&rig, "speed", 0);
    rig.click_with(at, egui::PointerButton::Secondary);
    let menu = rig.app.tree.drawn.menu.clone();
    let item = menu.iter().find(|(name, _)| name == "Detailed Post Processing").expect("the item");
    rig.click(item.1.center());
    let draft = rig.app.post.derive.as_mut().expect("the dialog");
    draft.browse.pick("highlights/file".to_owned());
    rig.settle();
    let button = rig.app.post.last.derive.as_ref().unwrap().add.center();
    rig.click(button);
    let sources: Vec<MadeOf> = rig.app.post.results[before..].iter().map(|d| d.source).collect();
    assert_eq!(sources, files);

    // In the KPIs tab it is these that are added.
    rig.act(Action::ShowTab(Tab::Kpi));
    let at = named(&rig, "speed", 0);
    rig.click(at);
    assert_eq!(adds(&rig), [ScriptKind::Kpi]);
    assert_eq!(add(&mut rig, ScriptKind::Kpi, "Mean"), files);

    // The other way round again all is where it always is.
    rig.app.tree.filters.inverted = false;
    rig.settle();
    let listed = rows(&rig);
    for (id, source) in results {
        let at = listed.iter().position(|(_, of)| matches!(of, Ok(key) if key.file == id));
        let at = at.expect("listed");
        match source {
            MadeOf::File(_) => assert_eq!(listed[at].0, 1),
            MadeOf::Group(..) => assert_eq!(listed[at].0, 2),
            MadeOf::Series(key) => assert_eq!(listed[at - 1].1, Ok(key)),
        }
    }
}

fn run_selected(of: MadeOf) -> Selection {
    let MadeOf::Group(file, group) = of else { panic!("{of:?} is no group") };
    Selection::Group(file, group)
}

#[test]
fn what_is_highlighted_is_said_under_the_pointer() {
    let scripts = [("sine.py", SINE), ("highlights/marks.py", MARKS)];
    let Some(mut rig) = Rig::new("pointed", &scripts) else { return };
    let sine = rig.run(rig.series(0), "sine");
    let key = rig.result(sine).key();
    let marks = rig.run(key, "highlights/marks");
    let (row, _) = rig.app.pane.line_of(key).unwrap();
    let corner = rig.app.pane.last.rows().find(|r| r.id == row).unwrap().figure.min.to_vec2();
    let at = rig.ring(key) + corner;
    rig.hover(at);
    assert_eq!(rig.app.pane.last.highlight, Some((marks, 0)));
    let label = rig.labels(key).into_iter().find(|(name, _)| name == "Stretch").unwrap().1;
    rig.hover(label + corner);
    assert_eq!(rig.app.pane.last.highlight, Some((marks, 2)));
    // Inside of it there is nothing to say: most of a plot can be.
    let inside = rig.place(key, 2.5, -1.9) + corner;
    rig.hover(inside);
    assert_eq!(rig.app.pane.last.highlight, None);
}

#[test]
fn the_marks_of_a_script_that_an_ai_wrote_say_so() {
    let by_ai = format!("AI_GENERATED = \"model, 2026-12-23\"\n{MARKS}");
    let scripts = [("sine.py", SINE), ("highlights/marks.py", by_ai.as_str())];
    let Some(mut rig) = Rig::new("marks by ai", &scripts) else { return };
    let sine = rig.run(rig.series(0), "sine");
    let key = rig.result(sine).key();
    let marks = rig.run(key, "highlights/marks");
    let note = "The first of them";
    assert_eq!(rig.label_names(key), ["AI: Limit", "AI: Moment", "AI: Stretch", "AI: Top", note]);
    // Once somebody checked it, they do not any more; nothing is run again for that.
    std::fs::write(rig.app.settings.post.folder().join("highlights/marks.py"), MARKS).unwrap();
    rig.act(Action::ReloadScripts);
    assert!(!rig.app.is_by_ai(marks));
    assert_eq!(rig.label_names(key), ["Limit", "Moment", "Stretch", note, "Top"]);
}

const ON_THE_WAY: &str = r#"
NAME = "On the way"

def process(series):
    return [
        {"x": 10.0, "y": 0.0, "label": "Spot", "note": "Where it was"},
        {"x": 20.0, "label": "Moment"},
        {"x": (30.0, 40.0), "label": "Stretch"},
        {"y": 1.0, "label": "Limit"},
        {"x": 1e6, "label": "Never"},
    ]
"#;

#[test]
fn highlights_are_on_the_path_of_their_series_where_it_was_at_the_time() {
    let [of_group, of_file] = ["group", "file"].map(|of| ENDS.replace('%', of));
    let scripts = [
        ("highlights/way.py", ON_THE_WAY),
        ("highlights/group.py", &of_group),
        ("highlights/file.py", &of_file),
    ];
    let Some(mut rig) = Rig::new("ways", &scripts) else { return };
    let geo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated/geo");
    let file = rig.app.open(geo.join("decimal_degrees.mf4"));
    rig.settle();
    let ds = rig.app.dataset(file).unwrap().clone();
    let of = |name: &str| ds.series.iter().find(|s| s.name == name).unwrap();
    let key = SeriesKey { file, series: of("VehicleSpeed").id };
    let time = of("VehicleSpeed").time_base;
    let found = guess(&ds, time, Kind::LatLon, |s| s.unit.clone());
    rig.act(Action::SetPosition(file, time, found, true));
    rig.act(Action::Plot(key));
    rig.act(Action::ShowTab(Tab::Geospatial));
    assert!(rig.app.map.last.highlights.is_empty());
    let marks = rig.run(key, "highlights/way");

    let path = rig.app.path_of(key).unwrap();
    let track = rig.app.geo.track(&path).unwrap().clone();
    let drawn = rig.app.map.last.highlights.clone();
    let which: Vec<_> = drawn.iter().map(|d| d.of).collect();
    assert_eq!(which, [(marks, 0), (marks, 1), (marks, 2)], "one is of no time, one never was");
    for (d, time) in drawn.iter().zip([10.0, 20.0]) {
        let at = rig.app.map.on_screen(track.at(time).unwrap()).unwrap();
        assert!(d.at.distance(at) < 0.5, "{:?} and {at:?}", d.at);
    }
    // Every label is on the map, beside its mark, and over no other.
    let pane = rig.app.map.last.pane.unwrap();
    let labels: Vec<Rect> = drawn.iter().map(|d| d.label.expect("room for it")).collect();
    for (i, label) in labels.iter().enumerate() {
        assert!(pane.contains_rect(*label) && label.distance_to_pos(drawn[i].at) < 16.0);
        assert!(!labels[..i].iter().any(|other| other.intersects(*label)));
    }
    rig.hover(labels[1].center());
    assert_eq!(rig.app.map.last.highlight, Some((marks, 1)));
    rig.hover(drawn[0].at);
    assert_eq!(rig.app.map.last.highlight, Some((marks, 0)));

    // They can be told from the path, and so can all others until there are more than colours.
    for _ in 0..3 {
        rig.run(key, "highlights/way");
    }
    let results: Vec<SeriesKey> = rig.app.post.results.iter().map(|d| d.key()).collect();
    assert_eq!(results.len(), 4);
    for dark in [false, true] {
        let [on, line] = [rig.app.geo.colour(&path, dark), rig.app.colour_in(key, dark)];
        for ink in results.iter().map(|of| rig.app.colour_in(*of, dark)) {
            assert!(carbon::apart(ink, on) >= 12.0, "{ink:?} on the path in {on:?}");
            assert!(carbon::apart(ink, line) >= 12.0, "{ink:?} on the line in {line:?}");
        }
    }
    results[1..].iter().for_each(|of| rig.act(Action::RemoveResult(of.file)));

    // Shifted by hand, it was elsewhere then.
    rig.act(Action::SetTransform(key, Transform { shift: 5.0, ..Transform::default() }));
    let at = rig.app.map.on_screen(track.at(15.0).unwrap()).unwrap();
    assert!(rig.app.map.last.highlights[0].at.distance(at) < 0.5);
    rig.act(Action::ShowHighlights(marks, false));
    assert!(rig.app.map.last.highlights.is_empty());

    // Those of the file and of the group it is in are on it too, attached to time or not.
    let group = MadeOf::Group(file, ds.series(key.series).unwrap().group.expect("a group"));
    for (source, script) in [(MadeOf::File(file), "highlights/file"), (group, "highlights/group")] {
        let id = rig.run(source, script);
        for attach in [true, false] {
            rig.act(Action::AttachHighlights(id, attach));
            let drawn = &rig.app.map.last.highlights;
            assert!(drawn.iter().any(|d| d.of == (id, 1)), "{source:?}: {drawn:?}");
        }
        rig.act(Action::RemoveResult(id));
    }

    // Those of a series that was recorded nowhere are on the map once they are attached to time.
    let elsewhere = rig.run(rig.series(0), "highlights/way");
    assert!(rig.app.map.last.highlights.is_empty());
    rig.act(Action::AttachHighlights(elsewhere, true));
    assert_eq!(rig.app.map.last.highlights.len(), 3);
}

const NESTED: &str = r#"
NAME = "Nested"

def process(series):
    names = ["Drive", "City", "Quarter", "Street", "Crossing", "Light"]
    spans = [(0.0, 1e9), (20.0, 180.0), (50.0, 150.0), (80.0, 120.0), (95.0, 105.0), (99.0, 101.0)]
    found = [{"x": span, "label": name} for name, span in zip(names, spans)]
    return found + [{"x": 100.0, "label": "Stop"}, {"x": 100.0, "y": 0.0, "label": "Slowest"}]
"#;

#[test]
fn every_highlight_in_view_has_a_label_on_the_map_that_no_other_is_on() {
    let Some(mut rig) = Rig::new("nested", &[("highlights/nested.py", NESTED)]) else { return };
    let geo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated/geo");
    let file = rig.app.open(geo.join("decimal_degrees.mf4"));
    rig.settle();
    let ds = rig.app.dataset(file).unwrap().clone();
    let of = ds.series.iter().find(|s| s.name == "VehicleSpeed").unwrap();
    let key = SeriesKey { file, series: of.id };
    let found = guess(&ds, of.time_base, Kind::LatLon, |s| s.unit.clone());
    rig.act(Action::SetPosition(file, of.time_base, found, true));
    rig.act(Action::Plot(key));
    rig.act(Action::ShowTab(Tab::Geospatial));
    let marks = rig.run(key, "highlights/nested");
    let path = rig.app.path_of(key).unwrap();
    let track = rig.app.geo.track(&path).unwrap().clone();
    let [first, last] = track.times();
    let spans = [[0.0f64, 1e9], [20.0, 180.0], [50.0, 150.0], [80.0, 120.0], [95.0, 105.0]];
    let spans = spans.into_iter().chain([[99.0, 101.0], [100.0, 100.0], [100.0, 100.0]]);
    let spans: Vec<[f64; 2]> = spans.map(|[a, b]| [a.max(first), b.min(last)]).collect();

    // Whatever is in view of one, by where it was at so many times: it is labelled, and there.
    let look = |rig: &Rig, when: &str| -> usize {
        let last = &rig.app.map.last;
        let pane = last.pane.unwrap();
        let labels: Vec<Rect> = last.highlights.iter().filter_map(|d| d.label).collect();
        for (n, [a, b]) in spans.iter().enumerate() {
            let at = |i: i32| a + (b - a) * f64::from(i) / 400.0;
            let on = |t: f64| rig.app.map.on_screen(track.at(t)?);
            let seen = (0..=400).filter_map(|i| on(at(i))).any(|at| pane.shrink(2.0).contains(at));
            let drawn = last.highlights.iter().find(|d| d.of == (marks, n));
            let label = drawn.and_then(|d| d.label);
            assert!(!seen || label.is_some(), "{when}: the {n}th is in view and has no label");
        }
        for (i, label) in labels.iter().enumerate() {
            assert!(pane.contains_rect(*label), "{when}: {label:?} is not on the map");
            let on = labels[..i].iter().find(|other| other.intersects(*label));
            assert!(on.is_none(), "{when}: {label:?} is on {on:?}");
        }
        labels.len()
    };
    assert_eq!(look(&rig, "all of it"), 8);
    let wheel = |rig: &mut Rig, at: Pos2, notches: f32| {
        rig.hover(at);
        rig.frame_with(vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::Vec2::new(0.0, notches),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        }]);
        rig.settle();
    };
    // Ever closer to where all of them are and to an end of the longest, and turned at each step.
    for to in [100.0, 21.0, last] {
        rig.act(Action::FitAll);
        for step in 0..18 {
            let at = rig.app.map.on_screen(track.at(to).unwrap()).unwrap();
            let pane = rig.app.map.last.pane.unwrap();
            wheel(&mut rig, at.clamp(pane.min, pane.max), 1.0);
            let rose = rig.app.map.last.rose.expect("a wind rose").rect.center();
            for turned in 0..4 {
                look(&rig, &format!("at {to}, step {step}, turned {turned} times"));
                wheel(&mut rig, rose, 5.0);
            }
        }
    }

    // Where the map is only moved a little no label jumps: each goes along with it.
    rig.act(Action::FitAll);
    let at = rig.app.map.on_screen(track.at(100.0).unwrap()).unwrap();
    wheel(&mut rig, at, 4.0);
    let button = |pressed, pos| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let pane = rig.app.map.last.pane.unwrap();
    let from = pane.center();
    rig.hover(from);
    let before = rig.app.map.last.highlights.clone();
    rig.frame_with(vec![button(true, from)]);
    for i in 1..=8 {
        rig.frame_with(vec![egui::Event::PointerMoved(from + egui::vec2(4.0, 2.0) * i as f32)]);
    }
    rig.frame_with(vec![button(false, from + egui::vec2(32.0, 16.0))]);
    rig.settle();
    look(&rig, "moved a little");
    for was in &before {
        let is = rig.app.map.last.highlights.iter().find(|d| d.of == was.of).unwrap();
        let moved = is.label.unwrap().min - was.label.unwrap().min;
        let room = pane.shrink(40.0).contains_rect(was.label.unwrap());
        assert!(!room || (moved - egui::vec2(32.0, 16.0)).length() < 3.0, "{was:?}: {moved:?}");
    }
}

const THREE_TIMES: &str = r#"
NAME = "Three times"

def process(series):
    back = {"x": (130.0, 150.0), "label": "Back", "color": "magenta"}
    return [{"x": (30.0, 50.0), "label": "There"}, back]
"#;

#[test]
fn highlights_on_the_map_are_over_all_of_it_and_on_their_side_of_the_road() {
    let scripts = [("highlights/three.py", THREE_TIMES)];
    let Some(mut rig) = Rig::new("three times", &scripts) else { return };
    // A road to the east that is driven there, back, and there once more, 100 s each: what is
    // highlighted of the first time has all of the third one on it.
    let time: Vec<f64> = (0..3000).map(|i| f64::from(i) * 0.1).collect();
    let far = |t: f64| 1.0 - ((t / 100.0).rem_euclid(2.0) - 1.0).abs();
    let across = 111_194.9 * 54f64.to_radians().cos();
    let lon: Vec<f64> = time.iter().map(|t| 8.0 + 800.0 * far(*t) / across).collect();
    let lat: Vec<f64> = time.iter().map(|t| 54.0 + (t / 7.0).sin() / 111_194.9).collect();
    let mut file = hdf5_pure::FileBuilder::new();
    for (name, values) in
        [("time", &time), ("latitude", &lat), ("longitude", &lon), ("clock", &time)]
    {
        file.create_dataset(name).with_f64_data(values);
    }
    let path = rig.folder.join("road.h5");
    std::fs::write(&path, file.finish().unwrap()).unwrap();
    let file = rig.app.open(path);
    rig.settle();
    let ds = rig.app.dataset(file).unwrap().clone();
    let clock = ds.series.iter().find(|s| s.name == "clock").unwrap();
    let (key, base) = (SeriesKey { file, series: clock.id }, clock.time_base);
    let found = guess(&ds, base, Kind::LatLon, |s| s.unit.clone());
    rig.act(Action::SetPosition(file, base, found, true));
    rig.act(Action::Plot(key));
    rig.act(Action::ShowTab(Tab::Geospatial));
    rig.run(key, "highlights/three");

    // How many rows of the picture above and below the road are in a colour, in the column where it
    // was at a time.
    let of = rig.app.path_of(key).unwrap();
    let ink = carbon::tokens(rig.app.dark).post_highlight;
    let ground = carbon::tokens(rig.app.dark).background;
    let seen = |rig: &mut Rig, t: f64, ink: egui::Color32| -> [usize; 2] {
        rig.app.export.board = Arc::new(Mutex::new(Board::Own(None)));
        rig.act(Action::CopyMap);
        let board = rig.app.export.board.lock().unwrap();
        let Board::Own(Some(([w, h], bytes))) = &*board else { panic!("nothing was copied") };
        let track = rig.app.geo.track(&of).unwrap();
        let at = rig.app.map.on_screen(track.at(t).unwrap()).unwrap() + rig.app.map.moved(&of, t);
        let pane = rig.app.map.last.pane.unwrap();
        let part = (at - pane.min) / pane.size();
        let (x, y) = ((part.x * *w as f32) as usize, (part.y * *h as f32) as usize);
        let is = |y: &usize| {
            let pixel = &bytes[4 * (y * w + x)..][..3];
            pixel.iter().zip([ink.r(), ink.g(), ink.b()]).all(|(a, b)| a.abs_diff(b) < 6)
        };
        let near = 60 * h / pane.height() as usize;
        [(y - near..y).filter(is).count(), (y..y + near).filter(is).count()]
    };
    // The path alone: around it, and over the line of the other times.
    let [above, below] = seen(&mut rig, 40.0, ink);
    assert!(above > 1 && below > 1, "{above} above and {below} below");
    assert_eq!(seen(&mut rig, 90.0, ink), [0, 0], "nothing is highlighted there");

    // With a series beside it: around that, which is right of the way it went.
    rig.act(Action::AddToMap(vec![key]));
    let [above, below] = seen(&mut rig, 45.0, ink);
    assert!(below > above && below > 1, "there: {above} above and {below} below");
    assert_eq!(seen(&mut rig, 135.0, ink), [0, 0], "its script has that in another colour");
    let place = carbon::HIGHLIGHT_NAMES.iter().position(|name| *name == "Magenta").unwrap();
    let other = carbon::HIGHLIGHTS[usize::from(rig.app.dark)][place].ink;
    let [above, below] = seen(&mut rig, 135.0, other);
    assert!(above > below && above > 1, "back: {above} above and {below} below");

    // Where the plots show another time it is faint, as the path is.
    rig.app.pane.x_view = Some([210.0, 290.0]);
    rig.app.pane.x_follow = false;
    rig.settle();
    assert_eq!(seen(&mut rig, 45.0, ink), [0, 0]);
    let [_, below] = seen(&mut rig, 45.0, ground.lerp_to_gamma(ink, 0.35));
    assert!(below > 1, "{below}");
}

#[test]
fn a_picture_has_the_highlights_if_it_is_to_have_them() {
    let scripts = [("sine.py", SINE), ("highlights/marks.py", MARKS)];
    let Some(mut rig) = Rig::new("pictured", &scripts) else { return };
    let sine = rig.run(rig.series(0), "sine");
    let key = rig.result(sine).key();
    rig.run(key, "highlights/marks");
    let item = rig.app.pane.model.item_of(key).unwrap();
    let subject = rig.app.pane.subject(&rig.app, &[item]);
    assert!(subject.highlighted());
    rig.act(Action::Export(item));
    let window = rig.app.export.window.as_ref().expect("the window");
    let look = |highlights: bool| Look { highlights, ..window.page(0).look };
    let mut studio = Studio::default();
    let mut grounds = |look: &Look| {
        let sheet = studio.draw(&subject, &subject.plots, None, look).unwrap();
        sheet.pixels().unwrap().data().chunks(4).filter(|p| p[..3] == [0x9e, 0xf0, 0xf0]).count()
    };
    let with = grounds(&look(true));
    assert!(with > 1000, "the grounds of their labels: {with}");
    assert_eq!(grounds(&look(false)), 0);
}

// --- folders of scripts, and those of an AI -----------------------------------------------------

/// Doubles, and says so with `by`, which it gets from the module `_by`.
const WITH_HELPER: &str = "import _by\nNAME = 'Double'\ndef process(series):\n    \
                           return series.values * _by.BY\n";

#[test]
fn scripts_in_folders_are_run_and_told_apart() {
    let scripts = [
        ("timeseries/double.py", DOUBLE),
        ("timeseries/axles/double.py", WITH_HELPER),
        (
            "timeseries/axles/front/triple.py",
            "NAME = 'Triple'\nimport _by, _here\n\
          def process(series):\n    return series.values * (_by.BY + _here.MORE)\n",
        ),
        ("timeseries/axles/_old/no.py", "1 / 0"),
        ("analysis/axles/double.py", "import _by\n1 / 0"),
    ];
    let folders = ["timeseries/axles/front", "timeseries/axles/_old", "analysis/axles"];
    let Some(mut rig) = Rig::new("folders", &[]) else { return };
    let write = |rig: &Rig, name: &str, text: &str| {
        std::fs::write(rig.folder.join(name), text).unwrap();
    };
    for folder in folders {
        std::fs::create_dir_all(rig.folder.join(folder)).unwrap();
    }
    for (name, text) in scripts {
        write(&rig, name, text);
    }
    // One for all of them, and one that only those in a folder of a folder find.
    write(&rig, "_by.py", "BY = 2.0\n");
    write(&rig, "timeseries/axles/front/_here.py", "MORE = 1.0\n");
    rig.act(Action::ReloadScripts);

    let of = |rig: &Rig| {
        let all = rig.app.post.scripts().iter();
        all.map(|s| (s.key.clone(), s.name.clone())).collect::<Vec<_>>()
    };
    let found = of(&rig);
    let keys: Vec<&str> = found.iter().map(|(key, _)| key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "timeseries/double",
            "timeseries/axles/double",
            "timeseries/axles/front/triple",
            "analysis/axles/double"
        ]
    );
    // Two of a kind have one name: they are told apart by their folders. The third has its own.
    let names: Vec<&str> = found.iter().map(|(_, name)| name.as_str()).collect();
    assert_eq!(names[..3], ["Double", "axles/Double", "Triple"]);

    let key = rig.series(0);
    let values = rig.given(key).0;
    let times = |by: f64| values.iter().map(|v| v * by).collect::<Vec<_>>();
    for (script, by) in [
        ("timeseries/double", 2.0),
        ("timeseries/axles/double", 2.0),
        ("timeseries/axles/front/triple", 3.0),
    ] {
        let id = rig.run(key, script);
        assert!(close(&rig.samples(id).unwrap().0, &times(by)), "{script}");
    }
    let ids: Vec<FileId> = rig.app.post.results.iter().map(|d| d.id).collect();
    let says = rig.app.series_name(rig.result(ids[1]).key()).to_string();
    assert!(says.ends_with(" › axles/Double"), "{says}");
    // The nearest of a name is taken, once there is one, and what used the other is made again.
    let mut counted = rig.app.post.counted();
    write(&rig, "timeseries/axles/_by.py", "BY = 5.0\n");
    rig.act(Action::ReloadScripts);
    assert_eq!(rig.since(&mut counted)[1], 2);
    assert!(close(&rig.samples(ids[1]).unwrap().0, &times(5.0)));
    assert!(close(&rig.samples(ids[2]).unwrap().0, &times(6.0)));
    assert!(close(&rig.samples(ids[0]).unwrap().0, &times(2.0)));
}

#[test]
fn the_menu_of_scripts_has_their_folders() {
    let Some(mut rig) = Rig::new("menus", &[("double.py", DOUBLE)]) else { return };
    let deep = rig.folder.join("timeseries/axles/front");
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::write(deep.join("triple.py"), DOUBLE.replace("Double", "Triple")).unwrap();
    std::fs::write(deep.join("../rear.py"), DOUBLE.replace("Double", "Rear")).unwrap();
    rig.act(Action::ReloadScripts);
    let key = rig.series(0);
    rig.act(Action::Select(Selection::Series(key)));
    let items = |rig: &Rig| -> Vec<String> {
        rig.app.post.last.items.iter().map(|(name, _)| name.clone()).collect()
    };
    let at = |rig: &Rig, name: &str| {
        let all = &rig.app.post.last.items;
        all.iter().find(|(n, _)| n == name).map(|(_, r)| r.center()).expect("an item")
    };
    // Right below it, as it is selected.
    let (_, add) = rig.app.post.last.adds[0];
    rig.click(add.center());
    let shown = items(&rig);
    assert!(shown.starts_with(&["Double".into(), "axles".into()]), "{shown:?}");
    let folder = at(&rig, "axles");
    rig.hover(folder);
    let shown = items(&rig);
    assert!(shown.contains(&"Rear".into()) && shown.contains(&"front".into()), "{shown:?}");
    assert!(!shown.contains(&"Triple".into()), "{shown:?}");
    // Into the menu beside it, and from there into the next.
    let rear = at(&rig, "Rear");
    rig.hover(rear);
    let folder = at(&rig, "front");
    rig.hover(folder);
    let triple = at(&rig, "Triple");
    rig.click(triple);
    let made = rig.app.post.results.last().expect("a result");
    assert_eq!(made.script, "timeseries/axles/front/triple");
    assert!(!egui::Popup::is_any_open(&rig.ctx), "all of the menus are closed");
}

#[test]
fn a_folder_is_in_the_menu_though_there_is_nothing_beside_it() {
    let Some(mut rig) = Rig::new("only standard", &[]) else { return };
    rig.act(Action::AddStandard);
    let key = rig.series(0);
    rig.act(Action::Select(Selection::Series(key)));
    let items = |rig: &Rig| -> Vec<String> {
        rig.app.post.last.items.iter().map(|(name, _)| name.clone()).collect()
    };
    let (_, add) = rig.app.post.last.adds[0];
    rig.click(add.center());
    // What is there to set the scripts up is in one dialog.
    let last = ["Detailed Post Processing", "Open Scripts Folder", "Post Processing Settings…"];
    assert_eq!(items(&rig), [&["Standard Tools"], &last[..]].concat());
    let at = |rig: &Rig, name: &str| {
        let all = &rig.app.post.last.items;
        all.iter().find(|(n, _)| n == name).map(|(_, r)| r.center()).expect("an item")
    };
    let folder = at(&rig, "Standard Tools");
    rig.hover(folder);
    assert!(items(&rig).contains(&"Clean".to_owned()), "{:?}", items(&rig));

    let settings = at(&rig, "Post Processing Settings…");
    rig.click(settings);
    let dialog = |rig: &Rig| rig.app.post.last.dialog.clone().expect("the dialog");
    // Python starts again, and the scripts are read again.
    let made = rig.run(key, "timeseries/Standard Tools/clean");
    let count = |rig: &Rig| rig.app.post.counted().scripts;
    let before = count(&rig);
    rig.click(dialog(&rig).restart.center());
    assert!(count(&rig) > before && rig.result(made).failure.is_none(), "everything is made anew");
    std::fs::write(rig.folder.join("timeseries/double.py"), DOUBLE).unwrap();
    let there = |rig: &Rig| {
        let listed = dialog(rig).list.scripts.iter().any(|(key, _)| key == "timeseries/double");
        [listed, rig.app.post.script("timeseries/double").is_some()]
    };
    assert_eq!(there(&rig), [false; 2]);
    rig.click(dialog(&rig).reload.center());
    assert_eq!(there(&rig), [true; 2]);
    // Not of a folder that is only written there: that is not in force.
    rig.app.post.draft.as_mut().unwrap().folder = "/nowhere".to_owned();
    std::fs::remove_file(rig.folder.join("timeseries/double.py")).unwrap();
    rig.settle();
    rig.click(dialog(&rig).reload.center());
    assert!(rig.app.post.script("timeseries/double").is_some());
}

#[test]
fn what_an_ai_wrote_is_marked_and_so_is_what_is_made_of_it() {
    let Some(mut rig) = Rig::new("by ai", &[("double.py", DOUBLE)]) else { return };
    let marked = label::marked(&DOUBLE.replace("Double", "Twice"), "a model, 2026-12-23");
    let file = rig.folder.join("timeseries/twice.py");
    std::fs::write(&file, &marked).unwrap();
    // One that nobody saved, which has a helper among the scripts.
    std::fs::write(rig.folder.join("_by.py"), "BY = 3.0\n").unwrap();
    let drafts = rig.folder.join("llm/drafts/timeseries/a chat");
    std::fs::create_dir_all(&drafts).unwrap();
    let draft = label::marked(&WITH_HELPER.replace("Double", "Drafted"), "a model, 2026-12-23");
    std::fs::write(drafts.join("drafted.py"), draft).unwrap();
    rig.act(Action::ReloadScripts);

    let key = rig.series(0);
    let plain = rig.run(key, "double");
    let twice = rig.run(key, "twice");
    let of_plain = rig.run(rig.result(plain).key(), "double");
    let of_twice = rig.run(rig.result(twice).key(), "double");
    let drafted = "draft:timeseries/a chat/drafted";
    rig.act(Action::AddResult(key.into(), drafted.to_owned()));
    let drafted = rig.app.post.results.last().unwrap().id;
    let values: Vec<f64> = rig.given(key).0.iter().map(|v| v * 3.0).collect();
    assert!(close(&rig.samples(drafted).unwrap().0, &values));
    let by_ai =
        |rig: &Rig| [plain, twice, of_plain, of_twice, drafted].map(|id| rig.app.is_by_ai(id));
    assert_eq!(by_ai(&rig), [false, true, false, true, true]);
    let mark = rig.app.ai_mark(of_twice).unwrap();
    assert_eq!((mark.through, mark.by.as_str()), (Some(twice), "a model, 2026-12-23"));
    assert!(!rig.app.is_by_ai(rig.file));
    // Wherever it is named: in lists and menus, in legends, and in the tree by the label itself.
    for id in [twice, of_twice, drafted] {
        let key = rig.result(id).key();
        let (name, legend) = (rig.app.series_name(key), rig.app.legend(key));
        assert!(name.is_by_ai() && name.text().ends_with(" AI"), "{name}");
        assert!(legend.is_by_ai() && legend.text().contains(" AI"), "{legend}");
        assert!(!name.clone().without_ai().text().contains(" AI"));
    }
    assert!(!rig.app.series_name(rig.result(of_plain).key()).is_by_ai());
    rig.app.tree.search = rig.app.info(key).unwrap().name.clone();
    rig.settle();
    let labelled: Vec<FileId> = rig.app.tree.drawn.ai.iter().map(|(key, _)| key.file).collect();
    for id in [twice, of_twice, drafted] {
        assert!(labelled.contains(&id), "{id} of {labelled:?}");
    }
    assert_eq!(labelled.len(), 3);

    // A person has checked it: it has no label then, and nothing is run for that.
    let mut counted = rig.app.post.counted();
    rig.act(Action::ReviewScript("timeseries/twice".to_owned()));
    let draft = rig.app.post.draft.as_mut().expect("the dialog");
    assert_eq!(draft.script(), "timeseries/twice.py");
    assert!(draft.is_ai());
    draft.set_ai(false);
    assert!(!draft.is_ai());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), marked, "not before it is applied");
    apply(&mut rig);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), DOUBLE.replace("Double", "Twice"));
    rig.act(Action::ReloadScripts);
    assert_eq!(by_ai(&rig), [false, false, false, false, true]);
    assert_eq!(rig.since(&mut counted), [0, 0, 0], "what it makes stays as it is");
    // And back again.
    rig.act(Action::ReviewScript("timeseries/twice".to_owned()));
    rig.app.post.draft.as_mut().unwrap().set_ai(true);
    apply(&mut rig);
    rig.act(Action::ReloadScripts);
    assert_eq!(by_ai(&rig), [false, true, false, true, true]);
    assert!(rig.app.ai_mark(twice).unwrap().by.starts_with("an AI, 20"));
    assert_eq!(rig.since(&mut counted), [0, 0, 0]);
}

/// Click Apply in the dialog of the scripts.
fn apply(rig: &mut Rig) {
    rig.settle();
    let at = rig.app.post.last.dialog.as_ref().expect("the dialog").apply.center();
    rig.hover(at);
    for pressed in [true, false] {
        let (button, modifiers) = (egui::PointerButton::Primary, egui::Modifiers::NONE);
        rig.frame_with(vec![egui::Event::PointerButton { pos: at, button, pressed, modifiers }]);
    }
    rig.settle();
    assert!(rig.app.post.draft.is_none(), "it is applied");
}

#[test]
fn a_series_is_picked_by_typing_and_what_it_was_found_by_is_said() {
    let find =
        "from multi_viewer import Channel\nNAME = 'Minus'\nSETTINGS = {'other': Channel('')}\n\
        def process(series, other):\n    return series.values - other.at(series.time)\n";
    let scripts = [post::STANDARD.as_slice(), &[("minus.py", find)]].concat();
    let Some(mut rig) = Rig::new("typeahead", &scripts) else { return };
    let [run, ..] = two_runs(&mut rig);
    let torque = rig.within("run_2", "torque");
    rig.act(Action::SetAlias(Named::Series(torque), "moment".into()));
    let press = |rig: &mut Rig, key| {
        let event = |pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        rig.frame_with(vec![event(true)]);
        rig.frame_with(vec![event(false)]);
        rig.settle();
    };
    // How many aliases and how many series are suggested, over what else says that.
    let count = |rig: &mut Rig| {
        let written = rig.written();
        ["Alias", "Series"].map(|says| written.iter().filter(|l| *l == says).count())
    };
    let tags = |rig: &mut Rig, before: [usize; 2]| {
        let now = count(rig);
        [now[0] - before[0], now[1] - before[1]]
    };

    // In a list of series.
    rig.act(Action::DeriveDialogWith(run, EXPRESSION.into()));
    rig.click_on("add");
    let before = count(&mut rig);
    rig.click_on("series 0");
    assert_eq!(tags(&mut rig, before), [0, 0], "nothing is suggested before something is typed");
    rig.write("mom");
    assert_eq!(tags(&mut rig, before), [1, 0]);
    press(&mut rig, egui::Key::Enter);
    assert!(rig.written().iter().any(|line| line.contains("/run_2/torque")), "Enter took it");
    rig.click_on("add");
    let before = count(&mut rig);
    rig.click_on("series 1");
    rig.write("speed");
    assert_eq!(tags(&mut rig, before), [0, 2]);
    // Down to the second, over the end to the first, and up to the last.
    press(&mut rig, egui::Key::ArrowDown);
    press(&mut rig, egui::Key::ArrowDown);
    press(&mut rig, egui::Key::ArrowUp);
    press(&mut rig, egui::Key::Enter);
    assert!(rig.written().iter().any(|line| line.contains("/run_2/speed")), "{:?}", rig.written());
    press(&mut rig, egui::Key::Escape);

    // And in the field of one.
    let own = rig.within("run_1", "speed");
    let id = rig.run(own, "minus");
    let was = rig.result(id).settings.get("other").cloned();
    rig.act(Action::Select(Selection::Series(rig.result(id).key())));
    let gear = |rig: &Rig| rig.app.post.last.gears.iter().find(|(of, _)| *of == id).unwrap().1;
    rig.click(gear(&rig).center());
    let fields = rig.app.post.last.fields.clone();
    rig.click(fields.iter().find(|(name, _)| name == "other").expect("its settings").1.center());
    let before = count(&mut rig);
    rig.write("mom");
    assert_eq!(tags(&mut rig, before), [1, 0]);
    press(&mut rig, egui::Key::Enter);
    let is = rig.result(id).settings.get("other").cloned();
    assert_ne!(is, was);
    assert_eq!(post::channel_of(&is.unwrap()), Some(torque.series));
}
