//! The Analysis tab, driven through egui headless: what opens under a series, the lists of
//! scripts, pages that are split, grouped and moved between tabs, plots that are zoomed together, and
//! what they say under the pointer.
//!
//! The scripts are run by a real Python with numpy: the one `MULTI_VIEWER_PYTHON` names, else the
//! platform's usual one. Without either these tests are skipped, and say so.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{Color32, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use multi_viewer::ai::AiSettings;
use multi_viewer::analysis::layout::{PageId, Place, Side};
use multi_viewer::analysis::pane::rows_of;
use multi_viewer::analysis::Act;
use multi_viewer::app::{Action, App, Selection, SeriesData};
use multi_viewer::channels::{By, Dimension};
use multi_viewer::export::Board;
use multi_viewer::figure::RowId;
use multi_viewer::files::{FileId, SeriesKey, Status};
use multi_viewer::i18n::{Lang, Pick};
use multi_viewer::layout::{Arrangement, Dragged, GroupMode, ItemId};
use multi_viewer::post::place::Spot;
use multi_viewer::post::{self, Order, PostSettings, Range, ScriptKind, Span};
use multi_viewer::settings::{Settings, Theme};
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
            std::fs::create_dir_all(folder.join(kind.folder()).join(post::STANDARD_TOOLS)).unwrap();
        }
        for (name, text) in post::STANDARD.iter().chain(&[("analysis/count.py", COUNT)]) {
            std::fs::write(folder.join(name), text).unwrap();
        }
        let mut app = App::new();
        app.tree.view.open(By::One(Dimension::File));
        let post =
            PostSettings { python, folder: folder.display().to_string(), ..Default::default() };
        // Nor is anything read that the AI wrote for the person at this computer.
        let ai = AiSettings {
            folder: folder.join("llm").display().to_string(),
            ..AiSettings::default()
        };
        app.set_settings(Settings { post, ai, ..Settings::default() });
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

    /// What the next frame draws.
    fn shapes(&mut self) -> Vec<egui::epaint::ClippedShape> {
        self.time += 1.0 / 60.0;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0))),
            time: Some(self.time),
            ..RawInput::default()
        };
        let app = &mut self.app;
        let mut output = self.ctx.run_ui(input, |ui| app.draw(ui));
        let shapes = std::mem::take(&mut output.shapes);
        output.drop_without_applying_deltas();
        shapes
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

    /// Where what is said of a series is, with the pointer on its row.
    fn tip(&self, key: SeriesKey) -> Option<Rect> {
        let id = egui::Tooltip::tooltip_id(multi_viewer::tree::row_id(key.into()), 0);
        self.ctx.memory(|m| m.area_rect(id))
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
        // Where nothing is on it: before the first button.
        Pos2::new(it.export.left() - 12.0, it.header.center().y)
    }

    fn arranged(&self, key: SeriesKey) -> Arrangement {
        self.app.analysis.pages.item(self.item_of(key)).expect("a plot of it").arrangement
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

    /// What the name of a series in a legend says of the script that made it.
    fn made_by(&self, key: SeriesKey) -> String {
        let name = self.app.legend(key);
        let mut of_scripts = name.of_scripts();
        let (says, kind) = of_scripts.next().expect("a script made it");
        assert_eq!(kind, ScriptKind::Analysis);
        says.to_owned()
    }

    /// Zoom to a rectangle, which is drawn with the right button.
    fn zoom_to(&mut self, from: Pos2, to: Pos2) {
        self.hover(from);
        self.button(from, PointerButton::Secondary, true);
        for i in 1..=6 {
            let at = from + (to - from) * i as f32 / 6.0;
            self.frame_with(vec![Event::PointerMoved(at)], Modifiers::NONE);
        }
        self.button(to, PointerButton::Secondary, false);
        self.settle();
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
fn what_can_be_made_of_a_series_is_in_a_line_under_its_row() {
    let Some(mut rig) = Rig::new("add") else { return };
    let key = rig.series(0);
    let (tick, _) = rig.row(key);
    let (next, _) = rig.row(rig.series(1));
    let at = tick.right_center() + Vec2::new(40.0, 0.0);
    rig.hover(at);
    rig.time += 1.0;
    rig.frames(2);
    assert!(rig.app.post.last.adds.is_empty(), "not for the pointer to be there");
    rig.click(at);
    assert_eq!(rig.app.selection, Selection::Series(key));
    let adds = rig.app.post.last.adds.clone();
    let kinds: Vec<ScriptKind> = adds.iter().map(|(kind, _)| *kind).collect();
    use ScriptKind::{Analysis, Highlight, TimeSeries};
    assert_eq!(kinds, [TimeSeries, Analysis, Highlight]);
    // Side by side right below it, one level further in than it is; what follows is moved down.
    assert!(adds[0].1.top() >= tick.bottom() && adds[0].1.left() > tick.left());
    assert!(adds[0].1.left() < tick.left() + 24.0, "{adds:?} of {tick:?}");
    let tall = adds[0].1.height();
    assert!(adds.iter().all(|(_, rect)| rect.y_range() == adds[0].1.y_range()), "{adds:?}");
    assert_eq!(rig.row(key).0, tick);
    assert_eq!(rig.row(rig.series(1)).0, next.translate(Vec2::new(0.0, tall)));
    // What is said of the series is above it, and hides nothing of that.
    let row = post_row(&rig, key);
    rig.time += 1.0;
    rig.frames(3);
    let tip = rig.tip(key).expect("a tooltip");
    assert!(tip.bottom() <= row.top() && tip.height() > 40.0, "{tip:?} of {row:?}");

    // A click on one lists the scripts of its category alone, those in a folder below that.
    rig.click(adds[1].1.center());
    let folder = rig.app.post.last.items.iter().find(|(name, _)| name == "Standard Tools");
    rig.click(folder.expect("a folder").1.center());
    let items: Vec<String> = rig.app.post.last.items.iter().map(|(name, _)| name.clone()).collect();
    assert!(items.contains(&"Count".to_owned()) && items.contains(&"Spectrum".to_owned()));
    assert!(!items.contains(&"Clean".to_owned()) && !items.contains(&"Peaks".to_owned()));
    let count = rig.app.post.last.items.iter().find(|(name, _)| name == "Count").unwrap().1;
    rig.click(count.center());
    let result = rig.app.post.results.last().expect("a result").key();
    assert_eq!(rig.items(), [vec![result]]);
    assert_eq!(rig.made_by(result), "Count");
    assert_eq!(rig.app.post.last.adds.len(), 3, "the series is still the one that is selected");

    // Of what an analysis made no time series are made.
    let (tick, name) = rig.row(result);
    assert!(name.starts_with("Count"), "{name}");
    rig.click(tick.right_center() + Vec2::new(40.0, 0.0));
    rig.time += 1.0;
    rig.frames(2);
    let kinds = |rig: &Rig| -> Vec<ScriptKind> {
        rig.app.post.last.adds.iter().map(|(kind, _)| *kind).collect()
    };
    assert_eq!(kinds(&rig), [Analysis, Highlight]);
    // In the other tabs is what these show, and nothing of an analysis.
    for tab in [Tab::TimeSeries, Tab::Geospatial] {
        rig.act(Action::ShowTab(tab));
        rig.act(Action::Select(Selection::Series(result)));
        rig.time += 1.0;
        rig.frames(2);
        assert_eq!(kinds(&rig), []);
        rig.act(Action::Select(Selection::Series(key)));
        assert_eq!(kinds(&rig), [TimeSeries, Highlight]);
    }
    rig.act(Action::Select(Selection::None));
    assert!(rig.app.post.last.adds.is_empty());
}

#[test]
fn what_is_clicked_in_the_list_stays_there() {
    let Some(mut rig) = Rig::new("stay") else { return };
    rig.act(Action::ShowTab(Tab::TimeSeries));
    let (a, b) = (rig.series(0), rig.series(1));
    let at = |rig: &Rig, key| rig.row(key).0.right_center() + Vec2::new(40.0, 0.0);
    let (first, second) = (at(&rig, a), at(&rig, b));
    let adds = |rig: &Rig| rig.app.post.last.adds.first().map(|(_, rect)| rect.center().y);
    rig.click(first);
    let tall = at(&rig, b).y - second.y;
    assert!(tall > 0.0);
    assert_eq!(adds(&rig), Some(first.y + tall));
    // The next one is further down by now. A click on it has what is under it there at once, and it
    // where it was before, as the one above has none any more.
    let there = at(&rig, b);
    rig.hover(there);
    for pressed in [true, false] {
        rig.button(there, PointerButton::Primary, pressed);
    }
    rig.frames(1);
    assert_eq!((at(&rig, a), at(&rig, b)), (first, second));
    assert_eq!((adds(&rig), rig.app.selection), (Some(second.y + tall), Selection::Series(b)));
    // It is not under the pointer any more, but a second click right after that is still for it, and
    // plots it. What is there by now has nothing of it.
    for pressed in [true, false] {
        rig.button(there, PointerButton::Primary, pressed);
    }
    rig.frames(2);
    assert_eq!(rig.app.selection, Selection::Series(b));
    assert!(rig.app.pane.model.contains(b) && !rig.app.pane.model.contains(a));
    assert_eq!(rig.app.pane.model.items.len(), 1);
    assert!(!egui::Popup::is_any_open(&rig.ctx), "nor is it one on what can be added");
    // A while later a click is for what is under the pointer.
    rig.click(first);
    rig.click(at(&rig, b));
    rig.time += 1.0;
    rig.frames(2);
    let c = rig.series(2);
    let under = at(&rig, c);
    rig.click(under);
    assert_eq!(rig.app.selection, Selection::Series(c));
    // It is the same back up.
    rig.click(first);
    assert_eq!((at(&rig, a), adds(&rig)), (first, Some(first.y + tall)));
}

#[test]
fn a_result_is_dragged_anywhere_in_the_list() {
    let Some(mut rig) = Rig::new("place") else { return };
    let (a, b) = (rig.series(0), rig.series(1));
    let [one, two, three] =
        ["analysis/count", "analysis/Standard Tools/spectrum", "timeseries/Standard Tools/clean"]
            .map(|s| rig.run(a, s));
    // The rows from the first series on: what is in them, and what is written there.
    let list = |rig: &Rig| {
        let rows = rig.app.tree.drawn.series.iter();
        rows.map(|(key, _, name)| (*key, name.clone())).collect::<Vec<_>>()
    };
    let order = |rig: &Rig| list(rig).into_iter().map(|(key, _)| key).collect::<Vec<_>>();
    assert_eq!(order(&rig)[..5], [a, one, two, three, b]);
    let row = |rig: &Rig, key: SeriesKey| post_row(rig, key);
    let away = Pos2::new(700.0, 880.0);

    // Before another, and after one.
    let (from, to) = (row(&rig, three).center(), row(&rig, one).center_top());
    rig.drag(from, to + Vec2::new(0.0, 3.0));
    rig.hover(away);
    assert_eq!(order(&rig)[..5], [a, three, one, two, b]);
    let (from, to) = (row(&rig, three).center(), row(&rig, one).center_bottom());
    rig.drag(from, to - Vec2::new(0.0, 3.0));
    rig.hover(away);
    assert_eq!(order(&rig)[..5], [a, one, three, two, b]);

    // Under another series: it says there what it is of, and is still made from that.
    let (from, to) = (row(&rig, one).center(), row(&rig, b).center());
    rig.drag_to(from, to);
    assert_eq!(rig.app.tree.carried.as_ref().and_then(|c| c.spot), Some(Spot::Into(b.into())));
    rig.button(to, PointerButton::Primary, false);
    rig.hover(away);
    assert_eq!(order(&rig)[..5], [a, three, two, b, one]);
    let name = |rig: &Rig, key| list(rig).into_iter().find(|(of, _)| *of == key).unwrap().1;
    let source = rig.app.info(a).unwrap().name.clone();
    assert!(name(&rig, one).starts_with(&format!("{source} › Count")), "{}", name(&rig, one));
    assert!(name(&rig, two).starts_with("Spectrum"));
    assert_eq!(rig.app.result(one.file).unwrap().source, a.into());
    // It was not plotted by that, nor taken off the page.
    assert_eq!(rig.items().len(), 3);

    // Under another result; but that not under it then, nor it under itself.
    let (from, to) = (row(&rig, two).center(), row(&rig, one).center());
    rig.drag(from, to);
    rig.hover(away);
    assert_eq!(order(&rig)[..5], [a, three, b, one, two]);
    let (from, to) = (row(&rig, one).center(), row(&rig, two).center());
    rig.drag_to(from, to);
    assert_eq!(rig.app.tree.carried.as_ref().unwrap().spot, None);
    rig.button(to, PointerButton::Primary, false);
    rig.hover(away);
    assert_eq!(order(&rig)[..5], [a, three, b, one, two]);

    // Its menu has it back where it was made; and one whose place is gone is there by itself.
    rig.click_right(row(&rig, one).center());
    let menu = rig.app.tree.drawn.menu.clone();
    let back = menu.iter().find(|(name, _)| name == multi_viewer::tr!("tree-move-back")).unwrap().1;
    rig.click(back.center());
    rig.hover(away);
    assert_eq!(order(&rig)[..5], [a, three, one, two, b]);
    rig.act(Action::RemoveResult(one.file));
    assert_eq!(order(&rig)[..4], [a, three, two, b]);
    assert!(name(&rig, two).starts_with("Spectrum"));

    // Onto a plot it goes as ever.
    rig.act(Action::Toggle(three));
    let (from, onto) = (row(&rig, three).center(), rig.rect(two).center());
    rig.drag(from, onto);
    assert!(rig.items().contains(&vec![two, three]), "{:?}", rig.items());
}

/// All of the row of a series in the tree.
fn post_row(rig: &Rig, key: SeriesKey) -> Rect {
    let mut rows = rig.app.tree.drawn.rows.iter();
    rows.find(|(of, _)| *of == key.into()).expect("a row of the tree").1
}

/// Whatever is not of all the series has its times under that, to be moved or written.
#[test]
fn the_times_of_an_analysis_are_set_with_a_slider() {
    let Some(mut rig) = Rig::new("slider") else { return };
    let a = rig.series(0);
    let id = rig.run(a, "analysis/count").file;
    let time = rig.app.handle_of(a.file).unwrap().time_of(a.series).unwrap();
    let whole = [time.first().unwrap(), time.last().unwrap()];
    let long = whole[1] - whole[0];
    let fields = |rig: &Rig| -> Vec<(String, Rect)> {
        let all = rig.app.post.last.fields.iter();
        all.filter(|(name, _)| name.starts_with("range")).cloned().collect()
    };
    let field = |rig: &Rig, name: &str| {
        let all = fields(rig);
        all.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("{name} in {all:?}")).1
    };
    let range = |rig: &Rig| rig.app.result(id).unwrap().range;
    let counted = |rig: &Rig| -> f64 {
        let made = rig.app.result(id).unwrap().handle.clone().expect("it is made");
        made.series(SeriesId(0)).unwrap().to_f64().unwrap().iter().sum()
    };
    rig.app.post.open = Some(id);
    rig.settle();
    assert_eq!(fields(&rig).len(), 1, "nothing to set of all of it: {:?}", fields(&rig));

    // One of the times that the plots show has them there. Moved, they are its own.
    rig.act(Action::SetRange(id, Range::Window));
    let track = field(&rig, "range slider");
    assert!(field(&rig, "range").bottom() <= track.top(), "it is under the list");
    assert_eq!(fields(&rig).len(), 4);
    let to = track.left_center() + Vec2::new(track.width() / 4.0, 0.0);
    rig.drag_to(track.left_center() + Vec2::new(1.0, 0.0), to);
    assert_eq!(range(&rig), Range::Window, "nothing is made while it is held");
    rig.button(to, PointerButton::Primary, false);
    rig.settle();
    let Range::Times([from, end]) = range(&rig) else { panic!("{:?}", range(&rig)) };
    assert!((from - whole[0] - long / 4.0).abs() < long / 50.0, "{from} of {whole:?}");
    assert_eq!(end, whole[1]);
    assert!(from.to_string().len() < 8, "{from} is a round number");
    let share = counted(&rig) / time.len() as f64;
    assert!((share - 0.75).abs() < 0.03, "{share} of the samples are counted");

    // Written, as a clock too, and never past the other or what there is.
    let write = |rig: &mut Rig, name: &str, text: &str| {
        rig.click(field(rig, name).center());
        rig.frame_with(vec![Event::Text(text.to_owned())], Modifiers::NONE);
        rig.key(egui::Key::Enter);
        rig.settle();
        let Range::Times(times) = range(rig) else { panic!("{:?}", range(rig)) };
        times
    };
    let near = |[a, b]: [f64; 2], [c, d]: [f64; 2]| (a - c).abs() + (b - d).abs() < 1e-9;
    let half = ((whole[0] + long / 2.0) * 10.0).round() / 10.0;
    let is = write(&mut rig, "range to", &multi_viewer::text::time(half, false));
    assert!(near(is, [from, half]), "{is:?}");
    let is = write(&mut rig, "range from", "-1000");
    assert!(near(is, [whole[0], half]), "{is:?}");
    let is = write(&mut rig, "range from", "1000000");
    assert!(is[0] < half && half - is[0] < long / 100.0, "{is:?}");
    assert!(rig.made_by(rig.app.result(id).unwrap().key()).contains(" – "));

    // Chosen from the list it begins with what the plots show; and all of it has no slider.
    rig.act(Action::SetRange(id, Range::Whole));
    assert_eq!(fields(&rig).len(), 1);
    // Of a file it is all that its series are over, as they were moved.
    let file = post::MadeOf::File(a.file);
    assert_eq!(rig.app.extent_of(file), None, "it is read first");
    rig.settle();
    let was = rig.app.extent_of(file).unwrap();
    assert!(was[0] <= whole[0] && was[1] >= whole[1], "{was:?}");
    let moved = multi_viewer::app::Transform { shift: 2.0 * long, ..Default::default() };
    rig.act(Action::SetTransform(a, moved));
    rig.app.extent_of(file);
    rig.settle();
    assert_eq!(rig.app.extent_of(file).unwrap()[1], whole[1] + 2.0 * long);
    assert_eq!(rig.app.extent_of(a.into()), Some(whole), "its own times are what they were");
}

#[test]
fn detailed_post_processing_sets_everything_before_anything_is_made() {
    let Some(mut rig) = Rig::new("menu") else { return };
    rig.act(Action::ShowTab(Tab::TimeSeries));
    let key = rig.series(0);
    let (tick, _) = rig.row(key);
    rig.click_right(tick.right_center() + Vec2::new(40.0, 0.0));
    let open = rig.app.tree.drawn.menu.iter().find(|(name, _)| name == "Detailed Post Processing");
    let open = open.expect("an item of the menu").1.center();
    rig.click(open);
    let geom = rig.app.post.last.derive.clone().expect("the dialog");
    let script =
        |name: &str| geom.list.scripts.iter().find(|(key, _)| key == name).map(|(_, r)| *r);
    assert!(
        script("timeseries/Standard Tools/clean").is_some() && script("analysis/count").is_some()
    );
    assert!(
        script("kpi/Standard Tools/group_overview").is_none(),
        "it takes groups, and this is none"
    );
    // It is further down than the list is tall.
    rig.app.post.derive.as_mut().unwrap().browse.search = "count".into();
    rig.frames(2);
    let geom = rig.app.post.last.derive.clone().unwrap();
    let count = geom.list.scripts.iter().find(|(key, _)| key == "analysis/count").unwrap().1;
    rig.click(count.center());
    let geom = rig.app.post.last.derive.clone().unwrap();
    let names: Vec<&str> = geom.fields.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["bins", "range"]);
    let count = |rig: &Rig| rig.app.post.counted().scripts;
    let before = count(&rig);
    // Its search finds others, and the first of them is picked.
    rig.app.post.derive.as_mut().unwrap().browse.search.clear();
    rig.click(geom.list.search.center());
    rig.frame_with(vec![Event::Text("spectrum".to_owned())], Modifiers::NONE);
    rig.frames(3);
    let picked = rig.app.post.derive.as_ref().unwrap().browse.picked.clone();
    assert_eq!(picked.as_deref(), Some("analysis/Standard Tools/spectrum"));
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
    rig.act(Action::DeriveDialog(key.into(), None));
    assert!(rig.app.post.last.derive.is_some());
    rig.key(egui::Key::Escape);
    assert!(rig.app.post.last.derive.is_none() && rig.app.post.results.len() == 1);
}

#[test]
fn scripts_are_filtered_by_kind_and_picked_with_the_keys() {
    let Some(mut rig) = Rig::new("filter") else { return };
    use ScriptKind::{Analysis, Highlight, Kpi, TimeSeries};
    let key = rig.series(0);
    rig.act(Action::DeriveDialog(key.into(), None));
    let list = |rig: &Rig| rig.app.post.last.derive.clone().expect("the dialog").list;
    let kinds = |rig: &Rig| {
        let of = |key: &str| ScriptKind::of_folder(key.split('/').next().unwrap()).unwrap();
        let mut kinds: Vec<ScriptKind> = list(rig).scripts.iter().map(|(key, _)| of(key)).collect();
        kinds.dedup();
        kinds
    };
    let tag = |rig: &Rig, kind: ScriptKind| {
        list(rig).kinds.iter().find(|(of, ..)| *of == kind).map(|(_, r, _)| r.center()).unwrap()
    };
    assert!(kinds(&rig).starts_with(&[TimeSeries, Analysis]));
    // One kind, then another with it, and all of them again.
    rig.click(tag(&rig, Highlight));
    assert_eq!(kinds(&rig), [Highlight]);
    let picked = |rig: &Rig| rig.app.post.derive.as_ref().unwrap().browse.picked.clone().unwrap();
    assert!(picked(&rig).starts_with("highlights/"), "what is picked is one that is seen");
    rig.click(tag(&rig, TimeSeries));
    assert_eq!(kinds(&rig), [TimeSeries, Highlight]);
    rig.click(tag(&rig, TimeSeries));
    assert_eq!(kinds(&rig), [Highlight]);
    // A search is over what is left, and says that there is more of another kind.
    rig.click(list(&rig).search.center());
    rig.frame_with(vec![Event::Text("spectrum window".to_owned())], Modifiers::NONE);
    rig.frames(3);
    assert!(list(&rig).scripts.is_empty());
    rig.click(list(&rig).all.center());
    assert_eq!(list(&rig).scripts[0].0, "analysis/Standard Tools/spectrum");
    // Up and down go through the list from the search, and Enter takes what is picked.
    rig.click(tag(&rig, TimeSeries));
    rig.app.post.derive.as_mut().unwrap().browse.search.clear();
    rig.frames(2);
    let all: Vec<String> = list(&rig).scripts.into_iter().map(|(key, _)| key).collect();
    rig.app.post.derive.as_mut().unwrap().browse.pick(all[0].clone());
    rig.click(list(&rig).search.center());
    rig.key(egui::Key::ArrowDown);
    assert_eq!(picked(&rig), all[1]);
    rig.key(egui::Key::ArrowUp);
    assert_eq!(picked(&rig), all[0]);
    rig.key(egui::Key::Enter);
    rig.settle();
    assert!(rig.app.post.derive.is_none());
    assert_eq!(rig.app.post.results.last().expect("a result").script, all[0]);

    // From the line of a kind only that is listed at first, and in the KPIs tab only KPIs.
    rig.act(Action::DeriveDialog(key.into(), Some(Analysis)));
    assert_eq!(kinds(&rig), [Analysis]);
    rig.key(egui::Key::Escape);
    rig.act(Action::ShowTab(Tab::Kpi));
    rig.act(Action::DeriveDialog(key.into(), None));
    assert_eq!(rig.app.post.derive.as_ref().unwrap().browse.kinds, [Kpi]);
    // Of a file there is something of each kind: with several series of it all can be made.
    rig.key(egui::Key::Escape);
    rig.act(Action::DeriveDialog(multi_viewer::post::MadeOf::File(key.file), None));
    let can: Vec<ScriptKind> =
        list(&rig).kinds.iter().filter(|(.., can)| *can).map(|(kind, ..)| *kind).collect();
    assert_eq!(can, [TimeSeries, Analysis, Highlight, Kpi]);
}

#[test]
fn the_folders_of_scripts_are_closed_and_opened_in_both_dialogs() {
    use ScriptKind::{Analysis, TimeSeries};
    let Some(mut rig) = Rig::new("folders") else { return };
    let key = rig.series(0);
    rig.act(Action::DeriveDialog(key.into(), None));
    let list = |rig: &Rig| rig.app.post.last.derive.clone().expect("the dialog").list;
    let picked = |rig: &Rig| rig.app.post.derive.as_ref().unwrap().browse.picked.clone().unwrap();
    let there = |rig: &Rig, key: &str| list(rig).scripts.iter().any(|(of, _)| of == key);
    let folder = |rig: &Rig, kind: ScriptKind| {
        let folders = list(rig).folders;
        let of = folders.iter().find(|((of, path), _)| *of == kind && path == &["Standard Tools"]);
        of.unwrap_or_else(|| panic!("{folders:?}")).1.center()
    };
    let [clean, count, spectrum] =
        ["timeseries/Standard Tools/clean", "analysis/count", "analysis/Standard Tools/spectrum"];
    assert!(there(&rig, clean) && there(&rig, count) && there(&rig, spectrum));
    // The folder of one kind, and not that of the same name of another. It is in sight with this,
    // once the list is scrolled there.
    rig.app.post.derive.as_mut().unwrap().browse.pick(spectrum);
    rig.frames(20);
    let at = folder(&rig, Analysis);
    rig.click(at);
    assert!(there(&rig, clean) && there(&rig, count) && !there(&rig, spectrum));
    // The arrow keys go past what is in it.
    rig.app.post.derive.as_mut().unwrap().browse.pick(count);
    rig.click(list(&rig).search.center());
    rig.key(egui::Key::ArrowDown);
    assert!(there(&rig, &picked(&rig)) && picked(&rig) != count, "{}", picked(&rig));
    // A search finds what is in it all the same.
    rig.frame_with(vec![Event::Text("spectrum".to_owned())], Modifiers::NONE);
    rig.frames(3);
    assert!(there(&rig, spectrum));
    rig.app.post.derive.as_mut().unwrap().browse.search.clear();
    rig.frames(2);
    assert!(!there(&rig, spectrum));

    // It is closed in the other dialog too. What is picked there is seen, which opens it.
    rig.key(egui::Key::Escape);
    rig.act(Action::PostDialog);
    rig.settle();
    let listed = |rig: &Rig| rig.app.post.last.dialog.clone().expect("the dialog").list;
    let has = |rig: &Rig| listed(rig).scripts.iter().any(|(of, _)| of == spectrum);
    assert!(!listed(&rig).scripts.is_empty() && !has(&rig));
    rig.app.post.draft.as_mut().unwrap().browse.pick(spectrum);
    rig.frames(3);
    assert!(has(&rig));
    // And a click opens one again.
    rig.app.post.draft.as_mut().unwrap().browse.kinds = vec![TimeSeries];
    rig.frames(3);
    let of = |rig: &Rig| listed(rig).folders[0].1.center();
    let shows = |rig: &Rig| listed(rig).scripts.iter().any(|(key, _)| key == clean);
    assert!(shows(&rig));
    for open in [false, true] {
        let at = of(&rig);
        rig.click(at);
        assert_eq!(shows(&rig), open);
    }
}

#[test]
fn the_tree_of_scripts_is_gone_through_with_the_arrow_keys() {
    use egui::Key::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp, Enter};
    let Some(mut rig) = Rig::new("tree keys") else { return };
    let key = rig.series(0);
    rig.act(Action::DeriveDialog(key.into(), Some(ScriptKind::Analysis)));
    let list = |rig: &Rig| rig.app.post.last.derive.clone().expect("the dialog").list;
    let picked = |rig: &Rig| rig.app.post.derive.as_ref().unwrap().browse.picked.clone().unwrap();
    let keys = |rig: &Rig| rig.ctx.memory(|m| m.focused());
    let all = list(&rig).scripts;
    let within: Vec<_> =
        all.iter().filter(|(key, _)| key.starts_with("analysis/Standard Tools/")).collect();
    let [(first, _), (second, at), ..] = within[..] else { panic!("{all:?}") };
    rig.click(at.center());
    let on_second = keys(&rig);
    assert!(picked(&rig) == *second && on_second.is_some());
    // They go from line to line, and pick nothing by that.
    rig.key(ArrowUp);
    let on_first = keys(&rig);
    assert!(picked(&rig) == *second && on_first.is_some() && on_first != on_second);
    // To the left is the folder it is in, and that is closed by it. It has nothing around it.
    rig.key(ArrowLeft);
    let on_folder = keys(&rig);
    assert!(![None, on_first, on_second].contains(&on_folder));
    assert_eq!(list(&rig).scripts.len(), all.len());
    rig.key(ArrowLeft);
    assert_eq!(list(&rig).scripts.len(), all.len() - within.len());
    rig.key(ArrowLeft);
    assert_eq!((keys(&rig), picked(&rig)), (on_folder, second.clone()));
    // To the right it is opened, and gone into.
    rig.key(ArrowRight);
    assert_eq!((keys(&rig), list(&rig).scripts.len()), (on_folder, all.len()));
    rig.key(ArrowRight);
    assert_eq!(keys(&rig), on_first);
    rig.key(ArrowRight);
    assert_eq!(keys(&rig), on_first, "there is nothing in a script");
    rig.key(Enter);
    assert_eq!(picked(&rig), *first);
    assert!(rig.app.post.derive.is_some(), "it is only picked");
    rig.key(ArrowDown);
    assert_eq!((keys(&rig), picked(&rig)), (on_second, first.clone()));
    // A click beside it takes the keys away again.
    let field = rig.app.post.last.derive.clone().unwrap().source;
    rig.click(field.center());
    assert_eq!(keys(&rig), None);
}

#[test]
fn the_scripts_and_what_there_is_to_set_of_them_are_seen_in_the_options() {
    let Some(mut rig) = Rig::new("options") else { return };
    rig.act(Action::PostDialog);
    rig.settle();
    let dialog = |rig: &Rig| rig.app.post.last.dialog.clone().expect("the dialog");
    let pick = |rig: &mut Rig, key: &str| {
        let list = dialog(rig).list.scripts;
        let at = list.iter().find(|(of, _)| of == key).unwrap_or_else(|| panic!("{list:?}")).1;
        rig.click(at.center());
    };
    pick(&mut rig, "timeseries/Standard Tools/clean");
    let names = |rig: &Rig| -> Vec<String> {
        dialog(rig).options.iter().map(|(name, _)| name.clone()).collect()
    };
    assert_eq!(names(&rig)[..3], ["take_out", "lower", "upper"]);
    // None of it can be set: a click into a field is one beside it.
    let field = dialog(&rig).options[0].1;
    rig.click(field.center());
    rig.frame_with(vec![Event::Text("7".to_owned())], Modifiers::NONE);
    rig.frames(2);
    assert!(rig.ctx.memory(|m| m.focused()).is_none());
    // It has the same search as the other dialog, and the text of what is picked.
    rig.click(dialog(&rig).list.search.center());
    rig.frame_with(vec![Event::Text("spectrum window".to_owned())], Modifiers::NONE);
    rig.frames(3);
    assert_eq!(
        rig.app.post.draft.as_ref().unwrap().script(),
        "analysis/Standard Tools/spectrum.py"
    );
    assert!(names(&rig).ends_with(&["range".to_owned(), "alias".to_owned()]));
    rig.click(dialog(&rig).pages[1].center());
    let text = rig.app.post.draft.as_ref().unwrap().source.text().map(str::to_owned);
    assert!(text.unwrap().contains("def process"));
    // Of another folder only the files are known.
    let other = std::env::temp_dir().join(format!("multi-viewer other {}", std::process::id()));
    std::fs::create_dir_all(other.join("kpi")).unwrap();
    std::fs::write(other.join("kpi/two_words.py"), "").unwrap();
    let draft = rig.app.post.draft.as_mut().unwrap();
    draft.folder = other.display().to_string();
    draft.browse.search.clear();
    draft.page = multi_viewer::post::ui::Page::Options;
    rig.settle();
    assert_eq!(rig.app.post.draft.as_ref().unwrap().script(), "kpi/two_words.py");
    assert_eq!(names(&rig), [""; 0]);
    std::fs::remove_dir_all(&other).unwrap();
}

#[test]
fn what_is_ticked_is_on_the_page_that_is_open() {
    let Some(mut rig) = Rig::new("tick") else { return };
    let (a, b) = (rig.series(0), rig.series(1));
    rig.double_click(rig.row(a).0.center());
    assert_eq!(rig.items(), [vec![a]]);
    assert!(rig.app.pane.model.is_empty(), "the plots over time are others");
    let first = rig.active();
    rig.click(rig.app.analysis.last.bar.add.center());
    assert_ne!(rig.active(), first);
    assert!(rig.items().is_empty());
    rig.double_click(rig.row(b).0.center());
    rig.double_click(rig.row(a).0.center());
    assert_eq!(rig.items(), [vec![b], vec![a]], "one can be on several");
    rig.double_click(rig.row(a).0.center());
    assert_eq!(rig.items(), [vec![b]]);
    rig.act(Action::RemoveAll);
    assert!(rig.items().is_empty());
    rig.click(rig.tab(first));
    assert_eq!(rig.items(), [vec![a]]);
    // A result is only plotted here: elsewhere there is no axis for it.
    let count = rig.run(a, "analysis/count");
    rig.act(Action::ShowTab(Tab::TimeSeries));
    rig.double_click(rig.row(count).0.center());
    rig.double_click(rig.row(b).0.center());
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
    assert_eq!(rig.arranged(b), Arrangement::Stacked);
    let count = rig.run(a, "analysis/count");
    rig.drag(rig.header(count), rig.rect(b).center());
    let item = rig.app.analysis.pages.item(id).unwrap().clone();
    assert_eq!((item.members.len(), item.arrangement), (3, Arrangement::StackedOwnX));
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
fn a_click_moves_and_resizes_nothing() {
    let Some(mut rig) = Rig::new("click") else { return };
    let (a, b, c) = (rig.series(0), rig.series(1), rig.series(2));
    let d = rig.run(a, "analysis/count");
    rig.act(Action::RemoveAll);
    rig.act(Action::PlotGroup(vec![a, b], GroupMode::Same));
    let page = rig.active();
    rig.page(Act::Put(Dragged::Series(c), page, Place::Edge(Side::Right)));
    let place = Place::Beside(rig.item_of(c), Side::Bottom);
    rig.page(Act::Put(Dragged::Series(d), page, place));
    let (items, rects) = (rig.items(), [a, c, d].map(|key| rig.rect(key)));
    let still = |rig: &Rig, what: &str| {
        assert_eq!(rig.items(), items, "{what}");
        assert_eq!([a, c, d].map(|key| rig.rect(key)), rects, "{what}");
    };
    // Whatever is clicked of a header, at the edge of the page and at that of a plot.
    let id = rig.item_of(a);
    let it = rig.app.analysis.last.items.iter().find(|it| it.id == id).unwrap().clone();
    for (what, rect) in [("export", it.export), ("options", it.options)] {
        for at in [rect.center_top() + Vec2::new(0.0, 1.0), rect.center()] {
            rig.click(at);
            still(&rig, what);
            rig.key(egui::Key::Escape);
        }
    }
    rig.click(it.header.left_top() + Vec2::new(it.header.width() / 2.0, 1.0));
    still(&rig, "the header itself");
    // Nor is a line between two of them drawn to the pointer by a click on it.
    for n in 0..2 {
        let line = rig.app.analysis.last.dividers[n].rect;
        for at in [line.min + Vec2::splat(1.0), line.max - Vec2::splat(1.0)] {
            rig.click(at);
            still(&rig, "a divider");
        }
    }
    // What is on a header is no handle, however far the pointer goes with it.
    rig.drag_to(it.options.center(), it.options.center() + Vec2::new(40.0, 200.0));
    assert!(rig.app.analysis.hand.drag.is_none());
    rig.button(it.options.center() + Vec2::new(40.0, 200.0), PointerButton::Primary, false);
    rig.settle();
    still(&rig, "a button that is dragged");
}

#[test]
fn a_page_that_nobody_named_is_called_as_the_language_has_it() {
    let Some(mut rig) = Rig::new("language") else { return };
    let first = rig.active();
    for _ in 0..3 {
        rig.page(Act::Add);
    }
    rig.page(Act::Rename(first, "Analysis of the rig".into()));
    let last = rig.active();
    rig.page(Act::Rename(last, "Analysis 7b".into()));
    let names = |rig: &Rig| -> Vec<String> {
        rig.app.analysis.pages.all.iter().map(|page| page.name.clone()).collect()
    };
    let speak = |rig: &mut Rig, lang| {
        let mut settings = rig.app.settings.clone();
        settings.locale.language = Pick::Of(lang);
        rig.app.set_settings(settings);
    };
    let english = ["Analysis of the rig", "Analysis 2", "Analysis 3", "Analysis 7b"];
    assert_eq!(names(&rig), english);
    speak(&mut rig, Lang::GERMAN);
    assert_eq!(names(&rig), ["Analysis of the rig", "Analyse 2", "Analyse 3", "Analysis 7b"]);
    // One that is new is called so, too, and other settings change nothing.
    rig.page(Act::Add);
    assert_eq!(names(&rig)[4], "Analyse 1");
    speak(&mut rig, Lang::GERMAN);
    assert_eq!(names(&rig)[1], "Analyse 2");
    speak(&mut rig, Lang::ENGLISH);
    assert_eq!(names(&rig)[..4], english);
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
    let (p, q) = (rig.run(a, "analysis/count"), rig.run(a, "analysis/Standard Tools/histogram"));
    let other = rig.run(b, "analysis/count");
    let grid = rig.run(a, "analysis/Standard Tools/spectrogram");
    rig.act(Action::RemoveAll);
    rig.act(Action::PlotGroup(vec![p, q], GroupMode::Same));
    let id = rig.item_of(p);
    let bands = |rig: &Rig| rows_of(&rig.app, rig.app.analysis.pages.item(id).unwrap()).len();
    assert_eq!(bands(&rig), 1);
    // A figure each, or one for all.
    for of in Arrangement::ALL {
        rig.page(Act::Arrange(id, of));
        assert_eq!((rig.arranged(p), bands(&rig)), (of, if of.in_one() { 1 } else { 2 }));
    }
    rig.act(Action::SetMode(id, GroupMode::Same));
    assert_eq!((rig.arranged(p), bands(&rig)), (Arrangement::Together, 1));
    // What is over values in another unit is on no common axis with them.
    assert_ne!(rig.app.unit_of(a), rig.app.unit_of(b));
    rig.act(Action::RemoveAll);
    rig.act(Action::PlotGroup(vec![p, other], GroupMode::Same));
    assert_eq!(rig.items(), [vec![p, other]]);
    assert_eq!(rig.arranged(other), Arrangement::StackedOwnX);
    rig.act(Action::RemoveAll);
    rig.act(Action::PlotGroup(vec![p, q], GroupMode::Same));
    let id = rig.item_of(p);
    // A heat map has a band in any case.
    let page = rig.active();
    rig.page(Act::Put(Dragged::Series(grid), page, Place::Join(id)));
    assert_eq!(rig.arranged(p), Arrangement::StackedOwnX, "it is over time, they over values");
    rig.act(Action::Ungroup(id));
    assert_eq!(rig.items().len(), 3);
    // A logarithmic axis is one of the plot's own.
    let spectrum = rig.run(a, "analysis/Standard Tools/spectrum");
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
    let (count, spectrum) =
        (rig.run(a, "analysis/count"), rig.run(a, "analysis/Standard Tools/spectrum"));
    let peaks = rig.run(a, "highlights/Standard Tools/extremes");
    rig.act(Action::RemoveAll);
    rig.act(Action::PlotGroup(vec![a, count, spectrum], GroupMode::Shared));
    let id = rig.item_of(a);
    assert_eq!(rig.arranged(a), Arrangement::StackedOwnX, "they are over nothing in common");
    // Out of three bands into one window, in which each has its own x axis.
    rig.page(Act::Arrange(id, Arrangement::TogetherOwnXY));
    assert_eq!(rig.app.analysis.last.rows().count(), 1);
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
    let alone = rig.run(a, "analysis/Standard Tools/histogram");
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
    // The line that was clicked is the last that is drawn now, over the others.
    let sorted = |mut lines: Vec<(bool, [f64; 2])>| {
        lines.sort_by(|(_, a), (_, b)| a[1].total_cmp(&b[1]));
        lines
    };
    for (now, was) in sorted(lines(&rig)).iter().zip(&sorted(whole.clone())) {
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
    let (at, [low, high]) =
        (here.at.x, whole[[a, count, spectrum].iter().position(|k| *k == here.key).unwrap()].1);
    let x = low + f64::from((at - pane.left()) / pane.width()) * (high - low);
    assert!((x - here.x).abs() < 0.01 * (high - low), "{} is at {x}", here.x);
    rig.page(Act::Arrange(id, Arrangement::StackedOwnX));
    assert_eq!(rig.app.analysis.last.rows().count(), 3 + 1);
}

#[test]
fn plots_side_by_side_have_the_same_y_and_an_x_each() {
    let Some(mut rig) = Rig::new("beside") else { return };
    let (a, b) = (rig.series(0), rig.series(1));
    let (p, q) = (
        rig.run(a, "analysis/Standard Tools/histogram"),
        rig.run(b, "analysis/Standard Tools/histogram"),
    );
    rig.act(Action::RemoveAll);
    rig.act(Action::PlotGroup(vec![p, q], GroupMode::Separate));
    let id = rig.item_of(p);
    let y = |rig: &Rig, key| [rig.view(key)[2], rig.view(key)[3]];
    let x = |rig: &Rig, key| [rig.view(key)[0], rig.view(key)[1]];
    let near = |a: [f64; 2], b: [f64; 2]| {
        let air = (a[1] - a[0]).abs() * 1e-6;
        (a[0] - b[0]).abs() <= air && (a[1] - b[1]).abs() <= air
    };
    let stacked = [x(&rig, p), x(&rig, q)];
    let own = [y(&rig, p), y(&rig, q)];
    rig.page(Act::Arrange(id, Arrangement::Beside));
    // At one height, as wide as one another, and with their axes in one line.
    let (left, right) = (rig.pane(p), rig.pane(q));
    assert!(left.right() < right.left(), "{left:?} {right:?}");
    assert!((left.top() - right.top()).abs() < 0.6 && (left.bottom() - right.bottom()).abs() < 0.6);
    assert!((left.width() - right.width()).abs() < 1.0);
    assert!(left.height() > 0.7 * rig.rect(p).height());
    // Each over all its own, and both up to what the higher of them needs.
    assert!(near(x(&rig, p), stacked[0]) && near(x(&rig, q), stacked[1]));
    let whole = y(&rig, p);
    assert!(near(whole, y(&rig, q)), "{whole:?} {:?}", y(&rig, q));
    let high = own[0][1].max(own[1][1]);
    assert!(whole[1] >= high * 0.999 && whole[1] < high * 1.1, "{whole:?} of {own:?}");
    // Along x one is zoomed alone, and neither changes along y.
    rig.zoom(rig.pane(p).center());
    assert!(!near(x(&rig, p), stacked[0]) && near(x(&rig, q), stacked[1]));
    assert!(near(y(&rig, p), whole) && near(y(&rig, q), whole));
    // Along y both are, whichever it is done in.
    for (hand, other) in [(p, q), (q, p)] {
        let pane = rig.pane(hand);
        let at = |x: f32, y: f32| pane.min + pane.size() * Vec2::new(x, y);
        let before = x(&rig, other);
        rig.zoom_to(at(0.2, 0.3), at(0.7, 0.8));
        let shown = y(&rig, hand);
        assert!(shown[1] - shown[0] < 0.6 * (whole[1] - whole[0]), "{shown:?} of {whole:?}");
        assert!(near(shown, y(&rig, other)), "{shown:?} {:?}", y(&rig, other));
        assert!(near(x(&rig, other), before));
        rig.double_click(rig.pane(hand).center());
        assert!(near(y(&rig, p), whole) && near(y(&rig, q), whole), "{:?}", y(&rig, p));
    }
    // With a common x they are over the same, and zoomed together.
    rig.page(Act::Arrange(id, Arrangement::BesideCommonX));
    let all = x(&rig, p);
    assert!(near(all, x(&rig, q)));
    assert!(all[0] <= stacked[0][0].min(stacked[1][0]) + 1e-9);
    assert!(all[1] >= stacked[0][1].max(stacked[1][1]) - 1e-9);
    rig.zoom(rig.pane(q).center());
    assert!(!near(x(&rig, q), all) && near(x(&rig, p), x(&rig, q)));
    // And one below the other again each has the y it needs.
    rig.page(Act::Arrange(id, Arrangement::StackedOwnX));
    assert!(near(y(&rig, p), own[0]) && near(y(&rig, q), own[1]));
    assert!(rig.pane(p).bottom() < rig.pane(q).top());
}

#[test]
fn how_a_group_is_arranged_is_picked_from_one_list() {
    let Some(mut rig) = Rig::new("arrange") else { return };
    let (a, b) = (rig.series(0), rig.series(1));
    let (p, q) = (
        rig.run(a, "analysis/Standard Tools/histogram"),
        rig.run(b, "analysis/Standard Tools/histogram"),
    );
    let grids = [a, b].map(|key| rig.run(key, "analysis/Standard Tools/spectrogram"));
    rig.act(Action::RemoveAll);
    rig.act(Action::PlotGroup(vec![p, q], GroupMode::Separate));
    let field = |rig: &Rig, key| {
        let id = rig.item_of(key);
        let mut items = rig.app.analysis.last.items.iter();
        items.find(|it| it.id == id).and_then(|it| it.mode).expect("the list")
    };
    let window = Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0));
    for (name, of) in [
        ("Side by Side, Own X", Arrangement::Beside),
        ("One Plot, Own X and Y", Arrangement::TogetherOwnXY),
        ("Stacked, Common X", Arrangement::Stacked),
    ] {
        rig.click(field(&rig, p).center());
        // All of it is there at once, none over another.
        let listed = rig.app.analysis.last.menu.clone();
        assert_eq!(listed.len(), Arrangement::ALL.len(), "{listed:?}");
        assert!(listed.iter().all(|(_, rect)| window.contains_rect(*rect)), "{listed:?}");
        let pairs = listed.windows(2);
        assert!(pairs.into_iter().all(|two| two[0].1.bottom() <= two[1].1.top()));
        rig.click(rig.menu(name));
        assert_eq!(rig.arranged(p), of);
        assert!(rig.app.analysis.last.menu.is_empty(), "it is closed");
    }
    // The field does not drag its plot, however it is pressed.
    let items = rig.items();
    let from = field(&rig, p).center();
    rig.drag(from, from + Vec2::new(-200.0, 300.0));
    assert_eq!((rig.items(), rig.arranged(p)), (items, Arrangement::Stacked));
    // Heat maps are not put on top of one another.
    rig.act(Action::RemoveAll);
    rig.act(Action::PlotGroup(grids.to_vec(), GroupMode::Separate));
    rig.click(field(&rig, grids[0]).center());
    rig.click(rig.menu("One Plot, Common Axes"));
    assert_eq!(rig.arranged(grids[0]), Arrangement::Stacked);
    if rig.app.analysis.last.menu.is_empty() {
        rig.click(field(&rig, grids[0]).center());
    }
    rig.click(rig.menu("Side by Side, Common X"));
    assert_eq!(rig.arranged(grids[0]), Arrangement::BesideCommonX);
    // A picture of them has them side by side as well, at one height.
    let file = rig.folder.join("beside.svg");
    rig.app.export.answer = Some(Some(file.clone()));
    rig.act(Action::SavePlot(rig.item_of(grids[0])));
    let there = images(&std::fs::read_to_string(&file).unwrap());
    let [[x, y, w, h], [x2, y2, w2, h2]] = there[..] else { panic!("{there:?}") };
    assert!(x + w < x2 && (y - y2).abs() < 1.0, "{there:?}");
    assert!((w - w2).abs() < 2.0 && (h - h2).abs() < 1.0, "{there:?}");
}

/// The colours of the lines in a shape within `rect`, in the order they are drawn.
fn lines_in(shape: &egui::Shape, rect: Rect, out: &mut Vec<Color32>) {
    match shape {
        egui::Shape::Vec(all) => all.iter().for_each(|s| lines_in(s, rect, out)),
        egui::Shape::Path(p) if rect.contains_rect(shape.visual_bounding_rect()) => {
            if let (egui::epaint::ColorMode::Solid(ink), true) =
                (&p.stroke.color, p.points.len() > 8)
            {
                out.push(*ink);
            }
        }
        _ => {}
    }
}

#[test]
fn the_ways_to_arrange_a_group_are_drawn_in_the_colours_of_its_plots_and_in_no_others() {
    let Some(mut rig) = Rig::new("arrange inks") else { return };
    let (a, b) = (rig.series(0), rig.series(1));
    let [p, q] = [a, b].map(|key| rig.run(key, "analysis/Standard Tools/histogram"));
    rig.act(Action::RemoveAll);
    rig.act(Action::PlotGroup(vec![p, q], GroupMode::Separate));
    for theme in [Theme::Dark, Theme::Light] {
        rig.app.set_settings(Settings { theme, ..rig.app.settings.clone() });
        rig.frames(3);
        let own = [p, q].map(|key| rig.app.colour_of(key).expect("a colour"));
        assert_ne!(own[0], own[1]);
        let id = rig.item_of(p);
        let field = rig.app.analysis.last.items.iter().find(|it| it.id == id).unwrap().mode;
        rig.click(field.expect("the list").center());
        let listed = rig.app.analysis.last.menu.clone();
        assert_eq!(listed.len(), Arrangement::ALL.len());
        // With the pointer on each of them, the one that is picked among them.
        for (over, at) in &listed {
            rig.hover(at.center());
            let shapes = rig.shapes();
            for (name, rect) in &listed {
                let mut inks = Vec::new();
                shapes.iter().for_each(|s| lines_in(&s.shape, *rect, &mut inks));
                assert_eq!(inks, own, "{name} with the pointer on {over}, {theme:?}");
            }
        }
        rig.key(egui::Key::Escape);
    }
}

#[test]
fn plots_that_are_put_together_are_arranged_as_plot_settings_say() {
    let Some(mut rig) = Rig::new("grouped") else { return };
    let (a, b) = (rig.series(0), rig.series(1));
    // Both over the same: those of two series would each have an x of their own.
    let histogram = "analysis/Standard Tools/histogram";
    let (p, q) = (rig.run(a, histogram), rig.run(a, histogram));
    let grids = [a, b].map(|key| rig.run(key, "analysis/Standard Tools/spectrogram"));
    // Put one plot on another, with that set; how they are arranged then.
    let joined = |rig: &mut Rig, analysis: Arrangement, [one, other]: [SeriesKey; 2]| {
        rig.app.settings.grouped.analysis = analysis;
        rig.act(Action::RemoveAll);
        rig.act(Action::Plot(one));
        rig.act(Action::Plot(other));
        let (page, onto) = (rig.active(), rig.item_of(one));
        rig.page(Act::Put(Dragged::Item(rig.item_of(other)), page, Place::Join(onto)));
        assert_eq!(rig.items(), [vec![one, other]]);
        rig.arranged(one)
    };
    for of in Arrangement::ALL {
        assert_eq!(joined(&mut rig, of, [p, q]), of);
        // Heat maps would hide one another.
        assert_eq!(joined(&mut rig, of, grids), of.in_bands());
    }
    // What is over something else has an x of its own whatever is set.
    assert_eq!(joined(&mut rig, Arrangement::Together, [p, grids[0]]), Arrangement::StackedOwnX);
    // A group stays as it is, dropped onto a plot too.
    let own = Arrangement::TogetherOwnXY;
    joined(&mut rig, own, [p, q]);
    rig.app.settings.grouped.analysis = Arrangement::Stacked;
    rig.act(Action::Plot(grids[0]));
    let (page, onto) = (rig.active(), rig.item_of(grids[0]));
    rig.page(Act::Put(Dragged::Item(rig.item_of(p)), page, Place::Join(onto)));
    assert_eq!((rig.items(), rig.arranged(p)), (vec![vec![grids[0], p, q]], own));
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
    let grid = rig.run(a, "analysis/Standard Tools/spectrogram");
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
fn a_chip_says_what_made_its_series_and_of_which_times() {
    let Some(mut rig) = Rig::new("chip") else { return };
    let a = rig.series(0);
    rig.act(Action::Plot(a));
    assert_eq!(rig.app.legend(a).of_scripts().count(), 0, "nothing made what a file has");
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
    assert_eq!(rig.made_by(result), "Count (bins = 8, time window)");
    let says = rig.app.result(result.file).unwrap().caption(false);
    assert!(says.starts_with("Count (bins = 8, ") && says.contains(" – "), "{says}");
    // A click on it selects the result, whose settings are at the right. Under its figure there is
    // nothing: that goes down to where the plot ends.
    let it = rig.app.analysis.last.items.iter().find(|it| it.chips[0].0 == result);
    let it = it.unwrap().clone();
    rig.click(it.chips[0].1.center());
    assert_eq!(rig.app.selection, Selection::Series(result));
    assert!((it.rows[0].column.bottom() - it.rect.bottom()).abs() < 0.5, "{it:?}");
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
    let grid = rig.run(a, "analysis/Standard Tools/spectrogram");
    rig.hover(rig.pane(grid).center());
    let said = rig.app.analysis.last.cursors.clone();
    assert_eq!(said.len(), 1);
    assert!(said[0].boxes[0].lines[0].text.contains(": "), "{:?}", said[0]);
    // One over the same time and frequency says what it is at the same place, beside it as well as in
    // a group with it; none does that is over something else.
    let b = rig.series(1);
    let second = rig.run(b, "analysis/Standard Tools/spectrogram");
    let count = rig.run(a, "analysis/count");
    rig.act(Action::MultiCursor(true));
    for grouped in [false, true] {
        if grouped {
            rig.act(Action::RemoveAll);
            rig.act(Action::PlotGroup(vec![grid, second], GroupMode::Same));
        }
        let pane = rig.pane(grid);
        rig.hover(pane.min + pane.size() * Vec2::new(0.3, 0.7));
        let said = rig.app.analysis.last.cursors.clone();
        assert_eq!(said.len(), 2, "{grouped}: {said:?}");
        assert_eq!((said[0].key, said[1].key), (grid, second));
        assert_eq!(said[0].x, said[1].x);
        let y = |i: usize| said[i].boxes[0].lines[0].text.split(": ").next().unwrap().to_owned();
        assert_eq!(y(0), y(1));
        let share = |i: usize, key| {
            let pane = rig.pane(key);
            (said[i].at - pane.min) / pane.size()
        };
        assert!((share(0, grid) - share(1, second)).length() < 0.01, "{said:?}");
        // And the other way round.
        let pane = rig.pane(second);
        rig.hover(pane.min + pane.size() * Vec2::new(0.6, 0.2));
        assert_eq!(rig.app.analysis.last.cursors.len(), 2);
    }
    assert!(rig.app.analysis.last.cursors.iter().all(|said| said.key != count));
    rig.act(Action::MultiCursor(false));
    rig.hover(rig.pane(grid).center());
    assert_eq!(rig.app.analysis.last.cursors.len(), 1);

    // With Multi Cursor those over the same say what they are at there.
    rig.act(Action::RemoveAll);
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
    assert!(rig.made_by(count).contains("bins = 6"));
}

#[test]
fn a_y_axis_on_the_analysis_page_takes_the_gestures() {
    let Some(mut rig) = Rig::new("y axis") else { return };
    let key = rig.series(0);
    rig.act(Action::Plot(key));
    let row = rig.app.analysis.row_of(&rig.app, key).expect("a plot");
    let figure = rig.app.analysis.last.rows().find(|r| r.id == row).expect("it is drawn").figure;
    let scene = rig.app.analysis.scene(row).expect("a scene");
    assert!(!scene.y_axes.is_empty(), "the scene names its y axes");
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
    rig.hover(at);
    let event = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: Vec2::new(0.0, 1.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    };
    rig.frame_with(vec![event], Modifiers::NONE);
    rig.settle();
    let after = window(&rig);
    assert!(
        (before[0] - after[0]).abs() > 1e-9 || (before[1] - after[1]).abs() > 1e-9,
        "the wheel shifts y: {before:?} -> {after:?}"
    );
    let x1 = x(&rig);
    assert!((x0[0] - x1[0]).abs() < 1e-9 && (x0[1] - x1[1]).abs() < 1e-9, "x stays {x0:?}");
}
