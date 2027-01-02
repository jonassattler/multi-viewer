//! HDF5 files in the viewer: what opens by itself in the list, names that plots share, and the
//! attributes that are read only once something is selected.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Pos2, RawInput, Rect, Vec2};
use multi_viewer::app::{Action, App, Selection, SeriesData};
use multi_viewer::channels::{Dimension, Layout};
use multi_viewer::files::{FileId, FileKind, SeriesKey, Status};
use multi_viewer::layout::{Dragged, GroupMode, Target};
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

    fn key(&mut self, key: egui::Key) {
        for pressed in [true, false] {
            self.frame_with(vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        self.settle();
    }

    fn double_click(&mut self, pos: Pos2) {
        self.frame_with(vec![egui::Event::PointerMoved(pos)]);
        self.frame();
        for _ in 0..2 {
            for pressed in [true, false] {
                let modifiers = egui::Modifiers::NONE;
                let event = egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers,
                };
                self.frame_with(vec![event]);
            }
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

    /// Plot from the Plot submenu of the menu that a right click there opens.
    fn plot_from_menu(&mut self, pos: Pos2) {
        self.plot_from_menu_as(pos, "each on its own");
    }

    fn plot_from_menu_as(&mut self, pos: Pos2, how: &str) {
        self.click(pos, egui::PointerButton::Secondary);
        let submenu = self
            .app
            .tree
            .drawn
            .menu
            .iter()
            .find(|(name, _)| name == "Plot")
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| panic!("Plot: {:?}", self.app.tree.drawn.menu));
        self.frame_with(vec![egui::Event::PointerMoved(submenu.center())]);
        self.settle();
        self.frame_with(vec![egui::Event::PointerMoved(
            submenu.right_center() - Vec2::new(4.0, 0.0),
        )]);
        self.settle();
        let inner = self
            .app
            .tree
            .drawn
            .menu
            .iter()
            .find(|(name, _)| name == how)
            .map(|(_, rect)| rect.center())
            .unwrap_or_else(|| panic!("{how}: {:?}", self.app.tree.drawn.menu));
        self.click(inner, egui::PointerButton::Primary);
    }

    /// All rows of the tree, each a dot further in than what it is in; and which are closed.
    fn outline(&self) -> Vec<String> {
        let app = &self.app;
        let line = |depth: usize, name: String, open: bool| {
            format!("{}{name}{}", ".".repeat(depth), if open { "" } else { " +" })
        };
        let row = |row: &Row| match row {
            Row::Series { key, depth, by_file: true, .. }
            | Row::Series { key, depth, as_file: true, .. } => {
                line(*depth, app.file_name(key.file).to_string(), true)
            }
            Row::Series { key, depth, .. } => line(*depth, app.series_name(*key).to_string(), true),
            Row::File { file, open, .. } => line(0, app.file_name(*file).to_string(), *open),
            Row::Group { file, group, depth, open, .. } => {
                line(*depth, app.dataset(*file).unwrap().group(*group).unwrap().name.clone(), *open)
            }
            Row::Dim { name, depth, open, .. } => line(*depth, name.clone(), *open),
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
fn grouped_by_channel_lists_the_same_names_together() {
    let mut run = Run::new();
    let [mon, _] = twins(&mut run, "by channel");
    run.app.tree.view.layout = Layout::Tree;
    run.app.tree.view.group_by = vec![Dimension::Channel];
    run.app.tree.open_groups.clear();
    run.settle();
    let tops: Vec<_> = run
        .outline()
        .into_iter()
        .filter(|line| !line.starts_with('.'))
        .map(|line| line.trim_end_matches(" +").to_owned())
        .collect();
    assert!(tops.iter().any(|n| n == "speed"), "{tops:?}");
    assert!(tops.iter().any(|n| n == "load"), "{tops:?}");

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
    let (_, tick, _) = drawn.iter().find(|(key, ..)| *key == speed).unwrap();
    run.double_click(tick.center());
    assert_eq!(run.plotted(), [speed]);
    run.act(Action::SetAlias(Named::Series(speed), "v".into()));
    let drawn = &run.app.tree.drawn.series;
    assert!(drawn.iter().any(|(key, _, called)| *key == speed && called.contains('v')));
    run.act(Action::SetAlias(Named::Series(speed), String::new()));
    run.act(Action::RemoveAll);

    run.app.tree.search = "spe*".into();
    run.settle();
    assert_eq!(run.app.tree.matches, 6);
    run.app.tree.search = "nowhere".into();
    run.settle();
    assert_eq!(run.app.tree.matches, 0);

    run.app.tree.search.clear();
    run.app.tree.view = Default::default();
    run.app.tree.filters = Default::default();
    run.act(Action::Select(Selection::None));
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
    let drawn = |run: &Run, of: MadeOf| {
        let rows = &run.app.tree.drawn.rows;
        rows.iter().find(|(is, _)| *is == of).expect("in sight").1.center()
    };
    let at = drawn(&run, MadeOf::File(tue));
    run.from_menu(at, "Select All");
    assert_eq!(run.app.tree.chosen.len(), 5);
    run.plot_from_menu(at);
    let all =
        ["load", "run_1/speed", "run_1/Engine/speed", "run_1/Engine/torque", "run_1/Engine/boost"];
    let sorted = |mut all: Vec<(FileId, String)>| {
        all.sort();
        all
    };
    assert_eq!(sorted(names(&run)), sorted(of(tue, &all)));
    run.act(Action::RemoveAll);
    run.app.tree.chosen.clear();
    let group = MadeOf::Group(mon, run.group(mon, "run_2"));
    let at = drawn(&run, group);
    run.from_menu(at, "Select All");
    assert_eq!(run.app.tree.chosen.len(), 3, "{:?}", run.app.tree.chosen);
    run.plot_from_menu(at);
    let of_group = ["run_2/speed", "run_2/Engine/speed", "run_2/Engine/torque"];
    assert_eq!(sorted(names(&run)), sorted(of(mon, &of_group)));
    run.act(Action::RemoveAll);

    run.app.tree.view.group_by = vec![Dimension::Channel];
    run.app.tree.open_groups.clear();
    run.settle();
    let at = run
        .app
        .tree
        .drawn
        .rows
        .iter()
        .find_map(|(of, rect)| matches!(of, MadeOf::Series(_)).then_some(rect.center()))
        .unwrap();
    let _ = at;
    run.app.tree.view = Default::default();
    run.settle();

    let wide = run.open(made("wide to select.h5", &[("many", 101)]));
    run.act(Action::CloseFile(mon));
    run.act(Action::CloseFile(tue));
    let at = drawn(&run, MadeOf::File(wide));
    run.from_menu(at, "Select All");
    run.plot_from_menu(at);
    assert!(run.plotted().is_empty());
    let asked = |c: &Option<Confirm>| matches!(c, Some(Confirm::Plot(keys)) if keys.len() == 101);
    assert!(asked(&run.app.tree.confirm));
}

/// A file of this name in a folder of its own, with a series in each of some groups, or without any.
fn placed(folder: &str, name: &str, groups: &[&str], series: &[&str]) -> PathBuf {
    let mut file = hdf5_pure::FileBuilder::new();
    for group in groups {
        let mut made = file.create_group(group);
        for series in series {
            made.create_dataset(series).with_f64_data(&[1.0, 2.0, 3.0]);
        }
        file.add_group(made.finish());
    }
    if groups.is_empty() {
        for series in series {
            file.create_dataset(series).with_f64_data(&[1.0, 2.0, 3.0]);
        }
    }
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(folder);
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, file.finish().unwrap()).unwrap();
    path
}

#[test]
fn files_of_one_name_are_each_listed_with_what_is_in_them() {
    let name = "50% of a+b.h5";
    for groups in [&["run"][..], &[]] {
        let mut run = Run::new();
        let one = run.open(placed("same name/one", name, groups, &["speed", "load"]));
        let two = run.open(placed("same name/two", name, groups, &["speed", "boost"]));
        let of = |run: &Run, file: FileId| -> Vec<String> {
            let keys = run.app.tree.rows.iter().filter_map(|row| match row {
                Row::Series { key, .. } if key.file == file => Some(*key),
                _ => None,
            });
            let mut names: Vec<_> = keys.map(|k| run.app.info(k).unwrap().name.clone()).collect();
            names.sort();
            names
        };
        let roots = |run: &Run| -> Vec<(FileId, bool)> {
            let root = |row: &Row| match row {
                Row::File { file, open, .. } => Some((*file, *open)),
                _ => None,
            };
            run.app.tree.rows.iter().filter_map(root).collect()
        };
        assert_eq!(roots(&run), [(one, true), (two, true)]);
        assert_eq!(of(&run, one), ["load", "speed"]);
        assert_eq!(of(&run, two), ["boost", "speed"]);

        // Each closes by itself, and stays as it is when another is opened.
        run.app.tree.toggle(Node::File(one), true);
        run.settle();
        assert_eq!(roots(&run), [(one, false), (two, true)]);
        let three = run.open(placed("same name/three", name, groups, &["speed"]));
        assert_eq!(roots(&run), [(one, false), (two, true), (three, true)]);
        assert_eq!(of(&run, two), ["boost", "speed"]);
        assert_eq!(of(&run, three), ["speed"]);

        // All of a file is all of that one.
        let rows = &run.app.tree.drawn.rows;
        let at = rows.iter().find(|(is, _)| *is == MadeOf::File(two)).unwrap().1.center();
        run.from_menu(at, "Select All");
        assert_eq!(run.app.tree.chosen.len(), 2);
        assert!(run.app.tree.chosen.iter().all(|key| key.file == two));
    }
}

#[test]
fn a_group_closed_in_a_search_stays_closed() {
    let mut run = Run::new();
    run.open(placed("closed", "a.h5", &[], &["speed", "load"]));
    run.app.tree.view.group_by = vec![Dimension::Unit];
    run.app.tree.search = "spe".into();
    run.settle();
    let group = |run: &Run| {
        let dim = |row: &Row| match row {
            Row::Dim { id, open, .. } => Some((id.clone(), *open)),
            _ => None,
        };
        run.app.tree.rows.iter().find_map(dim).expect("a group")
    };
    let (id, open) = group(&run);
    assert!(open, "a search opens what it finds");
    run.app.tree.open_groups.remove(&id);
    run.settle();
    assert_eq!(group(&run), (id.clone(), false));
    run.open(placed("closed", "b.h5", &[], &["speed"]));
    assert_eq!(group(&run), (id, false), "nor does another file open it");
}

#[test]
fn what_is_chosen_is_plotted_in_the_order_of_the_list() {
    let mut run = Run::new();
    let names: Vec<String> = (0..40).map(|i| format!("x{i}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let file = run.open(placed("order", "a.h5", &["run"], &names));
    let rows = &run.app.tree.drawn.rows;
    let at = rows.iter().find(|(is, _)| *is == MadeOf::File(file)).unwrap().1.center();
    run.from_menu(at, "Select All");
    let listed: Vec<SeriesKey> = run
        .app
        .tree
        .rows
        .iter()
        .filter_map(|row| match row {
            Row::Series { key, .. } => Some(*key),
            _ => None,
        })
        .collect();
    assert_eq!(listed.len(), 40);
    run.key(egui::Key::Enter);
    assert_eq!(run.plotted(), listed);
}

#[test]
fn enter_in_a_dialog_plots_nothing() {
    let mut run = Run::new();
    let file = run.open(placed("dialog", "a.h5", &["run"], &["speed", "load"]));
    let speed = run.series(file, "run", "speed");
    run.app.tree.chosen.insert(speed);
    run.app.tree.confirm = Some(Confirm::Plot(Vec::new()));
    run.settle();
    run.key(egui::Key::Enter);
    assert!(run.plotted().is_empty());
}

#[test]
fn many_are_not_plotted_on_one_axis_before_that_is_asked() {
    for how in ["all on one axis", "each unit on one axis"] {
        let mut run = Run::new();
        let file = run.open(made("wide to group.h5", &[("many", 101)]));
        let rows = &run.app.tree.drawn.rows;
        let at = rows.iter().find(|(is, _)| *is == MadeOf::File(file)).unwrap().1.center();
        run.plot_from_menu_as(at, how);
        assert!(run.plotted().is_empty(), "{how}");
        let Some(Confirm::PlotGroups(groups, _)) = &run.app.tree.confirm else { panic!("{how}") };
        assert_eq!(groups.iter().map(Vec::len).sum::<usize>(), 101);
    }
}

/// Folding a long series into its pyramid takes longer than a frame has.
#[test]
fn a_long_series_joins_a_plot_without_holding_up_the_window() {
    let mut file = hdf5_pure::FileBuilder::new();
    for (name, len) in [("a", 10), ("b", 10), ("long", 3_000_000)] {
        let values: Vec<f64> = (0..len).map(f64::from).collect();
        file.create_dataset(name).with_f64_data(&values);
    }
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("long to join.h5");
    std::fs::write(&path, file.finish().unwrap()).unwrap();

    let mut run = Run::new();
    let file = run.open(path);
    let ds = run.app.dataset(file).unwrap().clone();
    let key = |name: &str| {
        let series = ds.series.iter().find(|s| s.name == name).unwrap().id;
        SeriesKey { file, series }
    };
    let (a, b, long) = (key("a"), key("b"), key("long"));
    run.act(Action::PlotGroup(vec![a], GroupMode::Shared));
    let item = run.app.pane.model.item_of(a).unwrap();
    // Whether anything was made on another thread until the series is drawn.
    let apart = |run: &mut Run, key: SeriesKey| {
        run.app.act(Action::Drop(Dragged::Series(key), Target::Join(item)));
        let mut apart = false;
        let start = Instant::now();
        loop {
            run.frame();
            let ready = matches!(run.app.data.get(&key), Some(SeriesData::Ready(_)));
            apart |= ready && run.app.pane.building();
            if ready && !run.app.pane.building() && run.app.jobs.busy() == 0 {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(60));
            std::thread::sleep(Duration::from_millis(1));
        }
        run.settle();
        apart
    };
    assert!(!apart(&mut run, b), "what is short is there at once");
    assert!(apart(&mut run, long));
    assert_eq!(run.plotted(), [a, b, long]);
    let row = run.app.pane.last.rows().next().unwrap().id;
    let scene = run.app.pane.scene(row).unwrap();
    assert_eq!(scene.y_axes.len(), 3, "each has the axis it is to have");
}

/// A list has everything open: what opens and closes a node is shown and does nothing there,
/// and what the tree has closed is closed again once it is the tree that is shown.
#[test]
fn a_list_has_nothing_closed() {
    let mut run = Run::new();
    let [mon, tue] = twins(&mut run, "a list is open");
    let at = |run: &Run, of: MadeOf| {
        let rows = &run.app.tree.drawn.rows;
        rows.iter().find(|(is, _)| *is == of).expect("in sight").1.center()
    };
    let closed = |run: &Run| run.outline().iter().filter(|line| line.ends_with(" +")).count();
    let all = |run: &Run| {
        [mon, tue].map(|file| run.app.dataset(file).unwrap().series.len()).iter().sum::<usize>()
    };
    let run_1 = MadeOf::Group(tue, run.group(tue, "run_1"));
    run.from_menu(at(&run, MadeOf::File(mon)), "Collapse");
    run.from_menu(at(&run, run_1), "Collapse");
    let tree = run.outline();
    assert_eq!(closed(&run), 2, "{tree:?}");

    run.app.tree.view.layout = Layout::List;
    run.app.tree.view.group_by = vec![Dimension::File];
    run.settle();
    assert_eq!(closed(&run), 0, "{:?}", run.outline());
    let series = |row: &&Row| matches!(row, Row::Series { .. });
    assert_eq!(run.app.tree.rows.iter().filter(series).count(), all(&run));
    let list = run.outline();
    for of in [MadeOf::File(tue), run_1] {
        for item in ["Collapse", "Expand", "Expand all"] {
            run.from_menu(at(&run, of), item);
            run.key(egui::Key::Escape);
            assert_eq!(run.outline(), list, "{item}");
        }
        run.double_click(at(&run, of));
        assert_eq!(run.outline(), list, "a double click");
    }
    let button = run.app.tree.drawn.collapse_all.expect("the button");
    run.click(button.center(), egui::PointerButton::Primary);
    assert_eq!(run.outline(), list, "the button");

    run.app.tree.view = Default::default();
    run.settle();
    assert_eq!(run.outline(), tree, "the tree is as it was left");
    // And there they do what they say.
    run.from_menu(at(&run, MadeOf::File(mon)), "Expand");
    assert_eq!(closed(&run), 1, "{:?}", run.outline());
    let button = run.app.tree.drawn.collapse_all.expect("the button");
    run.click(button.center(), egui::PointerButton::Primary);
    assert!(run.outline().iter().all(|line| line.ends_with(" +")), "{:?}", run.outline());
}

/// With none of channel, unit and file chosen beside the search, the text is sought in all three:
/// in the list, and in what the search suggests.
#[test]
fn a_search_with_nothing_chosen_looks_everywhere() {
    use multi_viewer::typeahead::Kind;
    let mut run = Run::new();
    let [mon, tue] = twins(&mut run, "everywhere");
    let count = |run: &Run, file: FileId| run.app.dataset(file).unwrap().series.len();
    let found = |run: &mut Run, text: &str| {
        run.app.tree.search = text.into();
        run.settle();
        let kinds: Vec<Kind> = run.app.tree.suggest.list.iter().map(|s| s.kind).collect();
        (run.app.tree.matches, kinds)
    };
    // As it starts, only the names of channels are searched.
    assert_eq!(found(&mut run, "tue").0, 0);
    run.app.tree.view.clear_search_dimension();
    let (matches, kinds) = found(&mut run, "tue");
    assert_eq!(matches, count(&run, tue), "the channels of the file that is called so");
    assert!(kinds.contains(&Kind::File), "{kinds:?}");
    let (matches, kinds) = found(&mut run, "spe");
    assert_eq!(matches, 6, "by their names");
    assert!(kinds.contains(&Kind::Series), "{kinds:?}");
    // A unit, set by hand as these files have none.
    let torque = run.series(mon, "Engine", "torque");
    run.act(Action::SetUnit(torque, Some(tsmodel::Unit::from_raw("Nm"))));
    let (matches, kinds) = found(&mut run, "Nm");
    assert_eq!(matches, 1, "by its unit");
    assert!(kinds.contains(&Kind::Unit), "{kinds:?}");
    let series = |row: &&Row| matches!(row, Row::Series { .. });
    assert_eq!(run.app.tree.rows.iter().filter(series).count(), 1);
}
