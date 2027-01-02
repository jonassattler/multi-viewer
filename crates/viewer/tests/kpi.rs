//! The KPIs tab, driven through egui headless: what floats under a row, tables that results join or
//! not, values relative to one another, rows that are sorted and dragged, and what is left when
//! something is removed.
//!
//! The scripts are run by a real Python with numpy: the one `MULTI_VIEWER_PYTHON` names, else the
//! platform's usual one. Without either these tests are skipped, and say so.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use multi_viewer::ai::AiSettings;
use multi_viewer::analysis::layout::Refused;
use multi_viewer::analysis::Act;
use multi_viewer::app::{Action, App, Selection};
use multi_viewer::channels::{self, Dimension};
use multi_viewer::export::Board;
use multi_viewer::files::{FileId, SeriesKey, Status};
use multi_viewer::kpi::pane::TableRects;
use multi_viewer::kpi::table::{By, Shown};
use multi_viewer::post::{self, MadeOf, Order, PostSettings, Range, ScriptKind};
use multi_viewer::settings::Settings;
use multi_viewer::tab::Tab;
use multi_viewer::tr;
use tsmodel::{GroupId, SeriesId};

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

const RANGE: &str = "
NAME = 'Range'
SETTINGS = {'times': 1.0}
def process(series, times):
    v = series.values
    return {'Low': (v.min() * times, 'km'), 'High': (v.max() * times, 'km'), 'Samples': len(v)}
";
/// Some of the same KPIs, in another unit.
const LOW: &str = "
NAME = 'Low'
def process(series):
    return {'Low': (series.values.min() * 1000, 'm'), 'Samples': None}
";
/// And one that has another one besides, or a unit that does not convert.
const OTHER: &str = "
NAME = 'Other'
def process(series):
    return {'Low': (1.0, 'km'), 'Span': 2.0}
";
const SECONDS: &str = "
NAME = 'Seconds'
def process(series):
    return {'Low': (1.0, 's')}
";
const FAILS: &str = "
NAME = 'Fails'
def process(series):
    raise ValueError('there is nothing to say')
";
const WHOLE: &str = "
NAME = 'Whole'
INPUT = '%'
def process(whole):
    return {'Series': len(whole.series), 'Samples': sum(len(s.values) for s in whole.series if s.is_number)}
";

struct Rig {
    ctx: egui::Context,
    app: App,
    folder: PathBuf,
    file: FileId,
    time: f64,
    /// What text was copied last.
    text: Option<String>,
    /// How the pointer looks after the last frame.
    cursor: egui::CursorIcon,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Rig {
    /// The app with a file of several runs open, these scripts, and the KPIs tab.
    fn new(name: &str) -> Option<Rig> {
        let python = python()?;
        let folder = format!("multi-viewer kpi {name} {}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        let _ = std::fs::remove_dir_all(&folder);
        for kind in ScriptKind::ALL {
            std::fs::create_dir_all(folder.join(kind.folder()).join(post::STANDARD_TOOLS)).unwrap();
        }
        let whole = ["group", "file"].map(|of| WHOLE.replace('%', of));
        let scripts = [
            ("kpi/range.py", RANGE),
            ("kpi/low.py", LOW),
            ("kpi/other.py", OTHER),
            ("kpi/seconds.py", SECONDS),
            ("kpi/fails.py", FAILS),
            ("kpi/group.py", &whole[0]),
            ("kpi/file.py", &whole[1]),
        ];
        for (name, text) in post::STANDARD.iter().chain(&scripts) {
            std::fs::write(folder.join(name), text).unwrap();
        }
        let mut app = App::new();
        app.tree.view.open(channels::By::One(Dimension::File));
        let post =
            PostSettings { python, folder: folder.display().to_string(), ..Default::default() };
        // Nor is anything read that the AI wrote for the person at this computer.
        let ai = AiSettings {
            folder: folder.join("llm").display().to_string(),
            ..AiSettings::default()
        };
        app.set_settings(Settings { post, ai, ..Settings::default() });
        let file = app.open(data("hdf5/runs.h5"));
        let ctx = egui::Context::default();
        let mut rig = Rig {
            ctx,
            app,
            folder,
            file,
            time: 1.0,
            text: None,
            cursor: egui::CursorIcon::Default,
        };
        rig.settle();
        rig.app.want_scripts();
        rig.act(Action::ShowTab(Tab::Kpi));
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
        let output = self.ctx.run_ui(input, |ui| app.draw(ui));
        for command in &output.platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = command {
                self.text = Some(text.clone());
            }
        }
        self.cursor = output.platform_output.cursor_icon;
        output.drop_without_applying_deltas();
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

    fn group(&self, name: &str) -> GroupId {
        let ds = self.app.dataset(self.file).unwrap();
        ds.groups.iter().find(|g| g.name == name).unwrap_or_else(|| panic!("no {name}")).id
    }

    /// A series by its name, in a group or in one of its groups.
    fn series(&self, group: &str, name: &str) -> SeriesKey {
        let ds = self.app.dataset(self.file).unwrap();
        let group = self.group(group);
        let within = |s: &tsmodel::SeriesInfo| {
            let above = |g: &GroupId| ds.group(*g).and_then(|g| g.parent);
            std::iter::successors(s.group, above).any(|g| g == group)
        };
        let s = ds.series.iter().find(|s| s.name == name && within(s)).expect("a series");
        SeriesKey { file: self.file, series: s.id }
    }

    /// Have a script make KPIs of something.
    fn run(&mut self, source: impl Into<MadeOf>, script: &str) -> FileId {
        self.act(Action::AddResult(source.into(), format!("kpi/{script}")));
        self.app.post.results.last().expect("a result").id
    }

    /// The tables of the page that is open, each with the rows it has.
    fn tables(&self) -> Vec<Vec<FileId>> {
        let page = self.app.kpi.pages.active();
        let rows =
            |item: &&multi_viewer::layout::Item| item.members.iter().map(|k| k.file).collect();
        page.items().iter().map(rows).collect()
    }

    fn table(&self, n: usize) -> &TableRects {
        &self.app.kpi.last.tables[n]
    }

    fn head(&self, table: usize, name: &str) -> Pos2 {
        let heads = &self.table(table).heads;
        let head = heads.iter().find(|(head, _)| head.starts_with(name));
        head.unwrap_or_else(|| panic!("{name} is not in {heads:?}")).1.center()
    }

    fn heads(&self, table: usize) -> Vec<&str> {
        self.table(table).heads.iter().map(|(head, _)| head.as_str()).collect()
    }

    fn label(&self, table: usize, row: FileId) -> (&str, Pos2) {
        let mut labels = self.table(table).labels.iter();
        let (_, name, rect) = labels.find(|(id, ..)| *id == row).expect("a row");
        (name, rect.center())
    }

    fn cell(&self, table: usize, row: FileId, column: &str) -> (&str, Pos2) {
        let mut cells = self.table(table).cells.iter();
        let (.., text, rect) =
            cells.find(|(id, name, ..)| *id == row && name == column).expect("a cell");
        (text, rect.center())
    }

    fn row_values(&self, table: usize, row: FileId) -> Vec<&str> {
        let cells = self.table(table).cells.iter().filter(|(id, ..)| *id == row);
        cells.map(|(.., text, _)| text.as_str()).collect()
    }

    fn menu(&self, name: &str) -> Pos2 {
        let menu = &self.app.kpi.last.menu;
        let item = menu.iter().find(|(of, _)| of == name);
        item.unwrap_or_else(|| panic!("{name} is not in {menu:?}")).1.center()
    }

    /// The row of something in the tree, and what of it can be pointed at beside its buttons.
    fn tree(&self, of: impl Into<MadeOf>) -> (Rect, Pos2) {
        let of = of.into();
        let mut rows = self.app.tree.drawn.rows.iter();
        let rect = rows.find(|(row, _)| *row == of).expect("a row of the tree").1;
        (rect, rect.left_center() + Vec2::new(120.0, 0.0))
    }

    fn tree_menu(&self, name: &str) -> Pos2 {
        let menu = &self.app.tree.drawn.menu;
        menu.iter().find(|(of, _)| of == name).unwrap_or_else(|| panic!("{menu:?}")).1.center()
    }
}

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated").join(name)
}

fn key(id: FileId) -> SeriesKey {
    SeriesKey { file: id, series: SeriesId(0) }
}

#[test]
fn kpis_are_added_under_a_row_and_nothing_is_ticked() {
    let Some(mut rig) = Rig::new("add") else { return };
    let odd = rig.series("run_1", "odd");
    let run = MadeOf::Group(rig.file, rig.group("run_1"));
    for (of, script) in [(odd.into(), "Range"), (run, "Whole"), (MadeOf::File(rig.file), "Whole")] {
        let (_, at) = rig.tree(of);
        rig.click(at);
        let adds = rig.app.post.last.adds.clone();
        assert_eq!(adds.iter().map(|a| a.0).collect::<Vec<_>>(), [ScriptKind::Kpi], "{of:?}");
        rig.click(adds[0].1.center());
        let items = rig.app.post.last.items.clone();
        assert!(items.iter().all(|(name, _)| name != "Clip" && name != "Spectrum"), "{items:?}");
        let item = items.iter().find(|(name, _)| name == script).unwrap_or_else(|| {
            panic!("{script} is not in {items:?}");
        });
        rig.click(item.1.center());
        let d = rig.app.post.results.last().expect("a result");
        assert!(d.source == of && d.failure.is_none(), "{:?}", d.failure);
        rig.hover(Pos2::new(700.0, 880.0));
    }
    assert_eq!(rig.tables().len(), 2, "those of the group and of the file go together");

    // No series is ticked here, by a double click neither; and what has KPIs says so.
    let before = rig.app.kpi.pages.plotted();
    rig.act(Action::Toggle(odd));
    assert_eq!(rig.app.kpi.pages.plotted(), before);
    assert!(rig.app.is_plotted(odd) && !rig.app.fits_tab(odd));
    assert!(rig.app.tree.drawn.kpis.iter().any(|(of, _)| *of == odd.into()));
    let kpi = multi_viewer::carbon::tokens(rig.app.dark).post_kpi;
    let names = &rig.app.post.last.names;
    let ink = |key: SeriesKey| names.iter().find(|(of, ..)| *of == key).map(|n| n.2);
    assert_eq!(ink(odd), Some(kpi));

    // The × beside it takes them away again, and leaves those of the others.
    let close = rig.app.tree.drawn.kpis.iter().find(|(of, _)| *of == odd.into()).unwrap().1;
    rig.click(close.center());
    assert_eq!(rig.tables().len(), 1);
    assert!(!rig.app.has_kpis(odd.into()) && rig.app.has_kpis(run));
    // And so does the menu of a group.
    let (_, at) = rig.tree(run);
    rig.click_right(at);
    rig.click(rig.tree_menu(tr!("tree-remove-kpis")));
    assert_eq!(rig.app.post.results.len(), 1);
    rig.act(Action::RemoveAll);
    assert!(rig.app.post.results.is_empty() && rig.tables().is_empty());
}

#[test]
fn results_with_the_same_kpis_or_some_of_them_are_in_one_table() {
    let Some(mut rig) = Rig::new("join") else { return };
    let (one, two) = (rig.series("run_1", "odd"), rig.series("run_2", "odd"));
    let a = rig.run(one, "range");
    let b = rig.run(two, "range");
    let c = rig.run(one, "low");
    assert_eq!(rig.tables(), [vec![a, b, c]]);
    assert_eq!(rig.heads(0), ["Low [km]", "High [km]", "Samples"]);
    // In the unit of the first, and empty where it has none.
    assert_eq!(rig.cell(0, c, "Low").0, rig.cell(0, a, "Low").0);
    assert_eq!(rig.row_values(0, c)[1..], ["", ""]);
    // One with other KPIs has a table of its own.
    let d = rig.run(one, "other");
    // One that has them in a unit that does not convert goes with the others: the units are in the
    // table then, beside the values, and no longer over them.
    let e = rig.run(one, "seconds");
    assert_eq!(rig.tables().len(), 2);
    let at = |rig: &Rig, id| rig.tables().iter().position(|rows| rows.contains(&id)).unwrap();
    let both = at(&rig, a);
    assert_eq!(rig.tables()[both], [a, b, c, e]);
    let heads = rig.heads(both);
    assert!(heads.contains(&"Low") && !heads.contains(&"Low [km]"), "{heads:?}");
    assert!(rig.cell(both, a, "Low").0.ends_with(" km"), "{}", rig.cell(both, a, "Low").0);
    assert!(rig.cell(both, e, "Low").0.ends_with(" s"), "{}", rig.cell(both, e, "Low").0);
    // Dragged out of it, it has one of its own, and both say their unit over the values again.
    let rect = rig.table(both).rect;
    rig.drag(rig.label(both, e).1, rect.center_bottom() - Vec2::new(0.0, 24.0));
    assert_eq!(rig.tables().len(), 3);
    assert!(rig.heads(at(&rig, a)).contains(&"Low [km]"));
    assert!(rig.heads(at(&rig, e)).contains(&"Low [s]"));
    // One that failed is there, and says so.
    let f = rig.run(one, "fails");
    let table = rig.tables().iter().position(|rows| rows.contains(&f)).unwrap();
    assert_eq!(rig.tables()[table], [f]);

    // The table takes its KPIs with it.
    let table = rig.tables().iter().position(|rows| rows.contains(&d)).unwrap();
    rig.click(rig.table(table).close.center());
    assert!(rig.app.result(d).is_none() && rig.app.result(e).is_some());
    // A result that is removed is out of its table, and the last one takes that with it.
    rig.act(Action::RemoveResult(b));
    assert!(rig.tables().contains(&vec![a, c]));
    rig.act(Action::CloseFile(rig.file));
    assert!(rig.tables().is_empty() && rig.app.post.results.is_empty());
}

#[test]
fn labels_hide_what_repeats() {
    let Some(mut rig) = Rig::new("labels") else { return };
    let a = rig.run(rig.series("run_1", "odd"), "range");
    let whole = rig.label(0, a).0.to_owned();
    assert!(whole.starts_with("runs.h5 › run_1 › ") && whole.ends_with("odd › Range"), "{whole}");
    let b = rig.run(rig.series("run_2", "odd"), "range");
    assert_eq!(rig.label(0, a).0, "… › run_1 › …");
    assert_eq!(rig.label(0, b).0, "… › run_2 › …");
    rig.click(rig.table(0).hide.left_center() + Vec2::new(8.0, 0.0));
    assert_eq!(rig.label(0, a).0, whole, "{} is off", tr!("kpi-hide"));
}

#[test]
fn values_are_shown_relative_to_what_is_right_clicked() {
    let Some(mut rig) = Rig::new("relative") else { return };
    let a = rig.run(rig.series("run_1", "odd"), "range");
    let b = rig.run(rig.series("run_2", "odd"), "range");
    let before: Vec<String> = rig.row_values(0, a).iter().map(|s| s.to_string()).collect();
    // To a row.
    rig.click_right(rig.label(0, a).1);
    rig.click(rig.menu(tr!("kpi-relative")));
    assert_eq!(rig.table(0).relative.as_ref().unwrap().0, "run_1");
    assert_eq!(rig.row_values(0, a)[2], "1");
    assert_eq!(rig.heads(0), ["Low", "High", "Samples"], "there are no units left");
    // To a column.
    rig.click_right(rig.head(0, "High"));
    rig.click(rig.menu(tr!("kpi-relative")));
    assert_eq!(rig.table(0).relative.as_ref().unwrap().0, "High");
    assert_eq!([rig.cell(0, a, "High").0, rig.cell(0, b, "High").0], ["1", "1"]);
    // To a value, as a percentage.
    rig.click_right(rig.cell(0, b, "Samples").1);
    rig.click(rig.menu(tr!("kpi-relative")));
    assert!(rig.table(0).relative.as_ref().unwrap().0.starts_with("Samples of run_2: "));
    assert_eq!(rig.cell(0, b, "Samples").0, "1");
    rig.act(Action::ShowTab(Tab::Kpi));
    rig.click(rig.app.chrome.options.unwrap().center());
    rig.click(rig.app.chrome.table_settings_item.unwrap().center());
    let geom = rig.app.chrome.table_settings.unwrap();
    rig.click(geom.percent.left_center() + Vec2::new(8.0, 0.0));
    rig.click(rig.app.chrome.table_settings.unwrap().apply.center());
    assert!(rig.app.settings.relative_percent);
    assert_eq!(rig.cell(0, b, "Samples").0, "100");
    assert!(rig.heads(0).contains(&"Samples [%]"), "{:?}", rig.heads(0));

    // The menu of what it is relative to ends that, as the × of the tag does.
    rig.click_right(rig.cell(0, b, "Samples").1);
    rig.click(rig.menu(tr!("kpi-absolute")));
    assert!(rig.table(0).relative.is_none());
    assert_eq!(rig.row_values(0, a), before);
    rig.click_right(rig.label(0, b).1);
    rig.click(rig.menu(tr!("kpi-relative")));
    rig.click(rig.table(0).relative.as_ref().unwrap().1.center());
    assert!(rig.table(0).relative.is_none());
    // What it was relative to is gone.
    rig.click_right(rig.label(0, b).1);
    rig.click(rig.menu(tr!("kpi-relative")));
    rig.act(Action::RemoveResult(b));
    assert!(rig.table(0).relative.is_none() && rig.row_values(0, a) == before);
}

#[test]
fn rows_are_sorted_selected_and_set() {
    let Some(mut rig) = Rig::new("sort") else { return };
    let a = rig.run(rig.series("run_1", "odd"), "range");
    let b = rig.run(rig.series("run_2", "odd"), "range");
    rig.act(Action::SetResult(b, Some(("times".into(), serde_json::json!(-2.0)))));
    let order = |rig: &Rig| rig.table(0).labels.iter().map(|l| l.0).collect::<Vec<_>>();
    assert_eq!(order(&rig), [a, b]);
    rig.click(rig.head(0, "High"));
    assert_eq!(order(&rig), [b, a]);
    rig.click(rig.head(0, "High"));
    assert_eq!(order(&rig), [a, b]);
    rig.click(rig.head(0, "High"));
    rig.click(rig.table(0).corner.center());
    rig.click(rig.table(0).corner.center());
    assert_eq!(order(&rig), [b, a]);

    rig.click(rig.label(0, a).1);
    assert_eq!(rig.app.selection, Selection::Series(key(a)));
    // The settings of a row are in its menu.
    rig.click_right(rig.label(0, b).1);
    rig.click(rig.menu("Settings"));
    rig.frames(3);
    let fields: Vec<String> = rig.app.kpi.last.fields.iter().map(|f| f.0.clone()).collect();
    assert_eq!(fields, ["times", "range"]);
    rig.click(Pos2::new(700.0, 880.0));
    assert!(rig.app.kpi.last.fields.is_empty(), "a click beside them closes them");
    rig.click_right(rig.label(0, b).1);
    rig.click(rig.menu("Remove"));
    assert_eq!(rig.tables(), [vec![a]]);
}

#[test]
fn rows_and_tables_are_dragged() {
    let Some(mut rig) = Rig::new("drag") else { return };
    let (one, two) = (rig.series("run_1", "odd"), rig.series("run_2", "odd"));
    let a = rig.run(one, "range");
    let b = rig.run(two, "range");
    let c = rig.run(one, "other");
    let at = |rig: &Rig, id: FileId| rig.tables().iter().position(|t| t.contains(&id)).unwrap();
    assert_eq!(rig.tables().len(), 2);
    // A row does not go into a table with other KPIs, which is said while it is over that.
    let onto = rig.table(at(&rig, c)).rect.center();
    rig.drag_to(rig.label(at(&rig, b), b).1, onto);
    let aim = rig.app.kpi.hand.aim.clone().expect("somewhere to drop it");
    assert_eq!(aim.refused, Some(Refused::Incompatible));
    rig.button(onto, PointerButton::Primary, false);
    rig.settle();
    assert!(rig.tables().contains(&vec![a, b]));
    // Beside one it has a table of its own.
    let rect = rig.table(at(&rig, c)).rect;
    rig.drag(rig.label(at(&rig, b), b).1, rect.center_bottom() - Vec2::new(0.0, 24.0));
    assert_eq!(rig.tables().len(), 3);
    assert!(rig.tables().contains(&vec![b]));
    // Made again, it stays there.
    rig.act(Action::SetResult(b, Some(("times".into(), serde_json::json!(3.0)))));
    assert!(rig.tables().contains(&vec![b]));
    // The table is dragged onto the other by its header.
    let header = rig.table(at(&rig, b)).header;
    let onto = rig.table(at(&rig, a)).rect.center();
    rig.drag(Pos2::new(header.left() + 8.0, header.center().y), onto);
    assert!(rig.tables().contains(&vec![a, b]), "{:?}", rig.tables());
    // Another tab has tables of its own, and takes those it has with it.
    rig.click(rig.app.kpi.last.bar.add.center());
    assert!(rig.tables().is_empty());
    let d = rig.run(two, "low");
    assert_eq!(rig.tables(), [vec![d]]);
    let page = rig.app.kpi.pages.active().id;
    rig.act(Action::Page(Act::Close(page)));
    assert!(rig.app.result(d).is_none() && rig.app.result(a).is_some());
    assert_eq!(rig.tables().len(), 2);
}

#[test]
fn a_table_is_dragged_by_its_bar_but_not_by_what_is_on_it() {
    let Some(mut rig) = Rig::new("bar") else { return };
    let a = rig.run(rig.series("run_1", "odd"), "range");
    let b = rig.run(rig.series("run_1", "odd"), "other");
    rig.click_right(rig.label(0, a).1);
    rig.click(rig.menu(tr!("kpi-relative")));
    let (tables, rects) = (rig.tables(), [0, 1].map(|n| rig.table(n).rect));
    assert_eq!(tables, [vec![a], vec![b]]);
    let table = rig.table(0).clone();
    let not = table.relative.as_ref().expect("a tag").1;
    let controls = [table.shown, table.hide, table.export, table.close, not];
    for rect in controls {
        rig.hover(rect.center());
        assert_ne!(rig.cursor, egui::CursorIcon::Grab, "{rect:?}");
        rig.drag_to(rect.center(), rect.center() + Vec2::new(-30.0, 300.0));
        assert!(rig.app.kpi.hand.drag.is_none(), "{rect:?}");
        rig.button(rect.center() + Vec2::new(-30.0, 300.0), PointerButton::Primary, false);
        rig.settle();
        assert_eq!(rig.tables(), tables, "{rect:?}");
    }
    // A click on one, right at the edge of the page, leaves the tables where they are.
    rig.click(table.export.center_top() + Vec2::new(0.0, 1.0));
    rig.click(Pos2::new(700.0, 880.0));
    assert_eq!((rig.tables(), [0, 1].map(|n| rig.table(n).rect)), (tables, rects));
    // Beside them it is what the table is dragged by.
    let free = Pos2::new(table.header.left() + 8.0, table.header.center().y);
    rig.hover(free);
    assert_eq!(rig.cursor, egui::CursorIcon::Grab);
    rig.drag_to(free, free + Vec2::new(60.0, 200.0));
    assert!(rig.app.kpi.hand.drag.is_some());
}

#[test]
fn kpis_are_added_to_all_that_is_called_the_same() {
    let Some(mut rig) = Rig::new("all") else { return };
    let one = rig.series("run_1", "odd");
    let others = rig.app.others_like(one.into());
    assert!(others.contains(&rig.series("run_2", "odd").into()) && !others.contains(&one.into()));
    let (_, at) = rig.tree(one);
    rig.click(at);
    rig.click(rig.app.post.last.adds[0].1.center());
    let item = |rig: &Rig, name: &str| {
        let items = &rig.app.post.last.items;
        items.iter().find(|(of, _)| of == name).unwrap_or_else(|| panic!("{items:?}")).1
    };
    rig.click(item(&rig, tr!("post-to-all")).left_center() + Vec2::new(8.0, 0.0));
    assert!(rig.app.post.to_all);
    rig.click(item(&rig, "Range").center());
    assert_eq!(rig.tables().len(), 1);
    assert_eq!(rig.tables()[0].len(), others.len() + 1);

    // With the same settings, but the series they name are those beside each.
    let mut order = Order::new(one, "kpi/range");
    let beside = rig.series("run_1", "speed_2");
    let name = &rig.app.info(beside).unwrap().name;
    order.settings.insert("times".into(), serde_json::json!(2.0));
    order.settings.insert("beside".into(), post::channel(beside.series, name));
    order.range = Range::Window;
    let all = rig.app.orders_for_all(&order);
    assert_eq!(all.len(), others.len() + 1);
    let two = rig.series("run_2", "odd");
    let there = all.iter().find(|o| o.source == two.into()).unwrap();
    assert_eq!(there.settings["times"], serde_json::json!(2.0));
    assert_eq!(there.range, Range::Window);
    let beside = post::channel_of(&there.settings["beside"]).unwrap();
    assert_eq!(beside, rig.series("run_2", "speed_2").series);
    // The groups beside a group.
    let run = MadeOf::Group(rig.file, rig.group("run_1"));
    let two = MadeOf::Group(rig.file, rig.group("run_2"));
    assert!(rig.app.others_like(run).contains(&two));
    // So many that it is asked first.
    let many = vec![Order::new(one, "kpi/range"); multi_viewer::tree::SELECT_ALL_ASK + 1];
    let before = rig.app.post.results.len();
    rig.act(Action::AddOrders(many));
    assert!(rig.app.tree.confirm.is_some() && rig.app.post.results.len() == before);
}

#[test]
fn a_kpi_result_is_nothing_to_plot() {
    let Some(mut rig) = Rig::new("plot") else { return };
    rig.act(Action::ShowTab(Tab::TimeSeries));
    let odd = rig.series("run_1", "odd");
    let a = rig.run(odd, "range");
    assert_eq!(rig.app.tab, Tab::Kpi, "it is opened where it can be seen");
    for tab in [Tab::TimeSeries, Tab::Analysis] {
        rig.act(Action::ShowTab(tab));
        rig.act(Action::Plot(key(a)));
        rig.act(Action::PlotAll(multi_viewer::tree::select_all(&rig.app)));
        assert!(!rig.app.pane.model.contains(key(a)));
        assert!(!rig.app.analysis.pages.contains(key(a)));
        assert_eq!(rig.tables(), [vec![a]]);
    }
    // Its row has the colour the series has in its plot.
    rig.act(Action::ShowTab(Tab::Kpi));
    let b = rig.run(odd, "low");
    let item = rig.app.kpi.pages.active().items()[0].clone();
    let table = rig.app.kpi_table(&item, &rig.app.kpi.view(item.id));
    let colour = |id: FileId| table.rows[table.row(id).unwrap()].colours[usize::from(rig.app.dark)];
    assert_eq!(Some(colour(a)), rig.app.colour_of(odd));
    assert_ne!(colour(a), colour(b), "the second one of a series has a colour of its own");
}

#[test]
fn a_table_is_drawn_as_bars_and_as_donuts() {
    let Some(mut rig) = Rig::new("charts") else { return };
    let a = rig.run(rig.series("run_1", "odd"), "range");
    let b = rig.run(rig.series("run_2", "odd"), "range");
    let pick = |rig: &mut Rig, list: Rect, name: &str| {
        rig.click(list.center());
        rig.click(rig.menu(name));
    };
    assert_eq!(rig.table(0).by, Rect::NOTHING, "there is nothing to group in a table");
    let shown = rig.table(0).shown;
    pick(&mut rig, shown, Shown::Bars.label());
    // All values are there, with the names of the rows below them and of the KPIs in the legend.
    assert_eq!(rig.table(0).cells.len(), 6);
    assert!(rig.cell(0, a, "Low").1.x < rig.cell(0, b, "Low").1.x);
    assert_eq!(rig.heads(0), ["Low [km]", "High [km]", "Samples"]);
    assert_eq!(rig.label(0, b).0, "… › run_2 › …");
    let list = rig.table(0).by;
    pick(&mut rig, list, By::Kpi.label());
    assert!(rig.cell(0, b, "Low").1.x < rig.cell(0, a, "High").1.x);
    // Under the pointer a value is said beside it, a line for each thing, and nowhere else.
    let said = |rig: &mut Rig, at: Pos2| {
        rig.hover(at);
        rig.frames(2);
        let (rect, lines) = rig.app.kpi.last.tip.clone().expect("a tooltip");
        assert!(rect.distance_to_pos(at) < 24.0 && !rect.contains(at), "{rect:?} of {at:?}");
        lines
    };
    let at = rig.cell(0, b, "High").1;
    let lines = said(&mut rig, at);
    let labels: Vec<&str> = lines.iter().map(|(label, _)| label.as_str()).collect();
    assert_eq!(labels, ["KPI", "Value", "Row"], "last what has its colour");
    assert_eq!((lines[0].1.as_str(), lines[2].1.contains("run_2")), ("High", true));
    assert!(lines[1].1.ends_with(" km"), "{lines:?}");
    rig.hover(rig.table(0).header.center());
    rig.frames(2);
    assert!(rig.app.kpi.last.tip.is_none());
    // What is done in a table is done here too.
    rig.click(rig.cell(0, b, "High").1);
    assert_eq!(rig.app.selection, Selection::Series(key(b)));
    rig.click_right(rig.cell(0, a, "High").1);
    rig.click(rig.menu(tr!("kpi-relative")));
    assert!(rig.table(0).relative.as_ref().unwrap().0.starts_with("High of run_1"));
    rig.click_right(rig.label(0, b).1);
    rig.click(rig.menu(tr!("kpi-relative")));
    assert_eq!(rig.table(0).relative.as_ref().unwrap().0, "run_2");
    rig.click_right(rig.head(0, "Samples"));
    rig.click(rig.menu(tr!("kpi-relative")));
    assert_eq!(rig.table(0).relative.as_ref().unwrap().0, "Samples");
    rig.click(rig.table(0).relative.as_ref().unwrap().1.center());
    // Of what is below zero there is no donut.
    let shown = rig.table(0).shown;
    pick(&mut rig, shown, Shown::Donuts.label());
    let there: Vec<&str> = rig.table(0).cells.iter().map(|c| c.1.as_str()).collect();
    assert!(there.contains(&"High") && !there.contains(&"Low"), "{there:?}");
    let at = rig.cell(0, a, "High").1;
    let lines = said(&mut rig, at);
    assert!(lines.iter().any(|(label, value)| label == "Share" && value.ends_with('%')));
    // Nor of what failed.
    let c = rig.run(rig.series("run_1", "odd"), "fails");
    let at = rig.tables().iter().position(|t| t.contains(&c)).unwrap();
    let shown = rig.table(at).shown;
    pick(&mut rig, shown, Shown::Bars.label());
    assert!(rig.table(at).cells.is_empty());
}

#[test]
fn a_table_is_copied_and_saved() {
    let Some(mut rig) = Rig::new("export") else { return };
    let a = rig.run(rig.series("run_1", "odd"), "range");
    rig.run(rig.series("run_2", "odd"), "range");
    rig.run(rig.series("run_1", "odd"), "other");
    let item = |rig: &Rig, table: usize| rig.table(table).id;
    let at = rig.tables().iter().position(|t| t.contains(&a)).unwrap();

    // As text, by its menu and by the keys over it, with whole paths however short the labels are.
    let copy = |rig: &mut Rig| {
        rig.text = None;
        rig.hover(rig.table(at).rect.center());
        rig.frame_with(vec![Event::Copy], Modifiers::NONE);
        rig.settle();
        rig.text.clone().expect("a copy")
    };
    let text = copy(&mut rig);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!((lines.len(), lines[0]), (3, "Path\tLow [km]\tHigh [km]\tSamples"));
    assert!(lines[1].starts_with("runs.h5 › run_1 › Engine › odd › Range\t-2."), "{text}");
    rig.text = None;
    rig.click(rig.table(at).export.center());
    rig.click(rig.menu(tr!("kpi-as-text")));
    assert_eq!(rig.text.as_ref(), Some(&text));
    rig.click(rig.app.kpi.last.bar.export.center());
    rig.click(rig.menu(tr!("kpi-as-text")));
    assert_eq!(rig.text.as_ref().unwrap().lines().count(), 3 + 1 + 2, "both, and a line between");

    let file = |rig: &Rig, name: &str| rig.folder.join(name);
    let csv = file(&rig, "kpis");
    rig.app.export.answer = Some(Some(csv.clone()));
    rig.click(rig.table(at).export.center());
    rig.click(rig.menu(tr!("kpi-as-csv")));
    let written = std::fs::read_to_string(csv.with_extension("csv")).unwrap();
    assert_eq!(written, text.replace('\t', ","));

    // As a picture, which has all of it.
    rig.app.export.board = std::sync::Arc::new(std::sync::Mutex::new(Board::Own(None)));
    let copied = |rig: &Rig| {
        let board = rig.app.export.board.clone();
        let Board::Own(Some((size, bytes))) = &*board.lock().unwrap() else { panic!("no copy") };
        (*size, bytes.clone())
    };
    rig.act(Action::CopyPlot(item(&rig, at)));
    let (one, bytes) = copied(&rig);
    assert_eq!(one[1], 3 * 32 + 2 * 8);
    assert!(bytes.chunks(4).any(|p| p != &bytes[..4]), "something is drawn");
    rig.act(Action::CopyAll);
    let (all, _) = copied(&rig);
    assert!(all[0] > one[0] || all[1] > one[1], "{all:?} {one:?}");
    // A chart is copied as one.
    let mut view = rig.app.kpi.view(item(&rig, at));
    view.shown = Shown::Bars;
    rig.act(Action::SetView(item(&rig, at), view));
    rig.act(Action::CopyPlot(item(&rig, at)));
    assert_ne!(copied(&rig).1, bytes);
    let svg = file(&rig, "bars.svg");
    rig.app.export.answer = Some(Some(svg.clone()));
    rig.act(Action::SavePlot(item(&rig, at)));
    let written = std::fs::read_to_string(&svg).unwrap();
    assert!(written.starts_with("<svg") || written.contains("<svg"), "{}", &written[..80]);

    // Each in a file of its own, from the window.
    let folder = file(&rig, "pictures");
    std::fs::create_dir_all(&folder).unwrap();
    rig.app.export.answer = Some(Some(folder.clone()));
    rig.act(Action::ExportAll);
    let window = rig.app.export.window.as_mut().expect("the Export window");
    window.choices.each = true;
    rig.settle();
    rig.click(rig.app.chrome.export.as_ref().unwrap().save.center());
    let mut names: Vec<String> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["01 Range.png", "02 Other.png"]);
    assert!(rig.app.export.window.is_none());
}

#[test]
fn kpis_can_be_of_the_time_that_is_shown() {
    let Some(mut rig) = Rig::new("window") else { return };
    let speed = rig.series("run_1", "speed_1");
    rig.act(Action::ShowTab(Tab::TimeSeries));
    rig.act(Action::Plot(speed));
    let time = rig.app.handle_of(rig.file).unwrap().time_of(speed.series).unwrap().to_vec();
    let (first, last) = (time[0], time[time.len() - 1]);
    let a = rig.run(speed, "range");
    let group = MadeOf::Group(rig.file, rig.group("run_1"));
    let b = rig.run(group, "group");
    let samples = |rig: &Rig, id: FileId| {
        let kpis = rig.app.result(id).unwrap().kpis().unwrap();
        kpis.iter().find(|kpi| &*kpi.name == "Samples").unwrap().value.unwrap()
    };
    let (all, of_all) = (samples(&rig, a), samples(&rig, b));
    assert_eq!(all, time.len() as f64);
    for id in [a, b] {
        rig.act(Action::SetRange(id, Range::Window));
    }
    // The plots over time are zoomed, and the tables are made again, though they are not there.
    let to = first + (last - first) / 2.0;
    (rig.app.pane.x_view, rig.app.pane.x_follow) = (Some([first, to]), false);
    rig.settle();
    let within = time.iter().filter(|t| **t <= to).count() as f64;
    assert_eq!(samples(&rig, a), within);
    assert!(samples(&rig, b) < of_all && within < all);
    assert!(rig.label(0, a).0.contains("time window"), "{}", rig.label(0, a).0);

    // The panel on the right lists what a row has, and does not ask for a unit of it.
    rig.act(Action::Select(Selection::Series(key(a))));
    assert!(rig
        .app
        .inspector
        .transform
        .is_some_and(|(rect, high)| high > 40.0 && rect.is_positive()));
    assert_eq!(rig.heads(0).len(), 3);
}

#[test]
fn a_table_is_right_under_its_bar_and_fills_its_room() {
    let Some(mut rig) = Rig::new("carbon") else { return };
    let speed = rig.series("run_1", "speed_1");
    rig.run(speed, "range");
    let table = rig.table(0).clone();
    assert_eq!(table.header.width(), table.rect.width());
    // All in one line, as high as a row is. From the left: what it is drawn as, what is hidden, the
    // export and the ×.
    let all = [table.shown, table.hide, table.export, table.close];
    assert!(all.iter().all(|rect| table.header.contains_rect(*rect)), "{all:?}");
    assert!(all.windows(2).all(|two| two[0].right() <= two[1].left()), "{all:?}");
    assert_eq!(table.header.height(), table.labels[0].2.height());
    assert_eq!(table.body.top(), table.header.bottom(), "no gap over the header of the table");
    let last = table.heads.last().unwrap();
    assert!((last.1.right() - table.body.right()).abs() < 1.0, "{last:?} in {:?}", table.body);
    assert_eq!(table.corner.left(), table.body.left());
    // What its values are relative to is in it as well.
    let row = table.labels[0].2.center();
    rig.click_right(row);
    rig.click(rig.menu(tr!("kpi-relative")));
    let table = rig.table(0).clone();
    let tag = table.relative.as_ref().expect("a tag").1;
    assert!(table.header.contains_rect(tag) && tag.right() <= table.shown.left(), "{tag:?}");
    assert_eq!(table.body.top(), table.header.bottom());
}
