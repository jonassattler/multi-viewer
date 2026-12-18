//! The Geospatial mode: paths made from every kind of file there is one of, against what they
//! were made to be; which times a position is set for; and the map, its dialog and its sliders,
//! driven as the mouse does.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use multi_viewer::app::{Action, App, Selection, SeriesData, Transform};
use multi_viewer::files::{FileId, SeriesKey, Status};
use multi_viewer::geo::guess::guess;
use multi_viewer::geo::{Channels, Kind, PathKey, PathState, Tab};
use multi_viewer::layout::GroupMode;
use serde_json::Value;
use tsmodel::{SeriesId, TimeBaseId};

const SIZE: Vec2 = Vec2::new(1500.0, 1000.0);

struct Run {
    ctx: egui::Context,
    app: App,
    events: Vec<Event>,
    time: f64,
}

impl Run {
    fn new() -> Run {
        let mut run =
            Run { ctx: egui::Context::default(), app: App::new(), events: Vec::new(), time: 0.0 };
        run.frame();
        run
    }

    fn frame(&mut self) {
        self.time += 1.0 / 60.0;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)),
            time: Some(self.time),
            events: std::mem::take(&mut self.events),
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
            || self.app.geo.tab == Tab::Geospatial && self.app.geo.loading()
        {
            self.frame();
            assert!(start.elapsed() < Duration::from_secs(60));
            std::thread::sleep(Duration::from_millis(1));
        }
        for _ in 0..4 {
            self.frame();
        }
    }

    fn act(&mut self, action: Action) {
        self.app.act(action);
        self.settle();
    }

    fn open(&mut self, name: &str) -> FileId {
        let id = self.app.open(fixtures().join(name));
        self.settle();
        assert_eq!(self.app.file(id).unwrap().status, Status::Ready, "{name}");
        id
    }

    fn series(&self, file: FileId, group: Option<&str>, name: &str) -> SeriesKey {
        let ds = self.app.dataset(file).unwrap();
        let of = |s: &tsmodel::SeriesInfo| s.group.and_then(|g| ds.group(g)).map(|g| &*g.name);
        let found =
            ds.series.iter().find(|s| s.name == name && (group.is_none() || of(s) == group));
        SeriesKey { file, series: found.unwrap_or_else(|| panic!("no {name}")).id }
    }

    fn time(&self, key: SeriesKey) -> TimeBaseId {
        self.app.info(key).unwrap().time_base
    }

    /// Plot a series and look at the map.
    fn map_of(&mut self, key: SeriesKey) {
        self.app.act(Action::Plot(key));
        self.act(Action::ShowTab(Tab::Geospatial));
    }

    /// Set what is guessed for a series' time, and for the others.
    fn place(&mut self, key: SeriesKey, kind: Kind) -> PathKey {
        let channels = self.guessed(key, kind).expect("a guess");
        self.act(Action::SetPosition(key.file, self.time(key), Some(channels), true));
        self.app.path_of(key).expect("a path")
    }

    fn guessed(&self, key: SeriesKey, kind: Kind) -> Option<Channels> {
        guess(self.app.dataset(key.file).unwrap(), self.time(key), kind, |s| s.unit.clone())
    }

    fn pointer(&mut self, pos: Pos2, button: PointerButton, pressed: bool) {
        let modifiers = Modifiers::NONE;
        self.events.push(Event::PointerButton { pos, button, pressed, modifiers });
        self.frame();
    }

    fn hover(&mut self, at: Pos2) {
        self.events.push(Event::PointerMoved(at));
        self.frame();
        self.frame();
    }

    fn click(&mut self, at: Pos2) {
        self.hover(at);
        self.pointer(at, PointerButton::Primary, true);
        self.pointer(at, PointerButton::Primary, false);
        // Far enough from the next that the two are no double click.
        self.time += 1.0;
        self.settle();
    }

    fn drag(&mut self, from: Pos2, to: Pos2, button: PointerButton) {
        self.hover(from);
        self.pointer(from, button, true);
        for i in 1..=8 {
            self.events.push(Event::PointerMoved(from + (to - from) * (i as f32 / 8.0)));
            self.frame();
        }
        self.pointer(to, button, false);
        self.time += 1.0;
        self.settle();
    }

    fn wheel(&mut self, at: Pos2, notches: f32) {
        self.hover(at);
        self.events.push(Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: Vec2::new(0.0, notches),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Modifiers::NONE,
        });
        self.settle();
    }

    /// The time window of the plots.
    fn window(&self) -> [f64; 2] {
        self.app.pane.x_view.or(self.app.pane.extent).unwrap()
    }

    fn view(&self, kind: Kind) -> [f64; 4] {
        self.app.map.view(kind).expect("a map")
    }
}

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated/geo")
}

fn near(a: f64, b: f64, off: f64) -> bool {
    (a - b).abs() <= off
}

/// What every path was made to be, by the script that made the files.
fn tracks() -> Vec<Value> {
    let text = std::fs::read_to_string(fixtures().join("tracks.json")).unwrap();
    let all: Value = serde_json::from_str(&text).unwrap();
    match all {
        Value::Array(tracks) => tracks,
        Value::Object(o) => match o.get("tracks") {
            Some(Value::Array(tracks)) => tracks.clone(),
            _ => o.into_values().collect(),
        },
        _ => panic!("no tracks"),
    }
}

#[test]
fn paths_are_where_they_were_made_to_be() {
    let mut run = Run::new();
    let tracks = tracks();
    assert!(tracks.len() >= 6, "{}", tracks.len());
    let mut files: HashMap<String, FileId> = HashMap::new();
    for track in &tracks {
        let name = track["file"].as_str().unwrap().to_owned();
        let file = match files.get(&name) {
            Some(&file) => file,
            None => run.open(&name),
        };
        files.insert(name.clone(), file);
        let of = &track["channels"];
        let group = of.get("group").and_then(Value::as_str);
        let ids = |run: &Run, axis: &str| -> Vec<SeriesId> {
            let names = of[axis].as_array().unwrap().iter();
            names.map(|n| run.series(file, group, n.as_str().unwrap()).series).collect()
        };
        let kind = match track["kind"].as_str().unwrap() {
            "lat_lon" => Kind::LatLon,
            _ => Kind::Plane,
        };
        let channels = Channels { kind, x: ids(&run, "x"), y: ids(&run, "y") };
        let key = SeriesKey { file, series: channels.y[0] };
        // What was picked by hand here is what is guessed there.
        assert_eq!(run.guessed(key, kind).as_ref(), Some(&channels), "{name}");
        run.app.act(Action::RemoveAll);
        run.map_of(key);
        let time = run.time(key);
        run.act(Action::SetPosition(file, time, Some(channels), false));
        let path = run.app.path_of(key).unwrap();
        let Some(PathState::Ready(is)) = run.app.geo.state(&path) else {
            panic!("{name}: no path");
        };
        assert!(run.app.geo.in_metres(&path), "{name}");
        let far = track["length"].as_f64().unwrap();
        assert!(near(is.length(), far, far * 1e-3), "{name}: {} for {far}", is.length());
        let span = |s: &Value| [0, 1].map(|i| s[i].as_f64().unwrap());
        let unknown: Vec<[f64; 2]> =
            track["unknown"].as_array().into_iter().flatten().map(span).collect();
        for at in track["at"].as_array().unwrap() {
            let [t, x, y] = [0, 1, 2].map(|i| at[i].as_f64().unwrap());
            if unknown.iter().any(|[a, b]| (*a..=*b).contains(&t)) {
                assert_eq!(is.at(t), None, "{name}: nobody knows where at {t}");
                continue;
            }
            let [ix, iy] = is.at(t).unwrap_or_else(|| panic!("{name}: nowhere at {t}"));
            let off = if kind == Kind::LatLon { 2e-6 } else { 1e-4 };
            assert!(near(ix, x, off) && near(iy, y, off), "{name} {t}: {ix} {iy}, not {x} {y}");
        }
        for [a, b] in unknown {
            assert_eq!(is.at((a + b) / 2.0), None, "{name}: nobody knows where from {a} to {b}");
        }
        if let Some([a, b]) = track.get("stands").map(span) {
            assert!(near(is.distance_at(a + 0.1), is.distance_at(b - 0.1), 0.5), "{name}");
        }
    }
}

#[test]
fn one_position_does_for_a_whole_file() {
    let mut run = Run::new();
    let file = run.open("decimal_degrees.mf4");
    let speed = run.series(file, None, "VehicleSpeed");
    let gps = run.series(file, None, "GPS_Speed");
    assert_ne!(run.time(speed), run.time(gps));
    run.app.act(Action::Plot(gps));
    run.map_of(speed);
    assert!(run.app.unplaced(speed).is_some() && run.app.unplaced(gps).is_some());
    let path = run.place(speed, Kind::LatLon);
    // Both are on the one path, whatever times they have.
    assert_eq!(run.app.path_of(gps), Some(path.clone()));
    assert_eq!(run.app.geo.shown(), [path]);
    assert!(run.app.unplaced(speed).is_none() && run.app.unplaced(gps).is_none());

    // One of them can be changed on its own, and taken away.
    let time = run.time(gps);
    run.act(Action::SetPosition(file, time, None, false));
    assert!(run.app.unplaced(gps).is_some() && run.app.unplaced(speed).is_none());
    assert_eq!(run.app.alike(file, time), 0);
    // In the Time Series it is nobody's business.
    run.act(Action::ShowTab(Tab::TimeSeries));
    assert!(run.app.unplaced(gps).is_none());
}

#[test]
fn two_drives_in_a_file_are_two_paths() {
    let mut run = Run::new();
    let file = run.open("two_drives.h5");
    let [a, b] = ["drive_1", "drive_2"].map(|g| run.series(file, Some(g), "speed"));
    let climate = run.series(file, Some("climate"), "temperature");
    for key in [a, b, climate] {
        run.app.act(Action::Plot(key));
    }
    run.act(Action::ShowTab(Tab::Geospatial));
    let path = run.place(a, Kind::LatLon);
    let other = run.app.path_of(b).unwrap();
    assert_ne!(path, other, "the second drive has a latitude and a longitude of its own");
    assert_eq!(run.app.path_of(climate), Some(path.clone()));
    assert_eq!(run.app.geo.shown(), [path.clone(), other.clone()]);
    assert_ne!(run.app.geo.colour(&path, true), run.app.geo.colour(&other, true));
    let name = |p: &PathKey| run.app.path_name(p).text().to_owned();
    assert_eq!([name(&path), name(&other)], ["two_drives.h5 › drive_1", "two_drives.h5 › drive_2"]);
    assert_eq!(run.app.map.last.legend.len(), 2);
    assert_eq!(run.app.map.last.sliders.len(), 2);

    // Every plot is outlined in the colour of its path.
    let colours: Vec<_> =
        run.app.pane.last.items.iter().map(|i| (i.outlines.len(), i.outlines[0].1)).collect();
    let of = |p: &PathKey| (1, run.app.geo.colour(p, run.app.dark));
    assert_eq!(colours, [of(&path), of(&other), of(&path)]);
    // In a group of both its chips are.
    run.act(Action::RemoveAll);
    run.act(Action::PlotGroup(vec![a, b], GroupMode::Same));
    let item = &run.app.pane.last.items[0];
    let outlined: Vec<Rect> = item.outlines.iter().map(|(r, _)| *r).collect();
    let chips: Vec<Rect> = item.chips.iter().map(|(_, r)| *r).collect();
    assert_eq!(outlined, chips);
    // Alone on the map, none is.
    run.act(Action::Unplot(b));
    assert!(run.app.pane.last.items[0].outlines.is_empty());
}

#[test]
fn what_cannot_be_a_position_says_why() {
    let mut run = Run::new();
    let file = run.open("no_position.parquet");
    let speed = run.series(file, None, "speed_kmh");
    let other = run.series(file, None, "lateral_acc");
    run.map_of(speed);
    assert_eq!(run.guessed(speed, Kind::LatLon), None);
    assert!(run.app.map.last.dialog.is_some());
    let channels = Channels { kind: Kind::LatLon, x: vec![speed.series], y: vec![other.series] };
    let time = run.time(speed);
    run.act(Action::SetPosition(file, time, Some(channels.clone()), true));
    let path = run.app.path_of(speed).unwrap();
    assert!(run.app.geo.state(&path).is_some());
    // As metres per second squared it is no angle, and that is said.
    let unit = tsmodel::Unit::from_raw("m/s²");
    run.act(Action::SetUnit(other, Some(unit)));
    let Some(PathState::Failed(why)) = run.app.geo.state(&path) else { panic!("it is a path") };
    assert!(why.contains("lateral_acc") && why.contains("no angle"), "{why}");
    assert!(run.app.unplaced(speed).is_some());
    assert!(run.app.map.last.dialog.is_some(), "it is asked for again");
}

#[test]
fn the_dialog_sets_what_it_found() {
    let mut run = Run::new();
    let file = run.open("split_degrees.mf4");
    let speed = run.series(file, None, "Speed");
    run.map_of(speed);
    let asks = run.app.geo.last.map.clone().expect("the dialog");
    assert_eq!([asks.fields[0].len(), asks.fields[1].len()], [2, 2], "whole degrees and the rest");
    let (set, ready) = asks.set.unwrap();
    assert!(ready);
    // In the right panel it is the same one.
    run.act(Action::Select(Selection::Series(speed)));
    assert!(run.app.geo.last.panel.is_some());
    run.click(set.center());
    let path = run.app.path_of(speed).expect("a path");
    assert_eq!((path.channels.x.len(), path.channels.y.len()), (2, 2));
    assert!(run.app.map.last.dialog.is_none());
    assert_eq!(run.app.map.last.kind, Some(Kind::LatLon));
}

#[test]
fn sliders_and_timeline_move_one_another() {
    let mut run = Run::new();
    let file = run.open("stops_and_gaps.mf4");
    let speed = run.series(file, None, "WheelSpeed");
    run.map_of(speed);
    let path = run.place(speed, Kind::LatLon);
    let track = run.app.geo.track(&path).unwrap().clone();
    let slider = |run: &Run| run.app.map.last.sliders[0].clone();
    let whole = run.window();
    let s = slider(&run);
    assert!(near(f64::from(s.window.height()), f64::from(s.track.height()), 0.5), "{s:?}");

    // Moving the timeline moves the slider.
    run.app.pane.x_view = Some([20.0, 60.0]);
    run.app.pane.x_follow = false;
    run.settle();
    let s = slider(&run);
    let at = |d: f64| s.track.bottom() - (d / track.length()) as f32 * s.track.height();
    let [d0, d1] = [20.0, 60.0].map(|t| track.distance_at(t));
    assert!((s.window.bottom() - at(d0)).abs() < 0.5 && (s.window.top() - at(d1)).abs() < 0.5);
    assert!(s.says.is_some());

    // Its upper edge, pulled to where the car stood from 70 to 110 s, is at the time it left.
    let stood = at(track.distance_at(90.0));
    let edge = Pos2::new(s.window.center().x, s.window.top());
    run.drag(edge, Pos2::new(edge.x, stood - 0.2), PointerButton::Primary);
    let [v0, v1] = run.window();
    assert!(v0 == 20.0 && (109.0..116.0).contains(&v1), "{v0} {v1}");
    // And its lower edge there at the time it came.
    run.app.pane.x_view = Some([20.0, 150.0]);
    run.settle();
    let s = slider(&run);
    let edge = Pos2::new(s.window.center().x, s.window.bottom());
    run.drag(edge, Pos2::new(edge.x, stood + 0.2), PointerButton::Primary);
    let [v0, v1] = run.window();
    assert!(v1 == 150.0 && (64.0..71.0).contains(&v0), "{v0} {v1}");

    // Its window, moved: both edges are as much further along.
    run.app.pane.x_view = Some([20.0, 40.0]);
    run.settle();
    let s = slider(&run);
    let far = |t: f64| track.distance_at(t);
    let before = run.window().map(far);
    let by = s.track.height() / 10.0;
    run.drag(s.window.center(), s.window.center() - Vec2::new(0.0, by), PointerButton::Primary);
    let after = run.window().map(far);
    for (a, b) in before.into_iter().zip(after) {
        assert!(near(b - a, track.length() / 10.0, track.length() * 0.01), "{a} {b}");
    }
    // Wide open again.
    run.wheel(slider(&run).track.center(), -30.0);
    assert_eq!(run.window(), whole);
}

#[test]
fn the_map_is_moved_and_zoomed_both_ways_at_once() {
    let mut run = Run::new();
    let file = run.open("displacement.rsp");
    let force = run.series(file, None, "Force_Z");
    run.map_of(force);
    run.place(force, Kind::Plane);
    let pane = run.app.map.last.pane.unwrap();
    let equal = |run: &Run| {
        let [x0, x1, y0, y1] = run.view(Kind::Plane);
        let pane = run.app.map.last.pane.unwrap();
        let (x, y) = (f64::from(pane.width()) / (x1 - x0), f64::from(pane.height()) / (y1 - y0));
        assert!(near(x / y, 1.0, 1e-3), "{x} points a metre across, {y} up");
        x
    };
    let all = run.view(Kind::Plane);
    let per = equal(&run);
    run.wheel(pane.center(), 1.0);
    assert!(near(equal(&run) / per, 1.25, 1e-6));
    run.drag(pane.center(), pane.center() + Vec2::new(40.0, 0.0), PointerButton::Primary);
    let moved = run.view(Kind::Plane);
    equal(&run);
    run.drag(
        pane.center() - Vec2::splat(50.0),
        pane.center() + Vec2::splat(50.0),
        PointerButton::Secondary,
    );
    assert!(run.view(Kind::Plane)[1] - run.view(Kind::Plane)[0] < (moved[1] - moved[0]) * 0.7);
    equal(&run);
    run.click(run.app.map.last.fit.unwrap().center());
    for (a, b) in run.view(Kind::Plane).iter().zip(all) {
        assert!(near(*a, b, 1e-6 * (all[1] - all[0])), "{a} {b}");
    }
}

#[test]
fn every_path_has_a_mark_at_the_time_pointed_at() {
    let mut run = Run::new();
    let file = run.open("decimal_degrees.mf4");
    let other = run.open("stops_and_gaps.mf4");
    let speed = run.series(file, None, "VehicleSpeed");
    let wheel = run.series(other, None, "WheelSpeed");
    run.app.act(Action::Plot(speed));
    run.map_of(wheel);
    let (a, b) = (run.place(speed, Kind::LatLon), run.place(wheel, Kind::LatLon));
    let pane = run.app.pane.last.items[0].rows[0].pane.unwrap();
    run.hover(pane.center());
    let time = run.app.pane.last.cursors[0].x;
    let marks = run.app.map.last.marks.clone();
    // The ring is last, over the other.
    assert_eq!(marks.iter().map(|m| (&m.0, m.2)).collect::<Vec<_>>(), [(&b, false), (&a, true)]);
    let view = run.view(Kind::LatLon);
    let map = run.app.map.last.pane.unwrap();
    let at = |x: f64, y: f64| {
        let part = |v: f64, lo: f64, hi: f64| ((v - lo) / (hi - lo)) as f32;
        let x = map.left() + part(x, view[0], view[1]) * map.width();
        Pos2::new(x, map.bottom() - part(y, view[2], view[3]) * map.height())
    };
    let [x, y] = run.app.geo.track(&a).unwrap().at(time).unwrap();
    assert!(marks[1].1.distance(at(x, y)) < 0.5);

    // A series shifted by hand is at other places than it was, and so is its mark.
    run.act(Action::SetTransform(speed, Transform { shift: 5.0, ..Transform::default() }));
    run.hover(pane.center());
    let shifted = run.app.pane.last.cursors[0].x;
    let [x, y] = run.app.geo.track(&a).unwrap().at(shifted).unwrap();
    assert!(run.app.map.last.marks[1].1.distance(at(x, y)) < 0.5);
    // Off the plots there is none.
    run.hover(map.center());
    assert!(run.app.map.last.marks.is_empty());
}

#[test]
fn degrees_and_metres_have_a_map_each() {
    let mut run = Run::new();
    let drive = run.open("split_degrees.mf4");
    let rig = run.open("displacement.rsp");
    let speed = run.series(drive, None, "Speed");
    let force = run.series(rig, None, "Force_Z");
    run.app.act(Action::Plot(speed));
    run.map_of(force);
    run.place(speed, Kind::LatLon);
    assert!(run.app.map.last.tabs.is_empty(), "one of them alone needs no tabs");
    assert!(run.app.map.last.dialog.is_some(), "the other is asked for beside it");
    assert!(run.app.map.last.pane.is_some());
    run.place(force, Kind::Plane);
    let tabs = run.app.map.last.tabs.clone();
    assert_eq!(tabs.iter().map(|t| t.0).collect::<Vec<_>>(), Kind::ALL);
    assert_eq!(run.app.map.last.kind, Some(Kind::LatLon));
    assert_eq!(run.app.map.last.sliders.len(), 1);
    run.click(tabs[1].1.center());
    assert_eq!(run.app.map.last.kind, Some(Kind::Plane));
    let of = &run.app.map.last.sliders[0].path;
    assert_eq!(*of, run.app.path_of(force).unwrap());
}

#[test]
fn the_tabs_change_the_middle_alone() {
    let mut run = Run::new();
    let file = run.open("decimal_degrees.mf4");
    let speed = run.series(file, None, "VehicleSpeed");
    run.act(Action::Plot(speed));
    run.app.pane.x_view = Some([10.0, 20.0]);
    run.app.pane.x_follow = false;
    run.settle();
    let [plots, map] = run.app.chrome.tabs;
    run.click(map.center());
    assert_eq!(run.app.geo.tab, Tab::Geospatial);
    assert_eq!(run.window(), [10.0, 20.0]);
    assert!(run.app.pane.model.contains(speed));
    // What is dragged between the map and the plots shares the room out anew.
    let divider = run.app.map.last.divider.unwrap().center();
    let share = run.app.settings.map_share;
    run.drag(divider, divider - Vec2::new(0.0, 100.0), PointerButton::Primary);
    assert!(run.app.settings.map_share < share);
    let moved = run.app.map.last.divider.unwrap().center();
    assert!((divider.y - moved.y - 100.0).abs() < 2.0, "{} {}", divider.y, moved.y);
    run.click(plots.center());
    assert_eq!(run.app.geo.tab, Tab::TimeSeries);
    assert!(run.app.map.last.pane.is_none());
}
