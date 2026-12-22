//! HDF5 files in the viewer: what opens by itself in the list, names that plots share, and the
//! attributes that are read only once something is selected.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Pos2, RawInput, Rect, Vec2};
use multi_viewer::app::{Action, App, Selection, SeriesData};
use multi_viewer::files::{FileId, FileKind, SeriesKey, Status};
use multi_viewer::names::{FilePart, Legend, Named, SeriesPart};
use multi_viewer::tree::{Node, Row};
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
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)),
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
