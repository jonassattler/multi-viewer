//! The window, its sliders and how series are drawn, as someone at the mouse has them, and as the
//! window manager does, which takes the pointer away to move the window.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::App as _;
use egui::{CursorIcon, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use egui::{ViewportCommand, ViewportId};
use multi_viewer::app::{Action, App, SeriesData};
use multi_viewer::files::{SeriesKey, Status};
use multi_viewer::settings::Settings;
use multi_viewer::style::{Interp, LineStyle, Marks};
use multi_viewer::watermark::{Kind, Watermark};

const SIZE: Vec2 = Vec2::new(1500.0, 900.0);

struct Run {
    ctx: egui::Context,
    app: App,
    events: Vec<Event>,
    time: f64,
    /// What the last frame asked of the window, and the pointer's look in it.
    commands: Vec<ViewportCommand>,
    cursor: CursorIcon,
    /// Whether the window fills the screen, and how many pixels a point has.
    maximised: bool,
    scale: f32,
}

impl Run {
    fn new() -> Run {
        let mut run = Run {
            ctx: egui::Context::default(),
            app: App::new(),
            events: Vec::new(),
            time: 0.0,
            commands: Vec::new(),
            cursor: CursorIcon::Default,
            maximised: false,
            scale: 1.0,
        };
        run.settle();
        run
    }

    /// A frame, as eframe has it: the events go through the application first.
    fn frame(&mut self) {
        self.time += 1.0 / 60.0;
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)),
            time: Some(self.time),
            events: std::mem::take(&mut self.events),
            ..RawInput::default()
        };
        let window = input.viewports.entry(ViewportId::ROOT).or_default();
        window.maximized = Some(self.maximised);
        window.native_pixels_per_point = Some(self.scale);
        self.app.raw_input_hook(&self.ctx, &mut input);
        let app = &mut self.app;
        let mut output = self.ctx.run_ui(input, |ui| app.draw(ui));
        self.cursor = output.platform_output.cursor_icon;
        let window = output.viewport_output.get_mut(&ViewportId::ROOT);
        self.commands = window.map(|w| std::mem::take(&mut w.commands)).unwrap_or_default();
        output.drop_without_applying_deltas();
    }

    fn settle(&mut self) {
        let start = Instant::now();
        let mut idle = 0;
        while idle < 4 {
            let busy = self.app.jobs.busy() > 0
                || self.app.files.iter().any(|f| f.status != Status::Ready)
                || self.app.data.values().any(|d| matches!(d, SeriesData::Loading))
                || self.app.pane.building();
            idle = if busy { 0 } else { idle + 1 };
            self.frame();
            assert!(start.elapsed() < Duration::from_secs(60));
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn act(&mut self, action: Action) {
        self.app.act(action);
        self.settle();
    }

    fn to(&mut self, at: Pos2) -> CursorIcon {
        self.events.push(Event::PointerMoved(at));
        self.frame();
        self.cursor
    }

    fn button(&mut self, pos: Pos2, pressed: bool) {
        let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
        self.events.push(Event::PointerButton { pos, button, pressed, modifiers });
        self.frame();
    }

    /// A file of some series of one length, each a name and its values.
    fn open(&mut self, name: &str, series: &[(&str, Vec<f64>)]) -> Vec<SeriesKey> {
        let mut file = hdf5_pure::FileBuilder::new();
        let time: Vec<f64> = (0..series[0].1.len()).map(|i| i as f64 * 0.01).collect();
        file.create_dataset("time").with_f64_data(&time);
        for (name, values) in series {
            file.create_dataset(name).with_f64_data(values);
        }
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
        std::fs::write(&path, file.finish().unwrap()).unwrap();
        let file = self.app.open(path);
        self.settle();
        let of = |(name, _): &(&str, Vec<f64>)| {
            let found = self.app.dataset(file).unwrap().series.iter().find(|s| s.name == *name);
            SeriesKey { file, series: found.unwrap().id }
        };
        series.iter().map(of).collect()
    }
}

#[test]
fn the_window_is_moved_each_time_its_header_is_dragged() {
    let mut run = Run::new();
    let header = Pos2::new(1050.0, 20.0);
    let asked = |run: &Run, of: fn(&ViewportCommand) -> bool| run.commands.iter().any(of);
    for attempt in 0..5 {
        run.to(header);
        run.button(header, true);
        let mut moves = 0;
        for i in 1..=6 {
            run.to(header + Vec2::splat(4.0 * i as f32));
            moves += usize::from(asked(&run, |c| matches!(c, ViewportCommand::StartDrag)));
            if moves > 0 {
                break;
            }
        }
        assert_eq!(moves, 1, "attempt {attempt}");
        // The window manager has the pointer now. It leaves the window, and that the button is let
        // go of is said to nobody here.
        run.events.push(Event::PointerGone);
        run.frame();
        assert!(!run.ctx.input(|i| i.pointer.any_down()), "attempt {attempt}");
        assert_eq!(run.ctx.dragged_id(), None, "attempt {attempt}");
        assert!(run.commands.is_empty());
    }
    // Where it is said all the same, as on Windows, nothing comes of it.
    run.to(header);
    run.button(header, true);
    run.to(header + Vec2::splat(20.0));
    run.frame();
    run.button(header + Vec2::splat(20.0), false);
    run.frame();
    assert!(run.commands.is_empty());

    // Its edges are the same: one after the other is dragged, whatever was before.
    let edges = [Pos2::new(SIZE.x - 1.0, 400.0), Pos2::new(700.0, SIZE.y - 1.0)];
    for edge in edges.into_iter().chain(edges) {
        run.to(edge);
        run.button(edge, true);
        assert!(asked(&run, |c| matches!(c, ViewportCommand::BeginResize(_))), "{edge:?}");
        run.events.push(Event::PointerGone);
        run.frame();
    }
    run.to(header);
    run.button(header, true);
    run.to(header + Vec2::splat(20.0));
    assert!(asked(&run, |c| matches!(c, ViewportCommand::StartDrag)));
}

#[test]
fn the_pointer_over_a_slider_says_what_the_button_does_or_would_do() {
    let mut run = Run::new();
    let values: Vec<f64> = (0..5000).map(|i| f64::from(i) * 0.37).collect();
    let key = run.open("slider.h5", &[("speed", values)])[0];
    run.act(Action::Plot(key));
    let [t0, t1] = run.app.pane.extent.unwrap();
    let part = |p: f64| t0 + (t1 - t0) * p;
    run.app.pane.x_view = Some([part(0.4), part(0.6)]);
    run.app.pane.x_follow = false;
    run.settle();
    let track = run.app.pane.last.track;
    let at = |p: f32| Pos2::new(track.left() + track.width() * p, track.center().y);
    let edge = CursorIcon::ResizeHorizontal;

    // Nothing is held: it is what a press would take hold of.
    assert_eq!(run.to(at(0.5)), CursorIcon::Grab);
    assert_eq!(run.to(at(0.1)), CursorIcon::PointingHand);
    assert_eq!(run.to(at(0.6)), edge);

    // The edge is held, however far ahead of it the pointer is: into the window, past its other
    // edge, over its beginning and off the slider.
    run.button(at(0.6), true);
    for p in [0.58, 0.5, 0.45, 0.2, 0.05, 0.9, 0.99, 0.5] {
        assert_eq!(run.to(at(p)), edge, "at {p}");
    }
    assert_eq!(run.to(at(0.5) - Vec2::new(0.0, 200.0)), edge);
    run.to(at(0.55));
    run.button(at(0.55), false);
    run.settle();
    let [_, end] = run.app.pane.x_view.unwrap();
    assert!((end - part(0.55)).abs() < (t1 - t0) * 0.01, "{end}");

    // And the window, where it can go no farther and the pointer does.
    run.to(at(0.5));
    run.button(at(0.5), true);
    for p in [0.55, 0.8, 0.95, 1.0, 0.3, 0.0] {
        assert_eq!(run.to(at(p)), CursorIcon::Grab, "at {p}");
    }
    run.button(at(0.0), false);
    run.settle();
    assert_eq!(run.to(at(0.9)), CursorIcon::PointingHand);
}

#[test]
fn a_series_of_few_values_is_a_staircase() {
    let mut run = Run::new();
    let n = 5000;
    let of = |many: u32| (0..n).map(|i| f64::from(i * 7 % many) * 0.1).collect::<Vec<_>>();
    let series = [("gear", of(6)), ("most", of(256)), ("more", of(257)), ("speed", of(n))];
    let keys = run.open("few_values.h5", &series);
    for key in &keys {
        run.app.act(Action::Plot(*key));
    }
    run.settle();
    let lines = |run: &Run| keys.iter().map(|key| run.app.style(*key).line).collect::<Vec<_>>();
    let drawn = |run: &Run| {
        let steps = keys.iter().map(|key| {
            let (item, line) = run.app.pane.line_of(*key).unwrap();
            run.app.pane.figure(item).unwrap().line_bool(line, "steps").unwrap()
        });
        steps.collect::<Vec<_>>()
    };
    let (straight, stairs) = (Interp::Straight, Interp::Staircase);
    assert_eq!(lines(&run), [stairs, stairs, straight, straight]);
    assert_eq!(drawn(&run), [true, true, false, false]);

    // How many are few is a setting, and the plots go by it at once.
    let set = |run: &mut Run, few_values: u32| {
        run.app.set_settings(Settings { few_values, ..run.app.settings.clone() });
        run.settle();
    };
    set(&mut run, 10);
    assert_eq!(lines(&run), [stairs, straight, straight, straight]);
    assert_eq!(drawn(&run), [true, false, false, false]);
    set(&mut run, 0);
    assert_eq!(lines(&run), [straight; 4]);

    // What was set for one of them stays, and only that: marks do not make a line stay as it was.
    let marked = LineStyle { marks: Marks::On, ..run.app.style(keys[0]) };
    run.act(Action::SetStyle(keys[0], marked));
    let held = LineStyle { line: stairs, ..run.app.style(keys[3]) };
    run.act(Action::SetStyle(keys[3], held));
    set(&mut run, 256);
    assert_eq!(lines(&run), [stairs, stairs, straight, stairs]);
    assert_eq!(run.app.style(keys[0]).marks, Marks::On);
    assert_eq!(drawn(&run), [true, true, false, true]);
}

#[test]
fn a_window_has_a_frame_and_one_that_fills_the_screen_has_none() {
    let mut run = Run::new();
    for scale in [1.0, 1.25, 1.5, 2.0] {
        run.scale = scale;
        run.settle();
        let window = run.ctx.content_rect();
        let frame = run.app.chrome.frame.expect("a frame");
        let pixel = 1.0 / scale;
        let outer = frame.iter().fold(Rect::NOTHING, |all, side| all.union(*side));
        assert!((outer.min - window.min).length() < pixel, "{outer:?} around {window:?}");
        assert!((outer.max - window.max).length() < pixel, "{outer:?} around {window:?}");
        for (i, side) in frame.iter().enumerate() {
            // Whole pixels, and as many on every side.
            let wide = side.size().min_elem() * scale;
            assert!((wide - scale.round().max(1.0)).abs() < 0.01, "{scale}: {side:?}");
            for edge in [side.min.x, side.min.y, side.max.x, side.max.y] {
                assert!((edge * scale - (edge * scale).round()).abs() < 0.01, "{scale}: {side:?}");
            }
            for other in &frame[..i] {
                assert!(!other.shrink(0.01).intersects(side.shrink(0.01)), "one is on the other");
            }
        }
    }
    // It takes no click: what is under it is dragged to make the window larger.
    let edge = Pos2::new(run.ctx.content_rect().right() - 0.5, 300.0);
    assert_eq!(run.to(edge), CursorIcon::ResizeEast);
    run.maximised = true;
    run.settle();
    assert!(run.app.chrome.frame.is_none());
    run.maximised = false;
    run.settle();
    assert!(run.app.chrome.frame.is_some());
}

#[test]
fn a_text_is_repeated_over_the_window_in_the_size_that_is_set() {
    let mut run = Run::new();
    run.app.set_settings(Settings {
        watermark: Watermark { enabled: true, kind: Kind::Repeated, ..Watermark::default() },
        ..run.app.settings.clone()
    });
    let mut counts = Vec::new();
    for font_size in [12, 24, 48] {
        let watermark = Watermark { font_size, ..run.app.settings.watermark.clone() };
        run.app.set_settings(Settings { watermark, ..run.app.settings.clone() });
        run.settle();
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)),
            ..RawInput::default()
        };
        let app = &mut run.app;
        let mut output = run.ctx.run_ui(input, |ui| app.draw(ui));
        let shapes = std::mem::take(&mut output.shapes);
        output.drop_without_applying_deltas();
        // The text is the last thing over everything, one mesh of as many as there are.
        let Some(egui::Shape::Mesh(mesh)) = shapes.last().map(|s| &s.shape) else {
            panic!("no text over the window")
        };
        let bounds = mesh.calc_bounds();
        assert!(bounds.contains_rect(Rect::from_min_size(Pos2::ZERO, SIZE)), "{bounds:?}");
        counts.push(mesh.vertices.len() / 4);
    }
    assert!(counts[0] > 2 * counts[1] && counts[1] > 2 * counts[2] && counts[2] > 4, "{counts:?}");
}
