//! How the viewer copes with large files: the app driven headless, as the self-test does, and
//! timed -- opening, typing a search, reading series for plotting, and frames while zooming
//! and panning, egui's tessellation included.
//!
//! ```text
//! cargo run --release -p multi-viewer --example bench_large -- FILE… [--plots N]
//! ```
//! Make large files with `cargo run --release -p tsio --example gen_large -- DIR`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Event, Modifiers, MouseWheelUnit, PointerButton, Pos2, RawInput, Rect, Vec2};
use multi_viewer::app::{Action, App, Selection, SeriesData};
use multi_viewer::files::{SeriesKey, Status};
use multi_viewer::tree::{Node, Row};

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
    let mut b = Bench { ctx: egui::Context::default(), app: App::new() };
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
}
