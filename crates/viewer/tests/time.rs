//! The time of a series, set by hand in the details of a series whose file does not say it: from a
//! start and a step, from an index that leaves samples out, or from another series.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use multi_viewer::app::{Action, App, Selection, SeriesData};
use multi_viewer::files::{FileId, SeriesKey, Status};
use tsmodel::{TimeKind, TimeOverride};

struct Rig {
    ctx: egui::Context,
    app: App,
    file: FileId,
}

impl Rig {
    /// The app with a Parquet file that pandas wrote.
    fn new(name: &str) -> Rig {
        let mut app = App::new();
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated/parquet");
        let file = app.open(data.join(PathBuf::from(name)));
        let mut rig = Rig { ctx: egui::Context::default(), app, file };
        rig.settle();
        rig
    }

    fn frame(&mut self, events: Vec<Event>) {
        let size = Vec2::new(1500.0, 1200.0);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            events,
            ..RawInput::default()
        };
        let app = &mut self.app;
        self.ctx.run_ui(input, |ui| app.draw(ui)).drop_without_applying_deltas();
    }

    fn settle(&mut self) {
        let start = Instant::now();
        self.frame(vec![]);
        while self.app.jobs.busy() > 0
            || self.app.files.iter().any(|f| matches!(f.status, Status::Opening | Status::Loading))
            || self.app.data.values().any(|d| matches!(d, SeriesData::Loading))
            || self.app.pane.building()
        {
            self.frame(vec![]);
            assert!(start.elapsed() < Duration::from_secs(60));
            std::thread::sleep(Duration::from_millis(1));
        }
        (0..3).for_each(|_| self.frame(vec![]));
    }

    fn act(&mut self, action: Action) {
        self.app.act(action);
        self.settle();
    }

    fn click(&mut self, at: Pos2) {
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![]);
        for pressed in [true, false] {
            let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
            self.frame(vec![Event::PointerButton { pos: at, button, pressed, modifiers }]);
        }
        self.settle();
    }

    fn series(&self, name: &str) -> SeriesKey {
        let ds = self.app.dataset(self.file).expect("it is open");
        let s = ds.series.iter().find(|s| s.name == name);
        SeriesKey { file: self.file, series: s.unwrap_or_else(|| panic!("no {name}")).id }
    }

    /// The points of a series that is plotted.
    fn points(&self, key: SeriesKey) -> Vec<[f64; 2]> {
        match self.app.data.get(&key) {
            Some(SeriesData::Ready(p)) => (0..p.len()).map(|i| [p.x_at(i), p.y_at(i)]).collect(),
            Some(SeriesData::Failed(why)) => panic!("{why}"),
            _ => panic!("it is not read"),
        }
    }

    fn kind(&self, key: SeriesKey) -> TimeKind {
        let ds = self.app.dataset(key.file).unwrap();
        ds.time_base(ds.series(key.series).unwrap().time_base).unwrap().kind.clone()
    }

    fn set(&mut self, key: SeriesKey, change: TimeOverride) {
        let base = self.app.dataset(key.file).unwrap().series(key.series).unwrap().time_base;
        self.act(Action::SetTime(key.file, base, change));
    }
}

#[test]
fn rows_without_a_value_count_and_the_line_goes_on_over_them() {
    let mut rig = Rig::new("empty_rows.parquet");
    let slow = rig.series("slow");
    rig.act(Action::Plot(slow));
    assert_eq!(rig.points(slow).len(), 200);
    assert!(rig.points(slow)[4][1].is_nan(), "as the file has it there is a gap");
    // By hand: the second of the ways, and nothing else.
    rig.act(Action::Select(Selection::Series(slow)));
    rig.click(
        rig.app.inspector.time.from[1].expect("the way by an index").left_center()
            + Vec2::new(8.0, 0.0),
    );
    assert!(rig.app.inspector.time.index.is_some(), "what counts can be picked");
    rig.click(rig.app.inspector.time.apply.expect("a button").center());
    assert_eq!(rig.kind(slow), TimeKind::Counted { index: None, start: 0.0, step: 0.001 });
    let points = rig.points(slow);
    assert_eq!(points.len(), 20);
    assert_eq!((points[0], points[19]), ([0.003, 0.3], [0.193, 19.3]));
    // So have all that share that time.
    let fast = rig.series("fast");
    rig.act(Action::Plot(fast));
    let points = rig.points(fast);
    assert_eq!((points.len(), points[1]), (100, [0.002, 4.0]));
    // Given back, it is as it was.
    rig.set(slow, TimeOverride::Reset);
    assert_eq!(rig.points(slow).len(), 200);
}

#[test]
fn an_index_that_leaves_rows_out_is_the_time() {
    let mut rig = Rig::new("index_with_gaps.parquet");
    let slow = rig.series("slow");
    rig.act(Action::Plot(slow));
    rig.act(Action::Select(Selection::Series(slow)));
    rig.click(
        rig.app.inspector.time.from[1].expect("the way by an index").left_center()
            + Vec2::new(8.0, 0.0),
    );
    rig.click(rig.app.inspector.time.apply.expect("a button").center());
    // It is called one, and so it was there already.
    let index = Some(rig.series("index").series);
    assert_eq!(rig.kind(slow), TimeKind::Counted { index, start: 0.0, step: 0.001 });
    let points = rig.points(slow);
    assert_eq!((points.len(), points[0], points[19]), (20, [0.003, 0.3], [0.193, 19.3]));
    // Ten rows of the recording from one to the next, though there are six in the file.
    rig.set(slow, TimeOverride::Counted { index, start: 100.0, step: 0.5 });
    let points = rig.points(slow);
    assert_eq!((points[0][0], points[1][0]), (101.5, 106.5));
    // One that will not do says where.
    for (name, says) in [("broken", "is empty in row"), ("back", "goes back in row")] {
        let index = Some(rig.series(name).series);
        rig.set(slow, TimeOverride::Counted { index, start: 0.0, step: 1.0 });
        match rig.app.data.get(&slow) {
            Some(SeriesData::Failed(why)) => assert!(why.contains(says), "{why}"),
            _ => panic!("{name} is no index"),
        }
    }
}
