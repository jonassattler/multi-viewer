//! The Geospatial mode: paths made from every kind of file there is one of, against what they
//! were made to be; which times a position is set for; and the map, its dialog and its sliders,
//! driven as the mouse does.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use basemap::Sight;
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use multi_viewer::app::{Action, App, Selection, SeriesData, Transform};
use multi_viewer::colourmap::{ColourMap, Scheme};
use multi_viewer::controls::{Controls, Key};
use multi_viewer::export::Board;
use multi_viewer::files::{FileId, SeriesKey, Status};
use multi_viewer::geo::guess::guess;
use multi_viewer::geo::maps::Colours;
use multi_viewer::geo::{Channels, Kind, PathKey, PathState};
use multi_viewer::layout::GroupMode;
use multi_viewer::settings::{Settings, Theme};
use multi_viewer::tab::Tab;
use serde_json::Value;
use tsmodel::{SeriesId, TimeBaseId};

/// So high that all names of the map of a made up town have room beside the path at first.
const SIZE: Vec2 = Vec2::new(1500.0, 976.0);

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

    fn busy(&self) -> bool {
        self.app.jobs.busy() > 0
            || self.app.files.iter().any(|f| matches!(f.status, Status::Opening | Status::Loading))
            || self.app.data.values().any(|d| matches!(d, SeriesData::Loading))
            || self.app.pane.building()
            || self.app.tab == Tab::Geospatial
                && (self.app.geo.loading() || self.app.map.last.loading)
    }

    /// Frames until there is nothing to wait for, twice in a row: what a job sent just before it
    /// ended is only taken in by the frame after that.
    fn settle(&mut self) {
        let start = Instant::now();
        self.frame();
        let mut idle = 0;
        while idle < 2 {
            idle = if self.busy() { 0 } else { idle + 1 };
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

    fn click_with(&mut self, at: Pos2, button: PointerButton) {
        self.hover(at);
        self.pointer(at, button, true);
        self.pointer(at, button, false);
        self.time += 1.0;
        self.settle();
    }

    fn wheel(&mut self, at: Pos2, notches: f32) {
        self.wheel_with(at, notches, Modifiers::NONE);
    }

    fn wheel_with(&mut self, at: Pos2, notches: f32, modifiers: Modifiers) {
        self.hover(at);
        self.events.push(Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: Vec2::new(0.0, notches),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers,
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
        // Between degrees it is the way over the globe.
        let (far, off) = match kind {
            Kind::LatLon => (&track["haversine"], 1e-6),
            Kind::Plane => (&track["length"], 1e-3),
        };
        let far = far.as_f64().unwrap();
        assert!(near(is.length(), far, far * off), "{name}: {} for {far}", is.length());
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

/// Whoever looks at one of the drives counts on it: so long at that speed is so far on the map.
#[test]
fn a_drive_gets_as_far_as_its_speed_takes_it() {
    /// How long the parts of a drive are that are looked at, in seconds, and how far apart.
    const PART: f64 = 20.0;
    const APART: f64 = 5.0;
    let mut speeds = 0;
    for track in tracks().iter().filter(|track| track["kind"] == "lat_lon") {
        let mut run = Run::new();
        let file = run.open(track["file"].as_str().unwrap());
        let of = &track["channels"];
        let group = of.get("group").and_then(Value::as_str);
        let key = run.series(file, group, of["y"][0].as_str().unwrap());
        run.map_of(key);
        let path = run.place(key, Kind::LatLon);
        let Some(PathState::Ready(is)) = run.app.geo.state(&path) else { panic!("{track}") };
        let span = |s: &Value| [0, 1].map(|i| s[i].as_f64().unwrap());
        let unknown: Vec<[f64; 2]> =
            track["unknown"].as_array().into_iter().flatten().map(span).collect();
        let handle = run.app.file(file).unwrap().handle.as_ref().unwrap();
        let ds = run.app.dataset(file).unwrap();
        for s in &ds.series {
            // Every speed there is beside a position, so that none that is new is left out.
            let within = s.group.and_then(|g| ds.group(g)).map(|g| &*g.name);
            if !s.name.to_lowercase().contains("speed") || (group.is_some() && within != group) {
                continue;
            }
            let name = format!("{} of {}", s.name, track["file"]);
            assert_eq!(s.unit.raw.as_deref(), Some("km/h"), "{name}");
            speeds += 1;
            let time = handle.time_of(s.id).unwrap().to_vec();
            let speed = handle.series(s.id).unwrap().to_f64().unwrap();
            // How far it had come at each sample if it was as fast as that.
            let mut far = vec![0.0];
            for i in 1..time.len() {
                let mean = (speed[i] + speed[i - 1]) / 2.0 / 3.6;
                far.push(far[i - 1] + mean * (time[i] - time[i - 1]));
            }
            let far = |t: f64| {
                let i = time.partition_point(|&at| at < t).clamp(1, time.len() - 1);
                let part = (t - time[i - 1]) / (time[i] - time[i - 1]);
                far[i - 1] + (far[i] - far[i - 1]) * part
            };
            let [first, last] = is.times();
            let (first, last) = (first.max(time[0]), last.min(time[time.len() - 1]));
            let mut parts = 0;
            for a in (0..).map(|k| first + f64::from(k) * APART).take_while(|a| a + PART <= last) {
                let b = a + PART;
                if unknown.iter().any(|[from, to]| a < to + 0.2 && b > from - 0.2) {
                    continue;
                }
                let (way, by_speed) = (is.distance_at(b) - is.distance_at(a), far(b) - far(a));
                assert!(
                    near(way, by_speed, 1.0 + 0.005 * by_speed),
                    "{name}, {a} s to {b} s: {way} m on the map, and {by_speed} m at that speed"
                );
                parts += 1;
            }
            assert!(parts >= 8, "{name}: {parts}");
        }
    }
    assert!(speeds >= 7, "{speeds}");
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
fn the_dialog_has_what_the_user_says_a_position_is_called() {
    let mut run = Run::new();
    let terms = multi_viewer::advanced::SearchTerms {
        latitude: vec!["_acc$".into(), "SPEED".into()],
        longitude: vec!["speed_kmh".into()],
        ..Default::default()
    };
    let settings = Settings { terms, ..Settings::default() };
    run.app.set_settings(settings);
    let file = run.open("no_position.parquet");
    let speed = run.series(file, None, "speed_kmh");
    let other = run.series(file, None, "lateral_acc");
    run.map_of(speed);
    // Nothing is set by itself.
    assert!(run.app.path_of(speed).is_none());
    let asks = run.app.geo.last.map.clone().expect("the dialog");
    assert_eq!([asks.fields[0].len(), asks.fields[1].len()], [1, 2]);
    run.click(asks.set.unwrap().0.center());
    let path = run.app.path_of(speed).expect("a path");
    let channels =
        Channels { kind: Kind::LatLon, x: vec![speed.series], y: vec![other.series, speed.series] };
    assert_eq!(*path.channels, channels);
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

    // Its upper edge, pulled to where the car stood from 70 to 110 s, is at the time it left. It
    // is drawn on the pixel next to where it is.
    let stood = at(track.distance_at(90.0));
    let edge = Pos2::new(s.window.center().x, at(d1));
    run.drag(edge, Pos2::new(edge.x, stood - 0.2), PointerButton::Primary);
    let [v0, v1] = run.window();
    assert!(v0 == 20.0 && (109.0..116.0).contains(&v1), "{v0} {v1}");
    // And its lower edge there at the time it came.
    run.app.pane.x_view = Some([20.0, 150.0]);
    run.settle();
    let s = slider(&run);
    let edge = Pos2::new(s.window.center().x, at(d0));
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

/// How many points a metre is in the middle of the map of the Earth, across and up.
fn points_a_metre(run: &Run) -> [f64; 2] {
    let [west, east, south, north] = run.view(Kind::LatLon);
    let pane = run.app.map.last.pane.unwrap();
    let (lon, lat) = ((west + east) / 2.0, (south + north) / 2.0);
    let across = basemap::distance([west, lat], [east, lat]);
    let up = basemap::distance([lon, south], [lon, north]);
    [f64::from(pane.width()) / across, f64::from(pane.height()) / up]
}

#[test]
fn the_map_of_the_earth_is_moved_and_zoomed_as_the_other_one() {
    let mut run = Run::new();
    let file = run.open("decimal_degrees.mf4");
    let speed = run.series(file, None, "VehicleSpeed");
    run.map_of(speed);
    let path = run.place(speed, Kind::LatLon);
    let pane = run.app.map.last.pane.unwrap();
    let per = |run: &Run| {
        let [x, y] = points_a_metre(run);
        assert!(near(x / y, 1.0, 1e-3), "{x} points a metre across, {y} up");
        x
    };
    // All of the path is in view at first, and fills it one way or the other.
    let all = run.view(Kind::LatLon);
    let [x0, x1, y0, y1] = run.app.geo.track(&path).unwrap().bounds();
    assert!(all[0] < x0 && all[1] > x1 && all[2] < y0 && all[3] > y1, "{all:?}");
    let fills = ((x1 - x0) / (all[1] - all[0])).max((y1 - y0) / (all[3] - all[2]));
    assert!(near(fills, 0.9, 1e-3), "{fills}");

    // What is under the pointer stays there.
    let before = per(&run);
    let part = Vec2::new(0.8, 0.3);
    let at = pane.min + pane.size() * part;
    let under = |run: &Run| {
        let [west, east, south, north] = run.view(Kind::LatLon);
        let (x, y) = (f64::from(part.x), f64::from(part.y));
        [west + (east - west) * x, north - (north - south) * y]
    };
    let was = under(&run);
    run.wheel(at, 1.0);
    // Nearly: a tile of a map is a whole number of pixels wide, however far it is zoomed.
    let off = 1.25 / 256.0;
    assert!(near(per(&run) / before, 1.25, off), "{}", per(&run) / before);
    assert!(basemap::distance(was, under(&run)) < 1.0);
    // Two fingers on a touchpad do that too.
    run.hover(at);
    run.events.push(Event::Zoom(1.5));
    run.settle();
    assert!(near(per(&run) / before, 1.25 * 1.5, 2.0 * off));
    assert!(basemap::distance(was, under(&run)) < 1.0);

    let [west, east, ..] = run.view(Kind::LatLon);
    run.drag(pane.center(), pane.center() + Vec2::new(40.0, 0.0), PointerButton::Primary);
    let moved = west - run.view(Kind::LatLon)[0];
    let points = moved / (east - west) * f64::from(pane.width());
    assert!(near(points, 40.0, 0.5), "{points}");
    let wide = per(&run);
    let half = Vec2::splat(50.0);
    run.drag(pane.center() - half, pane.center() + half, PointerButton::Secondary);
    let side = f64::from(pane.size().min_elem());
    assert!(near(per(&run) / wide, side / 100.0, 0.05), "{}", per(&run) / wide);

    run.click(run.app.map.last.fit.unwrap().center());
    for (a, b) in run.view(Kind::LatLon).iter().zip(all) {
        assert!(near(*a, b, 1e-9), "{a} {b}");
    }
}

#[test]
fn the_map_of_the_earth_says_how_long_and_where_something_is() {
    let mut run = Run::new();
    let file = run.open("decimal_degrees.mf4");
    let speed = run.series(file, None, "VehicleSpeed");
    run.map_of(speed);
    run.place(speed, Kind::LatLon);
    let pane = run.app.map.last.pane.unwrap();
    for notches in [0.0, 5.0, -12.0] {
        run.wheel(pane.center(), notches);
        let (rect, bar) = run.app.map.last.scale.unwrap();
        assert!(pane.contains_rect(rect) && rect.width() > bar.points, "{rect} {bar:?}");
        let [across, _] = points_a_metre(&run);
        let long = f64::from(bar.points) / across;
        assert!(near(long / bar.metres, 1.0, 1e-3), "{bar:?} is {long} m long");
    }
    run.hover(pane.center());
    let says = run.app.map.last.says.clone().expect("where the pointer is");
    let said: Vec<f64> = says
        .split(", ")
        .map(|v| v.split('°').next().unwrap().parse().unwrap_or_else(|_| panic!("{says}")))
        .collect();
    let [west, east, south, north] = run.view(Kind::LatLon);
    let is = [(west + east) / 2.0, (south + north) / 2.0];
    assert!(says.contains("° N, ") && says.ends_with("° E"), "{says}");
    let [across, _] = points_a_metre(&run);
    let off = basemap::distance(is, [said[1], said[0]]) * across;
    assert!(off < 2.0, "{says} is {off} points from where the pointer is");
    run.hover(pane.max + Vec2::splat(200.0));
    assert_eq!(run.app.map.last.says, None);
}

#[test]
fn pointing_at_a_path_says_when_it_was_there_and_what_the_plots_were_at() {
    let mut run = Run::new();
    let file = run.open("two_drives.h5");
    let [a, b] = ["drive_1", "drive_2"].map(|g| run.series(file, Some(g), "speed"));
    run.app.act(Action::Plot(a));
    run.map_of(b);
    let path = run.place(a, Kind::LatLon);
    let other = run.app.path_of(b).unwrap();
    let track = run.app.geo.track(&path).unwrap().clone();
    let its_other = run.app.geo.track(&other).unwrap().clone();
    let [first, last] = track.times();
    let on = |run: &Run, t: f64| run.app.map.on_screen(track.at(t).unwrap()).unwrap();
    let time = first + (last - first) * 0.3;
    // The two were on one road, some metres apart: where those are nothing, both are pointed at,
    // each with the time that it was there.
    run.hover(on(&run, time));
    let both = run.app.map.pointed.clone();
    assert_eq!(both.iter().map(|p| &p.path).collect::<Vec<_>>(), [&path, &other]);
    assert!((both[0].times[0] - both[1].times[0]).abs() > 1.0, "{both:?}");
    assert_eq!(run.app.map.last.marks.len(), 2);
    assert_eq!(run.app.pane.last.marks.len(), 2);
    let keys: Vec<_> = run.app.pane.last.cursors.iter().map(|c| c.key).collect();
    assert!(keys.len() == 2 && keys.contains(&a) && keys.contains(&b), "{keys:?}");
    // From close by it is one of them.
    run.wheel(on(&run, time), 16.0);
    let at = on(&run, time);
    run.hover(at);
    let pointed = run.app.map.pointed.clone();
    assert_eq!(pointed.len(), 1, "{pointed:?}");
    assert_eq!(pointed[0].path, path);
    assert!(run.app.map.on_screen(pointed[0].place).unwrap().distance(at) < 1.0);
    // It alone is marked, and where it is is said: where the pointer is beside it is not.
    let last_map = run.app.map.last.clone();
    assert_eq!(last_map.marks.len(), 1);
    assert!(last_map.marks[0].0 == path && last_map.marks[0].2);
    let told: Vec<_> = last_map.told.iter().map(|(of, _)| of.clone()).collect();
    assert_eq!(told, [Some(path.clone())]);
    // How far along it that is, beside its slider and not beside the other.
    for s in &last_map.sliders {
        assert_eq!(s.mark.is_some(), s.path == path);
    }
    let slider = last_map.sliders.iter().find(|s| s.path == path).unwrap();
    let mark = slider.mark.clone().unwrap();
    assert!(slider.track.contains_rect(mark.rect));
    let far = track.distance_at(pointed[0].times[0]) / track.length();
    let high = f64::from((slider.track.bottom() - mark.rect.bottom()) / slider.track.height());
    assert!(near(high, far, 0.01), "{high} {far}");
    // When it was there, on the timeline, and the cursor in the plot of that path alone.
    let plots = &run.app.pane.last;
    assert_eq!(plots.marks.len(), 1);
    assert!(plots.track.contains_rect(plots.marks[0].rect));
    assert_eq!(plots.cursors.iter().map(|c| c.key).collect::<Vec<_>>(), [a]);
    assert!(near(plots.cursors[0].x, pointed[0].times[0], 1.0), "{}", plots.cursors[0].x);

    // Where the plots show another time there is no cursor in them; the timeline says it anyway.
    let [from, to] = run.app.pane.extent.unwrap();
    let part = (to - from) / 10.0;
    let off = if time > (from + to) / 2.0 { [from, from + part] } else { [to - part, to] };
    run.app.pane.x_view = Some(off);
    run.app.pane.x_follow = false;
    run.settle();
    run.hover(at);
    assert!(run.app.pane.last.cursors.is_empty());
    assert_eq!(run.app.pane.last.marks.len(), 1);
    assert_eq!(run.app.map.last.marks.len(), 1);

    // Away from all of them nothing is.
    let pane = run.app.map.last.pane.unwrap();
    let corner = pane.left_top() + Vec2::splat(3.0);
    run.hover(corner);
    assert!(run.app.map.pointed.is_empty() && run.app.map.last.marks.is_empty());
    assert!(run.app.pane.last.marks.is_empty() && run.app.pane.last.cursors.is_empty());
    assert!(run.app.map.last.sliders.iter().all(|s| s.mark.is_none()));

    // Nor while the map is moved.
    run.hover(at);
    run.pointer(at, PointerButton::Primary, true);
    assert!(run.app.map.pointed.is_empty());
    run.pointer(at, PointerButton::Primary, false);

    // Pointing at a plot marks every path at that time, with how far along it that is, and has
    // nothing to say on the timeline, which the plots themselves say.
    run.app.pane.x_view = None;
    run.app.pane.x_follow = true;
    run.settle();
    let plot = run.app.pane.last.rows().next().unwrap().pane.unwrap();
    run.hover(plot.center());
    let when = run.app.pane.last.cursors[0].x;
    let there = [&track, &its_other].into_iter().filter(|t| t.at(when).is_some()).count();
    assert_eq!(run.app.map.last.marks.len(), there);
    let marked = run.app.map.last.sliders.iter().filter(|s| s.mark.is_some()).count();
    assert_eq!(marked, there);
    assert!(run.app.pane.last.marks.is_empty() && run.app.map.pointed.is_empty());
}

#[test]
fn pointing_at_where_it_stood_says_from_when_to_when() {
    let mut run = Run::new();
    let file = run.open("stops_and_gaps.mf4");
    let ds = run.app.dataset(file).unwrap().clone();
    let of = |s: &&tsmodel::SeriesInfo| {
        let key = SeriesKey { file, series: s.id };
        guess(&ds, s.time_base, Kind::LatLon, |s| s.unit.clone()).map(|_| key)
    };
    let key = ds.series.iter().find_map(|s| of(&s)).expect("a series with a position");
    run.map_of(key);
    let path = run.place(key, Kind::LatLon);
    let track = run.app.geo.track(&path).unwrap().clone();
    // The longest that it stood.
    let [first, last] = track.times();
    let far = track.length();
    let stood = (0..=2000)
        .map(|i| far * f64::from(i) / 2000.0)
        .chain(
            (0..=4000).map(|i| track.distance_at(first + (last - first) * f64::from(i) / 4000.0)),
        )
        .map(|d| [track.time_at(d, tsmodel::Stay::Reached), track.time_at(d, tsmodel::Stay::Left)])
        .max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0])))
        .unwrap();
    assert!(stood[1] - stood[0] > 5.0, "it stood for a while: {stood:?}");
    let middle = (stood[0] + stood[1]) / 2.0;
    let Some(place) = track.at(middle) else { panic!("nobody knows where it was") };
    run.hover(run.app.map.on_screen(place).unwrap());
    let pointed = run.app.map.pointed.clone();
    assert_eq!(pointed.len(), 1);
    let [a, b] = pointed[0].times;
    assert!(a <= stood[0] + 1e-6 && b >= stood[1] - 1e-6, "{:?} {stood:?}", pointed[0].times);
    // Two times on the timeline, and the cursor at the first.
    let plots = &run.app.pane.last;
    assert_eq!(plots.marks[0].says.len(), 2, "{:?}", plots.marks);
    assert!(near(plots.cursors[0].x, a, 1.0), "{} {a}", plots.cursors[0].x);
    let mark = run.app.map.last.sliders[0].mark.clone().unwrap();
    assert!(mark.rect.height() >= 2.0 && !mark.says.is_empty());

    // Zoomed out to a dot, all of it is there, and how far from where to where is said too.
    let pane = run.app.map.last.pane.unwrap();
    let at = run.app.map.on_screen(place).unwrap();
    run.wheel(at, -40.0);
    run.hover(run.app.map.on_screen(place).unwrap());
    assert!(pane.contains(run.app.map.on_screen(place).unwrap()));
    let mark = run.app.map.last.sliders[0].mark.clone().unwrap();
    assert_eq!(mark.says.len(), 2, "{mark:?}");
    assert_eq!(run.app.pane.last.marks[0].says.len(), 2);

    // With the plots at a part of that time the cursor is where that begins.
    let window = [middle, stood[1] + 1.0];
    run.app.pane.x_view = Some(window);
    run.app.pane.x_follow = false;
    run.settle();
    run.hover(run.app.map.on_screen(place).unwrap());
    let cursors = &run.app.pane.last.cursors;
    assert!(near(cursors[0].x, middle, 1.0), "{} {window:?}", cursors[0].x);
}

#[test]
fn a_path_given_by_x_and_y_is_pointed_at_too() {
    let mut run = Run::new();
    let file = run.open("displacement.rsp");
    let key = run.app.dataset(file).unwrap().series[0].id;
    let key = SeriesKey { file, series: key };
    run.map_of(key);
    let path = run.place(key, Kind::Plane);
    let track = run.app.geo.track(&path).unwrap().clone();
    let [first, last] = track.times();
    let place = track.at(first + (last - first) * 0.4).unwrap();
    let at = run.app.map.on_screen(place).unwrap();
    run.hover(at);
    let pointed = run.app.map.pointed.clone();
    assert_eq!(pointed.len(), 1);
    assert!(run.app.map.on_screen(pointed[0].place).unwrap().distance(at) < 1.0);
    assert_eq!(run.app.map.last.marks.len(), 1);
    assert!(run.app.map.last.sliders[0].mark.is_some());
}

/// How many points a metre is in the middle of the map.
fn larger(run: &Run) -> f64 {
    let (_, bar) = run.app.map.last.scale.unwrap();
    f64::from(bar.points) / bar.metres
}

/// Which way a degree to the east and to the north goes on the screen, from a place.
fn ways(run: &Run, [lon, lat]: [f64; 2]) -> [Vec2; 2] {
    let at = |place| run.app.map.on_screen(place).unwrap();
    let from = at([lon, lat]);
    let d = 1e-3;
    [at([lon + d, lat]), at([lon, lat + d])].map(|to| (to - from).normalized())
}

#[test]
fn the_map_of_the_earth_is_turned_with_the_wheel_and_by_its_wind_rose() {
    let mut run = Run::new();
    let file = run.open("decimal_degrees.mf4");
    let speed = run.series(file, None, "VehicleSpeed");
    run.map_of(speed);
    let path = run.place(speed, Kind::LatLon);
    let track = run.app.geo.track(&path).unwrap().clone();
    let [first, last] = track.times();
    let places: Vec<[f64; 2]> =
        (0..=50).filter_map(|i| track.at(first + (last - first) * f64::from(i) / 50.0)).collect();
    let pane = run.app.map.last.pane.unwrap();
    let is = |a: Vec2, b: Vec2| (a - b).length() < 0.01;
    assert_eq!(run.app.map.last.turn, 0.0);

    // With Shift the wheel turns it around what is under the pointer, and it is as large.
    let place = places[10];
    let at = run.app.map.on_screen(place).unwrap();
    let large = larger(&run);
    run.wheel_with(at, 3.0, Modifiers::SHIFT);
    assert!(near(run.app.map.last.turn, 15.0, 1e-6), "{}", run.app.map.last.turn);
    assert!(run.app.map.on_screen(place).unwrap().distance(at) < 0.1);
    assert!(near(larger(&run) / large, 1.0, 1e-3));
    let (sin, cos) = 15.0f32.to_radians().sin_cos();
    let [_, north] = ways(&run, place);
    assert!(is(north, Vec2::new(sin, -cos)), "clockwise: {north}");
    // Without it, it zooms, and the map stays turned; so it does when it is moved.
    run.wheel(at, 2.0);
    assert!(larger(&run) > 1.1 * large && near(run.app.map.last.turn, 15.0, 1e-6));
    run.drag(pane.center(), pane.center() + Vec2::new(60.0, 20.0), PointerButton::Primary);
    let to = run.app.map.on_screen(place).unwrap();
    assert!(to.distance(at + Vec2::new(60.0, 20.0)) < 1.0, "{to} {at}");
    // The other key, once that is picked.
    let controls = Controls { rotate: Key::Ctrl, ..Controls::default() };
    run.app.set_settings(Settings { controls, ..Settings::default() });
    run.wheel_with(at, 1.0, Modifiers::SHIFT);
    assert!(near(run.app.map.last.turn, 15.0, 1e-6));
    run.wheel_with(at, -1.0, Modifiers::CTRL);
    assert!(near(run.app.map.last.turn, 10.0, 1e-6));

    // The letter that is clicked is up. All of the path is seen however it is turned.
    let fit = run.app.map.last.fit.unwrap();
    for (i, up) in [(1, [1.0, 0.0]), (2, [0.0, -1.0]), (3, [-1.0, 0.0]), (0, [0.0, 1.0])] {
        let rose = run.app.map.last.rose.unwrap();
        assert!(pane.contains_rect(rose.rect));
        run.click(rose.letters[i].1.center());
        let [east, north] = ways(&run, place);
        assert!(
            is(east * up[0] + north * up[1], -Vec2::Y),
            "{}: {east} {north}",
            rose.letters[i].0
        );
        let turned = run.app.map.last.turn;
        run.click(fit.center());
        assert_eq!(run.app.map.last.turn, turned, "Fit leaves it turned");
        let mut seen = places.iter().filter_map(|&p| run.app.map.on_screen(p));
        assert!(seen.all(|at| pane.contains(at)), "{}", rose.letters[i].0);
        // Its letters are where the directions are.
        let rose = run.app.map.last.rose.unwrap();
        let mut seen = places.iter().filter_map(|&p| run.app.map.on_screen(p));
        assert!(!seen.any(|at| rose.rect.contains(at)), "under the rose: {}", rose.letters[i].0);
        let top = rose.letters.iter().min_by(|a, b| a.1.top().total_cmp(&b.1.top())).unwrap();
        assert_eq!(top.0, rose.letters[i].0);
    }
    assert_eq!(run.app.map.last.turn, 0.0);
}

#[test]
fn the_map_is_turned_for_the_paths_to_be_as_large_as_can_be() {
    let mut run = Run::new();
    let file = run.open("two_drives.h5");
    let [a, b] = ["drive_1", "drive_2"].map(|g| run.series(file, Some(g), "speed"));
    run.app.act(Action::Plot(a));
    run.map_of(b);
    let first = run.place(a, Kind::LatLon);
    let pane = run.app.map.last.pane.unwrap();
    let places = |run: &Run, key: SeriesKey| -> Vec<Pos2> {
        let track = run.app.geo.track(&run.app.path_of(key).unwrap()).unwrap().clone();
        let [from, to] = track.times();
        let at = |i: i32| track.at(from + (to - from) * f64::from(i) / 200.0);
        (0..=200).filter_map(at).filter_map(|p| run.app.map.on_screen(p)).collect()
    };
    let inside = |all: &[Pos2]| all.iter().all(|at| pane.contains(*at));
    let large = larger(&run);
    run.click(run.app.map.last.rotate_fit.unwrap().center());
    let turn = run.app.map.last.turn;
    assert!(larger(&run) >= large * 0.999 && turn.abs() <= 90.0, "{turn}");
    assert!(inside(&places(&run, a)) && inside(&places(&run, b)));

    // From the menu of its name for one path alone, whatever there is of the others.
    let both = larger(&run);
    for (key, n) in [(a, 0), (b, 1)] {
        let name = run.app.map.last.legend[n].1;
        run.click(name.center());
        let item = |run: &Run, name: &str| {
            let menu = &run.app.map.last.menu;
            menu.iter().find(|(of, _)| *of == name).map(|(_, rect)| rect.center()).unwrap()
        };
        let at = item(&run, "Rotate & Fit");
        run.click(at);
        assert!(run.app.map.last.menu.is_empty(), "it is closed again");
        let (turn, best) = (run.app.map.last.turn, larger(&run));
        let all = places(&run, key);
        assert!(inside(&all) && best > both, "{best} {both}");
        // It goes to two sides of the room that is left for it.
        let is = Rect::from_points(&all);
        let fills = (is.width() / pane.width()).max(is.height() / pane.height());
        assert!((0.85..0.92).contains(&fills), "{fills}");
        // No smaller than with north up, which Fit there is after the wind rose was clicked.
        run.click(run.app.map.last.rose.unwrap().letters[0].1.center());
        run.click(name.center());
        let at = item(&run, "Fit");
        run.click(at);
        assert_eq!(run.app.map.last.turn, 0.0);
        assert!(larger(&run) <= best * 1.001, "{turn}: {best}");
    }
    assert_eq!(run.app.path_of(a), Some(first));
}

/// A folder for maps, gone with the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let name = format!("multi-viewer maps {name} {}", std::process::id());
        let folder = Folder(std::env::temp_dir().join(name));
        let _ = std::fs::remove_dir_all(&folder.0);
        folder
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_map_is_under_the_paths_where_it_has_something() {
    let folder = Folder::new("under");
    let mut run = Run::new();
    run.app.keep_maps_in(&folder.0);
    let file = run.open("decimal_degrees.mf4");
    let speed = run.series(file, None, "VehicleSpeed");
    run.map_of(speed);
    run.place(speed, Kind::LatLon);
    assert_eq!((run.app.map.last.sight, run.app.shown_map()), (None, None));
    let view = run.view(Kind::LatLon);

    // One that is added is shown, and nothing else changes by that.
    run.act(Action::AddMap(fixtures().join("made_up.mbtiles"), false));
    let map = run.app.shown_map().expect("a map").clone();
    assert_eq!((map.name.as_str(), map.copied), ("made_up", false));
    let last = run.app.map.last.clone();
    assert_eq!((last.sight, last.note), (Some(Sight::Map), None));
    assert_eq!(last.credit.as_deref(), Some("© Nobody: a made-up town"));
    assert_eq!(run.view(Kind::LatLon), view);

    // So far away that there would be thousands of its tiles.
    let pane = last.pane.unwrap();
    run.wheel(pane.center(), -40.0);
    assert_eq!(run.app.map.last.sight, Some(Sight::TooFar));
    assert_eq!(run.app.map.last.note.as_deref(), Some("Zoom in to see made_up"));
    assert_eq!(run.app.map.last.credit, None);
    run.click(run.app.map.last.fit.unwrap().center());
    assert_eq!(run.app.map.last.sight, Some(Sight::Map));

    // And where it has nothing, however close that is.
    let other = run.open("split_degrees.mf4");
    let far = run.series(other, None, "Speed");
    run.app.act(Action::RemoveAll);
    run.map_of(far);
    run.place(far, Kind::LatLon);
    for notches in [0.0, 30.0] {
        run.wheel(pane.center(), notches);
        let note = run.app.map.last.note.clone();
        assert_eq!(note.as_deref(), Some("made_up has nothing here"), "{notches}");
    }
    run.act(Action::ShowMap(None));
    assert_eq!((run.app.map.last.sight, run.app.map.last.note.clone()), (None, None));
}

#[test]
fn a_vector_map_is_in_the_colours_that_are_picked_for_it() {
    let folder = Folder::new("vector");
    let mut run = Run::new();
    run.app.keep_maps_in(&folder.0);
    let file = run.open("decimal_degrees.mf4");
    let speed = run.series(file, None, "VehicleSpeed");
    run.map_of(speed);
    run.place(speed, Kind::LatLon);
    run.act(Action::AddMap(fixtures().join("made_up_vector.mbtiles"), true));
    let viewer = if run.app.dark { egui::Theme::Dark } else { egui::Theme::Light };
    for (colours, theme) in [
        (Colours::Viewer, viewer),
        (Colours::Light, egui::Theme::Light),
        (Colours::Dark, egui::Theme::Dark),
    ] {
        run.act(Action::ColourMap(colours));
        let last = &run.app.map.last;
        assert_eq!((last.sight, last.theme), (Some(Sight::Map), Some(theme)), "{colours:?}");
        assert_eq!(last.credit.as_deref(), Some("© Nobody: a made-up town"));
        assert!(last.fit.unwrap().right() < last.lists.map.unwrap().left());
    }
    // As near as there is, and it is still there.
    let pane = run.app.map.last.pane.unwrap();
    run.wheel(pane.center(), 60.0);
    assert_eq!((run.app.map.last.sight, run.app.map.last.note.clone()), (Some(Sight::Map), None));

    // Pictures have colours of their own.
    run.act(Action::AddMap(fixtures().join("made_up.mbtiles"), false));
    assert_eq!(run.app.map.last.theme, None);
    assert!(run.app.notices.is_empty(), "{:?}", run.app.notices);
}

#[test]
fn the_names_on_a_vector_map_are_written_beside_the_paths() {
    let folder = Folder::new("names");
    let mut run = Run::new();
    run.app.keep_maps_in(&folder.0);
    let file = run.open("decimal_degrees.mf4");
    let speed = run.series(file, None, "VehicleSpeed");
    run.map_of(speed);
    let path = run.place(speed, Kind::LatLon);
    // A map of pictures has its names on them.
    run.act(Action::AddMap(fixtures().join("made_up.mbtiles"), false));
    assert!(run.app.map.last.names.is_empty());

    run.act(Action::AddMap(fixtures().join("made_up_vector.mbtiles"), false));
    let last = run.app.map.last.clone();
    let pane = last.pane.unwrap();
    let at = |name: &str| {
        let of = last.names.iter().find(|(text, _)| text == name);
        of.unwrap_or_else(|| panic!("no {name} in {:?}", last.names)).1
    };
    // One of them is in letters that the viewer has none for, and has another name abroad.
    for name in ["Made-up Town", "Old Side", "East Side", "Main Road", "B 1", "Fourth Street"] {
        assert!(pane.intersects(at(name)), "{name} at {}", at(name));
    }
    let [west, east, south, north] = run.view(Kind::LatLon);
    let on_screen = |[lon, lat]: [f64; 2]| {
        // A town is so small that a degree is as long all over it.
        let (x, y) = ((lon - west) / (east - west), (north - lat) / (north - south));
        pane.min + pane.size() * Vec2::new(x as f32, y as f32)
    };
    let town = at("Made-up Town").center().distance(on_screen([11.5790, 48.1400]));
    assert!(town < 60.0, "the town's name is {town} points from where the town is");
    // The main road is under the path, and no name is on that.
    let track = run.app.geo.track(&path).unwrap();
    let places: Vec<Pos2> =
        (0..=1200).filter_map(|i| track.at(f64::from(i) / 10.0)).map(on_screen).collect();
    for name in ["Made-up Town", "Old Side", "East Side", "B 1"] {
        assert!(!places.iter().any(|&p| at(name).contains(p)), "{name} is on the path");
    }
    let road = at("Main Road");
    let off = places.iter().map(|p| road.distance_to_pos(*p)).fold(f32::INFINITY, f32::min);
    assert!(off < 15.0, "its name is {off} points from the main road");

    // They go with the map, and none is under what is written in its corners.
    run.drag(pane.center(), pane.center() + Vec2::new(0.0, -60.0), PointerButton::Primary);
    let moved = &run.app.map.last;
    let b1 = moved.names.iter().find(|(text, _)| text == "B 1").unwrap().1;
    let by = b1.min - at("B 1").min;
    assert!((by - Vec2::new(0.0, -60.0)).length() < 1.5, "{by}");
    let (scale, _) = moved.scale.unwrap();
    assert!(!moved.names.iter().any(|(_, at)| at.intersects(scale)));
    // One at the upper edge had no room there, under whom the map is of, and has it further down.
    let is = |run: &Run| run.app.map.last.names.iter().any(|(text, _)| text == "Seventh Street");
    assert!(!is(&run));
    run.drag(pane.center(), pane.center() + Vec2::new(0.0, 160.0), PointerButton::Primary);
    assert!(is(&run), "{:?}", run.app.map.last.names);
    // The road somebody drove on says what it is called, from where all of it is half as large as
    // it can be to where it is twice as large.
    run.click(run.app.map.last.fit.unwrap().center());
    run.wheel(pane.center(), -3.0);
    for _ in 0..13 {
        let names = &run.app.map.last.names;
        let zoom = run.app.map.last.scale.unwrap().1;
        assert!(names.iter().any(|(text, _)| text == "Main Road"), "{zoom:?}: {names:?}");
        run.wheel(pane.center(), 0.5);
    }
    run.act(Action::ShowMap(None));
    assert!(run.app.map.last.names.is_empty());
}

#[test]
fn a_map_whose_file_is_gone_says_so() {
    let folder = Folder::new("gone");
    let maps = folder.0.join("maps");
    let own = folder.0.join("town.mbtiles");
    std::fs::create_dir_all(&maps).unwrap();
    std::fs::copy(fixtures().join("made_up.mbtiles"), &own).unwrap();
    let mut run = Run::new();
    run.app.keep_maps_in(&maps);
    run.settle();
    run.act(Action::AddMap(own.clone(), false));
    let shown = run.app.settings.map;
    assert!(shown.is_some());
    drop(run);
    std::fs::remove_file(&own).unwrap();

    // The next time the viewer is started, with the settings it had.
    let mut run = Run::new();
    run.app.settings.map = shown;
    run.app.keep_maps_in(&maps);
    let file = run.open("decimal_degrees.mf4");
    let speed = run.series(file, None, "VehicleSpeed");
    run.map_of(speed);
    run.place(speed, Kind::LatLon);
    let last = &run.app.map.last;
    assert_eq!(last.note.as_deref(), Some("town: its file is not there any more"));
    assert!(last.sight.is_none() && last.pane.is_some() && last.legend.len() == 1);
    // It is back, as on a drive that was plugged in again, and the dialog has a look.
    std::fs::copy(fixtures().join("made_up.mbtiles"), &own).unwrap();
    run.act(Action::MapsDialog);
    assert_eq!((run.app.map.last.sight, run.app.map.last.note.clone()), (Some(Sight::Map), None));
    run.app.maps.dialog = None;
    // What is no map is not listed, and why is said.
    run.act(Action::AddMap(fixtures().join("decimal_degrees.mf4"), true));
    assert_eq!(run.app.maps.list.len(), 1);
    let why = run.app.notices.last().unwrap();
    assert!(why.error && why.text.contains("no MBTiles file"), "{}", why.text);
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
        // The two drives are in Munich and in Sydney: on the map between them a degree of
        // latitude is not as long everywhere.
        let [y, south, north] = [y, view[2], view[3]].map(|v| v.to_radians().tan().asinh());
        Pos2::new(x, map.bottom() - part(y, south, north) * map.height())
    };
    let [x, y] = run.app.geo.track(&a).unwrap().at(time).unwrap();
    assert!(marks[1].1.distance(at(x, y)) < 0.5);
    // Where each is stands in the corner, one above another.
    let told = run.app.map.last.told.clone();
    let of: Vec<_> = told.iter().map(|(key, _)| key.clone()).collect();
    assert_eq!(of, [Some(b.clone()), Some(a.clone())]);
    // The car is in Munich, and the place is written to what a point on the map is, which shows
    // half of the globe.
    let part = |s: &str| s.split('°').next().unwrap().parse::<f64>().unwrap();
    let said: Vec<f64> = told[1].1.split(", ").map(part).collect();
    assert!(near(said[0], y, 0.5) && near(said[1], x, 0.5), "{} is {x} {y}", told[1].1);
    let corner = run.app.map.last.readout.unwrap();
    assert!(map.contains_rect(corner) && corner.right() > map.right() - 12.0);

    // A series shifted by hand is at other places than it was, and so is its mark.
    run.act(Action::SetTransform(speed, Transform { shift: 5.0, ..Transform::default() }));
    run.hover(pane.center());
    let shifted = run.app.pane.last.cursors[0].x;
    let [x, y] = run.app.geo.track(&a).unwrap().at(shifted).unwrap();
    assert!(run.app.map.last.marks[1].1.distance(at(x, y)) < 0.5);
    // Off the plots there is none, and only the place under the pointer is said.
    run.hover(map.center());
    assert!(run.app.map.last.marks.is_empty());
    let last = &run.app.map.last;
    assert_eq!(last.told, [(None, last.says.clone().unwrap())]);
    assert!(last.readout.unwrap().height() < corner.height());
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
    // They are upright at the side, one under the other, their names turned.
    assert!(tabs.iter().all(|(_, r)| r.height() > 1.5 * r.width()), "{tabs:?}");
    assert!(tabs[0].1.bottom() <= tabs[1].1.top() && tabs[0].1.left() == tabs[1].1.left());
    assert_eq!(Kind::ALL.map(Kind::label), ["Lat/Lon", "X/Y"]);
    run.click(tabs[1].1.center());
    assert_eq!(run.app.map.last.kind, Some(Kind::Plane));
    // It has no north, and is not turned: there is nothing for that, not in the menu of its path
    // either, and Shift and the wheel zoom it as the wheel does.
    let last = &run.app.map.last;
    assert!(last.rose.is_none() && last.rotate_fit.is_none());
    let (name, middle) = (last.legend[0].1, last.pane.unwrap().center());
    run.click(name.center());
    let names: Vec<&str> = run.app.map.last.menu.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["Fit", "Position…"]);
    run.click(name.center());
    assert!(run.app.map.last.menu.is_empty());
    let wide = |run: &Run| run.view(Kind::Plane)[1] - run.view(Kind::Plane)[0];
    let before = wide(&run);
    run.wheel_with(middle, 1.0, Modifiers::SHIFT);
    assert!(wide(&run) < before);
    run.click(run.app.map.last.fit.unwrap().center());
    // The place under the pointer is said in metres there, where it is at no path.
    let map = run.app.map.last.pane.unwrap();
    let bare = map.lerp_inside(Vec2::new(0.98, 0.5));
    run.hover(bare);
    let says = run.app.map.last.says.clone().unwrap();
    let [x0, x1, y0, y1] = run.view(Kind::Plane);
    let said: Vec<f64> = says
        .split(", ")
        .map(|s| s[2..].trim_end_matches(" m").replace('−', "-").parse().unwrap())
        .collect();
    assert!(near(said[0], x0 + (x1 - x0) * 0.98, (x1 - x0) / 50.0), "{says}");
    assert!(near(said[1], (y0 + y1) / 2.0, (y1 - y0) / 50.0), "{says}");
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
    let [plots, map, ..] = run.app.chrome.tabs;
    run.click(map.center());
    assert_eq!(run.app.tab, Tab::Geospatial);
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
    assert_eq!(run.app.tab, Tab::TimeSeries);
    assert!(run.app.map.last.pane.is_none());
}

/// Where an item of the open menu of a path is.
fn item(run: &Run, name: &str) -> Rect {
    let menu = &run.app.map.last.menu;
    let found = menu.iter().find(|(text, _)| text == name);
    found.unwrap_or_else(|| panic!("no {name} in {menu:?}")).1
}

#[test]
fn series_go_on_the_map_from_the_left_and_from_the_plots() {
    let mut run = Run::new();
    let file = run.open("two_drives.h5");
    let [a, b] = ["drive_1", "drive_2"].map(|g| run.series(file, Some(g), "speed"));
    let climate = run.series(file, Some("climate"), "temperature");
    run.app.act(Action::Plot(a));
    run.map_of(b);
    let path = run.place(a, Kind::LatLon);
    let other = run.app.path_of(b).unwrap();
    let room = run.app.map.last.room.unwrap();
    let before = run.app.map.last.figure.unwrap();

    // One that is not plotted, dragged out of the tree: it is on the map alone.
    let row = run.app.tree.drawn.series.iter().find(|(key, ..)| *key == climate).unwrap().1;
    let from = row.right_center() + Vec2::new(40.0, 0.0);
    run.drag(from, room.center(), PointerButton::Primary);
    assert_eq!(run.app.geo.on_map(), [climate]);
    assert!(!run.app.pane.model.contains(climate));
    // And a plot by the chip with its name, which stays where it is.
    let items = run.app.pane.model.items.len();
    let chip = run.app.pane.last.items[0].chips[0].1;
    run.drag(chip.center(), room.center(), PointerButton::Primary);
    assert_eq!(run.app.geo.on_map(), [climate, a]);
    assert_eq!(run.app.pane.model.items.len(), items);

    // Each is beside the path it was recorded on and in colours of its own, its plot too.
    let bands = run.app.map.last.bands.clone();
    let of: Vec<_> = bands.iter().map(|b| (b.key, b.path.clone())).collect();
    assert_eq!(of, [(a, path.clone()), (climate, path.clone())], "the first is nearest to it");
    let [one, two] = [climate, a].map(|key| run.app.colour_map(key));
    assert!(one.scheme != two.scheme && one.in_plot && two.in_plot);
    let line = run.app.pane.line_of(a).unwrap();
    let drawn = |run: &Run| {
        let scene = run.app.pane.scene(line.0).unwrap();
        scene.lines.iter().find(|l| l.line == line.1 && !l.casing).unwrap().shades.len()
    };
    assert!(drawn(&run) > 2);

    // Their sliders are left of that of the path, and as high: first the names, which stand.
    let slider = run.app.map.last.sliders.iter().find(|s| s.path == path).unwrap().clone();
    let last = run.app.map.last.clone();
    let mut right = last.figure.unwrap().right();
    assert!(right < before.right());
    for band in &bands {
        let chip = band.chip.expect("room for a name");
        assert!(chip.left() >= right && chip.right() < band.track.left(), "{band:?}");
        assert!(chip.height() > 2.0 * chip.width());
        right = band.track.right();
    }
    assert!(right < slider.track.left());
    assert_eq!(bands[0].track.y_range(), slider.track.y_range());
    // Below each path's there is the button of it, below the unit.
    let buttons: Vec<_> = last.settings.iter().map(|(of, _)| of.clone()).collect();
    assert_eq!(buttons, [path.clone(), other]);
    let button = last.settings[0].1;
    assert!(button.top() > slider.track.bottom() + 10.0 && button.bottom() <= room.bottom() + 1.0);
    assert!((button.center().x - slider.track.center().x).abs() < 1.0);

    // Dropped where it is already, or where nothing is, nothing happens.
    run.drag(chip.center(), room.center(), PointerButton::Primary);
    assert_eq!(run.app.geo.on_map(), [climate, a]);

    // With no plot left they are there all the same, over all of their time.
    run.app.act(Action::Unplot(b));
    run.act(Action::Unplot(a));
    let last = run.app.map.last.clone();
    assert!(run.app.pane.model.is_empty() && last.pane.is_some());
    assert_eq!((last.bands.len(), last.sliders.len()), (2, 1));
    assert_eq!(run.app.pane.extent, run.app.samples_of(climate).unwrap().x_range);
    // Remove All leaves nothing.
    run.act(Action::RemoveAll);
    assert!(run.app.geo.on_map().is_empty() && run.app.map.last.pane.is_none());
    assert!(run.app.data.is_empty());
    // What is put on a map that is empty brings its path with it.
    run.act(Action::AddToMap(vec![a]));
    assert_eq!(run.app.geo.shown(), [path]);
    run.act(Action::CloseFile(file));
    assert!(run.app.geo.on_map().is_empty() && run.app.colour_map(a) == Default::default());
}

#[test]
fn a_series_without_a_position_asks_for_it_on_the_map() {
    let mut run = Run::new();
    let file = run.open("two_drives.h5");
    let speed = run.series(file, Some("drive_1"), "speed");
    run.act(Action::ShowTab(Tab::Geospatial));
    run.act(Action::AddToMap(vec![speed]));
    assert!(run.app.map.last.pane.is_none() && run.app.map.last.dialog.is_some());
    let (set, ready) = run.app.geo.last.map.as_ref().unwrap().set.unwrap();
    assert!(ready);
    run.click(set.center());
    assert_eq!(run.app.map.last.bands.len(), 1);
}

#[test]
fn the_slider_of_a_series_is_in_its_colours_and_moves_the_plots_too() {
    let mut run = Run::new();
    let file = run.open("two_drives.h5");
    let speed = run.series(file, Some("drive_1"), "speed");
    run.map_of(speed);
    let path = run.place(speed, Kind::LatLon);
    run.act(Action::AddToMap(vec![speed]));
    let track = run.app.geo.track(&path).unwrap().clone();
    let scale = run.app.scale(speed).unwrap();
    let band = run.app.map.last.bands[0].clone();
    // It stood at both ends, and was the fastest somewhere: both ends of the colours are there.
    let [slowest, fastest] = [scale.colours[0], scale.colours[16]];
    assert_eq!((band.colours[0], *band.colours.last().unwrap()), (slowest, slowest));
    assert!(band.colours.contains(&fastest));
    // Each part of the way has the colour of one of the values it had there.
    let samples = run.app.samples_of(speed).unwrap().clone();
    let n = band.colours.len();
    for (k, colour) in band.colours.iter().enumerate() {
        let at = |k: usize| track.length() * k as f64 / n as f64;
        let from = track.time_at(at(k), tsmodel::Stay::Reached);
        let to = track.time_at(at(k + 1), tsmodel::Stay::Left);
        let there = samples.within(from - 0.5, to + 0.5).unwrap();
        let values: Vec<f64> = there.map(|i| samples.y_at(i)).collect();
        let [lo, hi] = [f64::min, f64::max].map(|of| values.iter().copied().reduce(of).unwrap());
        let some = (0..=200).map(|i| lo + (hi - lo) * f64::from(i) / 200.0);
        let near = |c: egui::Color32| {
            let off = |a: u8, b: u8| a.abs_diff(b) <= 3;
            off(c.r(), colour.r()) && off(c.g(), colour.g()) && off(c.b(), colour.b())
        };
        assert!(some.map(|v| scale.colour(v)).any(near), "{k}: {colour:?} of {lo} to {hi}");
    }

    // Its upper edge dragged to the middle is that of the path's and of the plots' window.
    let top = Pos2::new(band.window.center().x, band.window.top());
    run.drag(top, Pos2::new(top.x, band.track.center().y), PointerButton::Primary);
    let last = run.app.map.last.clone();
    assert!((last.bands[0].window.top() - band.track.center().y).abs() < 1.5);
    assert_eq!(last.bands[0].window.y_range(), last.sliders[0].window.y_range());
    let [from, to] = run.window();
    let whole = run.app.pane.extent.unwrap();
    assert!(from == whole[0] && to < whole[1]);
    assert!(near(track.distance_at(to), track.length() / 2.0, track.length() / 100.0));
    // The range can be another, and the colours go by that.
    let map = run.app.colour_map(speed);
    run.act(Action::SetColourMap(speed, ColourMap { range: Some([1e3, 2e3]), ..map }));
    assert!(run.app.map.last.bands[0].colours.iter().all(|c| *c == slowest));
}

#[test]
fn nothing_out_of_the_ordinary_is_lost_beside_a_path() {
    let mut run = Run::new();
    let file = run.open("stops_and_gaps.mf4");
    let speed = run.series(file, None, "WheelSpeed");
    run.map_of(speed);
    let path = run.place(speed, Kind::LatLon);
    run.act(Action::AddToMap(vec![speed]));
    let stats = run.app.samples_of(speed).unwrap().stats.unwrap();
    let pane = run.app.map.last.pane.unwrap();
    for notches in [0.0, -6.0, -6.0] {
        run.wheel(pane.center(), notches);
        let steps = run.app.map.bands.steps(speed);
        let values: Vec<f64> = steps.iter().map(|(_, v)| *v).collect();
        // The fastest and the slowest of it, as far away as that is.
        let has = |v: f64| values.iter().any(|x| near(*x, v, 1e-9 * v.abs().max(1.0)));
        let off = |v: f64| (v - stats.mean).abs();
        let far = if off(stats.max) > off(stats.min) { stats.max } else { stats.min };
        assert!(has(far), "{far} of {} steps at {notches}", values.len());
    }
    // Where nobody knows where it was there is nothing.
    let track = run.app.geo.track(&path).unwrap();
    let [x0, x1, y0, y1] = track.bounds();
    let [a, b] = [[x0, y1], [x1, y0]].map(basemap::world);
    for ([x, y], _) in run.app.map.bands.steps(speed) {
        assert!(x >= a[0] && x <= b[0] && y >= a[1] && y <= b[1]);
    }
}

#[test]
fn the_mark_on_the_map_says_what_the_series_were_at() {
    let mut run = Run::new();
    let file = run.open("two_drives.h5");
    let [a, b] = ["drive_1", "drive_2"].map(|g| run.series(file, Some(g), "speed"));
    run.app.act(Action::Plot(a));
    run.map_of(b);
    let path = run.place(a, Kind::LatLon);
    let other = run.app.path_of(b).unwrap();
    run.act(Action::AddToMap(vec![a]));
    let pane = run.app.pane.last.items[0].rows[0].pane.unwrap();
    run.hover(pane.center() - Vec2::new(60.0, 0.0));
    let cursor = run.app.pane.last.cursors[0].clone();
    assert_eq!(cursor.key, a);
    // Under the place of the path what the plot says, and only there.
    let told = run.app.map.last.told.clone();
    let of: Vec<_> = told.iter().map(|(of, _)| of.clone()).collect();
    assert_eq!(of, [Some(other), Some(path.clone()), Some(path)]);
    let says = &cursor.boxes[0].lines[0].text;
    assert_eq!(told[2].1, format!("speed {says}"));
}

#[test]
fn the_button_of_a_path_has_its_colour_and_its_series() {
    let mut run = Run::new();
    let file = run.open("two_drives.h5");
    let [a, b] = ["drive_1", "drive_2"].map(|g| run.series(file, Some(g), "speed"));
    run.app.act(Action::Plot(a));
    run.map_of(b);
    let path = run.place(a, Kind::LatLon);
    let other = run.app.path_of(b).unwrap();
    let colour = |run: &Run, p: &PathKey| run.app.geo.colour(p, run.app.dark);
    let [was, its] = [&path, &other].map(|p| colour(&run, p));

    // The colour the other path has: the two change it for one another.
    run.click(run.app.map.last.settings[0].1.center());
    run.click(item(&run, "Path Color").center());
    run.click(item(&run, "Purple 50").center());
    assert_eq!([&path, &other].map(|p| colour(&run, p)), [its, was]);
    assert_eq!(run.app.map.last.sliders[0].path, path);

    // A series is found by its name and put on the map; the list stays for the next.
    run.click(item(&run, "Add Time Series").center());
    run.events.push(Event::Text("temp".into()));
    run.settle();
    let climate = run.series(file, Some("climate"), "temperature");
    let name = run.app.map.last.menu.iter().find(|(text, _)| text.contains("temperature"));
    let (name, at) = name.expect("a series").clone();
    run.click(at.center());
    assert_eq!(run.app.geo.on_map(), [climate], "{name}");
    assert!(!run.app.map.last.menu.iter().any(|(text, r)| *text == name && *r == at));

    // Its colour map is set there, and it is taken off again.
    let label = run.app.label(climate).text().to_owned();
    run.click(item(&run, &label).center());
    run.click(item(&run, "Turbo").left_center() + Vec2::new(8.0, 0.0));
    assert_eq!(run.app.colour_map(climate).scheme, Scheme::Turbo);
    run.click(item(&run, "Remove from Map").center());
    assert!(run.app.geo.on_map().is_empty() && run.app.map.last.bands.is_empty());
}

#[test]
fn a_map_of_x_and_y_has_series_beside_its_paths_as_well() {
    let mut run = Run::new();
    let file = run.open("displacement.rsp");
    let force = run.series(file, None, "Force_Z");
    run.map_of(force);
    let path = run.place(force, Kind::Plane);
    run.act(Action::AddToMap(vec![force]));
    let last = run.app.map.last.clone();
    assert_eq!((last.kind, last.bands.len()), (Some(Kind::Plane), 1));
    let steps = run.app.map.bands.steps(force);
    let track = run.app.geo.track(&path).unwrap();
    let [x0, x1, y0, y1] = track.bounds();
    assert!(steps.len() > 20);
    assert!(steps.iter().all(|([x, y], _)| (x0..=x1).contains(x) && (y0..=y1).contains(y)));
}

#[test]
fn a_colour_means_the_same_whatever_a_plot_makes_of_the_values() {
    let mut run = Run::new();
    let file = run.open("two_drives.h5");
    let speed = run.series(file, Some("drive_1"), "speed");
    run.app.act(Action::Plot(speed));
    run.act(Action::SetColourMap(speed, ColourMap { in_plot: true, ..ColourMap::default() }));
    let was = run.app.plot_scale(speed).unwrap();
    let [lo, hi] = was.range;
    // Moved, larger and upside down.
    run.act(Action::SetTransform(speed, Transform { shift: 0.0, offset: 10.0, scale: -2.0 }));
    let now = run.app.plot_scale(speed).unwrap();
    assert!(now.range != was.range && now.range[0] < now.range[1]);
    for k in 0..=10 {
        let value = lo + (hi - lo) * f64::from(k) / 10.0;
        let [a, b] = [was.colour(value), now.colour(run.app.shows(speed).value(value))];
        let far = a.to_array().into_iter().zip(b.to_array()).map(|(a, b)| a.abs_diff(b)).max();
        assert!(far <= Some(1), "{value}: {a:?} and {b:?}");
    }
    // On the map they are the values of the file.
    assert_eq!(run.app.scale(speed).unwrap(), was);
}

#[test]
fn an_axis_beside_a_colour_map_is_written_in_no_colour_of_a_line() {
    let mut run = Run::new();
    let file = run.open("two_drives.h5");
    let speed = run.series(file, Some("drive_1"), "speed");
    run.act(Action::Plot(speed));
    let ink = |run: &Run| {
        let (row, line) = run.app.pane.line_of(speed).unwrap();
        let scene = run.app.pane.scene(row).unwrap();
        scene.lines.iter().find(|l| l.line == line && !l.casing).unwrap().colour
    };
    let was = ink(&run);
    let map = ColourMap { in_plot: true, ..ColourMap::default() };
    run.act(Action::SetColourMap(speed, map));
    let text = multi_viewer::carbon::tokens(run.app.dark).text_primary;
    assert_eq!(plotcore_egui::colour(ink(&run)), text);
    run.act(Action::SetColourMap(speed, ColourMap { in_plot: false, ..map }));
    assert_eq!(ink(&run), was);
}

/// Plot these and look at the first drive of the file, with the series of the second there too.
fn two_drives(run: &mut Run) -> (FileId, [SeriesKey; 2], [PathKey; 2]) {
    let file = run.open("two_drives.h5");
    let keys = ["drive_1", "drive_2"].map(|g| run.series(file, Some(g), "speed"));
    run.app.act(Action::Plot(keys[0]));
    run.map_of(keys[1]);
    let path = run.place(keys[0], Kind::LatLon);
    let other = run.app.path_of(keys[1]).unwrap();
    (file, keys, [path, other])
}

/// Have the plots show the part of their time from `a` to `b`, of 1.
fn show_part(run: &mut Run, a: f64, b: f64) {
    let [x0, x1] = run.app.pane.extent.unwrap();
    run.app.pane.x_view = Some([a, b].map(|part| x0 + (x1 - x0) * part));
    run.app.pane.x_follow = false;
    run.settle();
}

#[test]
fn the_map_is_as_far_from_what_is_left_of_it_and_over_it_and_under_it() {
    let mut run = Run::new();
    two_drives(&mut run);
    let last = run.app.map.last.clone();
    let pane = last.pane.unwrap();
    // The plots are as far from the edge, which is what they and the map are in.
    let left = multi_viewer::pane::MARGIN;
    assert_eq!(pane.left(), run.app.pane.last.stack.left());
    let under = last.divider.unwrap().center().y - pane.bottom();
    assert!((left - under).abs() <= 1.0, "{left} {under}");
    // The line under the head is what is over it.
    let over = pane.top() - last.room.unwrap().top() - multi_viewer::carbon::HEAD_H;
    assert!((left - over).abs() <= 1.0, "{left} {over}");
    // What is beside it begins and ends with it: the sliders are what is less high.
    for (slider, (_, button)) in last.sliders.iter().zip(&last.settings) {
        assert!((slider.track.top() - pane.top()).abs() <= 1.0);
        assert!(slider.track.bottom() < button.top() && button.bottom() <= pane.bottom() + 1.0);
    }

    // So do the tabs, where there are two maps.
    let rig = run.open("displacement.rsp");
    let force = run.series(rig, None, "Force_Z");
    run.act(Action::Plot(force));
    run.place(force, Kind::Plane);
    for kind in Kind::ALL {
        let tab = run.app.map.last.tabs.iter().find(|(of, _)| *of == kind).unwrap().1;
        run.click(tab.center());
        let last = run.app.map.last.clone();
        assert_eq!(last.kind, Some(kind));
        assert_eq!(last.tabs[0].1.top(), last.pane.unwrap().top(), "{kind:?}");
    }
}

#[test]
fn whom_a_map_is_of_is_said_in_its_upper_left_corner() {
    let folder = Folder::new("credit");
    let mut run = Run::new();
    run.app.keep_maps_in(&folder.0);
    let file = run.open("decimal_degrees.mf4");
    let speed = run.series(file, None, "VehicleSpeed");
    run.map_of(speed);
    run.place(speed, Kind::LatLon);
    run.act(Action::AddMap(fixtures().join("made_up.mbtiles"), false));
    let last = &run.app.map.last;
    let (pane, credit) = (last.pane.unwrap(), last.credited.unwrap());
    let off = credit.min - pane.min;
    assert!(off.min_elem() >= 0.0 && off.max_elem() <= 12.0, "{off}");
    // What says how long something is stays where it was.
    let scale = last.scale.unwrap().0;
    assert!(scale.center().y > pane.center().y && scale.center().x < pane.center().x);
}

#[test]
fn at_a_path_it_is_not_said_where_the_pointer_is() {
    let mut run = Run::new();
    let (_, _, [path, _]) = two_drives(&mut run);
    let track = run.app.geo.track(&path).unwrap().clone();
    let pane = run.app.map.last.pane.unwrap();
    let at = run
        .app
        .map
        .on_screen(track.at(track.time_at(track.length() / 2.0, tsmodel::Stay::Reached)).unwrap());
    run.hover(at.unwrap());
    let of: Vec<_> = run.app.map.last.told.iter().map(|(of, _)| of.clone()).collect();
    assert!(!of.is_empty() && of.iter().all(Option::is_some), "{of:?}");
    assert_eq!(run.app.map.last.says, None);
    // Away from all of them there is only that.
    let far = |at: &Pos2| {
        let near = |p: &[f64; 2]| run.app.map.on_screen(*p).is_some_and(|p| p.distance(*at) < 60.0);
        let [a, b] = track.times();
        !(0..=400).filter_map(|i| track.at(a + (b - a) * f64::from(i) / 400.0)).any(|p| near(&p))
    };
    let corners = [[0.02, 0.5], [0.98, 0.5], [0.5, 0.02], [0.5, 0.98], [0.02, 0.98], [0.02, 0.02]];
    let bare = corners.map(|[x, y]| pane.lerp_inside(Vec2::new(x, y))).into_iter().find(far);
    run.hover(bare.expect("a place at no path"));
    assert!(run.app.map.last.says.is_some());
}

#[test]
fn a_series_is_taken_off_the_map_below_its_slider() {
    let mut run = Run::new();
    let (_, [speed, other], _) = two_drives(&mut run);
    run.act(Action::AddToMap(vec![speed, other]));
    let band = run.app.map.last.bands.iter().find(|b| b.key == speed).unwrap().clone();
    let (_, settings) = run.app.map.last.settings[0].clone();
    // It is level with the button of the path, and under the slider it is of.
    assert!((band.off.center().y - settings.center().y).abs() <= 1.0);
    assert!((band.off.center().x - band.track.center().x).abs() <= 1.0);
    run.click(band.off.center());
    assert_eq!(run.app.geo.on_map(), [other]);
    assert!(run.app.map.last.bands.iter().all(|b| b.key == other));
    assert!(run.app.map.bands.steps(speed).is_empty());
    // Its plot is still there, and it can be put on the map again.
    assert!(run.app.pane.model.contains(speed));
    run.act(Action::AddToMap(vec![speed]));
    assert_eq!(run.app.geo.on_map(), [other, speed]);
}

/// A file of a drive once around a circle in 60 s with a new position every `hold` samples of
/// 100 a second, and a series that is at the time of each sample.
fn held(name: &str, hold: usize) -> PathBuf {
    let time: Vec<f64> = (0..6000).map(|i| f64::from(i) * 0.01).collect();
    let angle = |i: usize| (i / hold * hold) as f64 * 0.01 / 60.0 * std::f64::consts::TAU;
    let mut file = hdf5_pure::FileBuilder::new();
    file.create_dataset("time").with_f64_data(&time);
    let x: Vec<f64> = (0..6000).map(|i| 100.0 * angle(i).cos()).collect();
    let y: Vec<f64> = (0..6000).map(|i| 100.0 * angle(i).sin()).collect();
    for (name, values) in [("x_position", &x), ("y_position", &y), ("clock", &time)] {
        file.create_dataset(name).with_f64_data(values);
    }
    let path = std::env::temp_dir().join(format!("multi-viewer {} {name}.h5", std::process::id()));
    std::fs::write(&path, file.finish().unwrap()).unwrap();
    path
}

#[test]
fn a_position_that_is_new_every_so_often_is_on_its_way_in_between() {
    let mut run = Run::new();
    let path = held("held", 100);
    let file = run.app.open(path.clone());
    run.settle();
    let clock = run.series(file, None, "clock");
    run.map_of(clock);
    let of = run.place(clock, Kind::Plane);
    run.act(Action::AddToMap(vec![clock]));
    let track = run.app.geo.track(&of).unwrap().clone();
    // It has its 60 positions, and the end of the last of them.
    assert_eq!(track.len(), 61);
    // From second to second it goes on as far as before: it stands nowhere, and jumps nowhere.
    let far: Vec<f64> = (0..590).map(|i| track.distance_at(f64::from(i) * 0.1)).collect();
    let each = far[10] - far[0];
    for w in far.windows(2) {
        assert!(near(w[1] - w[0], each / 10.0, 1e-6), "{w:?}");
    }
    // The band beside it has the colours of all of its samples where they were recorded, and not
    // all of a second at the start of its way.
    let steps = run.app.map.bands.steps(clock);
    assert!(steps.len() > 300, "{}", steps.len());
    // But for the last: nobody knows where it went after its last position.
    for w in steps[..steps.len() - 1].windows(2) {
        assert!((w[1].1 - w[0].1).abs() < 0.5, "{w:?}");
    }
    for ([x, y], clock) in &steps {
        let angle = y.atan2(*x).rem_euclid(std::f64::consts::TAU);
        let there = angle / std::f64::consts::TAU * 60.0;
        let off = (there - clock).abs();
        assert!(off < 0.5 || *clock > 58.9, "{x} {y} is where it was at {there}, not {clock}");
    }
    std::fs::remove_file(path).unwrap();
}

/// Where a made-up drive is at a time, in metres east and north: 12 m a second along a bend, but
/// for a red light, before which it slows down for 5 s, and gets going as slowly after it.
const RED: [f64; 2] = [40.0, 60.0];
fn driven(t: f64) -> [f64; 2] {
    let slower = (t - RED[0] + 5.0).clamp(0.0, 5.0);
    let faster = (t - RED[1]).clamp(0.0, 5.0);
    let evenly = t.min(RED[0] - 5.0) + (t - RED[1] - 5.0).max(0.0);
    let far = 12.0 * (evenly + slower - slower * slower / 10.0 + faster * faster / 10.0);
    let angle = far / 900.0;
    [900.0 * angle.sin(), 900.0 * (1.0 - angle.cos())]
}

#[test]
fn a_slow_receiver_beside_fast_channels_puts_what_happened_about_where_it_did() {
    slow_receiver("held", false);
}

#[test]
fn it_does_so_in_a_table_that_has_nothing_in_the_rows_between() {
    slow_receiver("empty", true);
}

/// A drive that is written down so, and is about where it was at every time. The rows without a
/// new position have the last one, or are `empty`.
fn slow_receiver(name: &str, empty: bool) {
    // 100 samples a second, and about one position a second: not evenly, some of them missing, the
    // longitude three samples after the latitude, each to a centimetre. In a tunnel there is none.
    const TUNNEL: [f64; 2] = [80.0, 95.0];
    const PER_DEGREE: f64 = 111_194.9;
    let (n, across) = (12_000, 54f64.to_radians().cos());
    let mut fixes = Vec::new();
    let mut t = 0.0;
    for k in 0.. {
        if t >= 120.0 {
            break;
        }
        if k % 17 != 9 && !(TUNNEL[0]..TUNNEL[1]).contains(&t) {
            fixes.push(t);
        }
        t += [1.0, 0.93, 1.08, 1.0, 0.97][k % 5];
    }
    let time: Vec<f64> = (0..n).map(|i| f64::from(i) * 0.01).collect();
    let fix = |t: f64| fixes[fixes.partition_point(|at| *at <= t).max(1) - 1];
    let to = |metres: f64, per: f64| (metres / per * 1e7).round() / 1e7;
    let lat: Vec<f64> = time.iter().map(|&t| 54.0 + to(driven(fix(t))[1], PER_DEGREE)).collect();
    let late = |t: f64| (t - 0.03).max(0.0);
    let lon: Vec<f64> =
        time.iter().map(|&t| 8.0 + to(driven(fix(late(t)))[0], PER_DEGREE * across)).collect();
    // Of what is empty only the rows are left that have something new, never both of them.
    let new = |values: Vec<f64>, late: f64| -> Vec<f64> {
        let is = |i: usize| i == 0 || fix(time[i] - late) != fix(time[i - 1] - late);
        let left = |(i, v): (usize, f64)| if !empty || is(i) { v } else { f64::NAN };
        values.into_iter().enumerate().map(left).collect()
    };
    let (lat, lon) = (new(lat, 0.0), new(lon, 0.03));
    let mut file = hdf5_pure::FileBuilder::new();
    for (name, values) in
        [("time", &time), ("latitude", &lat), ("longitude", &lon), ("clock", &time)]
    {
        file.create_dataset(name).with_f64_data(values);
    }
    let path =
        std::env::temp_dir().join(format!("multi-viewer {} slow {name}.h5", std::process::id()));
    std::fs::write(&path, file.finish().unwrap()).unwrap();

    let mut run = Run::new();
    let file = run.app.open(path.clone());
    run.settle();
    let clock = run.series(file, None, "clock");
    run.map_of(clock);
    let of = run.place(clock, Kind::LatLon);
    run.act(Action::AddToMap(vec![clock]));
    let track = run.app.geo.track(&of).unwrap().clone();
    assert!(near(track.usual(), 1.0, 0.05), "{}", track.usual());
    let at = |t: f64| {
        let [lon, lat] = track.at(t).unwrap();
        [(lon - 8.0) * PER_DEGREE * across, (lat - 54.0) * PER_DEGREE]
    };
    let apart = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    for i in 10..1180 {
        let t = f64::from(i) * 0.1;
        // Without a position in the tunnel nobody says anything about where it was there.
        if empty && (TUNNEL[0] - 2.0..TUNNEL[1] + 2.0).contains(&t) {
            continue;
        }
        // The way is 12 m a second, and in the tunnel a bend that the line cuts off.
        let most = if (TUNNEL[0] - 1.0..TUNNEL[1] + 1.0).contains(&t) { 6.0 } else { 3.0 };
        let off = apart(at(t), driven(t));
        // Slowing down and getting going is not seen by the second.
        let most = if (RED[0] - 6.0..RED[1] + 6.0).contains(&t) { 8.0 } else { most };
        assert!(off < most, "at {t} it is {off} m from where it was");
        // While it goes it is nowhere twice, and at the light it is where that is.
        let goes = apart(driven(t), driven(t + 0.1)) > 0.5;
        let far = apart(at(t), at(t + 0.1));
        assert!(!goes || far > 0.4, "it stands at {t}");
        let stands = (RED[0] + 2.0..RED[1] - 3.0).contains(&t);
        assert!(!stands || far < 1e-6, "it goes at {t}");
    }
    // The band has each moment of the way where it was, but for the one that was at the light.
    let steps = run.app.map.bands.steps(clock);
    assert!(steps.len() > 100, "{}", steps.len());
    let near_light = |t: f64| (RED[0] - 6.0..RED[1] + 6.0).contains(&t);
    let long = |w: &&[([f64; 2], f64)]| w[1].1 - w[0].1 > 1.5 && !near_light(w[0].1);
    let lost = |w: &&[([f64; 2], f64)]| empty && (TUNNEL[0] - 2.0..TUNNEL[1]).contains(&w[0].1);
    let long: Vec<_> = steps.windows(2).filter(long).filter(|w| !lost(w)).collect();
    assert!(long.is_empty(), "only the light takes long: {long:?}");
    std::fs::remove_file(path).unwrap();
}

/// A file of a way over the ground, `at` so many metres east and north at a part of it, in 200 s at
/// 10 Hz, with a series that is at the time of each sample.
fn over_ground(name: &str, at: impl Fn(f64) -> [f64; 2]) -> PathBuf {
    let time: Vec<f64> = (0..2000).map(|i| f64::from(i) * 0.1).collect();
    let way: Vec<[f64; 2]> = (0..2000).map(|i| at(f64::from(i) / 1999.0)).collect();
    let lat: Vec<f64> = way.iter().map(|[_, y]| 54.0 + y / 111_194.9).collect();
    let across = 111_194.9 * 54f64.to_radians().cos();
    let lon: Vec<f64> = way.iter().map(|[x, _]| 8.0 + x / across).collect();
    let mut file = hdf5_pure::FileBuilder::new();
    for (name, values) in
        [("time", &time), ("latitude", &lat), ("longitude", &lon), ("clock", &time)]
    {
        file.create_dataset(name).with_f64_data(values);
    }
    let path = std::env::temp_dir().join(format!("multi-viewer {} {name}.h5", std::process::id()));
    std::fs::write(&path, file.finish().unwrap()).unwrap();
    path
}

/// The same on a plane, by its x and y, which the file may say are in metres.
fn over_plane(name: &str, metres: bool, at: impl Fn(f64) -> [f64; 2]) -> PathBuf {
    let time: Vec<f64> = (0..2000).map(|i| f64::from(i) * 0.1).collect();
    let way: Vec<[f64; 2]> = (0..2000).map(|i| at(f64::from(i) / 1999.0)).collect();
    let [x, y] = [0, 1].map(|axis| way.iter().map(|at| at[axis]).collect::<Vec<f64>>());
    let mut file = hdf5_pure::FileBuilder::new();
    for (name, values) in [("time", &time), ("x", &x), ("y", &y), ("clock", &time)] {
        let of = file.create_dataset(name).with_f64_data(values);
        if metres && ["x", "y"].contains(&name) {
            of.set_attr("unit", hdf5_pure::AttrValue::String("m".into()));
        }
    }
    let path = std::env::temp_dir().join(format!("multi-viewer {} {name}.h5", std::process::id()));
    std::fs::write(&path, file.finish().unwrap()).unwrap();
    path
}

#[test]
fn nothing_of_a_path_is_under_the_wind_rose_once_all_of_it_is_shown() {
    // Around a field, up into each corner of the map.
    let around = |k: f64| match k * 4.0 {
        s if s < 1.0 => [900.0 * s, 0.0],
        s if s < 2.0 => [900.0, 600.0 * (s - 1.0)],
        s if s < 3.0 => [900.0 * (3.0 - s), 600.0],
        s => [0.0, 600.0 * (4.0 - s)],
    };
    let path = over_ground("field", around);
    let mut run = Run::new();
    let file = run.app.open(path.clone());
    run.settle();
    let clock = run.series(file, None, "clock");
    run.map_of(clock);
    let of = run.place(clock, Kind::LatLon);
    let track = run.app.geo.track(&of).unwrap().clone();
    let under = |run: &Run, wide: f32| {
        let rose = run.app.map.last.rose.unwrap().rect.expand(wide);
        let at = (0..=400).filter_map(|i| track.at(f64::from(i) * 199.9 / 400.0));
        let all: Vec<Pos2> = at.filter_map(|place| run.app.map.on_screen(place)).collect();
        assert!(all.iter().all(|at| run.app.map.last.pane.unwrap().contains(*at)));
        all.iter().any(|at| rose.contains(*at))
    };
    assert!(!under(&run, 2.0), "as it is shown first");
    // The band beside it is not under it either: that is so much farther out where it goes the
    // other way round.
    run.act(Action::AddToMap(vec![clock]));
    assert!(!under(&run, 6.0), "with a series beside it");
    let middle = run.app.map.last.pane.unwrap().center();
    run.wheel(middle, 3.0);
    assert!(run.app.map.on_screen(track.at(0.0).unwrap()).unwrap().distance(middle) > 400.0);
    run.click(run.app.map.last.fit.unwrap().center());
    assert!(!under(&run, 6.0), "after Fit");
    run.click(run.app.map.last.rose.unwrap().letters[1].1.center());
    assert!(!under(&run, 6.0), "with east up");
    // So it is for a path alone, in its menu.
    run.wheel(middle, 3.0);
    run.click(run.app.map.last.legend[0].1.center());
    run.click(item(&run, "Fit").center());
    assert!(!under(&run, 6.0), "after Fit for the path");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_road_that_is_taken_there_and_back_is_one_with_the_marks_on_it() {
    // There, and back some metres to the right of that, as far as a receiver is off.
    let way = |k: f64| match k < 0.5 {
        true => [1600.0 * k, 0.0],
        false => [1600.0 * (1.0 - k), -2.0],
    };
    let path = over_ground("road", way);
    let mut run = Run::new();
    let file = run.app.open(path.clone());
    run.settle();
    let clock = run.series(file, None, "clock");
    run.map_of(clock);
    let of = run.place(clock, Kind::LatLon);
    let track = run.app.geo.track(&of).unwrap().clone();
    let there = |run: &Run, t: f64| run.app.map.on_screen(track.at(t).unwrap()).unwrap();
    let apart = there(&run, 150.0).y - there(&run, 50.0).y;
    assert!((1.0..3.0).contains(&apart), "{apart}");
    // Where the mark is once about a time is pointed at in the plots, and which it is.
    let mark = |run: &mut Run, t: f64| {
        let plot = run.app.pane.last.items[0].rows[0].pane.unwrap();
        let [a, b] = run.window();
        let x = plot.left() + ((t - a) / (b - a)) as f32 * plot.width();
        run.hover(Pos2::new(x, plot.center().y));
        let marks = &run.app.map.last.marks;
        assert_eq!(marks.len(), 1, "at {t}");
        assert!(run.app.map.last.pane.unwrap().contains(marks[0].1), "in view at {t}");
        (marks[0].1, run.app.pane.last.cursors[0].x)
    };
    // The path alone is where it is said to be, both times.
    for t in [45.0, 55.0, 145.0, 155.0] {
        let (at, t) = mark(&mut run, t);
        assert!(at.distance(there(&run, t)) < 1.5, "at {t}: {at} {}", there(&run, t));
    }
    // With a series beside it both have one line, that of the way there.
    run.act(Action::AddToMap(vec![clock]));
    for t in [45.0, 55.0, 145.0, 155.0] {
        let (at, t) = mark(&mut run, t);
        let line = there(&run, 50.0).y;
        assert!((at.y - line).abs() < 0.1, "at {t}: {at} is not on {line}");
        assert!((at.x - there(&run, t).x).abs() < 1.5);
    }
    // Where that is switched off each is where it was recorded.
    run.act(Action::MergeRoads(false));
    for t in [45.0, 145.0] {
        let (at, t) = mark(&mut run, t);
        assert!(at.distance(there(&run, t)) < 1.5, "at {t}: {at} {}", there(&run, t));
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn series_are_on_the_outer_sides_of_a_road_that_is_taken_there_and_back() {
    // To the east, and back 18 m to the south of that or to the north: on the left of the road, or
    // on the right. Where nobody says what x and y are in, a road is a small part of all there is.
    let maps = [(Kind::LatLon, true, 18.0), (Kind::Plane, true, 18.0), (Kind::Plane, false, 2.5)];
    for ((kind, metres, apart), left) in maps.into_iter().flat_map(|m| [(m, true), (m, false)]) {
        let south = if left { apart } else { -apart };
        let way = |k: f64| match k < 0.5 {
            true => [1600.0 * k, 0.0],
            false => [1600.0 * (1.0 - k), -south],
        };
        let path = match kind {
            Kind::LatLon => over_ground("sides", way),
            Kind::Plane => over_plane("sides", metres, way),
        };
        let mut run = Run::new();
        let file = run.app.open(path.clone());
        run.settle();
        let clock = run.series(file, None, "clock");
        run.map_of(clock);
        let of = run.place(clock, kind);
        run.app.settings.export.legend = false;
        run.act(Action::AddToMap(vec![clock]));
        let pane = run.app.map.last.pane.unwrap();
        run.wheel(pane.center(), if metres { 8.0 } else { 11.0 });
        let colour = run.app.geo.colour(&of, run.app.dark);
        let ground = multi_viewer::carbon::tokens(run.app.dark).background;
        // Down across the road, in the middle of the picture: where the two lines are.
        let picture = copy_map(&mut run);
        let x = picture.width() / 2;
        let is = |y: &u32| off(picture.get_pixel(x, *y), colour) < 6;
        let lines: Vec<u32> = (0..picture.height()).filter(is).collect();
        let (upper, lower) = (lines[0], lines[lines.len() - 1]);
        assert!(lower - upper > 14 && lines.len() < 8, "{south} {kind:?}: {lines:?}");
        // The band is from 2 to 6 points off the line, and at the inner side there is nothing.
        let bare = |y: u32| off(picture.get_pixel(x, y), ground) < 2;
        for (outer, inner) in [(upper - 3, upper + 7), (lower + 3, lower - 7)] {
            assert!(!bare(outer), "{south} {kind:?}: nothing at the outer side");
            assert!(bare(inner), "{south} {kind:?}: something at the inner side");
        }
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn what_the_plots_show_is_on_top_in_a_picture_if_it_is_to_be() {
    // Three times around the same field, and the plots show the second time.
    let way = |k: f64| {
        let a = (k * 3.0).fract() * std::f64::consts::TAU;
        [300.0 * a.sin(), 200.0 * a.cos()]
    };
    for (kind, banded) in [Kind::LatLon, Kind::Plane].map(|k| [(k, false), (k, true)]).concat() {
        let path = match kind {
            Kind::LatLon => over_ground("on top", way),
            Kind::Plane => over_plane("on top", true, way),
        };
        let mut run = Run::new();
        let file = run.app.open(path.clone());
        run.settle();
        let clock = run.series(file, None, "clock");
        run.map_of(clock);
        let of = run.place(clock, kind);
        run.app.settings.export.legend = false;
        if banded {
            run.act(Action::AddToMap(vec![clock]));
        }
        assert!(run.app.settings.selected_on_top, "it is, unless somebody says otherwise");
        let colour = run.app.geo.colour(&of, run.app.dark);
        // While they show all of it there is no difference.
        let all = copy_map(&mut run);
        run.act(Action::SelectedOnTop(false));
        assert!(copy_map(&mut run) == all, "{kind:?} {banded}");
        run.act(Action::SelectedOnTop(true));
        show_part(&mut run, 0.35, 0.65);
        // How much there is in the colour of the path, but for the disc where the part ends.
        let inked = |run: &mut Run| {
            let picture = copy_map(run);
            picture.pixels().filter(|pixel| off(pixel, colour) < 6).count()
        };
        let there = inked(&mut run);
        assert!(there > 1000, "{kind:?} {banded}: all of it is seen, {there}");
        run.act(Action::SelectedOnTop(false));
        let there = inked(&mut run);
        assert!(there < 250, "{kind:?} {banded}: the third time is over it, {there}");
        std::fs::remove_file(path).unwrap();
    }
}

/// A run: out of a village along its road, around a field and home along the same road, on the left
/// side of it both times. How far apart the two are goes from 1 to 9 metres.
fn round_a_field(k: f64) -> [f64; 2] {
    const ROAD: f64 = 600.0;
    let road = |x: f64| [x, 40.0 * (x / 90.0).sin()];
    let fork = road(ROAD);
    // Where it leaves the road it goes along the way it will come back on for a while, 40 m from it.
    let corners = [
        [0.0, 0.0],
        [30.0, -30.0],
        [170.0, -45.0],
        [300.0, -500.0],
        [600.0, 200.0],
        [300.0, 0.0],
        [0.0, 0.0],
    ];
    let far = |[from, to]: [[f64; 2]; 2]| (to[0] - from[0]).hypot(to[1] - from[1]);
    let sides: Vec<[[f64; 2]; 2]> = corners.windows(2).map(|w| [w[0], w[1]]).collect();
    let around: f64 = sides.iter().map(|side| far(*side)).sum();
    let mut on = k * (2.0 * ROAD + around);
    if on < ROAD {
        return road(on);
    }
    on -= ROAD;
    for side in sides {
        let long = far(side);
        if on < long {
            let at = |i: usize| fork[i] + side[0][i] + (side[1][i] - side[0][i]) * on / long;
            return [at(0), at(1)];
        }
        on -= long;
    }
    let [x, y] = road((ROAD - on).max(0.0));
    // It came to the road where it had left it.
    [x, y - (5.0 + 4.0 * (x / 60.0).sin()) * (on / 20.0).min(1.0)]
}

/// How far a place on the screen is from a line.
fn from_line(at: Pos2, line: &[Pos2]) -> f32 {
    let off = |w: &[Pos2]| {
        let (long, since) = (w[1] - w[0], at - w[0]);
        let part = (since.dot(long) / long.length_sq().max(1e-6)).clamp(0.0, 1.0);
        (since - long * part).length()
    };
    line.windows(2).map(off).fold(f32::INFINITY, f32::min)
}

#[test]
fn no_line_goes_anywhere_as_the_map_is_zoomed() {
    let path = over_ground("round a field", round_a_field);
    let mut run = Run::new();
    let file = run.app.open(path.clone());
    run.settle();
    let clock = run.series(file, None, "clock");
    run.map_of(clock);
    let of = run.place(clock, Kind::LatLon);
    let track = run.app.geo.track(&of).unwrap().clone();
    let times: Vec<f64> = (0..=500).map(|i| f64::from(i) * 199.9 / 500.0).collect();
    let places: Vec<[f64; 2]> = times.iter().map(|t| track.at(*t).unwrap()).collect();
    // From far off to near by, where the road forks, with one series beside it and with three.
    for more in [&["clock"][..], &["latitude", "longitude"]] {
        run.act(Action::AddToMap(more.iter().map(|n| run.series(file, None, n)).collect()));
        run.click(run.app.map.last.fit.unwrap().center());
        let pane = run.app.map.last.pane.unwrap();
        run.wheel(pane.center(), -6.0);
        let mut last: Option<Vec<Vec2>> = None;
        let mut most = 0.0f32;
        for step in 0..36 {
            let points = larger(&run) as f32;
            let by: Vec<Vec2> = times.iter().map(|t| run.app.map.moved(&of, *t)).collect();
            for (by, at) in by.iter().zip(&places) {
                // Never so far that it can be seen, nor farther than the two ways are apart.
                assert!(by.length() < 3.01, "{by} at {at:?}, zoom {step}");
                assert!(by.length() <= 9.1 * points, "{by} at {at:?}, zoom {step}");
            }
            // Nor does anything jump from one zoom to the next.
            for (by, was) in by.iter().zip(last.iter().flatten()) {
                assert!((*by - *was).length() < 1.6, "from {was} to {by}, zoom {step}");
            }
            most = by.iter().map(|by| by.length()).fold(most, f32::max);
            // What went another way than the road is where it was recorded.
            for (by, t) in by.iter().zip(&times).filter(|(_, t)| (40.0..158.0).contains(*t)) {
                assert!(by.length() < 0.01, "{by} at {t}, zoom {step}");
            }
            last = Some(by);
            let fork = run.app.map.on_screen(track.at(36.0).unwrap()).unwrap();
            run.wheel(fork, 0.5);
        }
        assert!(most > 2.0, "they are one line from far off");
        assert!(last.unwrap().iter().all(|by| *by == Vec2::ZERO), "and two from near by");
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn the_line_of_a_path_is_where_it_was_recorded_in_a_picture_at_every_zoom() {
    let path = over_ground("in pictures", round_a_field);
    let mut run = Run::new();
    let file = run.app.open(path.clone());
    run.settle();
    let clock = run.series(file, None, "clock");
    run.map_of(clock);
    let of = run.place(clock, Kind::LatLon);
    let track = run.app.geo.track(&of).unwrap().clone();
    // Its line has the colour of the path in a legend as well.
    run.app.settings.export.legend = false;
    let three = ["clock", "latitude", "longitude"].map(|name| run.series(file, None, name));
    run.act(Action::AddToMap(three.to_vec()));
    let pane = run.app.map.last.pane.unwrap();
    run.wheel(pane.center(), -4.0);
    let colour = run.app.geo.colour(&of, run.app.dark);
    for zoom in 0..8 {
        let to_picture = EDGE - run.app.map.last.pane.unwrap().min.to_vec2();
        let place = |i| run.app.map.on_screen(track.at(f64::from(i) * 199.9 / 2000.0)?);
        let line: Vec<Pos2> = (0..=2000).filter_map(place).map(|at| at + to_picture).collect();
        let marks: Vec<Pos2> = run.app.map.last.ends.iter().map(|e| e.mark + to_picture).collect();
        let picture = copy_map(&mut run);
        let there: Vec<f32> = (picture.enumerate_pixels())
            .filter(|(.., pixel)| off(pixel, colour) < 6)
            .map(|(x, y, _)| Pos2::new(x as f32 + 0.5, y as f32 + 0.5))
            .filter(|at| marks.iter().all(|mark| mark.distance(*at) > 14.0))
            .map(|at| from_line(at, &line))
            .collect();
        let far = there.iter().copied().fold(0.0, f32::max);
        assert!(there.len() > 200, "{} at zoom {zoom}", there.len());
        // Half of what it is wide, and what nobody sees.
        assert!(far < 4.5, "{far} points off at zoom {zoom}");
        run.wheel(pane.center(), 1.0);
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_part_of_a_colour_map_is_picked_and_it_is_flipped_in_the_menu() {
    let mut run = Run::new();
    let (_, [speed, _], _) = two_drives(&mut run);
    run.act(Action::AddToMap(vec![speed]));
    run.click(run.app.map.last.settings[0].1.center());
    let label = run.app.label(speed).text().to_owned();
    run.click(item(&run, &label).center());
    let colours = |run: &Run| run.app.scale(speed).unwrap().colours;
    let whole = colours(&run);
    assert_eq!(whole, Scheme::Viridis.ramp());

    // Its left edge dragged to the middle: the least value has the colour there.
    let slice = item(&run, "Colors");
    run.drag(slice.left_center(), slice.center(), PointerButton::Primary);
    let part = run.app.colour_map(speed).part;
    assert!((part[0] - 0.5).abs() < 0.02 && part[1] == 1.0, "{part:?}");
    let half = colours(&run);
    assert_eq!(half[16], whole[16]);
    assert_eq!(run.app.map.last.bands[0].colours[0], half[0], "on the map as in its plot");

    // Flipped it has the same colours the other way round, and they are picked at the left.
    run.click(item(&run, "Flip").left_center() + Vec2::new(8.0, 0.0));
    assert!(run.app.colour_map(speed).flipped);
    let mut turned = half;
    turned.reverse();
    assert_eq!(colours(&run), turned);
    run.drag(
        slice.center(),
        slice.left_center() + Vec2::new(0.75 * slice.width(), 0.0),
        PointerButton::Primary,
    );
    let part = run.app.colour_map(speed).part;
    assert!((part[0] - 0.25).abs() < 0.02 && part[1] == 1.0, "{part:?}");

    // Another map is used in the same way, and a double click has all of it again.
    run.click(item(&run, "Plasma").left_center() + Vec2::new(8.0, 0.0));
    let map = run.app.colour_map(speed);
    assert!(map.scheme == Scheme::Plasma && map.flipped && map.part == part);
    run.hover(slice.center());
    for pressed in [true, false, true, false] {
        run.pointer(slice.center(), PointerButton::Primary, pressed);
    }
    run.settle();
    assert_eq!(run.app.colour_map(speed).part, [0.0, 1.0]);
}

#[test]
fn a_colour_map_is_the_same_on_a_light_theme_and_on_a_dark_one() {
    let mut run = Run::new();
    let (_, [speed, _], _) = two_drives(&mut run);
    run.act(Action::AddToMap(vec![speed]));
    let seen = [Theme::Light, Theme::Dark].map(|theme| {
        run.app.set_settings(Settings { theme, ..Settings::default() });
        run.settle();
        let row = run.app.pane.line_of(speed).unwrap();
        let scene = run.app.pane.scene(row.0).unwrap();
        let line = scene.lines.iter().find(|l| l.line == row.1 && !l.casing).unwrap();
        (run.app.dark, run.app.map.last.bands[0].colours.clone(), line.shades.clone())
    });
    assert!(seen[0].0 != seen[1].0 && !seen[0].2.is_empty());
    assert!(seen[0].1 == seen[1].1 && seen[0].2 == seen[1].2);
}

#[test]
fn the_part_that_is_shown_is_marked_where_it_begins_and_ends_and_which_way_it_goes() {
    let mut run = Run::new();
    let (_, [speed, _], [path, _]) = two_drives(&mut run);
    let of = |run: &Run| -> Vec<_> {
        run.app.map.last.ends.iter().filter(|end| end.path == path).cloned().collect()
    };
    show_part(&mut run, 0.0, 1.0);
    assert!(of(&run).is_empty(), "all of it begins and ends where it does");
    run.app.act(Action::RemoveAll);
    run.map_of(speed);
    show_part(&mut run, 0.3, 0.6);
    let ends = of(&run);
    assert_eq!(ends.iter().map(|end| end.start).collect::<Vec<_>>(), [true, false]);
    let track = run.app.geo.track(&path).unwrap().clone();
    let [a, b] = run.window();
    for (end, (t, before, after)) in ends.iter().zip([(a, 0.0, 4.0), (b, 4.0, 0.0)]) {
        let at = |t: f64| run.app.map.on_screen(track.at(t).unwrap()).unwrap();
        assert!(end.at.distance(at(t)) < 1.0, "{end:?} {}", at(t));
        // It points where it went, and is outside of what is shown, so that this is seen.
        let went = (at(t + after) - at(t - before)).normalized();
        assert!((end.way.length() - 1.0).abs() < 1e-3 && end.way.dot(went) > 0.9, "{went}");
        let out = (end.mark - end.at).dot(end.way);
        assert!(if end.start { out < 0.0 } else { out > 0.0 }, "{out}");
    }
}

#[test]
fn the_wheel_over_the_wind_rose_turns_the_map_around_its_middle() {
    let mut run = Run::new();
    two_drives(&mut run);
    let pane = run.app.map.last.pane.unwrap();
    let large = larger(&run);
    // A place in the middle, which is where the wind rose is not.
    let [lon0, lon1, lat0, lat1] = run.view(Kind::LatLon);
    let mut middle = [(lon0 + lon1) / 2.0, (lat0 + lat1) / 2.0];
    for _ in 0..20 {
        let off = run.app.map.on_screen(middle).unwrap() - pane.center();
        middle[0] -= f64::from(off.x / pane.width()) * (lon1 - lon0);
        middle[1] += f64::from(off.y / pane.height()) * (lat1 - lat0);
    }
    let rose = run.app.map.last.rose.unwrap().rect.center();
    assert!(pane.contains(rose));
    run.wheel(rose, 2.0);
    assert!(near(run.app.map.last.turn, 10.0, 1e-6), "{}", run.app.map.last.turn);
    assert!(run.app.map.on_screen(middle).unwrap().distance(pane.center()) < 0.5);
    assert!(near(larger(&run) / large, 1.0, 1e-3), "it is as large as it was");
    run.wheel(rose, -2.0);
    assert!(near(run.app.map.last.turn, 0.0, 1e-6));
    // Beside it the wheel zooms, as ever.
    run.wheel(pane.center(), 2.0);
    assert!(larger(&run) > large * 1.1 && near(run.app.map.last.turn, 0.0, 1e-6));
}

#[test]
fn a_path_is_turned_out_of_the_corner_that_is_written_in() {
    let mut run = Run::new();
    for (name, group, series) in [
        ("two_drives.h5", Some("drive_1"), "speed"),
        ("two_drives.h5", Some("drive_2"), "speed"),
        ("decimal_degrees.mf4", None, "VehicleSpeed"),
        ("split_degrees.mf4", None, "Speed"),
    ] {
        run.act(Action::RemoveAll);
        let file = run.open(name);
        let key = run.series(file, group, series);
        run.map_of(key);
        let path = run.place(key, Kind::LatLon);
        let north = larger(&run);
        run.click(run.app.map.last.rotate_fit.unwrap().center());
        let pane = run.app.map.last.pane.unwrap();
        let track = run.app.geo.track(&path).unwrap().clone();
        let [a, b] = track.times();
        let all: Vec<Pos2> = (0..=400)
            .filter_map(|i| track.at(a + (b - a) * f64::from(i) / 400.0))
            .filter_map(|p| run.app.map.on_screen(p))
            .collect();
        assert!(all.iter().all(|at| pane.contains(*at)), "{name}");
        // As wide as what is written there, and as high as the place and one value are.
        let corner = Rect::from_min_max(pane.max - Vec2::new(200.0, 40.0), pane.max);
        let there = all.iter().filter(|at| corner.contains(**at)).count();
        assert_eq!(there, 0, "{name}: turned by {}", run.app.map.last.turn);
        // That is not bought with a path that is hardly seen.
        assert!(larger(&run) > north * 0.8, "{name}: {} {north}", larger(&run));
    }
}

#[test]
fn the_button_of_a_path_opens_its_menu() {
    let mut run = Run::new();
    let (file, _, [path, other]) = two_drives(&mut run);
    let large = larger(&run);
    let button = run.app.map.last.legend[0].clone();
    assert!(button.0 == path && button.1.height() >= 20.0);
    run.click(button.1.center());
    assert_eq!(larger(&run), large, "that alone changes nothing on the map");
    let names: Vec<_> = run.app.map.last.menu.iter().map(|(name, _)| name.clone()).collect();
    assert_eq!(names, ["Fit", "Rotate & Fit", "Position…"]);
    run.click(item(&run, "Fit").center());
    assert!(larger(&run) > large && run.app.map.last.menu.is_empty());
    // What its position is made of is set from there, in the panel at the right.
    run.act(Action::CollapseInfo(true));
    run.click(run.app.map.last.legend[1].1.center());
    run.click(item(&run, "Position…").center());
    let Selection::Series(key) = run.app.selection else { panic!("nothing is selected") };
    assert_eq!(run.app.path_of(key), Some(other));
    assert!(!run.app.settings.info_collapsed && key.file == file);
}

#[test]
fn a_plot_is_put_on_the_map_and_taken_off_it_by_its_button() {
    let mut run = Run::new();
    let (_, [a, b], _) = two_drives(&mut run);
    let item = |run: &Run, i: usize| run.app.pane.last.items[i].clone();
    let first = item(&run, 0);
    let button = first.map.expect("a button for the map");
    assert!(button.right() <= first.export.left() + 0.5 && first.on_map.is_empty());
    run.click(button.center());
    assert_eq!(run.app.geo.on_map(), [a]);
    // Its chip says so, between the handle it is dragged by and the dot: the name moves on.
    let now = item(&run, 0);
    let (key, sign) = now.on_map[0];
    assert!(key == a && now.chips[0].1.contains_rect(sign) && now.on_map.len() == 1);
    assert!(now.chips[0].1.width() > first.chips[0].1.width());
    assert!(item(&run, 1).on_map.is_empty());
    run.click(item(&run, 0).map.unwrap().center());
    assert!(run.app.geo.on_map().is_empty() && item(&run, 0).on_map.is_empty());
    assert!(run.app.pane.model.contains(a), "its plot stays");

    // A group's is for all of it, also when some of them are there.
    run.act(Action::RemoveAll);
    run.act(Action::PlotGroup(vec![a, b], GroupMode::Same));
    run.act(Action::AddToMap(vec![b]));
    run.click(item(&run, 0).map.unwrap().center());
    assert_eq!(run.app.geo.on_map(), [b, a]);
    run.click(item(&run, 0).map.unwrap().center());
    assert!(run.app.geo.on_map().is_empty());

    // Where there is no map to see, there is no button for it, and no sign.
    run.app.act(Action::AddToMap(vec![a]));
    run.act(Action::ShowTab(Tab::TimeSeries));
    assert!(item(&run, 0).map.is_none() && item(&run, 0).on_map.is_empty());
}

#[test]
fn a_series_is_put_on_the_map_from_the_menu_in_the_list() {
    let mut run = Run::new();
    let (file, _, _) = two_drives(&mut run);
    let climate = run.series(file, Some("climate"), "temperature");
    let row = |run: &Run| {
        let row = run.app.tree.drawn.series.iter().find(|(key, ..)| *key == climate).unwrap().1;
        row.right_center() + Vec2::new(40.0, 0.0)
    };
    let entry = |run: &mut Run, name: &str| -> Option<Rect> {
        let at = row(run);
        run.click_with(at, PointerButton::Secondary);
        run.app.tree.drawn.menu.iter().find(|(text, _)| text == name).map(|(_, rect)| *rect)
    };
    let add = entry(&mut run, "Add to Map").expect("what adds it");
    run.click(add.center());
    assert_eq!(run.app.geo.on_map(), [climate]);
    assert!(run.app.tree.drawn.menu.is_empty(), "the menu is closed");
    let off = entry(&mut run, "Remove from Map").expect("what takes it off again");
    run.click(off.center());
    assert!(run.app.geo.on_map().is_empty());
    // Beside the time series there is no map.
    run.act(Action::ShowTab(Tab::TimeSeries));
    assert_eq!(entry(&mut run, "Add to Map"), None);
    assert!(run.app.tree.drawn.menu.iter().any(|(text, _)| text == "Set Alias…"));
}

#[test]
fn what_is_plotted_is_the_first_to_be_added_to_a_path() {
    let mut run = Run::new();
    let (file, [speed, _], _) = two_drives(&mut run);
    let climate = run.series(file, Some("climate"), "temperature");
    let list = |run: &mut Run| -> Vec<String> {
        run.click(run.app.map.last.settings[0].1.center());
        run.click(item(run, "Add Time Series").center());
        let menu = run.app.map.last.menu.clone();
        let from = menu.iter().position(|(name, _)| name == "Search time series").unwrap();
        let those = menu[from + 1..].iter().take_while(|(name, _)| name != "Add Time Series");
        let mut those: Vec<_> = those.cloned().collect();
        those.sort_by(|a, b| a.1.top().total_cmp(&b.1.top()));
        those.into_iter().map(|(name, _)| name).collect()
    };
    let name = |run: &Run, key| run.app.label(key).text().to_owned();
    let first = list(&mut run);
    assert!(first.iter().any(|of| of.contains("temperature")), "{first:?}");
    let is = first.iter().position(|of| of.contains("speed")).expect("the plotted one");
    let other = first.iter().position(|of| of.contains("latitude")).expect("one that is not");
    assert!(is < other, "{first:?}");
    // What is on the map already is not in it.
    run.act(Action::AddToMap(vec![speed, climate]));
    run.events.push(Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    });
    run.settle();
    run.app.map.last.menu.clear();
    let gone = list(&mut run);
    let (speed, climate) = (name(&run, speed), name(&run, climate));
    assert!(!gone.contains(&speed) && !gone.contains(&climate), "{gone:?}");
}

#[test]
fn a_flat_zoom_region_is_of_a_time_and_a_narrow_one_of_values() {
    let mut run = Run::new();
    let file = run.open("two_drives.h5");
    let speed = run.series(file, Some("drive_1"), "speed");
    run.act(Action::Plot(speed));
    let seen = |run: &Run| {
        let row = run.app.pane.line_of(speed).unwrap().0;
        run.app.pane.figure(row).unwrap().view()
    };
    let zoomed = |run: &mut Run, from: [f32; 2], by: Vec2| -> [bool; 2] {
        run.act(Action::FitAll);
        let before = seen(run);
        let pane = run.app.pane.last.items[0].rows[0].pane.unwrap();
        let from = pane.lerp_inside(Vec2::from(from));
        run.drag(from, from + by, PointerButton::Secondary);
        let after = seen(run);
        [0, 2].map(|i| after[i + 1] - after[i] < (before[i + 1] - before[i]) * 0.9)
    };
    assert_eq!(zoomed(&mut run, [0.3, 0.3], Vec2::new(300.0, 200.0)), [true, true]);
    assert_eq!(zoomed(&mut run, [0.3, 0.5], Vec2::new(300.0, 4.0)), [true, false]);
    assert_eq!(zoomed(&mut run, [0.5, 0.3], Vec2::new(4.0, 200.0)), [false, true]);
    // While it is drawn it says what it is of, and no longer than that.
    run.act(Action::FitAll);
    let pane = run.app.pane.last.items[0].rows[0].pane.unwrap();
    let from = pane.lerp_inside(Vec2::new(0.3, 0.5));
    run.hover(from);
    run.pointer(from, PointerButton::Secondary, true);
    for (to, marks) in [([200.0, 3.0], 2), ([3.0, 200.0], 2), ([200.0, 150.0], 4)] {
        run.hover(from + Vec2::from(to));
        assert_eq!(run.app.pane.last.band_marks.len(), marks, "{to:?}");
        // Its corners are at a time and a value, but of one that is all of either only at the
        // other, which is all that becomes of it.
        let both = |says: &&String| says.contains(", ");
        let says = &run.app.pane.last.band_says;
        let corners = says.iter().filter(both).count();
        assert_eq!(corners, if marks == 4 { 2 } else { 0 }, "{says:?}");
        let times = says.iter().filter(|s| s.ends_with('s') || s.contains(':')).count();
        assert_eq!(times > 0, to[0] > 100.0, "{says:?}");
        assert!(says.len() >= 2, "{says:?}");
    }
    run.pointer(from + Vec2::new(200.0, 150.0), PointerButton::Secondary, false);
    run.settle();
    assert!(run.app.pane.last.band_marks.is_empty());
    // Without it a region is what it is, unless it is too small to be one.
    let flat = Vec2::new(300.0, 14.0);
    assert_eq!(zoomed(&mut run, [0.3, 0.5], flat), [true, false]);
    let controls = Controls { box_zoom: false, ..Controls::default() };
    run.app.set_settings(Settings { controls, ..Settings::default() });
    assert_eq!(zoomed(&mut run, [0.3, 0.5], flat), [true, true]);
}

#[test]
fn lines_are_as_wide_as_the_settings_say() {
    let mut run = Run::new();
    let (_, [a, b], _) = two_drives(&mut run);
    run.act(Action::AddToMap(vec![a]));
    let wide = |run: &Run, key: SeriesKey| {
        let (row, line) = run.app.pane.line_of(key).unwrap();
        let scene = run.app.pane.scene(row).unwrap();
        scene.lines.iter().find(|l| l.line == line && !l.casing).unwrap().width
    };
    // That one is in the colours of its values, the other in one.
    assert_eq!([a, b].map(|key| wide(&run, key) as f32), [2.5, 1.5]);
    let mut settings = run.app.settings.clone();
    (settings.lines.one, settings.lines.mapped) = (3.0, 4.0);
    run.app.set_settings(settings);
    run.settle();
    assert_eq!([a, b].map(|key| wide(&run, key) as f32), [4.0, 3.0]);
}

/// What was copied last: how large it is, and its pixels.
fn copied(run: &Run) -> image::RgbaImage {
    let board = run.app.export.board.lock().unwrap();
    let Board::Own(Some(([w, h], bytes))) = &*board else { panic!("nothing was copied") };
    image::RgbaImage::from_raw(*w as u32, *h as u32, bytes.clone()).unwrap()
}

/// What the menu over the map makes of it, picked there: what is to be copied goes nowhere else.
fn copy_map(run: &mut Run) -> image::RgbaImage {
    run.app.export.board = Arc::new(Mutex::new(Board::Own(None)));
    run.click(run.app.map.last.export.unwrap().center());
    run.click(item(run, "Copy Map").center());
    run.settle();
    copied(run)
}

/// How far a colour is from another.
fn off(pixel: &image::Rgba<u8>, colour: egui::Color32) -> u8 {
    let of = [colour.r(), colour.g(), colour.b()];
    pixel.0.iter().zip(of).map(|(a, b)| a.abs_diff(b)).max().unwrap()
}

/// Whether something in this colour is within some pixels of a place.
fn is_at(picture: &image::RgbaImage, at: Pos2, colour: egui::Color32) -> bool {
    let near = |v: f32, most: u32| {
        (v as u32).saturating_sub(3)..(v.max(0.0) as u32).saturating_add(4).min(most)
    };
    near(at.y, picture.height())
        .any(|y| near(at.x, picture.width()).any(|x| off(picture.get_pixel(x, y), colour) < 40))
}

/// Some places all along what the plots show of a path, from the upper left corner of the map, but
/// for those under the marks of where that begins and ends.
fn along(run: &Run, path: &PathKey) -> Vec<Pos2> {
    let track = run.app.geo.track(path).unwrap();
    let ([a, b], [from, to]) = (track.times(), run.window());
    let (a, b) = (a.max(from), b.min(to));
    let pane = run.app.map.last.pane.unwrap();
    let place = |i| run.app.map.on_screen(track.at(a + (b - a) * f64::from(i) / 60.0)?);
    let marks: Vec<Pos2> = run.app.map.last.ends.iter().map(|end| end.mark).collect();
    let bare = |at: &Pos2| marks.iter().all(|mark| mark.distance(*at) > 14.0);
    let seen = (0..=60).filter_map(place).filter(|at| pane.shrink(8.0).contains(*at) && bare(at));
    seen.map(|at| at - pane.min.to_vec2()).collect()
}

/// From the edge of a picture to what is in it.
const EDGE: Vec2 = Vec2::splat(8.0);

#[test]
fn a_picture_of_the_map_is_what_is_on_the_screen() {
    let folder = Folder::new("picture");
    let mut run = Run::new();
    run.app.keep_maps_in(&folder.0);
    let file = run.open("decimal_degrees.mf4");
    let speed = run.series(file, None, "VehicleSpeed");
    run.map_of(speed);
    let path = run.place(speed, Kind::LatLon);
    run.act(Action::AddMap(fixtures().join("made_up.mbtiles"), false));
    let button = run.app.map.last.export.unwrap();
    assert!(button.left() >= run.app.map.last.rotate_fit.unwrap().right());
    run.click(button.center());
    let names: Vec<_> = run.app.map.last.menu.iter().map(|(name, _)| name.clone()).collect();
    let boxes = ["Plots", "Background Map", "Scale and Wind Rose", "Legend"];
    assert_eq!(names[..4], boxes);
    assert_eq!(names[4..], ["Copy Map", "Save Map", "Export Map"]);
    // Boxes are ticked one after the other: it stays open for that.
    for name in ["Scale and Wind Rose", "Legend"] {
        run.click(item(&run, name).center());
    }
    let choices = &run.app.settings.export;
    assert!(!choices.map.scale && !choices.legend && choices.map.tiles && !choices.map.plots);
    run.click(run.app.map.last.export.unwrap().center());

    // As large as it is, each place of the path where it is on the screen, over the map.
    let picture = copy_map(&mut run);
    let pane = run.app.map.last.pane.unwrap();
    let size = pane.size() + 2.0 * EDGE;
    assert!((size.x - picture.width() as f32).abs() <= 1.0, "{size} {:?}", picture.dimensions());
    assert!((size.y - picture.height() as f32).abs() <= 1.0, "{size} {:?}", picture.dimensions());
    let places = along(&run, &path);
    let colour = run.app.geo.colour(&path, run.app.dark);
    assert!(places.len() > 30);
    for at in &places {
        assert!(is_at(&picture, *at + EDGE, colour), "{at}");
    }
    let ground = multi_viewer::carbon::tokens(run.app.dark).background;
    let bare = |picture: &image::RgbaImage| {
        picture.pixels().filter(|p| off(p, ground) < 2).count() as f32
            / (picture.width() * picture.height()) as f32
    };
    assert!(bare(&picture) < 0.2, "{}", bare(&picture));
    // Whom the map is of is said on it, whatever else is not.
    let credit = run.app.map.last.credited.unwrap().translate(EDGE - pane.min.to_vec2());
    let ink = multi_viewer::carbon::tokens(run.app.dark).text_secondary;
    let written = |picture: &image::RgbaImage| {
        let rows = credit.top() as u32..credit.bottom() as u32;
        rows.flat_map(|y| (credit.left() as u32..credit.right() as u32).map(move |x| (x, y)))
            .filter(|(x, y)| off(picture.get_pixel(*x, *y), ink) < 24)
            .count()
    };
    assert!(written(&picture) > 30, "{}", written(&picture));

    // Without the map there is the path alone, where it was.
    run.app.settings.export.map.tiles = false;
    let picture = copy_map(&mut run);
    assert!(bare(&picture) > 0.9 && written(&picture) == 0);
    assert!(places.iter().all(|at| is_at(&picture, *at + EDGE, colour)));
    // And what says which path that is is somewhere in a corner.
    run.app.settings.export.legend = true;
    let with = copy_map(&mut run);
    let other = with.enumerate_pixels().filter(|(x, y, p)| picture.get_pixel(*x, *y) != *p);
    let at: Vec<Pos2> = other.map(|(x, y, _)| Pos2::new(x as f32, y as f32)).collect();
    let rect = Rect::from_points(&at);
    let size = Vec2::new(picture.width() as f32, picture.height() as f32);
    assert!(rect.width() < 0.5 * size.x && rect.height() < 0.5 * size.y, "{rect}");
    let left = [rect.left(), size.x - rect.right()].into_iter().fold(f32::MAX, f32::min);
    let above = [rect.top(), size.y - rect.bottom()].into_iter().fold(f32::MAX, f32::min);
    assert!(left <= 18.0 && above <= 18.0, "{rect} in {size}");
    assert!(run.app.notices.iter().all(|n| !n.error), "{:?}", run.app.notices);
}

#[test]
fn the_plots_are_below_the_map_in_its_picture_if_they_are_to_be() {
    let mut run = Run::new();
    // The second of them is over the first where they are the same way.
    let (_, [speed, other], [_, path]) = two_drives(&mut run);
    run.act(Action::AddToMap(vec![speed]));
    run.app.settings.export.legend = false;
    let alone = copy_map(&mut run);
    run.click(run.app.map.last.export.unwrap().center());
    run.click(item(&run, "Plots").center());
    run.click(run.app.map.last.export.unwrap().center());
    let both = copy_map(&mut run);
    let stack = run.app.pane.drawn_size(None);
    let more = both.height() as f32 - alone.height() as f32;
    assert!((more - stack.y).abs() < 24.0, "{more} for plots {stack} high");
    // The map is where it was, and as large.
    let places = along(&run, &path);
    let colour = run.app.geo.colour(&path, run.app.dark);
    // It has all of the width, and the plots are wider: more is seen left of it and right of it.
    let at = |picture: &image::RgbaImage| {
        let by = Vec2::new((picture.width() as f32 - alone.width() as f32) / 2.0, 0.0);
        places.iter().filter(|at| is_at(picture, **at + EDGE + by, colour)).count()
    };
    // All but some that something else is over.
    for picture in [&alone, &both] {
        assert!(at(picture) + 3 >= places.len(), "{} of {}", at(picture), places.len());
    }
    // One that is on no map is in the color of its line, below it.
    let ink = run.app.colour_of(other).unwrap();
    let rows = |picture: &image::RgbaImage| {
        let of = picture.enumerate_pixels().filter(|(_, _, p)| off(p, ink) < 6);
        of.map(|(_, y, _)| y).filter(|y| *y > alone.height()).count()
    };
    assert!(rows(&both) > 100, "{}", rows(&both));

    // One that is minimised is not among them.
    let items: Vec<_> = run.app.pane.model.items.iter().map(|i| i.id).collect();
    for id in items {
        run.app.pane.model.items.iter_mut().find(|i| i.id == id).unwrap().collapsed = true;
    }
    run.settle();
    assert_eq!(copy_map(&mut run).height(), alone.height());
}

#[test]
fn a_picture_can_have_all_of_every_path() {
    let mut run = Run::new();
    let (_, _, [path, other]) = two_drives(&mut run);
    run.app.settings.export.legend = false;
    // So near a place that is at no path that nothing else is seen.
    let pane = run.app.map.last.pane.unwrap();
    run.wheel(pane.lerp_inside(Vec2::new(0.02, 0.02)), 40.0);
    let colours = [&path, &other].map(|p| run.app.geo.colour(p, true));
    let count = |picture: &image::RgbaImage| {
        colours.map(|c| picture.pixels().filter(|p| off(p, c) < 6).count())
    };
    run.app.export.board = Arc::new(Mutex::new(Board::Own(None)));
    run.click(run.app.map.last.export.unwrap().center());
    run.click(item(&run, "Export Map").center());
    run.settle();
    assert!(!run.app.settings.export.map.all);
    let shot = |run: &mut Run, all: usize| {
        let geom = run.app.chrome.export.clone().expect("the window");
        run.click(geom.map.part[all].center());
        run.settle();
        let geom = run.app.chrome.export.clone().expect("the window");
        run.click(geom.themes[1].center());
        run.settle();
        let copy = run.app.chrome.export.clone().unwrap().copy;
        run.click(copy.center());
        run.settle();
        copied(run)
    };
    let seen = shot(&mut run, 0);
    assert_eq!(count(&seen), [0, 0]);
    let all = shot(&mut run, 1);
    assert_eq!(all.dimensions(), (1920, 1080));
    assert!(count(&all).iter().all(|n| *n > 1000), "{:?}", count(&all));
}

#[test]
fn a_map_of_x_and_y_is_a_picture_with_its_axes() {
    let mut run = Run::new();
    let file = run.open("displacement.rsp");
    let force = run.series(file, None, "Force_Z");
    run.map_of(force);
    let path = run.place(force, Kind::Plane);
    run.app.settings.export.legend = false;
    let picture = copy_map(&mut run);
    let colour = run.app.geo.colour(&path, run.app.dark);
    // Every place of it, as large as on the screen: only what is around the map can be moved.
    let places = along(&run, &path);
    let shifts = (0..120).flat_map(|x| (0..40).map(move |y| Vec2::new(x as f32, y as f32)));
    let fits = |by: &Vec2| places.iter().all(|at| is_at(&picture, *at + *by, colour));
    assert!(places.len() > 20 && shifts.into_iter().any(|by| fits(&by)));
}

#[test]
fn a_map_that_cannot_be_read_any_more_is_said_instead_of_a_picture_without_it() {
    let folder = Folder::new("picture gone");
    let mut run = Run::new();
    run.app.keep_maps_in(&folder.0);
    let file = run.open("decimal_degrees.mf4");
    let speed = run.series(file, None, "VehicleSpeed");
    run.map_of(speed);
    run.place(speed, Kind::LatLon);
    run.act(Action::AddMap(fixtures().join("made_up.mbtiles"), true));
    let map = run.app.shown_map().unwrap().path.clone();
    std::fs::write(&map, "no map at all").unwrap();
    run.app.export.board = Arc::new(Mutex::new(Board::Own(None)));
    run.click(run.app.map.last.export.unwrap().center());
    run.click(item(&run, "Copy Map").center());
    run.settle();
    assert!(matches!(&*run.app.export.board.lock().unwrap(), Board::Own(None)));
    let notice = run.app.notices.last().unwrap();
    assert!(notice.error && notice.text.starts_with("The map was not copied: the map made_up"));
}

#[test]
fn a_picture_of_the_map_is_saved_as_what_its_ending_says() {
    let folder = Folder::new("picture kinds");
    let mut run = Run::new();
    run.app.keep_maps_in(&folder.0);
    let file = run.open("decimal_degrees.mf4");
    let speed = run.series(file, None, "VehicleSpeed");
    run.map_of(speed);
    run.place(speed, Kind::LatLon);
    run.act(Action::AddMap(fixtures().join("made_up_vector.mbtiles"), false));
    run.act(Action::AddToMap(vec![speed]));
    run.app.settings.export.map.plots = true;
    let mut sizes = Vec::new();
    for ending in ["png", "jpg", "svg", "pdf"] {
        let path = folder.0.join(format!("map.{ending}"));
        run.app.export.answer = Some(Some(path.clone()));
        run.click(run.app.map.last.export.unwrap().center());
        run.click(item(&run, "Save Map").center());
        run.settle();
        let notice = run.app.notices.last().expect("a word of it");
        assert!(!notice.error && notice.text.contains(ending), "{}", notice.text);
        let bytes = std::fs::read(&path).unwrap();
        match ending {
            "svg" => {
                let text = String::from_utf8(bytes).unwrap();
                // The map is an image, and what is on it are shapes.
                assert_eq!(text.matches("<image ").count(), 1);
                assert!(text.matches("<path ").count() > 100 && !text.contains("NaN"));
            }
            "pdf" => assert!(bytes.starts_with(b"%PDF-")),
            _ => sizes.push(image::load_from_memory(&bytes).unwrap().to_rgb8().dimensions()),
        }
    }
    let [(w, h), (x, y)] = sizes[..] else { panic!("{sizes:?}") };
    assert!(w.abs_diff(x) <= 1 && h.abs_diff(y) <= 1, "{sizes:?}");
}
