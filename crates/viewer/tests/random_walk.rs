//! Whatever is done to the window, nothing in it panics: a walk of clicks, drags, keys, odd texts
//! and sizes of the window that chance makes, the same each time. `WALK_STEPS` has it go on for
//! longer, `WALK_SEED` has it begin elsewhere, and `WALK_LOG` has it say what it does.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use multi_viewer::analysis::Act;
use multi_viewer::app::{Action, App, Selection, SeriesData, Transform};
use multi_viewer::figure::Pin;
use multi_viewer::files::{SeriesKey, Status};
use multi_viewer::layout::GroupMode;
use multi_viewer::names::Named;
use multi_viewer::tab::Tab;
use tsmodel::{TimeBaseId, TimeOverride};

/// Where something panicked in the viewer's own crates, and what it said, by the first walk that
/// found it.
static PANICS: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

struct Chance(u64);

impl Chance {
    fn of(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 11) % n.max(1) as u64) as usize
    }

    fn part(&mut self) -> f32 {
        self.of(10_001) as f32 / 10_000.0
    }

    fn one<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.of(of.len())]
    }
}

struct Walk {
    ctx: egui::Context,
    app: App,
    chance: Chance,
    size: Vec2,
    scale: f32,
    time: f64,
    /// Where something is written: mostly that is where there is something to click.
    written: Vec<Pos2>,
    /// All that was, for a while.
    seen: BTreeSet<String>,
    modifiers: Modifiers,
    folder: PathBuf,
}

const TEXTS: [&str; 22] = [
    "0",
    "-1",
    "1e999",
    "-1e308",
    "NaN",
    "0.00000000000000001",
    "99999999999999999999999",
    "1,5",
    "%",
    "speed",
    "a",
    " ",
    "\u{202E}abc",
    "🚗👩‍👩‍👧",
    "((((((((",
    "[a-",
    "*",
    "\\",
    "\"'`",
    "../../..",
    "é\u{301}\u{301}\u{301}",
    "x*2+",
];
const KEYS: [Key; 20] = [
    Key::Enter,
    Key::Escape,
    Key::Tab,
    Key::Space,
    Key::Backspace,
    Key::Delete,
    Key::ArrowUp,
    Key::ArrowDown,
    Key::ArrowLeft,
    Key::ArrowRight,
    Key::Home,
    Key::End,
    Key::PageUp,
    Key::PageDown,
    Key::A,
    Key::F,
    Key::Z,
    Key::Y,
    Key::X,
    Key::W,
];

fn texts(shape: &egui::Shape, clip: Rect, out: &mut Vec<Pos2>, seen: &mut BTreeSet<String>) {
    match shape {
        egui::Shape::Vec(all) => all.iter().for_each(|s| texts(s, clip, out, seen)),
        egui::Shape::Text(t) => {
            let rect = t.visual_bounding_rect().intersect(clip);
            if rect.is_positive() {
                out.push(rect.center());
                let says = t.galley.text();
                if says.len() < 60 && !says.contains(|c: char| c.is_ascii_digit()) {
                    seen.insert(says.to_owned());
                }
            }
        }
        _ => {}
    }
}

impl Walk {
    fn frame(&mut self, events: Vec<Event>) {
        self.time += 1.0 / 60.0;
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.time),
            // What a graphics card has at least that can show a window so large.
            max_texture_side: Some(16_384),
            events,
            ..RawInput::default()
        };
        let window = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        window.native_pixels_per_point = Some(self.scale);
        let app = &mut self.app;
        eframe::App::raw_input_hook(app, &self.ctx, &mut input);
        let output = self.ctx.run_ui(input, |ui| app.draw(ui));
        self.written.clear();
        for s in &output.shapes {
            texts(&s.shape, s.clip_rect, &mut self.written, &mut self.seen);
        }
        output.drop_without_applying_deltas();
    }

    fn settle(&mut self) {
        let start = Instant::now();
        let mut idle = 0;
        while idle < 2 && start.elapsed() < Duration::from_secs(20) {
            let busy = self.app.jobs.busy() > 0
                || self.app.files.iter().any(|f| f.status == Status::Opening)
                || self.app.data.values().any(|d| matches!(d, SeriesData::Loading))
                || self.app.pane.building();
            idle = if busy { 0 } else { idle + 1 };
            self.frame(vec![]);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn somewhere(&mut self) -> Pos2 {
        match self.chance.of(4) {
            0 => (self.size * Vec2::new(self.chance.part(), self.chance.part())).to_pos2(),
            _ if self.written.is_empty() => Pos2::ZERO,
            _ => {
                let at = self.chance.of(self.written.len());
                self.written[at] + Vec2::new(self.chance.part(), self.chance.part()) * 6.0
            }
        }
    }

    fn button(&self, pos: Pos2, button: PointerButton, pressed: bool) -> Event {
        Event::PointerButton { pos, button, pressed, modifiers: self.modifiers }
    }

    /// One thing after the other: what it was.
    fn step(&mut self) -> String {
        match self.chance.of(100) {
            0..=5 => self.asked(),
            6..=44 => {
                let at = self.somewhere();
                let button = match self.chance.of(8) {
                    0 => PointerButton::Secondary,
                    1 => PointerButton::Middle,
                    _ => PointerButton::Primary,
                };
                self.frame(vec![Event::PointerMoved(at)]);
                for _ in 0..=self.chance.of(2) {
                    self.frame(vec![self.button(at, button, true)]);
                    self.frame(vec![self.button(at, button, false)]);
                }
                format!("click {button:?} at {at:?}")
            }
            45..=59 => {
                let (from, to) = (self.somewhere(), self.somewhere());
                let button = self.chance.one(&[PointerButton::Primary, PointerButton::Middle]);
                self.frame(vec![Event::PointerMoved(from)]);
                self.frame(vec![self.button(from, button, true)]);
                for k in 1..=4 {
                    self.frame(vec![Event::PointerMoved(from + (to - from) * (k as f32 / 4.0))]);
                }
                self.frame(vec![self.button(to, button, false)]);
                format!("drag {button:?} from {from:?} to {to:?}")
            }
            60..=69 => {
                let at = self.somewhere();
                let by = Vec2::new(0.0, self.chance.one(&[-1.0, 1.0, -30.0, 30.0, 3000.0]));
                self.frame(vec![Event::PointerMoved(at)]);
                let wheel = Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: by,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: self.modifiers,
                };
                self.frame(vec![wheel]);
                format!("wheel {by:?} at {at:?}")
            }
            70..=79 => {
                let text = self.chance.one(&TEXTS);
                let times = self.chance.one(&[1, 1, 1, 1, 200]);
                if self.chance.of(2) == 0 {
                    self.key(Key::A, Modifiers::COMMAND);
                }
                self.frame(vec![Event::Text(text.repeat(times))]);
                format!("write {text:?} {times} times")
            }
            80..=91 => {
                let key = self.chance.one(&KEYS);
                let modifiers = self.chance.one(&[
                    Modifiers::NONE,
                    Modifiers::NONE,
                    Modifiers::COMMAND,
                    Modifiers::SHIFT,
                    Modifiers::ALT,
                ]);
                self.key(key, modifiers);
                format!("press {key:?} with {modifiers:?}")
            }
            92..=94 => {
                let (w, h) = self.chance.one(&[
                    (1500.0, 900.0),
                    (1500.0, 900.0),
                    (800.0, 500.0),
                    (400.0, 300.0),
                    (3000.0, 200.0),
                    (250.0, 1400.0),
                    (120.0, 80.0),
                    (1.0, 1.0),
                ]);
                self.size = Vec2::new(w, h);
                self.scale = self.chance.one(&[1.0, 1.0, 1.25, 2.0, 0.5]);
                self.frame(vec![]);
                format!("window of {:?} with {} pixels a point", self.size, self.scale)
            }
            95..=96 => {
                let tabs = [Tab::TimeSeries, Tab::Geospatial, Tab::Analysis, Tab::Kpi];
                let tab = self.chance.one(&tabs);
                self.app.act(Action::ShowTab(tab));
                self.settle();
                format!("show {tab:?}")
            }
            97 if self.app.files.len() < 4 => {
                let files = files(&self.folder);
                let path = files[self.chance.of(files.len())].clone();
                let says = format!("open {}", path.display());
                self.app.open(path);
                self.settle();
                says
            }
            97 => {
                let series = self.series();
                if series.is_empty() {
                    return "nothing to plot".to_owned();
                }
                let key = series[self.chance.of(series.len())];
                self.app.act(Action::Toggle(key));
                self.settle();
                format!("plot {key:?}")
            }
            98 => {
                self.modifiers = self.chance.one(&[
                    Modifiers::NONE,
                    Modifiers::NONE,
                    Modifiers::COMMAND,
                    Modifiers::SHIFT,
                    Modifiers::ALT,
                ]);
                self.frame(vec![Event::ModifiersChanged(self.modifiers)]);
                format!("hold {:?}", self.modifiers)
            }
            _ => {
                self.time += 5.0;
                self.settle();
                "wait".to_owned()
            }
        }
    }

    fn series(&self) -> Vec<SeriesKey> {
        let there = self.app.files.iter().filter_map(|f| Some((f.id, self.app.dataset(f.id)?)));
        there
            .flat_map(|(file, ds)| {
                ds.series.iter().map(|s| SeriesKey { file, series: s.id }).collect::<Vec<_>>()
            })
            .collect()
    }

    /// What is some clicks away, or a number that is hard to come by with a field.
    fn asked(&mut self) -> String {
        let series = self.series();
        let one = (!series.is_empty()).then(|| series[self.chance.of(series.len())]);
        let app = &mut self.app;
        let numbers = [0.0, 1.0, -1.0, 1e-300, 1e300, -1e300, f64::MIN_POSITIVE, 0.5, 1e9, -3600.0];
        let mut what = self.chance.of(31);
        // Under a dialog there is nothing to ask for.
        if self.ctx.memory(|m| m.top_modal_layer()).is_some() {
            what = 100;
        }
        match (what, one) {
            (0, _) => app.units_draft = Some(app.settings.units.clone()),
            (1, _) => app.controls_draft = Some(app.settings.controls),
            (2, _) => {
                app.plot_settings_draft =
                    Some(multi_viewer::plot_settings::Draft::new(&app.settings));
            }
            (3, _) => app.table_settings_draft = Some(app.settings.relative_percent),
            (4, _) => {
                app.locale_draft = Some(multi_viewer::locale_settings::Draft::new(&app.settings));
            }
            (5, _) => {
                let terms = &app.settings.terms;
                app.advanced_draft = Some(multi_viewer::advanced::Draft::new(terms));
            }
            (6, _) => app.about = true,
            (7, _) => app.watermark_draft = Some(app.settings.watermark.clone()),
            (8, _) => app.act(Action::PostDialog),
            (9, _) => app.act(Action::MapsDialog),
            (10, _) => app.act(Action::ShowChat(self.chance.of(3) > 0)),
            (11, _) => app.act(Action::DbcDialogAll),
            (12, _) => app.act(Action::FitAll),
            (13, _) => app.act(Action::MultiCursor(self.chance.of(2) == 0)),
            (14, _) => app.act(Action::Page(Act::Add)),
            (15, _) => {
                let window = [self.chance.one(&numbers), self.chance.one(&numbers)];
                app.act(Action::SetWindow(window));
            }
            (16, Some(key)) => app.act(Action::AliasDialog(Named::Series(key))),
            (17, Some(key)) => app.act(Action::DeriveDialog(key.into(), None)),
            (18 | 19, Some(key)) => app.act(Action::SetTransform(
                key,
                Transform {
                    shift: self.chance.one(&numbers),
                    offset: self.chance.one(&numbers),
                    scale: self.chance.one(&numbers),
                },
            )),
            (20, Some(key)) => {
                let bases = app.dataset(key.file).map_or(0, |ds| ds.time_bases.len());
                let base = TimeBaseId(self.chance.of(bases) as u32);
                let [start, step] = [self.chance.one(&numbers), self.chance.one(&numbers)];
                let time = match self.chance.of(4) {
                    0 => TimeOverride::Uniform { start, step },
                    1 => TimeOverride::Counted { index: Some(key.series), start, step },
                    2 => TimeOverride::Series(key.series),
                    _ => TimeOverride::Reset,
                };
                app.act(Action::SetTime(key.file, base, time));
            }
            (21, Some(_)) => {
                let some: Vec<SeriesKey> =
                    (0..5).map(|_| series[self.chance.of(series.len())]).collect();
                let modes = [GroupMode::Separate, GroupMode::Same, GroupMode::Shared];
                app.act(Action::PlotGroup(some, self.chance.one(&modes)));
            }
            (22..=24, Some(key)) => {
                let scripts: Vec<String> =
                    app.scripts_for(key).iter().map(|s| s.key.clone()).collect();
                if !scripts.is_empty() {
                    let script = scripts[self.chance.of(scripts.len())].clone();
                    app.act(Action::AddResult(key.into(), script));
                }
            }
            (25, _) => app.act(Action::ExportAll),
            (26 | 27, _) => {
                let plots: Vec<_> = app.pane.model.items.iter().map(|item| item.id).collect();
                if !plots.is_empty() {
                    let plot = plots[self.chance.of(plots.len())];
                    let export = what == 26;
                    app.act(if export { Action::Export(plot) } else { Action::Ungroup(plot) });
                }
            }
            (28, Some(key)) => app.act(Action::DbcDialog(key.file)),
            (29, Some(key)) => app.act(Action::Pin(Pin {
                time: self.chance.one(&numbers),
                key,
                everywhere: self.chance.of(2) == 0,
            })),
            (_, Some(key)) => app.act(Action::Select(Selection::Series(key))),
            (_, None) => {}
        }
        self.settle();
        format!("ask for {what} of {one:?}")
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            let event = Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
            self.frame(vec![event]);
        }
    }
}

fn testdata(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated").join(name)
}

/// Files with many series, with none that can be plotted, with positions, and of odd values.
fn files(folder: &Path) -> Vec<PathBuf> {
    let odd = folder.join("odd.csv");
    let mut text = String::from("time,none,same,huge,tiny,jumps,one,text\n");
    for i in 0..300 {
        let huge = [1e308, -1e308, 0.0][i % 3];
        let one = if i == 7 { "5" } else { "" };
        text += &format!("{},,3,{huge:e},{}e-310,{},{one},\"t {i}\"\n", i / 2, i, (i % 7) * 1000);
    }
    std::fs::write(&odd, text).unwrap();
    let empty = folder.join("few.csv");
    std::fs::write(&empty, "time;a;b\n1;2;3\n1;5;6\n").unwrap();
    let mut all: Vec<PathBuf> = [
        "geo/bremen.h5",
        "geo/split_degrees.mf4",
        "geo/displacement.rsp",
        "mdf/can_bus_logging.mf4",
        "mdf/v400_arrays_structs.mf4",
        "hdf5/types.h5",
        "parquet/empty_rows.parquet",
    ]
    .map(testdata)
    .to_vec();
    all.extend([odd, empty]);
    all
}

fn walk(seed: u64, steps: usize, folder: &Path, python: &str) {
    let log = std::env::var_os("WALK_LOG").is_some();
    let own = folder.join(format!("walk {seed}"));
    let mut walk = Walk {
        ctx: egui::Context::default(),
        app: App::new(),
        chance: Chance(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
        size: Vec2::new(1500.0, 900.0),
        scale: 1.0,
        time: 0.0,
        written: Vec::new(),
        seen: BTreeSet::new(),
        modifiers: Modifiers::NONE,
        folder: own.clone(),
    };
    let mut settings = walk.app.settings.clone();
    settings.post.python = python.to_owned();
    settings.post.folder = format!("scripts {seed}");
    settings.ai.folder = format!("llm {seed}");
    walk.app.set_settings(settings);
    std::fs::create_dir_all(&own).unwrap();
    multi_viewer::post::first_start(Path::new(&format!("scripts {seed}"))).unwrap();
    walk.app.keep_maps_in(own.join("maps"));
    for path in files(&own) {
        walk.app.open(path);
    }
    walk.settle();
    let map = ["geo/made_up.mbtiles", "geo/made_up_vector.mbtiles"][seed as usize % 2];
    walk.app.act(Action::AddMap(testdata(map), false));
    walk.settle();
    let ready = walk.app.files.iter().filter(|f| f.status == Status::Ready).count();
    assert!(ready >= 7, "only {ready} files are open to walk with");
    for n in 0..steps {
        let start = Instant::now();
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| walk.step()));
        match done {
            Ok(what) if log => println!("{seed}/{n}: {what}"),
            Ok(_) => {}
            Err(_) => {
                println!("walk {seed} fell at step {n}");
                return;
            }
        }
        assert!(start.elapsed() < Duration::from_secs(25), "walk {seed} took so long for step {n}");
    }
    if log {
        println!("{seed} saw {:?}", walk.seen);
    }
}

/// A short walk with every run of the tests; `WALKS`, `WALK_STEPS` and `WALK_SEED` size it.
#[test]
fn nothing_that_is_done_to_the_window_is_a_panic() {
    walk_the_window(2, 100);
}

/// The long walk of some 20 minutes, on request: `cargo test --test random_walk -- --ignored`.
#[test]
#[ignore = "takes some 20 minutes: run it before a release, or when the walk itself changes"]
fn a_long_walk_is_no_panic_either() {
    walk_the_window(8, 500);
}

fn walk_the_window(walks: u64, steps: usize) {
    // One at a time: the walks change the environment and the working directory of the process.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let folder =
        std::env::temp_dir().join(format!("multi-viewer walk {} {walks}", std::process::id()));
    let bin = folder.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    // Nothing of the one who runs this is read or written, and no program of theirs is started:
    // a click may be on what shows a folder, or asks for a file.
    let python = std::env::var("MULTI_VIEWER_PYTHON").ok().filter(|p| !p.is_empty());
    let python = python.or_else(|| {
        let places = std::env::var_os("PATH")?;
        let there = std::env::split_paths(&places).map(|place| place.join("python3"));
        there.into_iter().find(|p| p.is_file()).map(|p| p.display().to_string())
    });
    let python = python.unwrap_or_default();
    for name in ["HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_CONFIG_HOME", "XDG_RUNTIME_DIR"] {
        std::env::set_var(name, folder.join("home"));
    }
    std::env::set_var("PATH", &bin);
    // What is written into the field for a folder may be made one. So the folders that are set are
    // named from here, deep enough for every ../ there is among the texts.
    let here = folder.join("one/two/three/four/five/six");
    std::fs::create_dir_all(&here).unwrap();
    std::env::set_current_dir(&here).unwrap();
    std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/none");
    // Nor is anybody asked anything, wherever it would connect the AI Chat to.
    std::env::set_var("ALL_PROXY", "http://127.0.0.1:1");
    for name in ["HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY"] {
        std::env::remove_var(name);
        std::env::remove_var(name.to_lowercase());
    }
    std::env::remove_var("DISPLAY");
    std::env::remove_var("WAYLAND_DISPLAY");

    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let own = info.location().filter(|at| !at.file().contains("tests/random_walk"));
        let Some(at) = own else { return hook(info) };
        let thread = std::thread::current();
        let says = info.payload_as_str().unwrap_or_default().to_owned();
        // Where it was in the viewer: what panics is often in egui or the standard library.
        let trace = std::backtrace::Backtrace::force_capture().to_string();
        let ours = |name: &&str| name.contains("multi_viewer::") || name.contains("basemap::");
        let calls = trace.lines().filter_map(|line| line.trim().split_once(": ").map(|(_, f)| f));
        let calls: Vec<&str> = calls.filter(ours).take(6).collect();
        let place = format!("{at} in {}", calls.first().unwrap_or(&"nothing of the viewer"));
        let of = format!("{says} [{}] {calls:#?}", thread.name().unwrap_or_default());
        PANICS.lock().unwrap_or_else(|e| e.into_inner()).entry(place).or_insert(of);
    }));
    let of = |name: &str| std::env::var(name).ok().and_then(|n| n.parse::<usize>().ok());
    let steps = of("WALK_STEPS").unwrap_or(steps);
    let first = of("WALK_SEED").unwrap_or(1) as u64;
    let walks = of("WALKS").map_or(walks, |n| n as u64);
    std::thread::scope(|s| {
        for seed in first..first + walks {
            let (folder, python) = (&folder, &python);
            let thread = std::thread::Builder::new().name(format!("walk {seed}"));
            thread.spawn_scoped(s, move || walk(seed, steps, folder, python)).unwrap();
        }
    });
    let panics = std::mem::take(&mut *PANICS.lock().unwrap());
    // All it made is in there. Windows does not let go of a folder that somebody is in.
    std::env::set_current_dir(std::env::temp_dir()).unwrap();
    let _ = std::fs::remove_dir_all(&folder);
    assert!(panics.is_empty(), "{panics:#?}");
}
