//! HDF5 files in the viewer: what opens by itself in the list, names that plots share, and the
//! attributes that are read only once something is selected.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Pos2, RawInput, Rect, Vec2};
use multi_viewer::app::{Action, App, Selection, SeriesData};
use multi_viewer::files::{FileId, FileKind, SeriesKey, Status};
use multi_viewer::names::{FilePart, Legend, Named, SeriesPart};
use multi_viewer::post::MadeOf;
use multi_viewer::tree::{Confirm, Node, Row};
use tsmodel::{GroupId, Item, MetaValue};

const SIZE: Vec2 = Vec2::new(1500.0, 900.0);

struct Run {
    ctx: egui::Context,
    app: App,
}

impl Run {
    fn new() -> Run {
        let mut run = Run { ctx: egui::Context::default(), app: App::new() };
        run.frame();
        run
    }

    fn frame(&mut self) {
        self.frame_with(Vec::new());
    }

    fn frame_with(&mut self, events: Vec<egui::Event>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)),
            events,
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
        for _ in 0..3 {
            self.frame();
        }
    }

    fn act(&mut self, action: Action) {
        self.app.act(action);
        self.settle();
    }

    fn click(&mut self, pos: Pos2, button: egui::PointerButton) {
        self.frame_with(vec![egui::Event::PointerMoved(pos)]);
        self.frame();
        for pressed in [true, false] {
            let modifiers = egui::Modifiers::NONE;
            let event = egui::Event::PointerButton { pos, button, pressed, modifiers };
            self.frame_with(vec![event]);
        }
        self.settle();
    }

    /// Pick something from the menu that a right click there opens.
    fn from_menu(&mut self, pos: Pos2, item: &str) {
        self.click(pos, egui::PointerButton::Secondary);
        let menu = &self.app.tree.drawn.menu;
        let at = menu.iter().find(|(name, _)| name == item).map(|(_, rect)| rect.center());
        self.click(at.unwrap_or_else(|| panic!("{item}: {menu:?}")), egui::PointerButton::Primary);
    }

    /// Where a row of the inverted tree is that is no series.
    fn named(&self, name: &str, depth: usize) -> Pos2 {
        let all = &self.app.tree.drawn.named;
        let row = all.iter().find(|(is, deep, _)| (is.as_str(), *deep) == (name, depth));
        row.unwrap_or_else(|| panic!("{name}: {all:?}")).2.center()
    }

    /// All rows of the tree, each a dot further in than what it is in; and which are closed.
    fn outline(&self) -> Vec<String> {
        let app = &self.app;
        let line = |depth: usize, name: String, open: bool| {
            format!("{}{name}{}", ".".repeat(depth), if open { "" } else { " +" })
        };
        let row = |row: &Row| match row {
            Row::Named { called, depth, open, .. } => line(*depth, app.called(*called).0, *open),
            Row::Series { key, depth, by_file: true, .. } => {
                line(*depth, app.file_name(key.file).to_string(), true)
            }
            Row::Series { key, depth, .. } => line(*depth, app.series_name(*key).to_string(), true),
            Row::File { file, open, .. } => line(0, app.file_name(*file).to_string(), *open),
            Row::Group { file, group, depth, open, .. } => {
                line(*depth, app.dataset(*file).unwrap().group(*group).unwrap().name.clone(), *open)
            }
            Row::Empty { .. } => "nothing".to_owned(),
        };
        app.tree.rows.iter().map(row).collect()
    }

    fn plotted(&self) -> Vec<SeriesKey> {
        self.app.pane.model.plotted().collect()
    }

    fn open(&mut self, path: PathBuf) -> FileId {
        let id = self.app.open(path);
        self.settle();
        let file = self.app.file(id).unwrap();
        assert_eq!(file.status, Status::Ready);
        assert_eq!(file.format(), Some(FileKind::Hdf5));
        id
    }

    fn group(&self, file: FileId, name: &str) -> GroupId {
        let ds = self.app.dataset(file).unwrap();
        ds.groups.iter().find(|g| g.name == name).unwrap_or_else(|| panic!("no {name}")).id
    }

    /// The series `name` in the group `group`.
    fn series(&self, file: FileId, group: &str, name: &str) -> SeriesKey {
        let group = self.group(file, group);
        let ds = self.app.dataset(file).unwrap();
        let s = ds.series.iter().find(|s| s.group == Some(group) && s.name == name);
        SeriesKey { file, series: s.unwrap_or_else(|| panic!("no {name}")).id }
    }

    /// The groups listed, and whether each is open.
    fn groups(&self, file: FileId) -> Vec<(String, bool)> {
        let ds = self.app.dataset(file).unwrap();
        let row = |r: &Row| match r {
            Row::Group { group, open, .. } => Some((ds.group(*group).unwrap().name.clone(), *open)),
            _ => None,
        };
        self.app.tree.rows.iter().filter_map(row).collect()
    }
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated/hdf5").join(name)
}

/// A file made for one test, with datasets of `len` values at `paths`.
fn made(name: &str, groups: &[(&str, usize)]) -> PathBuf {
    let mut file = hdf5_pure::FileBuilder::new();
    for &(group, datasets) in groups {
        let mut g = file.create_group(group);
        for i in 0..datasets {
            g.create_dataset(&format!("x{i}")).with_f64_data(&[1.0, 2.0, 3.0]);
        }
        file.add_group(g.finish());
    }
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let path = dir.join(name);
    std::fs::write(&path, file.finish().unwrap()).unwrap();
    path
}

#[test]
fn nothing_is_read_before_it_is_plotted() {
    let mut run = Run::new();
    let file = run.open(fixture("runs.h5"));
    let handle = run.app.handle_of(file).unwrap();
    assert_eq!(handle.cache_bytes(), 0);

    let speed = run.series(file, "run_1", "speed_1");
    run.act(Action::Plot(speed));
    assert!(matches!(run.app.data.get(&speed), Some(SeriesData::Ready(_))));
    assert!(handle.is_cached(speed.series));
    let cached = handle.cache_bytes();
    assert!(cached > 0);

    // It stays when the plot is taken away: the next time it is there at once.
    run.act(Action::Unplot(speed));
    assert!(run.app.data.is_empty());
    assert_eq!(handle.cache_bytes(), cached);
}

#[test]
fn series_of_one_name_are_told_apart_by_their_groups() {
    let mut run = Run::new();
    let file = run.open(fixture("runs.h5"));
    let [a, b] = ["run_1", "run_2"].map(|g| run.series(file, g, "speed_1"));
    run.act(Action::Plot(a));
    assert_eq!(run.app.label(a), "speed_1 [km/h]", "alone, its name is enough");
    run.act(Action::Plot(b));
    assert_eq!(run.app.label(a), "run_1 › speed_1 [km/h]");
    assert_eq!(run.app.label(b), "run_2 › speed_1 [km/h]");
    let other = run.series(file, "run_2", "speed_2");
    run.act(Action::Plot(other));
    assert_eq!(run.app.label(other), "speed_2 [km/h]");
    run.act(Action::Unplot(a));
    assert_eq!(run.app.label(b), "speed_1 [km/h]");
}

#[test]
fn legends_say_the_names_or_the_aliases() {
    let mut run = Run::new();
    let file = run.open(fixture("runs.h5"));
    let [a, b] = ["run_1", "run_2"].map(|g| run.series(file, g, "speed_1"));
    run.act(Action::Plot(a));
    run.act(Action::Plot(b));
    run.act(Action::SetAlias(Named::Series(a), "  Before ".into()));
    assert_eq!(run.app.label(a), "Before • run_1 › speed_1 [km/h]");

    // The alias tells the two apart by itself.
    assert_eq!(run.app.legend(a), "Before [km/h]");
    assert_eq!(run.app.legend(b), "run_2 › speed_1 [km/h]");
    let says = |run: &mut Run, file, series, key| {
        run.app.settings.legend = Legend { file, series };
        run.app.legend(key).to_string()
    };
    let (none, name, alias) = (FilePart::None, FilePart::Name, FilePart::Alias);
    let (own, other) = (SeriesPart::Name, SeriesPart::Alias);
    assert_eq!(says(&mut run, none, own, a), "run_1 › speed_1 [km/h]");
    assert_eq!(says(&mut run, name, other, a), "runs.h5 › Before [km/h]");
    assert_eq!(says(&mut run, alias, other, a), "runs.h5 › Before [km/h]", "it has no alias yet");
    run.act(Action::SetAlias(Named::File(file), "Monday".into()));
    assert_eq!(says(&mut run, alias, other, a), "Monday › Before [km/h]");
    assert_eq!(says(&mut run, alias, own, b), "Monday › run_2 › speed_1 [km/h]");
    assert_eq!(says(&mut run, name, own, b), "runs.h5 › run_2 › speed_1 [km/h]");

    // One that is empty is none.
    run.act(Action::SetAlias(Named::Series(a), " ".into()));
    assert_eq!(run.app.label(a), "run_1 › speed_1 [km/h]");
}

/// The attribute `Alias` of a dataset is its alias from the start; it is changed and taken away as
/// any other.
#[test]
fn an_alias_in_the_file_is_taken_over() {
    let mut file = hdf5_pure::FileBuilder::new();
    let text = |s: &str| hdf5_pure::AttrValue::String(s.to_owned());
    file.create_dataset("ch_17")
        .with_f64_data(&[1.0, 2.0])
        .set_attr("Alias", text("Oil temperature"));
    file.create_dataset("ch_18").with_f64_data(&[1.0, 2.0]).set_attr("ALIAS_NAME", text("ch_18"));
    file.create_dataset("ch_19").with_f64_data(&[1.0, 2.0]);
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("aliases.h5");
    std::fs::write(&path, file.finish().unwrap()).unwrap();

    let mut run = Run::new();
    let file = run.open(path.clone());
    let ds = run.app.dataset(file).unwrap().clone();
    let key = |name: &str| {
        let series = ds.series.iter().find(|s| s.name == name).unwrap().id;
        SeriesKey { file, series }
    };
    let oil = key("ch_17");
    assert_eq!(run.app.series_name(oil), "Oil temperature • ch_17");
    // One that says no more than the name is none.
    assert_eq!(run.app.series_name(key("ch_18")), "ch_18");
    assert_eq!(run.app.series_name(key("ch_19")), "ch_19");

    // The search finds it by that, unless it is not to.
    let found = |run: &mut Run, by_alias: bool| {
        run.app.settings.search_aliases = by_alias;
        run.app.tree.search = "oil".into();
        run.settle();
        run.app.tree.matches
    };
    assert_eq!([found(&mut run, true), found(&mut run, false)], [1, 0]);

    run.act(Action::SetAlias(Named::Series(oil), "Water".into()));
    assert_eq!(run.app.series_name(oil), "Water • ch_17");
    run.act(Action::SetAlias(Named::Series(oil), String::new()));
    assert_eq!(run.app.series_name(oil), "ch_17");
    // Opened another time it has it again.
    run.act(Action::CloseFile(file));
    let file = run.open(path);
    assert_eq!(run.app.series_name(SeriesKey { file, ..oil }), "Oil temperature • ch_17");
}

#[test]
fn attributes_are_read_once_something_is_selected() {
    let mut run = Run::new();
    let file = run.open(fixture("runs.h5"));
    assert!(run.app.attributes.is_none());

    let speed = run.series(file, "run_1", "speed_2");
    run.act(Action::Select(Selection::Series(speed)));
    let of = |run: &Run, item: Item| {
        let a = run.app.attributes_of(file, item).expect("asked for");
        a.found.clone().expect("read").expect("readable")
    };
    let read = of(&run, Item::Series(speed.series));
    assert_eq!(read.get("Description"), Some(&MetaValue::Text("wheel 2".into())));
    assert_eq!(read.get("HDF5 path"), Some(&MetaValue::Text("/run_1/speed_2".into())));

    let group = run.group(file, "run_2");
    run.act(Action::Select(Selection::Group(file, group)));
    assert!(run.app.attributes_of(file, Item::Series(speed.series)).is_none());
    let read = of(&run, Item::Group(group));
    assert_eq!(read.get("Weather"), Some(&MetaValue::Text("dry".into())));

    run.act(Action::CloseFile(file));
    assert!(run.app.attributes.is_none());
}

#[test]
fn groups_of_much_stay_closed() {
    let mut run = Run::new();
    let few = run.open(made("few.h5", &[("a", 3), ("b", 4)]));
    assert_eq!(run.groups(few), [("a".to_owned(), true), ("b".to_owned(), true)]);
    run.act(Action::CloseFile(few));

    // Many datasets: the file is closed, and so is the group they are in once it is opened.
    let wide = run.open(made("wide.h5", &[("few", 5), ("many", 300)]));
    assert_eq!(run.groups(wide), []);
    run.app.tree.toggle(Node::File(wide), false);
    run.settle();
    assert_eq!(run.groups(wide), [("few".to_owned(), true), ("many".to_owned(), false)]);
    run.act(Action::CloseFile(wide));

    // Many groups: each is closed, however little is in it.
    let names: Vec<String> = (0..20).map(|i| format!("run_{i}")).collect();
    let groups: Vec<(&str, usize)> = names.iter().map(|n| (n.as_str(), 2)).collect();
    let many = run.open(made("many.h5", &groups));
    let listed = run.groups(many);
    assert_eq!(listed.len(), 20);
    assert!(listed.iter().all(|(_, open)| !open));
    assert_eq!(listed[2].0, "run_2", "in the order a person counts in");
    // A search opens what it finds.
    run.app.tree.search = "x1".into();
    run.settle();
    assert!(run.groups(many).iter().all(|(_, open)| *open));
}

#[test]
fn a_series_that_cannot_be_read_says_why() {
    let mut run = Run::new();
    let file = run.open(fixture("newest.h5"));
    let ds = run.app.dataset(file).unwrap().clone();
    let key = |name: &str| {
        let s = ds.series.iter().find(|s| s.name == name).unwrap();
        SeriesKey { file, series: s.id }
    };
    run.act(Action::Plot(key("plain")));
    run.act(Action::Plot(key("x")));
    assert!(matches!(run.app.data.get(&key("plain")), Some(SeriesData::Ready(_))));
    let Some(SeriesData::Failed(why)) = run.app.data.get(&key("x")) else { panic!("read") };
    assert!(why.contains("HDF5 2.0"), "{why}");
}

/// Two files with the same series, the second of which has one more and lacks a group.
fn twins(run: &mut Run, name: &str) -> [FileId; 2] {
    let made = |file: &str, runs: &[&str], more: bool| {
        let mut builder = hdf5_pure::FileBuilder::new();
        builder.create_dataset("load").with_f64_data(&[1.0, 2.0, 3.0]);
        for run in runs {
            let mut group = builder.create_group(run);
            group.create_dataset("speed").with_f64_data(&[1.0, 2.0, 3.0]);
            let mut engine = group.create_group("Engine");
            engine.create_dataset("speed").with_f64_data(&[4.0, 5.0, 6.0]);
            engine.create_dataset("torque").with_f64_data(&[7.0, 8.0, 9.0]);
            if more {
                engine.create_dataset("boost").with_f64_data(&[7.0, 8.0, 9.0]);
            }
            group.add_group(engine.finish());
            builder.add_group(group.finish());
        }
        let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(file);
        std::fs::write(&path, builder.finish().unwrap()).unwrap();
        path
    };
    [made("mon.h5", &["run_1", "run_2"], false), made("tue.h5", &["run_1"], true)]
        .map(|path| run.open(path))
}

#[test]
fn inverted_the_tree_has_what_files_share_together() {
    let mut run = Run::new();
    let [mon, tue] = twins(&mut run, "inverted");
    let usual = run.app.tree.rows.clone();
    run.app.tree.filters.inverted = true;
    run.settle();
    // By name, then by the groups from the innermost out, and then by file.
    let names = ["load", "speed", "torque", "boost"];
    let outline = [
        "load",
        ".mon.h5",
        ".tue.h5",
        "speed",
        ".run_1",
        "..mon.h5",
        "..tue.h5",
        ".Engine",
        "..run_1",
        "...mon.h5",
        "...tue.h5",
        "..run_2",
        "...mon.h5",
        ".run_2",
        "..mon.h5",
        "torque",
        ".Engine",
        "..run_1",
        "...mon.h5",
        "...tue.h5",
        "..run_2",
        "...mon.h5",
        "boost",
        ".Engine",
        "..run_1",
        "...tue.h5",
    ];
    assert_eq!(run.outline(), outline);
    let shown: Vec<_> = run.app.tree.drawn.named.iter().filter(|(_, deep, _)| *deep == 0).collect();
    assert!(shown.iter().map(|(name, ..)| name.as_str()).eq(names), "{shown:?}");

    // The box of a file is that of the one series that the way there leads to.
    let engine = |run: &Run, file, of: &str, name: &str| {
        let ds = run.app.dataset(file).unwrap();
        let there = |s: &&tsmodel::SeriesInfo| {
            let group = s.group.and_then(|g| ds.group(g));
            let above = group.and_then(|g| ds.group(g.parent?));
            s.name == name && above.is_some_and(|g| g.name == of)
        };
        SeriesKey { file, series: ds.series.iter().find(there).expect(name).id }
    };
    let speed = engine(&run, mon, "run_2", "speed");
    let drawn = run.app.tree.drawn.series.clone();
    let (_, tick, called) = drawn.iter().find(|(key, ..)| *key == speed).unwrap();
    assert!(called.starts_with("mon.h5"), "{called}");
    run.click(tick.center(), egui::PointerButton::Primary);
    assert_eq!(run.plotted(), [speed]);
    // An alias of the series is with it, for its name is elsewhere.
    run.act(Action::SetAlias(Named::Series(speed), "v".into()));
    let drawn = &run.app.tree.drawn.series;
    assert!(drawn.iter().any(|(key, _, called)| *key == speed && called.starts_with("v • mon.h5")));
    run.act(Action::SetAlias(Named::Series(speed), String::new()));
    run.act(Action::RemoveAll);

    // A name closes and opens, and everything below it with it.
    let caret = run.named("speed", 0);
    run.click(caret, egui::PointerButton::Primary);
    assert_eq!(run.app.selection, Selection::None);
    assert_eq!(run.app.tree.picked.as_ref().map(|picked| picked.below.len()), Some(6));
    let Some(&Row::Named { node, .. }) = run.app.tree.rows.iter().find(
        |row| matches!(row, Row::Named { called, .. } if run.app.called(*called).0 == "speed"),
    ) else {
        panic!("it is listed")
    };
    run.app.tree.toggle(Node::Named(node), true);
    run.settle();
    assert_eq!(run.outline().len(), outline.len() - 11);
    assert!(run.outline().contains(&"speed +".to_owned()));
    // What is selected otherwise takes its place, as there is one at a time.
    run.act(Action::Select(Selection::File(mon)));
    assert!(run.app.tree.picked.is_none());
    run.app.tree.toggle(Node::Named(node), false);

    // Without groups the files are right under the name, and say themselves where it is in them.
    run.app.tree.filters.flat = true;
    run.settle();
    assert_eq!(run.outline()[..4], ["load", ".mon.h5", ".tue.h5", "speed"]);
    let drawn = &run.app.tree.drawn.series;
    let called = drawn.iter().find(|(key, ..)| *key == speed).map(|(.., called)| called.as_str());
    assert!(called.unwrap().starts_with("mon.h5 › run_2 › Engine"), "{called:?}");
    run.app.tree.filters.flat = false;

    // The options and the search go by the same series as ever.
    run.app.tree.filters.sort_by_name = true;
    run.settle();
    let tops = run.outline().into_iter().filter(|line| !line.starts_with('.'));
    assert!(tops.eq(["boost", "load", "speed", "torque"]));
    run.app.tree.filters.file = Some(tue);
    run.app.tree.search = "spe*".into();
    run.settle();
    let found = ["speed", ".run_1", "..tue.h5", ".Engine", "..run_1", "...tue.h5"];
    assert_eq!((run.outline(), run.app.tree.matches), (found.map(str::to_owned).into(), 2));
    run.app.tree.search = "nowhere".into();
    run.settle();
    assert_eq!(run.outline(), ["nothing"]);

    // And back again nothing is another than it was.
    run.app.tree.search.clear();
    run.app.tree.filters = Default::default();
    run.act(Action::Select(Selection::None));
    assert_eq!(run.app.tree.rows, usual);
}

#[test]
fn select_all_of_a_row_takes_what_is_below_it() {
    let mut run = Run::new();
    let [mon, tue] = twins(&mut run, "select all");
    let names = |run: &Run| -> Vec<(FileId, String)> {
        let name = |key: SeriesKey| {
            let mut path = run.app.groups_of(key.into());
            let name = run.app.info(key).unwrap().name.as_str();
            path.push(name);
            (key.file, path.join("/"))
        };
        run.plotted().into_iter().map(name).collect()
    };
    let of = |file: FileId, all: &[&str]| -> Vec<(FileId, String)> {
        all.iter().map(|name| (file, (*name).to_owned())).collect()
    };
    // Of a file it is all there is in it, and of a group what is in the groups within that, too.
    let drawn = |run: &Run, of: MadeOf| {
        let rows = &run.app.tree.drawn.rows;
        rows.iter().find(|(is, _)| *is == of).expect("in sight").1.center()
    };
    let at = drawn(&run, MadeOf::File(tue));
    run.from_menu(at, "Select All");
    let all =
        ["load", "run_1/speed", "run_1/Engine/speed", "run_1/Engine/torque", "run_1/Engine/boost"];
    let sorted = |mut all: Vec<(FileId, String)>| {
        all.sort();
        all
    };
    assert_eq!(sorted(names(&run)), sorted(of(tue, &all)));
    // Then there is nothing left of it.
    run.from_menu(at, "Select All");
    assert_eq!(run.plotted().len(), 5);
    run.frame_with(vec![egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    run.act(Action::RemoveAll);
    let group = MadeOf::Group(mon, run.group(mon, "run_2"));
    let at = drawn(&run, group);
    run.from_menu(at, "Select All");
    let of_group = ["run_2/speed", "run_2/Engine/speed", "run_2/Engine/torque"];
    assert_eq!(sorted(names(&run)), sorted(of(mon, &of_group)));
    run.act(Action::RemoveAll);

    // The other way round it is what the files have in common.
    run.app.tree.filters.inverted = true;
    run.settle();
    let at = run.named("torque", 0);
    run.from_menu(at, "Select All");
    let mut torques = of(mon, &["run_1/Engine/torque"]);
    torques.extend(of(tue, &["run_1/Engine/torque"]));
    torques.extend(of(mon, &["run_2/Engine/torque"]));
    assert_eq!(names(&run), torques, "in the order they are listed in");
    run.act(Action::RemoveAll);
    let at = run.named("Engine", 1);
    run.from_menu(at, "Select All");
    assert!(names(&run).iter().all(|(_, name)| name.ends_with("Engine/speed")));
    assert_eq!(run.plotted().len(), 3);
    run.act(Action::RemoveAll);
    // With a search only of what that finds.
    run.app.tree.filters.file = Some(tue);
    run.settle();
    let at = run.named("speed", 0);
    run.from_menu(at, "Select All");
    assert_eq!(names(&run), of(tue, &["run_1/speed", "run_1/Engine/speed"]));
    run.act(Action::RemoveAll);
    run.app.tree.filters = Default::default();

    // Many are not plotted before that is asked.
    let wide = run.open(made("wide to select.h5", &[("many", 101)]));
    run.act(Action::CloseFile(mon));
    run.act(Action::CloseFile(tue));
    let at = drawn(&run, MadeOf::File(wide));
    run.from_menu(at, "Select All");
    assert!(run.plotted().is_empty());
    let asked = |c: &Option<Confirm>| matches!(c, Some(Confirm::Plot(keys)) if keys.len() == 101);
    assert!(asked(&run.app.tree.confirm));
}
