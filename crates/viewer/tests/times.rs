//! Times are always there to be read: the numbers of the time axes are never cut off at the edge
//! of a plot, and the timeline always says from when to when the plots are.

use std::path::Path;
use std::time::{Duration, Instant};

use egui::{Pos2, RawInput, Rect, Vec2};
use multi_viewer::app::{Action, App, SeriesData, Transform};
use multi_viewer::carbon;
use multi_viewer::files::{FileId, SeriesKey, Status};
use multi_viewer::layout::GroupMode;
use multi_viewer::settings::Settings;
use plotcore::{Align, MarkKind, Scene, TextRole};

struct Rig {
    ctx: egui::Context,
    app: App,
    size: Vec2,
}

impl Rig {
    fn new() -> Rig {
        let mut rig =
            Rig { ctx: egui::Context::default(), app: App::new(), size: Vec2::new(1500.0, 900.0) };
        rig.frame();
        rig
    }

    fn frame(&mut self) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            ..RawInput::default()
        };
        let app = &mut self.app;
        self.ctx.run_ui(input, |ui| app.draw(ui)).drop_without_applying_deltas();
    }

    fn settle(&mut self) {
        let start = Instant::now();
        self.frame();
        while self.app.jobs.busy() > 0
            || self.app.files.iter().any(|f| matches!(f.status, Status::Opening | Status::Loading))
            || self.app.data.values().any(|d| matches!(d, SeriesData::Loading))
            || self.app.pane.building()
        {
            self.frame();
            assert!(start.elapsed() < Duration::from_secs(60));
            std::thread::sleep(Duration::from_millis(1));
        }
        (0..3).for_each(|_| self.frame());
    }

    fn act(&mut self, action: Action) {
        self.app.act(action);
        self.settle();
    }

    fn open(&mut self, name: &str) -> FileId {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated");
        let id = self.app.open(data.join(name));
        self.settle();
        assert_eq!(self.app.file(id).unwrap().status, Status::Ready, "{name}");
        id
    }

    fn keys(&self, file: FileId) -> Vec<SeriesKey> {
        let ds = self.app.dataset(file).unwrap();
        ds.series.iter().map(|s| SeriesKey { file, series: s.id }).collect()
    }

    fn show(&mut self, [a, b]: [f64; 2]) {
        self.app.pane.x_view = Some([a, b]);
        self.app.pane.x_follow = false;
        (0..3).for_each(|_| self.frame());
        let is = self.app.pane.x_view.expect("a window");
        let near = (is[0] - a).abs().max((is[1] - b).abs()) <= (b - a) * 1e-6;
        assert!(near, "{is:?} is shown, not {a} to {b}");
    }

    fn wide(&self, text: &str) -> f64 {
        let font = carbon::mono(carbon::LABEL);
        let ink = egui::Color32::WHITE;
        let galley = self.ctx.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), font, ink));
        f64::from(galley.size().x)
    }

    /// The numbers under a plot, and how far each is over its left and its right edge.
    fn numbers(&self, scene: &Scene) -> Vec<(String, f64)> {
        let numbers = scene.over.iter().filter(|m| {
            m.kind == MarkKind::Text && m.role == TextRole::Tick && m.across == Align::Middle
        });
        let over = |m: &plotcore::Mark| {
            let half = self.wide(&m.text) / 2.0;
            (m.text.clone(), (half - m.x0).max(m.x0 + half - scene.width))
        };
        numbers.map(over).collect()
    }

    /// All numbers under the plots, none of which may be cut off.
    fn whole_numbers(&self, when: &str) -> Vec<String> {
        let mut all = Vec::new();
        for row in self.app.pane.last.rows() {
            let scene = self.app.pane.scene(row.id).expect("it is drawn");
            for (text, over) in self.numbers(scene) {
                assert!(over <= 0.0, "{when}: {text} is cut off by {over:.1} px");
                all.push(text);
            }
        }
        all
    }
}

const DRIVE: &str = "geo/split_degrees_greenwich.parquet";

#[test]
fn no_time_under_a_plot_is_cut_off() {
    let mut rig = Rig::new();
    let file = rig.open(DRIVE);
    let key = *rig.keys(file).last().unwrap();
    rig.act(Action::Plot(key));
    let [t0, t1] = rig.app.pane.extent.expect("there is something");
    let mut longest = 0;
    for only_seconds in [false, true] {
        rig.app.set_settings(Settings { only_seconds, ..rig.app.settings.clone() });
        for wide in [700.0, 1000.0, 1337.0, 1500.0, 1900.0] {
            rig.size.x = wide;
            // Ever closer, to an end of it that is on a step and to ones that are not.
            for k in 0..22 {
                let span = (t1 - t0) / 1.7f64.powi(k);
                for end in [t1, t0 + span, (t0 + (t1 - t0) * 0.6).ceil()] {
                    rig.show([end - span, end]);
                    let when = format!("{span} s up to {end}, {wide} px wide");
                    let texts = rig.whole_numbers(&when);
                    assert!(!texts.is_empty(), "{when}: no times");
                    longest = texts.iter().map(String::len).fold(longest, usize::max);
                }
            }
        }
    }
    assert!(longest >= 10, "none of them was long: {longest}");
}

#[test]
fn a_recording_of_days_has_its_times_whole_too() {
    let mut rig = Rig::new();
    let file = rig.open(DRIVE);
    let key = *rig.keys(file).last().unwrap();
    rig.act(Action::Plot(key));
    // As if it had begun long before: a hundred hours are nine characters before the fraction.
    let later = Transform { shift: 500_000.0, ..Transform::default() };
    rig.act(Action::SetTransform(key, later));
    rig.act(Action::FitAll);
    let [t0, t1] = rig.app.pane.extent.expect("there is something");
    assert!(t0 >= 500_000.0 && t1 > 504_000.0);
    for k in 0..40 {
        let span = (t1 - t0) / 1.6f64.powi(k);
        // Up to 140 hours, on a step however near it is.
        rig.show([504_000.0 - span, 504_000.0]);
        rig.whole_numbers(&format!("{span} s"));
    }
}

#[test]
fn the_plots_stay_where_they_are_while_it_is_zoomed() {
    let mut rig = Rig::new();
    let file = rig.open(DRIVE);
    let key = *rig.keys(file).last().unwrap();
    rig.act(Action::Plot(key));
    let [t0, t1] = rig.app.pane.extent.expect("there is something");
    rig.show([t0, t1]);
    let right = rig.app.pane.last.pane_x.unwrap()[1];
    for k in 0..12 {
        rig.show([t0, t0 + (t1 - t0) / 1.8f64.powi(k)]);
        assert_eq!(rig.app.pane.last.pane_x.unwrap()[1], right, "at the {k}th step");
    }
}

#[test]
fn plots_one_below_the_other_have_their_times_whole() {
    let mut rig = Rig::new();
    let file = rig.open(DRIVE);
    let keys = rig.keys(file);
    rig.act(Action::PlotAll(keys[..3].to_vec()));
    let group = rig.app.pane.last.items[0].id;
    for mode in [GroupMode::Shared, GroupMode::Same] {
        rig.act(Action::SetMode(group, mode));
        let [t0, t1] = rig.app.pane.extent.expect("there is something");
        for k in 0..12 {
            rig.show([t0, t0 + (t1 - t0) / 1.9f64.powi(k)]);
            rig.whole_numbers(&format!("{mode:?} at the {k}th step"));
        }
    }
}

#[test]
fn the_timeline_always_says_from_when_to_when() {
    let mut rig = Rig::new();
    let file = rig.open(DRIVE);
    let key = *rig.keys(file).last().unwrap();
    rig.act(Action::Plot(key));
    let [t0, t1] = rig.app.pane.extent.expect("there is something");
    for wide in [620.0, 800.0, 1500.0] {
        rig.size.x = wide;
        for part in [0.9, 0.5, 0.2, 0.05, 0.001] {
            for at in [0.0, 0.03, 0.3, 0.5, 0.8, 0.97, 1.0] {
                let span = (t1 - t0) * part;
                let from = t0 + (t1 - t0 - span) * at;
                rig.show([from, from + span]);
                let last = &rig.app.pane.last;
                let when = format!("{part} of it at {at}, {wide} px wide");
                assert!(last.shown.is_some(), "{when}");
                assert!(!last.shown_at.is_empty(), "{when}: it is not written");
                for (i, r) in last.shown_at.iter().enumerate() {
                    let track = last.track.expand(0.5);
                    assert!(track.contains_rect(*r) || track.width() < r.width(), "{when}: {r:?}");
                    let apart = last.shown_at[..i].iter().all(|o| !o.intersects(*r));
                    assert!(apart, "{when}: one is on the other");
                }
            }
        }
    }
}
