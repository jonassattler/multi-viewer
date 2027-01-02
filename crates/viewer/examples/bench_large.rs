//! How the viewer copes with large files: the app driven headless, as the self-test does, and
//! timed -- opening, typing a search, reading series for plotting, and frames while zooming
//! and panning, egui's tessellation included.
//!
//! ```text
//! cargo run --release -p multi-viewer --example bench_large -- FILE… [--plots N] [--views]
//! ```
//! `--views` times the other ways to look at a file instead: the pointer over the plots, a time that
//! is out of order, the map with series beside the path if there is a position in the file, and what
//! scripts make -- highlights, analyses and KPIs -- if there is a Python with numpy.
//!
//! Make large files with `cargo run --release -p tsio --example gen_large -- DIR`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Event, Modifiers, MouseWheelUnit, PointerButton, Pos2, RawInput, Rect, Vec2};
use multi_viewer::ai::AiSettings;
use multi_viewer::app::{Action, App, Selection, SeriesData};
use multi_viewer::channels::{By, Dimension};
use multi_viewer::controls::Snap;
use multi_viewer::files::{FileId, SeriesKey, Status};
use multi_viewer::geo::guess::guess;
use multi_viewer::geo::Kind;
use multi_viewer::post::{self, PostSettings, ScriptKind};
use multi_viewer::settings::Settings;
use multi_viewer::tab::Tab;
use multi_viewer::tree::{Node, Row};
use tsmodel::TimeOverride;

/// Three hundred highlights, many of them inside of one another: what a map has the most to do with.
const MANY: &str = r#"
NAME = "Many"

def process(series):
    first, last = float(series.x[0]), float(series.x[-1])
    long = last - first
    found = []
    for i in range(300):
        middle = first + long * ((i * 37) % 300 + 0.5) / 300
        half = long * 0.4 / (1 + i % 60)
        span = (max(middle - half, first), min(middle + half, last))
        found.append({"x": span, "label": f"No. {i}"})
    return found
"#;

/// Three thousand moments that say the same, as the peaks of a long measurement do.
const PEAKS: &str = r#"
NAME = "Peaks"

def process(series):
    first, last = float(series.x[0]), float(series.x[-1])
    return [{"x": first + (last - first) * i / 3000, "label": "Peak"} for i in range(3000)]
"#;

const SIZE: Vec2 = Vec2::new(1600.0, 1000.0);

struct Bench {
    ctx: egui::Context,
    app: App,
}

impl Bench {
    /// One frame, laid out and tessellated; how long it took.
    fn frame(&mut self, events: Vec<Event>) -> Duration {
        let start = Instant::now();
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)),
            events,
            ..RawInput::default()
        };
        let app = &mut self.app;
        let output = self.ctx.run_ui(input, |ui| app.draw(ui));
        let _ = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        start.elapsed()
    }

    fn busy(&self) -> bool {
        self.app.jobs.busy() > 0
            || self.app.files.iter().any(|f| matches!(f.status, Status::Opening | Status::Loading))
            || self.app.data.values().any(|d| matches!(d, SeriesData::Loading))
            || self.app.pane.building()
            || self.app.post.busy()
            || self.app.analysis.building()
            || self.app.tab == Tab::Geospatial
                && (self.app.geo.loading() || self.app.map.last.loading)
    }

    /// Do it, and wait until it is done: how long that took, and the slowest frame meanwhile.
    fn act(&mut self, action: Action) -> String {
        let start = Instant::now();
        self.app.act(action);
        let worst = self.settle();
        format!(
            "{:.2} s; slowest frame meanwhile {:.1} ms",
            start.elapsed().as_secs_f64(),
            worst.as_secs_f64() * 1e3
        )
    }

    fn idle(&mut self) -> Vec<Duration> {
        (0..30).map(|_| self.frame(vec![])).collect()
    }

    /// The pointer from one side of `area` to the other.
    fn point(&mut self, area: Rect) -> Vec<Duration> {
        let at = |k: i32| Pos2::new(area.left() + area.width() * k as f32 / 40.0, area.center().y);
        (1..40).map(|k| self.frame(vec![Event::PointerMoved(at(k))])).collect()
    }

    /// The wheel over the middle of `area`: nearer, and back.
    fn zoom(&mut self, area: Rect) -> Vec<Duration> {
        self.frame(vec![Event::PointerMoved(area.center())]);
        let notch = |k: i32| Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: Vec2::new(0.0, if k < 20 { 1.0 } else { -1.0 }),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Modifiers::NONE,
        };
        (0..40).map(|k| self.frame(vec![notch(k)])).collect()
    }

    /// `area` dragged to the left, somewhat nearer than all of it.
    fn pan(&mut self, area: Rect) -> Vec<Duration> {
        let at = area.center();
        for _ in 0..6 {
            self.frame(vec![Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta: Vec2::new(0.0, 1.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Modifiers::NONE,
            }]);
        }
        let press = |pressed, pos| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(at), press(true, at)]);
        let to = |k: i32| at - Vec2::new(k as f32 * 6.0, 0.0);
        let out = (1..=40).map(|k| self.frame(vec![Event::PointerMoved(to(k))])).collect();
        self.frame(vec![press(false, to(40))]);
        out
    }

    /// All of these, of all there is on the map.
    fn moved_map(&mut self, what: &str) {
        let press = |pressed, pos| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        if let Some(at) = self.app.map.last.fit.map(|rect| rect.center()) {
            self.frame(vec![Event::PointerMoved(at), press(true, at)]);
            self.frame(vec![press(false, at)]);
            self.settle();
        }
        println!("    {} highlights on the map", self.app.map.last.highlights.len());
        self.hold(what);
        self.moved(what, self.app.map.last.pane.expect("a map"));
    }

    /// All of these, of what is in `area`.
    fn moved(&mut self, what: &str, area: Rect) {
        println!("  {what}, idle: {}", stats(self.idle()));
        println!("  {what}, pointer: {}", stats(self.point(area)));
        println!("  {what}, zoom: {}", stats(self.zoom(area)));
        println!("  {what}, pan: {}", stats(self.pan(area)));
    }

    fn a_plot(&self) -> Rect {
        self.app.pane.last.rows().next().and_then(|r| r.pane).expect("a plot drawn")
    }

    /// Frames for as long as it takes to look with a debugger where the time goes, if `BENCH_HOLD`
    /// names this place.
    fn hold(&mut self, place: &str) {
        if std::env::var("BENCH_HOLD").is_ok_and(|of| of == place) {
            println!("  holding: process {}", std::process::id());
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(20) {
                let still = std::env::var("BENCH_STILL").is_ok() || self.app.tab != Tab::Geospatial;
                match self.app.map.last.pane.filter(|_| !still) {
                    Some(pane) => self.zoom(pane),
                    None => self.idle(),
                };
            }
        }
    }

    fn no_highlights(&mut self) {
        let made: Vec<_> = self.app.post.results.iter().map(|d| d.id).collect();
        made.into_iter().for_each(|id| self.app.act(Action::CloseFile(id)));
        self.settle();
    }

    /// What the scripts said that found nothing.
    fn failures(&self) {
        for d in self.app.post.results.iter().filter_map(|d| d.failure.as_ref()) {
            println!("    {}", d.text);
        }
    }

    /// The other ways to look at some series of a file.
    fn views(&mut self, file: FileId, chosen: &[SeriesKey]) {
        self.act(Action::PlotAll(chosen.to_vec()));
        self.moved("plots", self.a_plot());

        let ds = self.app.dataset(file).expect("it is open").clone();
        let time = ds.series(chosen[0].series).expect("it is there").time_base;
        let found = guess(&ds, time, Kind::LatLon, |s| s.unit.clone());
        if let Some(found) = found {
            self.act(Action::FitAll);
            self.act(Action::SetPosition(file, time, Some(found), true));
            println!("  map: {}", self.act(Action::ShowTab(Tab::Geospatial)));
            self.moved_map("map");
            let many = Action::AddResult(chosen[0].into(), "highlights/many".to_owned());
            println!("  many highlights: {}", self.act(many));
            self.failures();
            self.moved_map("map with highlights");
            let two = chosen[..chosen.len().min(2)].to_vec();
            println!("  two series on it: {}", self.act(Action::AddToMap(two)));
            self.moved_map("map with both");
            self.no_highlights();
            let peaks = Action::AddResult(chosen[0].into(), "highlights/peaks".to_owned());
            println!("  peaks: {}", self.act(peaks));
            self.moved_map("map with peaks");
            self.no_highlights();
            self.moved_map("map with series");
            self.act(Action::FitAll);
            self.act(Action::ShowTab(Tab::TimeSeries));
        }

        // An x that goes back and forth, as one that is no time does.
        let other = chosen.last().expect("some are plotted").series;
        let back = TimeOverride::Series(other);
        println!("  x out of order: {}", self.act(Action::SetTime(file, time, back)));
        self.act(Action::FitAll);
        println!("  out of order, pointer: {}", stats(self.point(self.a_plot())));
        println!("  out of order, idle: {}", stats(self.idle()));
        self.hold("order");
        // What every plot is at where the pointer is, by the time of that.
        let was = self.app.settings.clone();
        self.app.settings.multi_cursor = true;
        self.app.settings.controls.snap = Snap::Time;
        println!("  out of order, a cursor on all: {}", stats(self.point(self.a_plot())));
        self.app.settings = was;
        self.act(Action::SetTime(file, time, TimeOverride::Reset));
        self.act(Action::FitAll);

        for (tab, script) in [
            (Tab::Analysis, "analysis/Standard Tools/spectrum"),
            (Tab::Analysis, "analysis/Standard Tools/spectrogram"),
            (Tab::Kpi, "kpi/Standard Tools/statistics"),
        ] {
            self.act(Action::ShowTab(tab));
            println!(
                "  {script}: {}",
                self.act(Action::AddResult(chosen[0].into(), script.into()))
            );
            self.failures();
            let area = match tab {
                Tab::Kpi => self.app.kpi.last.area,
                _ => self.app.analysis.last.area,
            };
            let on_page = (self.app.analysis.last.items.len(), self.app.kpi.last.tables.len());
            println!("    plots on the page and tables: {on_page:?}");
            self.moved(script.rsplit('/').next().unwrap_or(script), area);
        }
        self.act(Action::ShowTab(Tab::TimeSeries));
    }

    /// Frames until nothing is being read; the slowest frame meanwhile.
    fn settle(&mut self) -> Duration {
        // The first frame applies what was asked; the plots see it in the next.
        let mut worst = self.frame(vec![]);
        let start = Instant::now();
        loop {
            worst = worst.max(self.frame(vec![]));
            if !self.busy() {
                break;
            }
            if start.elapsed() > Duration::from_secs(600) {
                eprintln!("    gave up waiting after 10 minutes");
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        for _ in 0..3 {
            worst = worst.max(self.frame(vec![]));
        }
        worst
    }
}

/// Resident memory: the process's own (heap) and file pages mapped in (which the system
/// takes back when it needs them).
struct Rss;

impl std::fmt::Display for Rss {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        let field = |name: &str| {
            status
                .lines()
                .find(|l| l.starts_with(name))
                .and_then(|l| l.split_whitespace().nth(1)?.parse::<f64>().ok())
                .map_or(0.0, |kib| kib / 1024.0)
        };
        write!(f, "{:.0} MiB own + {:.0} MiB mapped file", field("RssAnon:"), field("RssFile:"))
    }
}

fn stats(mut d: Vec<Duration>) -> String {
    d.sort();
    let ms = |x: Duration| x.as_secs_f64() * 1e3;
    format!(
        "median {:.1} ms, 90% {:.1} ms, max {:.1} ms",
        ms(d[d.len() / 2]),
        ms(d[d.len() * 9 / 10]),
        ms(*d.last().unwrap())
    )
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let plots = args
        .iter()
        .position(|a| a == "--plots")
        .and_then(|i| args.get(i + 1)?.parse().ok())
        .unwrap_or(8usize);
    let files: Vec<PathBuf> = args
        .iter()
        .enumerate()
        .filter(|(i, a)| !a.starts_with("--") && (*i == 0 || args[i - 1] != "--plots"))
        .map(|(_, a)| PathBuf::from(a))
        .collect();
    let views = args.iter().any(|a| a == "--views");
    let mut b = Bench { ctx: egui::Context::default(), app: App::new() };
    let folder = std::env::temp_dir().join(format!("multi-viewer bench {}", std::process::id()));
    if views {
        for kind in ScriptKind::ALL {
            let folder = folder.join(kind.folder()).join(post::STANDARD_TOOLS);
            std::fs::create_dir_all(folder).expect("a folder for the scripts");
        }
        for (name, text) in post::STANDARD {
            std::fs::write(folder.join(name), text).expect("a script is written");
        }
        for (name, text) in [("many", MANY), ("peaks", PEAKS)] {
            let path = folder.join(format!("highlights/{name}.py"));
            std::fs::write(path, text).expect("a script is written");
        }
        let ai = AiSettings {
            folder: folder.join("llm").display().to_string(),
            ..AiSettings::default()
        };
        let python = std::env::var("MULTI_VIEWER_PYTHON").ok();
        let python = python.unwrap_or_else(|| post::default_python().to_owned());
        let post =
            PostSettings { python, folder: folder.display().to_string(), ..Default::default() };
        b.app.set_settings(Settings { post, ai, ..Settings::default() });
        b.app.want_scripts();
    }
    b.frame(vec![]);
    println!("start: {Rss}");

    for path in files {
        println!("\n{}", path.display());
        let t = Instant::now();
        let id = b.app.open(path.clone());
        let worst = b.settle();
        let f = b.app.file(id).unwrap();
        let n = f.dataset.as_ref().map_or(0, |d| d.series.len());
        println!(
            "  open: {:.2} s, {n} series, {:?}; slowest frame meanwhile {:.1} ms; {}",
            t.elapsed().as_secs_f64(),
            f.status,
            worst.as_secs_f64() * 1e3,
            Rss
        );

        if views {
            let ds = b.app.dataset(id).unwrap().clone();
            let all = ds.series.iter().filter(|s| s.name.starts_with("signal"));
            let all = all.map(|s| SeriesKey { file: id, series: s.id }).take(plots);
            b.views(id, &all.collect::<Vec<_>>());
            b.app.act(Action::CloseFile(id));
            b.settle();
            continue;
        }

        // A search typed a key at a time: each key rebuilds the list.
        let mut keys = Vec::new();
        for text in ["s", "si", "sig", "sign", "signal_00", "signal_001", "nothing"] {
            b.app.tree.search = text.into();
            keys.push(b.frame(vec![]));
        }
        println!("  search, a frame a key: {}", stats(keys));
        b.app.tree.search = "sig*1".into();
        b.frame(vec![]);
        let held: Vec<Duration> = (0..20).map(|_| b.frame(vec![])).collect();
        println!("  frames with a search typed in: {}", stats(held));
        b.app.tree.search.clear();
        b.frame(vec![]);

        // Opening the file in the list, and a group of it.
        let group = b.app.dataset(id).unwrap().groups.first().map(|g| g.id);
        b.app.tree.view.open(By::One(Dimension::File));
        b.frame(vec![]);
        let open = b.app.tree.rows.iter().any(|r| matches!(r, Row::File { open: true, .. }));
        if !open {
            b.app.tree.toggle(Node::File(id), false);
        }
        let listed = b.frame(vec![]);
        println!(
            "  opening it in the list, {} rows: {}",
            b.app.tree.rows.len(),
            stats(vec![listed])
        );
        if let Some(group) = group {
            b.app.tree.toggle(Node::Group(id, group), false);
            let opened = b.frame(vec![]);
            let rows = b.app.tree.rows.len();
            println!("  opening a group of it, {rows} rows: {}", stats(vec![opened]));
            b.app.act(Action::Select(Selection::Group(id, group)));
            b.frame(vec![]);
            let shown: Vec<Duration> = (0..20).map(|_| b.frame(vec![])).collect();
            println!("  frames with the group selected: {}", stats(shown));
        }

        // Plot series spread over the file.
        let ds = b.app.dataset(id).unwrap().clone();
        let candidates: Vec<SeriesKey> = ds
            .series
            .iter()
            .filter(|s| s.dtype.is_plottable() && !s.is_master && s.len > 1)
            .map(|s| SeriesKey { file: id, series: s.id })
            .collect();
        let step = (candidates.len() / plots.max(1)).max(1);
        let chosen: Vec<SeriesKey> = candidates.iter().step_by(step).take(plots).copied().collect();
        let samples: u64 = chosen.iter().filter_map(|k| ds.series(k.series)).map(|s| s.len).sum();
        let t = Instant::now();
        for &k in &chosen {
            b.app.act(Action::Plot(k));
        }
        let worst = b.settle();
        println!(
            "  plot {} series ({:.1} M samples): {:.2} s; slowest frame meanwhile {:.1} ms; {}",
            chosen.len(),
            samples as f64 / 1e6,
            t.elapsed().as_secs_f64(),
            worst.as_secs_f64() * 1e3,
            Rss
        );

        // Frames: idle, with a series shown in the right panel, zooming with the wheel over a
        // plot, panning by dragging one.
        let idle: Vec<Duration> = (0..30).map(|_| b.frame(vec![])).collect();
        println!("  idle frames: {}", stats(idle));
        b.app.act(Action::Select(Selection::Series(chosen[0])));
        b.frame(vec![]);
        let shown: Vec<Duration> = (0..20).map(|_| b.frame(vec![])).collect();
        println!("  frames with a plotted series selected: {}", stats(shown));
        b.app.act(Action::Select(Selection::None));
        let pane = b.app.pane.last.rows().next().and_then(|r| r.pane).expect("a plot drawn");
        let at = pane.center();
        b.frame(vec![Event::PointerMoved(at)]);
        let mut zoom = Vec::new();
        for k in 0..40 {
            let notches = if k < 20 { 1.0 } else { -1.0 };
            zoom.push(b.frame(vec![Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta: Vec2::new(0.0, notches),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Modifiers::NONE,
            }]));
        }
        println!("  zoom frames (wheel over a plot, all follow): {}", stats(zoom));
        for _ in 0..6 {
            b.frame(vec![Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta: Vec2::new(0.0, 1.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Modifiers::NONE,
            }]);
        }
        let press = |pressed, pos| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        b.frame(vec![press(true, at)]);
        let mut pan = Vec::new();
        for k in 1..=40 {
            let p = at + Vec2::new(-(k as f32) * 6.0, 0.0);
            pan.push(b.frame(vec![Event::PointerMoved(p)]));
        }
        b.frame(vec![press(false, at + Vec2::new(-240.0, 0.0))]);
        println!("  pan frames (drag a plot, all follow): {}", stats(pan));
        b.app.act(Action::FitAll);
        b.settle();
        b.app.act(Action::RemoveAll);
        b.settle();
        println!("  after removing the plots: {Rss}");
        std::thread::sleep(Duration::from_millis(400));
        println!("  and once the memory is given back: {Rss}");
    }
    let _ = std::fs::remove_dir_all(&folder);
}
