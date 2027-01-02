//! Gestures on a y axis: left drag and the wheel shift it, right drag and Ctrl+wheel scale it.
//! X stays as it is. The axis under the pointer is the one that moves.

use std::path::Path;
use std::time::{Duration, Instant};

use egui::{
    Event, Modifiers, MouseWheelUnit, PointerButton, Pos2, RawInput, Rect, TouchPhase, Vec2,
};
use multi_viewer::app::{Action, App, SeriesData};
use multi_viewer::files::{FileId, SeriesKey, Status};
use multi_viewer::layout::{AxisSide, Dragged, GroupMode, Target};
use multi_viewer::tab::Tab;
use multi_viewer::tree::Confirm;
use plotcore::Scene;

struct Rig {
    ctx: egui::Context,
    app: App,
    size: Vec2,
}

impl Rig {
    fn new() -> Rig {
        let mut rig =
            Rig { ctx: egui::Context::default(), app: App::new(), size: Vec2::new(1500.0, 900.0) };
        rig.frame(vec![], Modifiers::NONE);
        rig
    }

    fn frame(&mut self, events: Vec<Event>, modifiers: Modifiers) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events: [Event::ModifiersChanged(modifiers)].into_iter().chain(events).collect(),
            ..RawInput::default()
        };
        let app = &mut self.app;
        self.ctx.run_ui(input, |ui| app.draw(ui)).drop_without_applying_deltas();
    }

    fn settle(&mut self) {
        let start = Instant::now();
        self.frame(vec![], Modifiers::NONE);
        while self.app.jobs.busy() > 0
            || self.app.files.iter().any(|f| matches!(f.status, Status::Opening | Status::Loading))
            || self.app.data.values().any(|d| matches!(d, SeriesData::Loading))
            || self.app.pane.building()
            || self.app.analysis.building()
        {
            self.frame(vec![], Modifiers::NONE);
            assert!(start.elapsed() < Duration::from_secs(60));
            std::thread::sleep(Duration::from_millis(1));
        }
        (0..3).for_each(|_| self.frame(vec![], Modifiers::NONE));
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

    fn hover(&mut self, at: Pos2) {
        self.hover_with(at, Modifiers::NONE);
    }

    fn hover_with(&mut self, at: Pos2, modifiers: Modifiers) {
        self.frame(vec![Event::PointerMoved(at)], modifiers);
        self.frame(vec![], modifiers);
    }

    fn wheel(&mut self, at: Pos2, notches: f32, modifiers: Modifiers) {
        self.hover(at);
        let event = Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: Vec2::new(0.0, notches),
            phase: TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers,
        };
        self.frame(vec![event], modifiers);
        self.settle();
    }

    fn drag(&mut self, from: Pos2, to: Pos2, button: PointerButton) {
        self.hover(from);
        self.frame(
            vec![Event::PointerButton {
                pos: from,
                button,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
            Modifiers::NONE,
        );
        for k in 1..=4 {
            let t = k as f32 / 4.0;
            let at = from + (to - from) * t;
            self.frame(vec![Event::PointerMoved(at)], Modifiers::NONE);
        }
        self.frame(
            vec![Event::PointerButton {
                pos: to,
                button,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
            Modifiers::NONE,
        );
        self.settle();
    }

    fn drag_alt(&mut self, from: Pos2, to: Pos2) {
        self.frame(vec![Event::ModifiersChanged(Modifiers::ALT)], Modifiers::ALT);
        self.hover_with(from, Modifiers::ALT);
        self.frame(
            vec![Event::PointerButton {
                pos: from,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::ALT,
            }],
            Modifiers::ALT,
        );
        for k in 1..=6 {
            let t = k as f32 / 6.0;
            let at = from + (to - from) * t;
            self.frame(vec![Event::PointerMoved(at)], Modifiers::ALT);
        }
        self.frame(
            vec![Event::PointerButton {
                pos: to,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::ALT,
            }],
            Modifiers::ALT,
        );
        self.frame(vec![Event::ModifiersChanged(Modifiers::NONE)], Modifiers::NONE);
        self.settle();
    }
}

const DRIVE: &str = "geo/split_degrees_greenwich.parquet";

fn axis_at(rig: &Rig, i: usize) -> Pos2 {
    let row = rig.app.pane.last.rows().next().expect("a plot");
    let scene = rig.app.pane.scene(row.id).expect("it is drawn");
    let axis =
        scene.y_axes.get(i).unwrap_or_else(|| panic!("no y axis {i} of {}", scene.y_axes.len()));
    let x = row.figure.left() + (axis.rect.x + axis.rect.width * 0.5) as f32;
    let y = row.figure.top() + (axis.rect.y + axis.rect.height * 0.5) as f32;
    Pos2::new(x, y)
}

fn x_of(rig: &Rig) -> [f64; 2] {
    let row = rig.app.pane.last.rows().next().expect("a plot");
    let v = rig.app.pane.figure(row.id).expect("a figure").view();
    [v[0], v[1]]
}

fn window(rig: &mut Rig, key: SeriesKey) -> [f64; 2] {
    rig.app.pane.axis_of(key).expect("an axis")
}

fn span(w: [f64; 2]) -> f64 {
    w[1] - w[0]
}

fn moved(before: [f64; 2], after: [f64; 2]) -> bool {
    (before[0] - after[0]).abs() > 1e-9 || (before[1] - after[1]).abs() > 1e-9
}

fn same_x(before: [f64; 2], after: [f64; 2]) {
    assert!(
        (before[0] - after[0]).abs() < 1e-9 && (before[1] - after[1]).abs() < 1e-9,
        "x moved from {before:?} to {after:?}"
    );
}

fn plot_at(rig: &Rig) -> Pos2 {
    let row = rig.app.pane.last.rows().next().expect("a plot");
    let scene = rig.app.pane.scene(row.id).expect("it is drawn");
    let a = scene.area;
    Pos2::new(
        row.figure.left() + (a.x + a.width * 0.5) as f32,
        row.figure.top() + (a.y + a.height * 0.5) as f32,
    )
}

fn pan_the_plot(rig: &mut Rig) {
    let at = plot_at(rig);
    rig.wheel(at, 2.0, Modifiers::NONE);
    rig.drag(at, at + Vec2::new(36.0, 48.0), PointerButton::Primary);
}

fn y_axes_of(rig: &Rig) -> usize {
    let row = rig.app.pane.last.rows().next().expect("a plot");
    rig.app.pane.scene(row.id).expect("it is drawn").y_axes.len()
}

fn plot_one(rig: &mut Rig) -> SeriesKey {
    let file = rig.open(DRIVE);
    let key = *rig.keys(file).last().unwrap();
    rig.act(Action::Plot(key));
    let scene = {
        let row = rig.app.pane.last.rows().next().expect("a plot");
        rig.app.pane.scene(row.id).expect("it is drawn")
    };
    assert_eq!(scene.y_axes.len(), 1, "one series has the common axis");
    assert_eq!(scene.y_axes[0].line, -1);
    key
}

#[test]
fn alt_drops_one_y_axis_on_another() {
    let mut rig = Rig::new();
    let file = rig.open(DRIVE);
    let keys = rig.keys(file);
    let (a, b) = (keys[0], keys[1]);
    rig.act(Action::PlotGroup(vec![a, b], GroupMode::Shared));
    assert_eq!(y_axes_of(&rig), 2, "two own axes");
    let from = axis_at(&rig, 0);
    let to = axis_at(&rig, 1);
    rig.drag_alt(from, to);
    assert_eq!(y_axes_of(&rig), 1, "the axes joined");
    let scene = {
        let row = rig.app.pane.last.rows().next().expect("a plot");
        rig.app.pane.scene(row.id).expect("it is drawn").clone()
    };
    assert_eq!(scene.y_axes[0].line, -1);
}

#[test]
fn switching_to_a_common_y_axis_draws_one_axis() {
    let mut rig = Rig::new();
    let file = rig.open(DRIVE);
    let keys = rig.keys(file);
    let (a, b, c) = (keys[0], keys[1], keys[2]);
    rig.act(Action::PlotGroup(vec![a, b], GroupMode::Shared));
    assert_eq!(y_axes_of(&rig), 2, "shared starts with an axis each");
    let id = rig.app.pane.model.item_of(a).expect("the group");
    rig.act(Action::SetMode(id, GroupMode::Same));
    assert_eq!(rig.app.pane.model.item(id).unwrap().mode, GroupMode::Same);
    assert_eq!(y_axes_of(&rig), 1, "a common y axis is one axis");
    let scene = {
        let row = rig.app.pane.last.rows().next().expect("a plot");
        rig.app.pane.scene(row.id).expect("it is drawn").clone()
    };
    assert_eq!(scene.y_axes[0].line, -1);

    rig.act(Action::Plot(c));
    rig.act(Action::Drop(
        Dragged::Series(c),
        Target::JoinAxis { item: id, onto: Some(a), side: AxisSide::Left },
    ));
    assert_eq!(rig.app.pane.model.item(id).unwrap().mode, GroupMode::Shared);
    assert!(y_axes_of(&rig) >= 2, "the fifth makes another axis");
    rig.act(Action::SetMode(id, GroupMode::Same));
    assert_eq!(rig.app.pane.model.item(id).unwrap().mode, GroupMode::Same);
    assert!(rig.app.pane.model.item(id).unwrap().axes.is_empty());
    assert_eq!(y_axes_of(&rig), 1, "after axis groups, a common y axis is one axis");
}

#[test]
fn the_common_y_axis_takes_the_gestures() {
    let mut rig = Rig::new();
    let key = plot_one(&mut rig);
    let at = axis_at(&rig, 0);
    let x = x_of(&rig);

    let before = window(&mut rig, key);
    rig.wheel(at, 1.0, Modifiers::NONE);
    let after = window(&mut rig, key);
    assert!(moved(before, after), "the wheel shifts y: {before:?} -> {after:?}");
    assert!(
        (span(before) - span(after)).abs() < 1e-6 * span(before).max(1.0),
        "the wheel keeps the span"
    );
    same_x(x, x_of(&rig));

    let before = window(&mut rig, key);
    rig.wheel(at, 1.0, Modifiers::CTRL);
    let after = window(&mut rig, key);
    assert!(span(after) < span(before) * 0.99, "Ctrl+wheel scales y: {before:?} -> {after:?}");
    same_x(x, x_of(&rig));

    let before = window(&mut rig, key);
    rig.drag(at, at + Vec2::new(0.0, 40.0), PointerButton::Primary);
    let after = window(&mut rig, key);
    assert!(moved(before, after), "a left drag shifts y: {before:?} -> {after:?}");
    assert!(
        (span(before) - span(after)).abs() < 1e-6 * span(before).max(1.0),
        "a left drag keeps the span"
    );
    same_x(x, x_of(&rig));

    let before = window(&mut rig, key);
    rig.drag(at, at + Vec2::new(0.0, 40.0), PointerButton::Secondary);
    let after = window(&mut rig, key);
    assert!(
        span(after) > span(before) * 1.01,
        "a right drag down shows more of the axis, as one up magnifies: {before:?} -> {after:?}"
    );
    same_x(x, x_of(&rig));
}

#[test]
fn a_drag_that_began_before_the_scene_still_moves_y() {
    let mut rig = Rig::new();
    let key = plot_one(&mut rig);
    let at = axis_at(&rig, 0);
    let before = window(&mut rig, key);
    let x = x_of(&rig);
    // Press, then move on later frames: the hold is of the press, not of a scene of that frame.
    rig.hover(at);
    rig.frame(
        vec![Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        }],
        Modifiers::NONE,
    );
    rig.frame(vec![Event::PointerMoved(at + Vec2::new(0.0, 36.0))], Modifiers::NONE);
    rig.frame(
        vec![Event::PointerButton {
            pos: at + Vec2::new(0.0, 36.0),
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }],
        Modifiers::NONE,
    );
    rig.settle();
    let after = window(&mut rig, key);
    assert!(moved(before, after), "the remembered press still shifts y: {before:?} -> {after:?}");
    same_x(x, x_of(&rig));
}

#[test]
fn each_own_y_axis_moves_by_itself() {
    let mut rig = Rig::new();
    let file = rig.open(DRIVE);
    let keys = rig.keys(file);
    let (a, b) = (keys[0], keys[1]);
    rig.act(Action::PlotGroup(vec![a, b], GroupMode::Shared));
    let scene: Scene = {
        let row = rig.app.pane.last.rows().next().expect("a plot");
        rig.app.pane.scene(row.id).expect("it is drawn").clone()
    };
    assert_eq!(scene.y_axes.len(), 2, "two own axes");
    assert!(scene.y_axes.iter().all(|axis| axis.line >= 0));

    let at = axis_at(&rig, 0);
    let line = scene.y_axes[0].line;
    let (first, second) =
        if rig.app.pane.line_of(a).map(|(_, l)| l) == Some(line) { (a, b) } else { (b, a) };
    let x = x_of(&rig);
    let before_a = window(&mut rig, first);
    let before_b = window(&mut rig, second);

    rig.wheel(at, 1.0, Modifiers::NONE);
    let after_a = window(&mut rig, first);
    let after_b = window(&mut rig, second);
    assert!(
        moved(before_a, after_a),
        "the wheel shifts the axis under it: {before_a:?} -> {after_a:?}"
    );
    assert!(!moved(before_b, after_b), "the other axis stays: {before_b:?} -> {after_b:?}");
    same_x(x, x_of(&rig));

    let before_a = window(&mut rig, first);
    let before_b = window(&mut rig, second);
    rig.wheel(at, 1.0, Modifiers::CTRL);
    let after_a = window(&mut rig, first);
    let after_b = window(&mut rig, second);
    assert!(
        span(after_a) < span(before_a) * 0.99,
        "Ctrl+wheel scales that axis: {before_a:?} -> {after_a:?}"
    );
    assert!(!moved(before_b, after_b), "the other axis stays: {before_b:?} -> {after_b:?}");
    same_x(x, x_of(&rig));

    let before_a = window(&mut rig, first);
    let before_b = window(&mut rig, second);
    rig.drag(at, at + Vec2::new(0.0, 40.0), PointerButton::Primary);
    let after_a = window(&mut rig, first);
    let after_b = window(&mut rig, second);
    assert!(moved(before_a, after_a), "a left drag shifts that axis: {before_a:?} -> {after_a:?}");
    assert!(!moved(before_b, after_b), "the other axis stays: {before_b:?} -> {after_b:?}");
    same_x(x, x_of(&rig));
}

#[test]
fn the_analysis_y_axis_takes_the_gestures() {
    let mut rig = Rig::new();
    let file = rig.open(DRIVE);
    let key = *rig.keys(file).last().unwrap();
    rig.act(Action::ShowTab(Tab::Analysis));
    rig.act(Action::Plot(key));
    let row = rig.app.analysis.row_of(&rig.app, key).expect("a plot");
    let figure = rig.app.analysis.last.rows().find(|r| r.id == row).expect("it is drawn").figure;
    let scene = rig.app.analysis.scene(row).expect("a scene");
    assert_eq!(scene.y_axes.len(), 1);
    let axis = scene.y_axes[0];
    let at = Pos2::new(
        figure.left() + (axis.rect.x + axis.rect.width * 0.5) as f32,
        figure.top() + (axis.rect.y + axis.rect.height * 0.5) as f32,
    );
    let window = |rig: &Rig| {
        let scene = rig.app.analysis.scene(row).expect("a scene");
        [scene.y_axes[0].low, scene.y_axes[0].high]
    };
    let x = |rig: &Rig| {
        let v = rig.app.analysis.figure(row).expect("a figure").view();
        [v[0], v[1]]
    };
    let before = window(&rig);
    let x0 = x(&rig);
    rig.wheel(at, 1.0, Modifiers::NONE);
    let after = window(&rig);
    assert!(moved(before, after), "the wheel shifts y: {before:?} -> {after:?}");
    same_x(x0, x(&rig));

    let before = window(&rig);
    rig.wheel(at, 1.0, Modifiers::CTRL);
    let after = window(&rig);
    assert!(span(after) < span(before) * 0.99, "Ctrl+wheel scales y: {before:?} -> {after:?}");
    same_x(x0, x(&rig));

    let before = window(&rig);
    rig.drag(at, at + Vec2::new(0.0, 40.0), PointerButton::Primary);
    let after = window(&rig);
    assert!(moved(before, after), "a left drag shifts y: {before:?} -> {after:?}");
    same_x(x0, x(&rig));
}

#[test]
fn the_common_y_axis_still_shifts_after_a_pan_in_the_plot() {
    let mut rig = Rig::new();
    let key = plot_one(&mut rig);
    pan_the_plot(&mut rig);
    let at = axis_at(&rig, 0);
    let x = x_of(&rig);

    let before = window(&mut rig, key);
    rig.drag(at, at + Vec2::new(0.0, 40.0), PointerButton::Primary);
    let after = window(&mut rig, key);
    assert!(moved(before, after), "a left drag shifts y after a pan: {before:?} -> {after:?}");
    assert!(
        (span(before) - span(after)).abs() < 1e-6 * span(before).max(1.0),
        "a left drag keeps the span"
    );
    same_x(x, x_of(&rig));

    let before = window(&mut rig, key);
    rig.wheel(at, 1.0, Modifiers::NONE);
    let after = window(&mut rig, key);
    assert!(moved(before, after), "the wheel shifts y after a pan: {before:?} -> {after:?}");
    assert!(
        (span(before) - span(after)).abs() < 1e-6 * span(before).max(1.0),
        "the wheel keeps the span"
    );
    same_x(x, x_of(&rig));
}

#[test]
fn an_own_y_axis_still_shifts_after_a_pan_in_the_plot() {
    let mut rig = Rig::new();
    let file = rig.open(DRIVE);
    let keys = rig.keys(file);
    let (a, b) = (keys[0], keys[1]);
    rig.act(Action::PlotGroup(vec![a, b], GroupMode::Shared));
    pan_the_plot(&mut rig);
    let scene: Scene = {
        let row = rig.app.pane.last.rows().next().expect("a plot");
        rig.app.pane.scene(row.id).expect("it is drawn").clone()
    };
    assert_eq!(scene.y_axes.len(), 2, "two own axes");
    let at = axis_at(&rig, 0);
    let line = scene.y_axes[0].line;
    let (first, second) =
        if rig.app.pane.line_of(a).map(|(_, l)| l) == Some(line) { (a, b) } else { (b, a) };
    let x = x_of(&rig);

    let before_a = window(&mut rig, first);
    let before_b = window(&mut rig, second);
    rig.drag(at, at + Vec2::new(0.0, 40.0), PointerButton::Primary);
    let after_a = window(&mut rig, first);
    let after_b = window(&mut rig, second);
    assert!(
        moved(before_a, after_a),
        "a left drag shifts that axis after a pan: {before_a:?} -> {after_a:?}"
    );
    assert!(
        (span(before_a) - span(after_a)).abs() < 1e-6 * span(before_a).max(1.0),
        "a left drag keeps the span"
    );
    assert!(!moved(before_b, after_b), "the other axis stays: {before_b:?} -> {after_b:?}");
    same_x(x, x_of(&rig));

    let before_a = window(&mut rig, first);
    let before_b = window(&mut rig, second);
    rig.wheel(at, 1.0, Modifiers::NONE);
    let after_a = window(&mut rig, first);
    let after_b = window(&mut rig, second);
    assert!(
        moved(before_a, after_a),
        "the wheel shifts that axis after a pan: {before_a:?} -> {after_a:?}"
    );
    assert!(
        (span(before_a) - span(after_a)).abs() < 1e-6 * span(before_a).max(1.0),
        "the wheel keeps the span"
    );
    assert!(!moved(before_b, after_b), "the other axis stays: {before_b:?} -> {after_b:?}");
    same_x(x, x_of(&rig));
}

#[test]
fn the_analysis_y_axis_still_shifts_after_a_pan_in_the_plot() {
    let mut rig = Rig::new();
    let file = rig.open(DRIVE);
    let key = *rig.keys(file).last().unwrap();
    rig.act(Action::ShowTab(Tab::Analysis));
    rig.act(Action::Plot(key));
    let row = rig.app.analysis.row_of(&rig.app, key).expect("a plot");
    let figure = rig.app.analysis.last.rows().find(|r| r.id == row).expect("it is drawn").figure;
    let scene = rig.app.analysis.scene(row).expect("a scene");
    let area = scene.area;
    let plot = Pos2::new(
        figure.left() + (area.x + area.width * 0.5) as f32,
        figure.top() + (area.y + area.height * 0.5) as f32,
    );
    rig.wheel(plot, 2.0, Modifiers::NONE);
    rig.drag(plot, plot + Vec2::new(36.0, 48.0), PointerButton::Primary);
    let figure = rig.app.analysis.last.rows().find(|r| r.id == row).expect("it is drawn").figure;
    let scene = rig.app.analysis.scene(row).expect("a scene");
    let axis = scene.y_axes[0];
    let at = Pos2::new(
        figure.left() + (axis.rect.x + axis.rect.width * 0.5) as f32,
        figure.top() + (axis.rect.y + axis.rect.height * 0.5) as f32,
    );
    let window = |rig: &Rig| {
        let scene = rig.app.analysis.scene(row).expect("a scene");
        [scene.y_axes[0].low, scene.y_axes[0].high]
    };
    let x = |rig: &Rig| {
        let v = rig.app.analysis.figure(row).expect("a figure").view();
        [v[0], v[1]]
    };
    let before = window(&rig);
    let x0 = x(&rig);
    rig.drag(at, at + Vec2::new(0.0, 40.0), PointerButton::Primary);
    let after = window(&rig);
    assert!(moved(before, after), "a left drag shifts y after a pan: {before:?} -> {after:?}");
    same_x(x0, x(&rig));

    let before = window(&rig);
    rig.wheel(at, 1.0, Modifiers::NONE);
    let after = window(&rig);
    assert!(moved(before, after), "the wheel shifts y after a pan: {before:?} -> {after:?}");
    same_x(x0, x(&rig));
}

#[test]
fn a_drag_of_the_plot_over_its_y_axis_stays_one_of_the_plot() {
    let ends = [false, true].map(|over_the_axis| {
        let mut rig = Rig::new();
        let key = plot_one(&mut rig);
        let (plot, axis) = (plot_at(&rig), axis_at(&rig, 0));
        rig.wheel(plot, 2.0, Modifiers::NONE);
        let by = Vec2::new(axis.x - plot.x, 40.0);
        let from = if over_the_axis { plot } else { plot + Vec2::new(120.0, 0.0) };
        rig.drag(from, from + by, PointerButton::Primary);
        (x_of(&rig), window(&mut rig, key))
    });
    let [(x, y), (x_over, y_over)] = ends;
    for (a, b, span) in [(x, x_over, span(x)), (y, y_over, span(y))] {
        let near = |i: usize| (a[i] - b[i]).abs() < 1e-3 * span;
        assert!(near(0) && near(1), "{a:?} and {b:?}");
    }
}

#[test]
fn a_dialog_over_a_y_axis_has_the_gestures() {
    let mut rig = Rig::new();
    let key = plot_one(&mut rig);
    let at = axis_at(&rig, 0);
    let before = window(&mut rig, key);
    rig.app.tree.confirm = Some(Confirm::Plot(Vec::new()));
    rig.settle();
    rig.wheel(at, 1.0, Modifiers::NONE);
    rig.app.tree.confirm = Some(Confirm::Plot(Vec::new()));
    rig.settle();
    rig.drag(at, at + Vec2::new(0.0, 40.0), PointerButton::Primary);
    let after = window(&mut rig, key);
    assert!(!moved(before, after), "{before:?} -> {after:?}");
}

/// Alt and the left button down at `from`, then to `to` frame by frame; `each` sees every frame.
fn alt_drag(rig: &mut Rig, from: Pos2, to: Pos2, mut each: impl FnMut(&Rig)) {
    let alt = Modifiers::ALT;
    let button = |pos: Pos2, pressed: bool| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: alt,
    };
    rig.hover_with(from, alt);
    rig.frame(vec![button(from, true)], alt);
    for k in 1..=12 {
        let at = from + (to - from) * (k as f32 / 12.0);
        rig.frame(vec![Event::PointerMoved(at)], alt);
        each(rig);
    }
    rig.frame(vec![button(to, false)], alt);
    rig.frame(vec![], Modifiers::NONE);
}

#[test]
fn alt_on_a_y_axis_never_moves_a_curve() {
    // With one axis there is nowhere to drop it, and with two the pointer leaves the axes.
    for axes in [1, 2] {
        let mut rig = Rig::new();
        let file = rig.open(DRIVE);
        let keys = rig.keys(file);
        let members = keys[..axes].to_vec();
        rig.act(Action::PlotGroup(members.clone(), GroupMode::Shared));
        assert_eq!(y_axes_of(&rig), axes);
        let (from, to) = (axis_at(&rig, 0), plot_at(&rig) + Vec2::new(60.0, 40.0));
        let x = x_of(&rig);
        let windows: Vec<_> = members.iter().map(|&key| window(&mut rig, key)).collect();
        alt_drag(&mut rig, from, to, |rig| {
            assert!(members.iter().all(|&key| rig.app.transform(key).is_identity()), "{axes}");
        });
        rig.settle();
        assert!(members.iter().all(|&key| rig.app.transform(key).is_identity()), "{axes} axes");
        same_x(x, x_of(&rig));
        for (&key, before) in members.iter().zip(windows) {
            let after = window(&mut rig, key);
            assert!(!moved(before, after), "{axes} axes: {before:?} -> {after:?}");
        }
        assert_eq!(y_axes_of(&rig), axes, "dropped on no axis, they are as they were");
    }
}

/// A curve that is moved by hand keeps its line: only where it is drawn changes, frame by frame,
/// however long it is. Made again each time, a long one was behind the pointer.
#[test]
fn a_long_curve_moved_by_hand_is_not_made_again() {
    let mut file = hdf5_pure::FileBuilder::new();
    let values: Vec<f64> = (0..2_000_000).map(|i| f64::from(i % 1000)).collect();
    file.create_dataset("long").with_f64_data(&values);
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("long to move.h5");
    std::fs::write(&path, file.finish().unwrap()).unwrap();

    let mut rig = Rig::new();
    let file = rig.open(path.to_str().unwrap());
    let key = rig.keys(file)[0];
    rig.act(Action::Plot(key));
    let line = rig.app.pane.line_of(key).expect("its line");
    let from = plot_at(&rig);
    let mut seen = Vec::new();
    alt_drag(&mut rig, from, from + Vec2::new(90.0, 60.0), |rig| {
        assert!(!rig.app.pane.building(), "nothing is made on another thread, or waits");
        assert_eq!(rig.app.pane.line_of(key), Some(line), "it is the line it was");
        seen.push(rig.app.transform(key));
    });
    let t = rig.app.transform(key);
    assert!(t.shift != 0.0 && t.offset != 0.0, "{t:?}");
    seen.dedup();
    assert!(seen.len() > 8, "it follows the pointer in every frame: {}", seen.len());
    // And it is drawn where it was moved to.
    let (row, line) = line;
    let figure = rig.app.pane.figure(row).unwrap();
    assert_eq!(figure.line_number(line, "xOffset").ok(), Some(t.shift));
}
