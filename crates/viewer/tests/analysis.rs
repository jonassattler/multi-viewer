//! The Analysis tab, driven through egui headless: what floats under a series, the Derived Menu,
//! pages that are split, grouped and moved between tabs, plots that are zoomed together, and what
//! they say under the pointer.
//!
//! The scripts are run by a real Python with numpy: the one `MULTI_VIEWER_PYTHON` names, else the
//! platform's usual one. Without either these tests are skipped, and say so.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use multi_viewer::analysis::layout::{PageId, Place, Side};
use multi_viewer::analysis::pane::rows_of;
use multi_viewer::analysis::Act;
use multi_viewer::app::{Action, App, Selection, SeriesData};
use multi_viewer::export::Board;
use multi_viewer::figure::RowId;
use multi_viewer::files::{FileId, SeriesKey, Status};
use multi_viewer::layout::{Dragged, GroupMode, ItemId};
use multi_viewer::post::{self, Order, PostSettings, Range, ScriptKind, Span};
use multi_viewer::settings::Settings;
use multi_viewer::tab::Tab;
use serde_json::json;
use tsmodel::SeriesId;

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
    time: f64,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// A script that says only that it ran, to be quick.
const COUNT: &str = r#"
NAME = "Count"
SETTINGS = {"bins": 4}

def process(series, bins):
    import numpy as np
    counts, edges = np.histogram(series.values, bins=bins)
    return {"edges": edges, "counts": counts, "x_unit": series.unit, "x_label": "Value"}
"#;

impl Rig {
    /// The app with a file open, the examples and [`COUNT`], and the Analysis tab.
    fn new(name: &str) -> Option<Rig> {
        let python = python()?;
        let folder = format!("multi-viewer analysis {name} {}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        let _ = std::fs::remove_dir_all(&folder);
        for kind in ScriptKind::ALL {
            std::fs::create_dir_all(folder.join(kind.folder())).unwrap();
        }
        for (name, text) in post::EXAMPLES.iter().chain(&[("analysis/count.py", COUNT)]) {
            std::fs::write(folder.join(name), text).unwrap();
        }
        let mut app = App::new();
        let post = PostSettings { python, folder: folder.display().to_string() };
        app.set_settings(Settings { post, ..Settings::default() });
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated");
        let file = app.open(data.join("rpc3/int16_sine_ramp.rsp"));
        let mut rig = Rig { ctx: egui::Context::default(), app, folder, file, time: 1.0 };
        rig.settle();
        rig.app.want_scripts();
        rig.act(Action::ShowTab(Tab::Analysis));
        Some(rig)
    }

    fn frame_with(&mut self, events: Vec<Event>, modifiers: Modifiers) {
        let size = Vec2::new(1400.0, 900.0);
        self.time += 1.0 / 60.0;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            time: Some(self.time),
            events: [Event::ModifiersChanged(modifiers)].into_iter().chain(events).collect(),
            ..RawInput::default()
        };
        let app = &mut self.app;
        self.ctx.run_ui(input, |ui| app.draw(ui)).drop_without_applying_deltas();
    }

    fn frame(&mut self) {
        self.frame_with(Vec::new(), Modifiers::NONE);
    }

    fn frames(&mut self, n: usize) {
        (0..n).for_each(|_| self.frame());
    }

    fn settle(&mut self) {
        let start = Instant::now();
        self.frame();
        while self.app.jobs.busy() > 0
            || self.app.post.busy()
            || self.app.files.iter().any(|f| matches!(f.status, Status::Opening | Status::Loading))
            || self.app.data.values().any(|d| matches!(d, SeriesData::Loading))
            || self.app.analysis.building()
        {
            self.frame();
            assert!(start.elapsed() < Duration::from_secs(60));
            std::thread::sleep(Duration::from_millis(2));
        }
        self.frames(3);
    }

    fn act(&mut self, action: Action) {
        self.app.act(action);
        self.settle();
    }

    fn page(&mut self, act: Act) {
        self.act(Action::Page(act));
    }

    /// Have the pointer there, for as long as it takes to be seen.
    fn hover(&mut self, at: Pos2) {
        self.frame_with(vec![Event::PointerMoved(at)], Modifiers::NONE);
        self.frames(2);
    }

    fn button(&mut self, at: Pos2, button: PointerButton, pressed: bool) {
        let modifiers = Modifiers::NONE;
        let event = Event::PointerButton { pos: at, button, pressed, modifiers };
        self.frame_with(vec![event], modifiers);
    }

    fn click(&mut self, at: Pos2) {
        self.hover(at);
        self.button(at, PointerButton::Primary, true);
        self.button(at, PointerButton::Primary, false);
        // Two of them are not to be a double click.
        self.time += 1.0;
        self.settle();
    }

    fn click_right(&mut self, at: Pos2) {
        self.hover(at);
        self.button(at, PointerButton::Secondary, true);
        self.button(at, PointerButton::Secondary, false);
        self.frames(3);
    }

    fn double_click(&mut self, at: Pos2) {
        self.hover(at);
        for _ in 0..2 {
            self.button(at, PointerButton::Primary, true);
            self.button(at, PointerButton::Primary, false);
        }
        self.time += 1.0;
        self.settle();
    }

    /// Press at `from`, and have the pointer at `to` after a few steps, still held.
    fn drag_to(&mut self, from: Pos2, to: Pos2) {
        self.hover(from);
        self.button(from, PointerButton::Primary, true);
        for i in 1..=6 {
            let at = from + (to - from) * i as f32 / 6.0;
            self.frame_with(vec![Event::PointerMoved(at)], Modifiers::NONE);
        }
        self.frame();
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.drag_to(from, to);
        self.button(to, PointerButton::Primary, false);
        self.settle();
    }

    fn key(&mut self, key: egui::Key) {
        for pressed in [true, false] {
            let modifiers = Modifiers::NONE;
            let event = Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
            self.frame_with(vec![event], modifiers);
        }
        self.frames(2);
    }

    fn series(&self, n: u32) -> SeriesKey {
        SeriesKey { file: self.file, series: SeriesId(n) }
    }

    /// Make something of a series, on the page that is open.
    fn run(&mut self, source: SeriesKey, script: &str) -> SeriesKey {
        self.act(Action::AddResult(source.into(), script.to_owned()));
        let d = self.app.post.results.last().expect("a result");
        assert!(d.failure.is_none(), "{script}: {:?}", d.failure);
        d.key()
    }

    /// The row of a series in the tree: its checkbox and what is written in it.
    fn row(&self, key: SeriesKey) -> (Rect, &str) {
        let mut rows = self.app.tree.drawn.series.iter();
        let (_, rect, name) = rows.find(|(of, ..)| *of == key).expect("a row of the tree");
        (*rect, name)
    }

    /// The items of the page that is open, by their members, from left to right and from the top.
    fn items(&self) -> Vec<Vec<SeriesKey>> {
        let page = self.app.analysis.pages.active();
        page.items().into_iter().map(|item| item.members.clone()).collect()
    }

    fn item_of(&self, key: SeriesKey) -> ItemId {
        self.app.analysis.pages.active().item_of(key).expect("a plot of it")
    }

    fn row_of(&self, key: SeriesKey) -> RowId {
        self.app.analysis.row_of(&self.app, key).expect("a figure of it")
    }

    fn view(&self, key: SeriesKey) -> [f64; 4] {
        self.app.analysis.figure(self.row_of(key)).expect("a figure").view()
    }

    fn pane(&self, key: SeriesKey) -> Rect {
        let row = self.row_of(key);
        let mut rows = self.app.analysis.last.rows();
        rows.find(|r| r.id == row).and_then(|r| r.pane).expect("a pane")
    }

    fn rect(&self, key: SeriesKey) -> Rect {
        let id = self.item_of(key);
        self.app.analysis.last.items.iter().find(|it| it.id == id).expect("a plot").rect
    }

    fn header(&self, key: SeriesKey) -> Pos2 {
        let id = self.item_of(key);
        let it = self.app.analysis.last.items.iter().find(|it| it.id == id).expect("a plot");
        Pos2::new(it.options.left() - 10.0, it.header.center().y)
    }

    fn active(&self) -> PageId {
        self.app.analysis.pages.active().id
    }

    fn tab(&self, id: PageId) -> Pos2 {
        let tabs = &self.app.analysis.last.bar.tabs;
        tabs.iter().find(|(of, ..)| *of == id).expect("a tab").1.center()
    }

    fn menu(&self, name: &str) -> Pos2 {
        let menu = &self.app.analysis.last.menu;
        let item = menu.iter().find(|(of, _)| of == name);
        item.unwrap_or_else(|| panic!("{name} is not in {menu:?}")).1.center()
    }

    fn caption(&self, key: SeriesKey) -> &str {
        let row = self.row_of(key);
        let mut captions = self.app.analysis.last.captions.iter();
        &captions.find(|(of, ..)| *of == row).expect("a caption").1
    }

    /// Turn the wheel over a place, which zooms along x.
    fn zoom(&mut self, at: Pos2) {
        self.hover(at);
        let event = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: Vec2::new(0.0, 3.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Modifiers::NONE,
        };
        self.frame_with(vec![event], Modifiers::NONE);
        self.settle();
    }
}

fn same(a: [f64; 4], b: [f64; 4]) -> bool {
    let air = (a[1] - a[0]).abs() * 1e-6;
    (a[0] - b[0]).abs() <= air && (a[1] - b[1]).abs() <= air
}

#[test]
fn what_can_be_made_of_a_series_floats_under_its_row() {
    let Some(mut rig) = Rig::new("float") else { return };
    let key = rig.series(0);
    let (tick, _) = rig.row(key);
    let (next, _) = rig.row(rig.series(1));
    rig.hover(tick.right_center() + Vec2::new(40.0, 0.0));
    assert!(rig.app.post.last.adds.is_empty(), "not before the pointer rests");
    rig.time += 0.4;
    rig.frames(2);
    let adds = rig.app.post.last.adds.clone();
    let kinds: Vec<ScriptKind> = adds.iter().map(|(kind, _)| *kind).collect();
    use ScriptKind::{Analysis, Highlight, TimeSeries};
    assert_eq!(kinds, [TimeSeries, Analysis, Highlight]);
    // Below it, one level further in than it is; and nothing in the list has moved.
    assert!(adds[0].1.top() >= tick.bottom() && adds[0].1.left() > tick.left());
    assert!(adds[0].1.left() < tick.left() + 24.0, "{adds:?} of {tick:?}");
    assert_eq!(rig.row(rig.series(1)).0, next);
    // The icon with which it is done in the other tabs is not there.
    assert!(rig.app.post.last.functions.is_empty());

    // It stays while the pointer goes to it, and lists the scripts of its category alone.
    rig.click(adds[1].1.center());
    let items: Vec<String> = rig.app.post.last.items.iter().map(|(name, _)| name.clone()).collect();
    assert!(items.contains(&"Count".to_owned()) && items.contains(&"Spectrum".to_owned()));
    assert!(!items.contains(&"Clip".to_owned()) && !items.contains(&"Peaks".to_owned()));
    let count = rig.app.post.last.items.iter().find(|(name, _)| name == "Count").unwrap().1;
    rig.click(count.center());
    let result = rig.app.post.results.last().expect("a result").key();
    assert_eq!(rig.items(), [vec![result]]);
    assert_eq!(rig.caption(result), "Count");
    assert!(rig.app.post.last.adds.is_empty(), "it is gone once something is picked");

    // Of what an analysis made no time series are made.
    let (tick, name) = rig.row(result);
    assert!(name.starts_with("Count"), "{name}");
    rig.hover(tick.right_center() + Vec2::new(40.0, 0.0));
    rig.time += 0.4;
    rig.frames(2);
    let kinds: Vec<ScriptKind> = rig.app.post.last.adds.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(kinds, [Analysis, Highlight]);
    // Beside it, or with Escape, it is gone.
    rig.key(egui::Key::Escape);
    assert!(rig.app.post.last.adds.is_empty());
    rig.act(Action::ShowTab(Tab::TimeSeries));
    rig.hover(tick.right_center() + Vec2::new(40.0, 0.0));
    rig.time += 0.4;
    rig.frames(2);
    assert!(rig.app.post.last.adds.is_empty() && !rig.app.post.last.functions.is_empty());
}

#[test]
fn the_derived_menu_sets_everything_before_anything_is_made() {
    let Some(mut rig) = Rig::new("menu") else { return };
    rig.act(Action::ShowTab(Tab::TimeSeries));
    let key = rig.series(0);
    let (tick, _) = rig.row(key);
    rig.click_right(tick.right_center() + Vec2::new(40.0, 0.0));
    let open = rig.app.tree.drawn.menu.iter().find(|(name, _)| name == "Open Derived Menu");
    let open = open.expect("an item of the menu").1.center();
    rig.click(open);
    let geom = rig.app.post.last.derive.clone().expect("the dialog");
    let script = |name: &str| geom.scripts.iter().find(|(key, _)| key == name).map(|(_, r)| *r);
    assert!(script("timeseries/clip").is_some() && script("analysis/count").is_some());
    assert!(script("analysis/octave_smoothing").is_none(), "it takes analyses, and this is none");
    rig.click(script("analysis/count").unwrap().center());
    let geom = rig.app.post.last.derive.clone().unwrap();
    let names: Vec<&str> = geom.fields.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["bins", "range"]);
    let count = |rig: &Rig| rig.app.post.counted().scripts;
    let before = count(&rig);
    // Its search finds others, and the first of them is picked.
    rig.click(geom.search.center());
    rig.frame_with(vec![Event::Text("spectrum".to_owned())], Modifiers::NONE);
    rig.frames(3);
    let picked = rig.app.post.derive.as_ref().unwrap().script.clone();
    assert_eq!(picked.as_deref(), Some("analysis/spectrum"));
    let geom = rig.app.post.last.derive.clone().unwrap();
    rig.click(geom.alias.center());
    rig.frame_with(vec![Event::Text("Order 2".to_owned())], Modifiers::NONE);
    rig.frames(2);
    assert_eq!((count(&rig), rig.app.post.results.len()), (before, 0));
    let geom = rig.app.post.last.derive.clone().unwrap();
    rig.click(geom.add.center());
    assert!(rig.app.post.derive.is_none() && count(&rig) == before + 1);
    // An analysis is drawn in its own tab, which opens.
    let result = rig.app.post.results[0].key();
    assert_eq!((rig.app.tab, rig.items()), (Tab::Analysis, vec![vec![result]]));
    assert!(rig.row(result).1.starts_with("Order 2"), "{}", rig.row(result).1);

    // Left with Escape, nothing is made.
    rig.act(Action::DeriveDialog(key.into()));
    assert!(rig.app.post.last.derive.is_some());
    rig.key(egui::Key::Escape);
    assert!(rig.app.post.last.derive.is_none() && rig.app.post.results.len() == 1);
}

#[test]
fn what_is_ticked_is_on_the_page_that_is_open() {
    let Some(mut rig) = Rig::new("tick") else { return };
    let (a, b) = (rig.series(0), rig.series(1));
    rig.click(rig.row(a).0.center());
    assert_eq!(rig.items(), [vec![a]]);
    assert!(rig.app.pane.model.is_empty(), "the plots over time are others");
    let first = rig.active();
    rig.click(rig.app.analysis.last.bar.add.center());
    assert_ne!(rig.active(), first);
    assert!(rig.items().is_empty());
    rig.click(rig.row(b).0.center());
    rig.click(rig.row(a).0.center());
    assert_eq!(rig.items(), [vec![b], vec![a]], "one can be on several");
    rig.click(rig.row(a).0.center());
    assert_eq!(rig.items(), [vec![b]]);
    rig.act(Action::RemoveAll);
    assert!(rig.items().is_empty());
    rig.click(rig.tab(first));
    assert_eq!(rig.items(), [vec![a]]);
    // A result is only ticked here: elsewhere there is no axis for it.
    let count = rig.run(a, "analysis/count");
    rig.act(Action::ShowTab(Tab::TimeSeries));
    rig.click(rig.row(count).0.center());
    rig.click(rig.row(b).0.center());
    assert!(!rig.app.pane.model.contains(count) && rig.app.pane.model.contains(b));
    // Closed, a file is on no page.
    rig.act(Action::ShowTab(Tab::Analysis));
    rig.act(Action::CloseFile(rig.file));
    assert!(rig.items().is_empty());
}

#[test]
fn a_plot_is_dropped_beside_another_on_it_or_on_a_tab() {
    let Some(mut rig) = Rig::new("drop") else { return };
    let (a, b, c) = (rig.series(0), rig.series(1), rig.series(2));
    let from = |rig: &Rig, key| rig.row(key).0.right_center() + Vec2::new(40.0, 0.0);
    let start = from(&rig, a);
    rig.drag(start, rig.app.analysis.last.area.center());
    assert_eq!(rig.items(), [vec![a]]);
    // At its right side: beside it, half as wide.
    let whole = rig.rect(a);
    let start = from(&rig, b);
    rig.drag_to(start, whole.right_center() - Vec2::new(40.0, 0.0));
    let aim = rig.app.analysis.hand.aim.clone().expect("somewhere to drop it");
    assert_eq!((aim.place, aim.refused), (Place::Beside(rig.item_of(a), Side::Right), None));
    rig.button(whole.right_center() - Vec2::new(40.0, 0.0), PointerButton::Primary, false);
    rig.settle();
    assert_eq!(rig.items(), [vec![a], vec![b]]);
    let (left, right) = (rig.rect(a), rig.rect(b));
    assert!((left.width() - right.width()).abs() < 2.0 && left.right() < right.left());
    assert_eq!((left.top(), left.height()), (right.top(), right.height()));
    // At the bottom of that: the right half is split.
    let start = from(&rig, c);
    rig.drag(start, right.center_bottom() - Vec2::new(0.0, 60.0));
    assert!(rig.rect(c).top() > rig.rect(b).bottom() - 1.0);
    assert_eq!(rig.rect(c).left(), rig.rect(b).left());
    assert_eq!(rig.rect(a), left);
    // At the edge of the page: beside everything. By its header a plot is moved.
    let area = rig.app.analysis.last.area;
    rig.drag(rig.header(a), area.center_bottom() - Vec2::new(200.0, 4.0));
    assert_eq!(rig.items(), [vec![b], vec![c], vec![a]]);
    assert!((rig.rect(a).width() - area.width()).abs() < 1.0);
    // Two that are over the same are on one x axis; what is not, has one of its own.
    rig.drag(rig.header(c), rig.rect(b).center());
    assert_eq!(rig.items(), [vec![b, c], vec![a]]);
    let id = rig.item_of(b);
    assert_eq!(rig.app.analysis.pages.item(id).unwrap().x_mode, GroupMode::Same);
    let count = rig.run(a, "analysis/count");
    rig.drag(rig.header(count), rig.rect(b).center());
    let item = rig.app.analysis.pages.item(id).unwrap().clone();
    assert_eq!((item.members.len(), item.x_mode), (3, GroupMode::Separate));
    assert_eq!(rows_of(&rig.app, &item).len(), 3, "a band for each");

    // On the name of a tab it goes there; held there, that opens.
    let first = rig.active();
    rig.page(Act::Add);
    let second = rig.active();
    rig.page(Act::Open(first));
    rig.drag(rig.header(a), rig.tab(second));
    assert_eq!(rig.active(), first);
    assert_eq!(rig.items().len(), 1);
    assert!(rig.app.analysis.pages.page(second).unwrap().contains(a));
    let to = rig.tab(second);
    rig.drag_to(rig.header(b), to);
    rig.time += 0.7;
    rig.frames(3);
    assert_eq!(rig.active(), second, "it opened under what is held");
    let at = rig.rect(a).center_top() + Vec2::new(0.0, 40.0);
    rig.frame_with(vec![Event::PointerMoved(at)], Modifiers::NONE);
    rig.frame();
    rig.button(at, PointerButton::Primary, false);
    rig.settle();
    assert_eq!(rig.items(), [vec![b, c, count], vec![a]]);
    assert!(rig.app.analysis.pages.page(first).unwrap().root.is_none());
    // Dropped where it is, or let go with Escape, nothing changes.
    let before = rig.items();
    rig.drag(rig.header(a), rig.rect(a).center());
    assert_eq!(rig.items(), before);
    rig.drag_to(rig.header(a), rig.rect(b).center());
    rig.key(egui::Key::Escape);
    rig.button(rig.rect(b).center(), PointerButton::Primary, false);
    rig.settle();
    assert_eq!(rig.items(), before);
}

#[test]
fn a_page_is_divided_by_hand_and_evened_out() {
    let Some(mut rig) = Rig::new("divide") else { return };
    let (a, b) = (rig.series(0), rig.series(1));
    let page = rig.active();
    rig.page(Act::Put(Dragged::Series(a), page, Place::Anywhere));
    let place = Place::Beside(rig.item_of(a), Side::Right);
    rig.page(Act::Put(Dragged::Series(b), page, place));
    let even = rig.rect(a).width();
    let divider = rig.app.analysis.last.dividers[0].rect.center();
    rig.drag(divider, divider + Vec2::new(60.0, 0.0));
    assert!((rig.rect(a).width() - even - 60.0).abs() < 3.0, "{even}, then {:?}", rig.rect(a));
    // Not further than there is room for a plot.
    let divider = rig.app.analysis.last.dividers[0].rect.center();
    rig.drag(divider, divider + Vec2::new(2000.0, 0.0));
    assert!(rig.rect(b).width() >= 219.0, "{}", rig.rect(b).width());
    rig.click(rig.app.analysis.last.bar.equalize.center());
    assert!((rig.rect(a).width() - even).abs() < 2.0);
}

#[test]
fn tabs_are_named_moved_and_closed() {
    let Some(mut rig) = Rig::new("tabs") else { return };
    let first = rig.active();
    rig.double_click(rig.tab(first));
    assert!(rig.app.analysis.last.bar.field.is_some());
    rig.frame_with(vec![Event::Text("Vibration".to_owned())], Modifiers::NONE);
    rig.key(egui::Key::Enter);
    let name = |rig: &Rig, id| rig.app.analysis.pages.page(id).unwrap().name.clone();
    assert_eq!(name(&rig, first), "Vibration");
    rig.double_click(rig.tab(first));
    rig.frame_with(vec![Event::Text("Nothing".to_owned())], Modifiers::NONE);
    rig.key(egui::Key::Escape);
    assert_eq!(name(&rig, first), "Vibration");
    rig.click(rig.app.analysis.last.bar.add.center());
    let second = rig.active();
    let order = |rig: &Rig| -> Vec<PageId> {
        rig.app.analysis.pages.all.iter().map(|page| page.id).collect()
    };
    assert_eq!(order(&rig), [first, second]);
    let (from, to) = (rig.tab(second), rig.tab(first) - Vec2::new(40.0, 0.0));
    rig.drag(from, to);
    assert_eq!(order(&rig), [second, first]);
    rig.click_right(rig.tab(first));
    let rename = rig.menu("Rename");
    rig.click(rename);
    assert!(rig.app.analysis.last.bar.field.is_some());
    rig.key(egui::Key::Escape);
    // Its × takes it away with its plots; one is always left.
    rig.act(Action::Plot(rig.series(0)));
    let close = |rig: &Rig| {
        let mut tabs = rig.app.analysis.last.bar.tabs.iter();
        tabs.find(|(id, ..)| *id == rig.active()).unwrap().2.center()
    };
    let at = close(&rig);
    rig.click(at);
    assert_eq!(order(&rig), [first]);
    rig.act(Action::Plot(rig.series(0)));
    let at = close(&rig);
    rig.click(at);
    assert_eq!(rig.app.analysis.pages.all.len(), 1);
    assert!(rig.items().is_empty());
}

#[test]
fn many_tabs_are_scrolled_through() {
    let Some(mut rig) = Rig::new("many tabs") else { return };
    let first = rig.active();
    for _ in 0..20 {
        rig.app.act(Action::Page(Act::Add));
    }
    rig.settle();
    let seen = |rig: &Rig, id| {
        let tabs = &rig.app.analysis.last.bar.tabs;
        tabs.iter().any(|(of, rect, _)| *of == id && rect.width() > 80.0)
    };
    let last = rig.active();
    assert!(seen(&rig, last) && !seen(&rig, first), "the one that is open is in sight");
    let bar = &rig.app.analysis.last.bar;
    assert!(bar.tabs.iter().all(|(_, rect, _)| rect.right() <= bar.add.left() + 1.0));
    assert!(bar.add.right() <= bar.fit.left(), "{bar:?}");
    rig.page(Act::Open(first));
    assert!(seen(&rig, first) && !seen(&rig, last));
}

#[test]
fn plots_over_the_same_are_zoomed_together_while_they_are_linked() {
    let Some(mut rig) = Rig::new("linked") else { return };
    let (a, b) = (rig.series(0), rig.series(1));
    rig.act(Action::PlotAll(vec![a, b]));
    let count = rig.run(a, "analysis/count");
    let (whole, bins) = (rig.view(a), rig.view(count));
    let handle = rig.app.handle_of(rig.file).unwrap();
    let time = handle.time_of(a.series).unwrap().to_vec();
    assert_eq!([whole[0], whole[1]], [time[0], time[time.len() - 1]]);
    let of = rig.app.result(count.file).unwrap().analysis().unwrap().clone();
    let post::Shape::Bins { edges } = &of.shape else { panic!("{of:?}") };
    assert!((bins[0] - edges[0]).abs() < 1e-9 && (bins[1] - edges[4]).abs() < 1e-9, "{bins:?}");
    assert!(same(whole, rig.view(b)));
    rig.zoom(rig.pane(a).center());
    let zoomed = rig.view(a);
    assert!(zoomed[1] - zoomed[0] < 0.9 * (whole[1] - whole[0]), "{zoomed:?} of {whole:?}");
    assert!(same(zoomed, rig.view(b)) && same(bins, rig.view(count)), "one over values is not");
    // Unlinked each goes on from where it is, by itself.
    rig.click(rig.app.analysis.last.bar.linked.center());
    assert!(same(zoomed, rig.view(a)) && same(zoomed, rig.view(b)));
    rig.double_click(rig.pane(b).center());
    assert!(same(whole, rig.view(b)) && same(zoomed, rig.view(a)));
    // And linked again all show one window.
    rig.click(rig.app.analysis.last.bar.linked.center());
    assert!(same(rig.view(a), rig.view(b)));
    rig.click(rig.app.analysis.last.bar.fit.center());
    assert!(same(whole, rig.view(a)) && same(whole, rig.view(b)));
    // The plots over time are not moved by them, nor these by those.
    assert!(rig.app.pane.window().is_none_or(|w| w[1] - w[0] >= whole[1] - whole[0]));
}

#[test]
fn a_group_has_its_axes_as_they_are_asked_for() {
    let Some(mut rig) = Rig::new("group") else { return };
    let (a, b) = (rig.series(0), rig.series(1));
    let (p, q) = (rig.run(a, "analysis/count"), rig.run(a, "analysis/histogram"));
    let other = rig.run(b, "analysis/count");
    let grid = rig.run(a, "analysis/spectrogram");
    rig.act(Action::RemoveAll);
    rig.act(Action::PlotGroup(vec![p, q], GroupMode::Same));
    let id = rig.item_of(p);
    let bands = |rig: &Rig| rows_of(&rig.app, rig.app.analysis.pages.item(id).unwrap()).len();
    assert_eq!(bands(&rig), 1);
    let modes = |rig: &Rig| {
        let item = rig.app.analysis.pages.item(id).unwrap();
        (item.mode, item.x_mode)
    };
    // Each with an x of its own needs a band of its own.
    rig.page(Act::XMode(id, GroupMode::Separate));
    assert_eq!((modes(&rig), bands(&rig)), ((GroupMode::Separate, GroupMode::Separate), 2));
    rig.act(Action::SetMode(id, GroupMode::Same));
    assert_eq!((modes(&rig), bands(&rig)), ((GroupMode::Same, GroupMode::Same), 1));
    // What is over values in another unit is on no common axis with them.
    assert_ne!(rig.app.unit_of(a), rig.app.unit_of(b));
    rig.act(Action::RemoveAll);
    rig.act(Action::PlotGroup(vec![p, other], GroupMode::Same));
    let apart = rig.app.analysis.pages.item(rig.item_of(other)).unwrap();
    assert_eq!((apart.members.len(), apart.x_mode), (2, GroupMode::Separate));
    rig.act(Action::RemoveAll);
    rig.act(Action::PlotGroup(vec![p, q], GroupMode::Same));
    let id = rig.item_of(p);
    let modes = |rig: &Rig| rig.app.analysis.pages.item(id).unwrap().x_mode;
    // A heat map has a band in any case.
    let page = rig.active();
    rig.page(Act::Put(Dragged::Series(grid), page, Place::Join(id)));
    assert_eq!(modes(&rig), GroupMode::Separate, "it is over time, they are over values");
    rig.act(Action::Ungroup(id));
    assert_eq!(rig.items().len(), 3);
    // A logarithmic axis is one of the plot's own.
    let spectrum = rig.run(a, "analysis/spectrum");
    let log = |rig: &Rig, key, axis| {
        let f = rig.app.analysis.figure(rig.row_of(key)).unwrap();
        f.get_bool(axis).unwrap_or_default()
    };
    let was = log(&rig, spectrum, "xLog");
    let id = rig.item_of(spectrum);
    rig.page(Act::Log(id, 0, !was));
    assert_eq!(log(&rig, spectrum, "xLog"), !was);
    assert!(!log(&rig, p, "xLog"));
    let v = rig.view(spectrum);
    assert!(v[0].is_finite() && v[1] > v[0]);
}

#[test]
fn plots_over_different_things_can_be_in_one_window() {
    let Some(mut rig) = Rig::new("shared x") else { return };
    let a = rig.series(0);
    let (count, spectrum) = (rig.run(a, "analysis/count"), rig.run(a, "analysis/spectrum"));
    let peaks = rig.run(a, "highlights/extremes");
    rig.act(Action::RemoveAll);
    rig.act(Action::PlotGroup(vec![a, count, spectrum], GroupMode::Shared));
    let id = rig.item_of(a);
    let x_mode = |rig: &Rig| rig.app.analysis.pages.item(id).unwrap().x_mode;
    assert_eq!(x_mode(&rig), GroupMode::Separate, "they are over nothing in common");
    // Out of three bands into one window, in which each has its own x axis.
    rig.act(Action::SetMode(id, GroupMode::Shared));
    rig.page(Act::XMode(id, GroupMode::Shared));
    assert_eq!((x_mode(&rig), rig.app.analysis.last.rows().count()), (GroupMode::Shared, 1));
    let row = rig.row_of(a);
    let lines = |rig: &Rig| -> Vec<(bool, [f64; 2])> {
        let scene = rig.app.analysis.scene(row).expect("drawn");
        let drawn = scene.lines.iter().filter(|l| !l.casing);
        drawn.map(|l| (l.own_x, [l.x_low, l.x_high])).collect()
    };
    let whole = lines(&rig);
    assert!(whole.len() == 3 && whole.iter().all(|(own, _)| *own), "{whole:?}");
    let names = |rig: &Rig| -> Vec<String> {
        let f = rig.app.analysis.figure(row).unwrap();
        (0..3).map(|line| f.line_text(line, "xAxisLabel").unwrap()).collect()
    };
    assert_eq!(names(&rig)[0], "Time");
    assert_eq!(names(&rig)[2], "Frequency [Hz]");
    // A highlight stays on what it was found in, on the axes of that.
    let found = rig.app.result(peaks.file).unwrap().highlights().to_vec();
    let scene = rig.app.analysis.scene(row).unwrap();
    let marked = |x: f64| {
        let [low, high] = whole[0].1;
        let at = scene.area.x + (x - low) / (high - low) * scene.area.width;
        let mut over = scene.over.iter().filter(|m| m.kind == plotcore::MarkKind::Marker);
        over.any(|m| (m.x0 - at).abs() < 1.0)
    };
    assert!(!found.is_empty());
    for h in found.iter().filter(|h| h.x.is_some()) {
        let Some(Span::At(x)) = h.x else { panic!("{h:?}") };
        assert!(marked(x), "{h:?} is not at its time");
    }
    // Moved together: the same share of each is seen, and nothing else goes along.
    let alone = rig.run(a, "analysis/histogram");
    let (before, whole) = (rig.view(alone), lines(&rig));
    rig.zoom(rig.pane(a).center());
    let zoomed = lines(&rig);
    let share = |i: usize| {
        let ([a, b], [c, d]) = (whole[i].1, zoomed[i].1);
        [(c - a) / (b - a), (d - a) / (b - a)]
    };
    assert!(share(0)[1] - share(0)[0] < 0.9, "{zoomed:?} of {whole:?}");
    for i in [1, 2] {
        let off = (share(i)[0] - share(0)[0]).abs() + (share(i)[1] - share(0)[1]).abs();
        assert!(off < 1e-6, "{:?} is not {:?}", share(i), share(0));
    }
    assert!(same(before, rig.view(alone)));
    rig.double_click(rig.pane(a).center());
    for (now, was) in lines(&rig).iter().zip(&whole) {
        assert!((now.1[0] - was.1[0]).abs() < 1e-6 && (now.1[1] - was.1[1]).abs() < 1e-6);
    }
    // Each says what it is at where the pointer is, and the nearest where that is on its axis.
    rig.act(Action::MultiCursor(true));
    let pane = rig.pane(a);
    rig.hover(pane.center());
    let said = rig.app.analysis.last.cursors.clone();
    let here = said.iter().find(|s| s.row == row).expect("a cursor");
    let says: usize = here.boxes.iter().map(|b| b.lines.len()).sum();
    assert_eq!(says, 3, "{here:?}");
    let (at, [low, high]) = (
        here.at.x,
        lines(&rig)[[a, count, spectrum].iter().position(|k| *k == here.key).unwrap()].1,
    );
    let x = low + f64::from((at - pane.left()) / pane.width()) * (high - low);
    assert!((x - here.x).abs() < 0.01 * (high - low), "{} is at {x}", here.x);
    // With a band each there is no window to be in together.
    rig.act(Action::SetMode(id, GroupMode::Separate));
    assert_eq!((x_mode(&rig), rig.app.analysis.last.rows().count()), (GroupMode::Same, 3 + 1));
}

/// The attributes of the images in an SVG that say where they are: x, y, width and height.
fn images(svg: &str) -> Vec<[f32; 4]> {
    let one = |tag: &str| {
        ["x", "y", "width", "height"].map(|name| {
            let from = tag.find(&format!(" {name}=\"")).expect(name) + name.len() + 3;
            tag[from..].split('"').next().unwrap().parse().expect("a number")
        })
    };
    svg.split("<image").skip(1).map(one).collect()
}

#[test]
fn a_page_is_a_picture_with_its_plots_where_they_are() {
    let Some(mut rig) = Rig::new("export") else { return };
    let a = rig.series(0);
    rig.act(Action::Plot(a));
    let count = rig.run(a, "analysis/count");
    let grid = rig.run(a, "analysis/spectrogram");
    // The heat map at the right of the two others, one below the other.
    let page = rig.active();
    let id = rig.item_of(a);
    rig.page(Act::Put(Dragged::Series(count), page, Place::Beside(id, Side::Bottom)));
    rig.page(Act::Put(Dragged::Series(grid), page, Place::Edge(Side::Right)));
    rig.page(Act::Rename(page, "Vibration: front".into()));
    let area = rig.app.analysis.last.area;
    let cell = rig.rect(grid);
    // Copied as it is shown.
    rig.app.export.board = std::sync::Arc::new(std::sync::Mutex::new(Board::Own(None)));
    rig.act(Action::CopyAll);
    let board = rig.app.export.board.clone();
    let Board::Own(Some((size, _))) = &*board.lock().unwrap() else { panic!("no copy") };
    assert_eq!(size.map(|side| side as f32), [area.width(), area.height()].map(f32::round));
    // Saved as shapes: the heat map alone is an image, and where it is on the page.
    let file = rig.folder.join("page.svg");
    rig.app.export.answer = Some(Some(file.clone()));
    rig.act(Action::SaveAll);
    let svg = std::fs::read_to_string(&file).unwrap();
    let there = images(&svg);
    assert_eq!(there.len(), 1);
    let [x, y, w, h] = there[0];
    let image = Rect::from_min_size(area.min + Vec2::new(x, y), Vec2::new(w, h));
    assert!(cell.expand(4.0).contains_rect(image), "{image:?} is not in {cell:?}");
    assert!(image.width() > 0.5 * cell.width() && image.height() > 0.5 * cell.height());
    // One plot alone has all of its picture.
    let file = rig.folder.join("plot.svg");
    rig.app.export.answer = Some(Some(file.clone()));
    rig.act(Action::SavePlot(rig.item_of(grid)));
    let alone = images(&std::fs::read_to_string(&file).unwrap())[0];
    assert!(alone[0] < 100.0 && alone[1] < 60.0, "{alone:?}");
    // The window has all of the tab, too, as one file or as one for each.
    rig.act(Action::ExportAll);
    let window = rig.app.export.window.as_mut().expect("the Export window");
    assert_eq!((window.page(0).plots, window.page(0).name.as_str()), (0..3, "Vibration: front"));
    window.choices.each = true;
    assert_eq!(window.page(2).plots, 2..3);
}

#[test]
fn a_plot_says_what_made_it_and_of_which_times() {
    let Some(mut rig) = Rig::new("caption") else { return };
    let a = rig.series(0);
    rig.act(Action::Plot(a));
    assert!(rig.app.analysis.last.captions.is_empty(), "nothing made what a file has");
    let order = Order {
        settings: [("bins".to_owned(), json!(8))].into(),
        range: Range::Window,
        ..Order::new(a, "analysis/count")
    };
    rig.act(Action::ShowTab(Tab::TimeSeries));
    rig.act(Action::Plot(a));
    // Of all there is while the plots over time show that, and of what they are zoomed to.
    let pane = rig.app.pane.last.rows().next().unwrap().pane.unwrap();
    rig.zoom(pane.center());
    rig.act(Action::AddOrder(order));
    let result = rig.app.post.results[0].key();
    let says = rig.caption(result).to_owned();
    assert!(says.starts_with("Count (bins = 8, ") && says.contains(" – "), "{says}");
    // A click on it selects the result, whose settings are at the right.
    let row = rig.row_of(result);
    let at = rig.app.analysis.last.captions.iter().find(|c| c.0 == row).unwrap().2;
    rig.click(at.left_center() + Vec2::new(10.0, 0.0));
    assert_eq!(rig.app.selection, Selection::Series(result));
}

#[test]
fn a_histogram_says_its_bin_and_a_heat_map_its_cell() {
    let Some(mut rig) = Rig::new("say") else { return };
    let a = rig.series(0);
    let count = rig.run(a, "analysis/count");
    rig.hover(rig.pane(count).center() - Vec2::new(3.0, 0.0));
    let said = rig.app.analysis.last.cursors.clone();
    assert_eq!(said.len(), 1);
    assert!(said[0].time.lines[0].text.contains(" – "), "{:?}", said[0]);
    rig.act(Action::RemoveAll);
    let grid = rig.run(a, "analysis/spectrogram");
    rig.hover(rig.pane(grid).center());
    let said = rig.app.analysis.last.cursors.clone();
    assert_eq!(said.len(), 1);
    assert!(said[0].boxes[0].lines[0].text.contains(": "), "{:?}", said[0]);
    // With Multi Cursor those over the same say what they are at there.
    rig.act(Action::RemoveAll);
    let b = rig.series(1);
    rig.act(Action::PlotAll(vec![a, b]));
    rig.act(Action::MultiCursor(false));
    rig.hover(rig.pane(a).center());
    assert_eq!(rig.app.analysis.last.cursors.len(), 1);
    rig.act(Action::MultiCursor(true));
    rig.hover(rig.pane(a).center() + Vec2::new(1.0, 0.0));
    assert_eq!(rig.app.analysis.last.cursors.len(), 2);
}

#[test]
fn only_what_is_seen_somewhere_is_made() {
    let Some(mut rig) = Rig::new("wanted") else { return };
    let a = rig.series(0);
    let count = rig.run(a, "analysis/count");
    let runs = |rig: &Rig| rig.app.post.counted().scripts;
    rig.act(Action::Unplot(count));
    rig.act(Action::Select(Selection::Series(a)));
    let before = runs(&rig);
    rig.act(Action::SetResult(count.file, Some(("bins".to_owned(), json!(6)))));
    assert_eq!(runs(&rig), before, "it is on no page");
    rig.act(Action::Plot(count));
    assert_eq!(runs(&rig), before + 1);
    assert!(rig.caption(count).contains("bins = 6"));
}
