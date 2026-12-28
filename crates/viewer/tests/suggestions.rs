//! What the search over the list suggests while something is typed in it, as a user has it: with
//! real keys and clicks, over files that have groups, aliases and names with spaces.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use multi_viewer::app::{Action, App};
use multi_viewer::files::{FileId, SeriesKey, Status};
use multi_viewer::names::Named;
use multi_viewer::tree::Row;
use multi_viewer::typeahead::Kind;

const SIZE: Vec2 = Vec2::new(1400.0, 900.0);

struct Rig {
    ctx: egui::Context,
    app: App,
    folder: PathBuf,
    files: Vec<FileId>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// Two drives, each with groups in a group and series of the same names in several of them.
fn drive(engine: &str) -> Vec<u8> {
    let time: Vec<f64> = (0..50).map(f64::from).collect();
    let mut file = hdf5_pure::FileBuilder::new();
    let mut vehicle = file.create_group("Vehicle");
    for (name, series) in
        [(engine, ["Oil Temp", "speed"]), ("Wheels", ["speed", "Front Left Pressure"])]
    {
        let mut group = vehicle.create_group(name);
        group.create_dataset("time").with_f64_data(&time);
        for one in series {
            group.create_dataset(one).with_f64_data(&time);
        }
        vehicle.add_group(group.finish());
    }
    file.add_group(vehicle.finish());
    file.finish().unwrap()
}

impl Rig {
    fn new(name: &str, files: &[(&str, &str)]) -> Rig {
        let folder = std::env::temp_dir()
            .join(format!("multi-viewer suggestions {name} {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let app = App::new();
        let mut rig = Rig { ctx: egui::Context::default(), app, folder, files: Vec::new() };
        rig.frame(vec![]);
        for (name, engine) in files {
            let path = rig.folder.join(name);
            std::fs::write(&path, drive(engine)).unwrap();
            let id = rig.app.open(path);
            rig.files.push(id);
        }
        rig.settle();
        rig
    }

    fn frame(&mut self, events: Vec<Event>) {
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
        self.frame(vec![]);
        while self.app.jobs.busy() > 0
            || self.app.files.iter().any(|f| matches!(f.status, Status::Opening | Status::Loading))
        {
            self.frame(vec![]);
            assert!(start.elapsed() < Duration::from_secs(60));
            std::thread::sleep(Duration::from_millis(1));
        }
        for _ in 0..3 {
            self.frame(vec![]);
        }
    }

    fn click(&mut self, at: Pos2) {
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![]);
        for pressed in [true, false] {
            let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
            self.frame(vec![Event::PointerButton { pos: at, button, pressed, modifiers }]);
            // As long as a finger takes.
            self.frame(vec![]);
        }
        self.settle();
    }

    fn press(&mut self, key: Key) {
        for pressed in [true, false] {
            let modifiers = Modifiers::NONE;
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }]);
        }
        self.settle();
    }

    fn field(&mut self) {
        let at = self.app.tree.drawn.head.unwrap().center();
        self.click(at);
    }

    fn write(&mut self, text: &str) {
        for c in text.chars() {
            self.frame(vec![Event::Text(c.to_string())]);
        }
        self.settle();
    }

    /// The suggestions that are shown, as they are drawn.
    fn shown(&self) -> Vec<(Kind, String)> {
        self.app.tree.drawn.suggested.iter().map(|(k, name, _)| (*k, name.clone())).collect()
    }

    fn take(&mut self, kind: Kind, name: &str) {
        let all = &self.app.tree.drawn.suggested;
        let one = all.iter().find(|(k, n, _)| (*k, n.as_str()) == (kind, name));
        let at = one.unwrap_or_else(|| panic!("no {kind:?} {name}: {all:?}")).2.center();
        self.click(at);
    }

    fn has_keys(&self) -> bool {
        let field = self.app.tree.drawn.search.unwrap();
        self.ctx.memory(|m| m.has_focus(field))
    }

    /// The series listed, with the group each is in.
    fn listed(&self) -> Vec<String> {
        let name = |key: &SeriesKey| {
            let ds = self.app.dataset(key.file).unwrap();
            let s = ds.series(key.series).unwrap();
            let group = s.group.and_then(|g| ds.group(g)).map_or("", |g| g.name.as_str());
            format!("{group}/{}", s.name)
        };
        let row = |row: &Row| match row {
            Row::Series { key, .. } => Some(name(key)),
            _ => None,
        };
        self.app.tree.rows.iter().filter_map(row).collect()
    }

    fn series(&self, file: FileId, name: &str) -> SeriesKey {
        let ds = self.app.dataset(file).unwrap();
        let s = ds.series.iter().find(|s| s.name == name).unwrap();
        SeriesKey { file, series: s.id }
    }
}

#[test]
fn typing_suggests_series_aliases_groups_and_files_each_with_its_tag() {
    let mut rig = Rig::new("kinds", &[("spring.h5", "Engine"), ("summer.h5", "Speedometer")]);
    let oil = rig.series(rig.files[0], "Oil Temp");
    rig.app.act(Action::SetAlias(Named::Series(oil), "special".into()));
    rig.settle();
    assert!(rig.shown().is_empty());
    rig.field();
    assert!(rig.shown().is_empty(), "nothing before something is typed");
    rig.write("sp");
    let shown = rig.shown();
    let want = [
        (Kind::Series, "speed"),
        (Kind::Alias, "special • Oil Temp"),
        (Kind::File, "spring.h5"),
        (Kind::Group, "summer.h5 › Vehicle › Speedometer"),
    ];
    for (kind, name) in want {
        assert!(shown.contains(&(kind, name.to_owned())), "{kind:?} {name}: {shown:?}");
    }
    assert_eq!(shown.len(), 4, "each name once: {shown:?}");
    // Right below the field, inside of the window.
    let head = rig.app.tree.drawn.head.unwrap();
    let first = rig.app.tree.drawn.suggested[0].2;
    assert!((first.top() - head.bottom()).abs() < 2.0, "{head:?} {first:?}");
    // The list goes on being searched while they are there.
    assert!(rig.listed().iter().all(|s| s.ends_with("speed") || s.ends_with("Oil Temp")));
    // Without aliases none is suggested.
    rig.app.settings.search_aliases = false;
    rig.settle();
    assert!(!rig.shown().iter().any(|(kind, _)| *kind == Kind::Alias), "{:?}", rig.shown());
}

#[test]
fn a_series_or_an_alias_completes_what_is_typed() {
    let mut rig = Rig::new("complete", &[("a.h5", "Engine")]);
    rig.field();
    rig.write("temp");
    rig.take(Kind::Series, "Oil Temp");
    // It has a space in it, and is one name all the same.
    assert_eq!(rig.app.tree.search, "\"Oil Temp\"");
    assert_eq!(rig.listed(), ["Engine/Oil Temp"]);
    assert!(rig.shown().is_empty() && rig.has_keys(), "they are gone, and the field has the keys");
    assert_eq!(rig.app.plotted_here(), [], "nothing is plotted");
    // What is typed next goes on after it.
    rig.write(" x");
    assert_eq!(rig.app.tree.search, "\"Oil Temp\" x");
    assert!(rig.listed().is_empty());

    let front = rig.series(rig.files[0], "Front Left Pressure");
    rig.app.act(Action::SetAlias(Named::Series(front), "p_fl".into()));
    // There is nothing to leave but the text.
    rig.press(Key::Escape);
    assert_eq!(rig.app.tree.search, "");
    rig.write("p_");
    rig.take(Kind::Alias, "p_fl • Front Left Pressure");
    assert_eq!(rig.app.tree.search, "p_fl");
    assert_eq!(rig.listed(), ["Wheels/Front Left Pressure"]);
}

#[test]
fn a_group_or_a_file_is_what_the_list_is_limited_to_until_its_tag_is_taken_off() {
    let mut rig = Rig::new("limits", &[("a.h5", "Engine"), ("b.h5", "Gearbox")]);
    rig.field();
    rig.write("whe");
    assert_eq!(rig.shown().len(), 2, "one in each file: {:?}", rig.shown());
    rig.take(Kind::Group, "b.h5 › Vehicle › Wheels");
    assert_eq!(rig.app.tree.search, "", "that was to find the group");
    assert_eq!(rig.listed(), ["Wheels/Front Left Pressure", "Wheels/speed", "Wheels/time"]);
    let [(Kind::Group, close)] = rig.app.tree.drawn.limits[..] else { panic!("no tag") };
    // Within it there is only what is in it.
    rig.write("speed");
    assert_eq!(rig.listed(), ["Wheels/speed"]);
    assert_eq!(rig.shown(), [], "there is nothing more to say than what is typed");
    rig.click(close.center());
    assert!(rig.app.tree.drawn.limits.is_empty() && rig.app.tree.filters.group.is_none());
    assert_eq!(rig.listed().len(), 4);

    // One with groups in it has what is in those.
    rig.app.tree.search.clear();
    rig.field();
    rig.write("vehi");
    rig.take(Kind::Group, "a.h5 › Vehicle");
    assert_eq!(rig.app.tree.matches, 6);

    // A file takes the place of the group, and is the one of the options.
    rig.write("b.h");
    assert_eq!(rig.shown(), [], "only what is listed is suggested");
    rig.press(Key::Escape);
    rig.app.tree.filters.group = None;
    rig.write("b.h");
    rig.take(Kind::File, "b.h5");
    assert_eq!(rig.app.tree.filters.file, Some(rig.files[1]));
    assert_eq!(rig.app.tree.matches, 6);
    assert!(matches!(rig.app.tree.drawn.limits[..], [(Kind::File, _)]));
    // With the file it is gone, or nothing would be listed and nobody could say why.
    rig.app.act(Action::CloseFile(rig.files[1]));
    rig.settle();
    assert!(rig.app.tree.drawn.limits.is_empty() && !rig.app.tree.searching());
}

#[test]
fn the_keys_go_through_them_and_leave_them() {
    let mut rig = Rig::new("keys", &[("a.h5", "Engine")]);
    rig.field();
    rig.write("e");
    let names: Vec<String> = rig.shown().into_iter().map(|(_, name)| name).collect();
    assert!(names.len() >= 4, "{names:?}");
    // Nothing is meant before a key goes to it: Enter does what it did.
    rig.press(Key::Enter);
    assert_eq!(rig.app.tree.search, "e");
    assert!(rig.shown().is_empty());
    rig.field();
    assert!(rig.shown().is_empty(), "they are there once something is typed");
    // The arrow brings them back, at the first one; up from there is the last one.
    rig.press(Key::ArrowDown);
    assert_eq!(rig.shown().len(), names.len());
    rig.press(Key::ArrowUp);
    rig.press(Key::ArrowDown);
    rig.press(Key::ArrowDown);
    let second = rig.app.tree.suggest.list[1].clone();
    rig.press(Key::Enter);
    assert!(rig.shown().is_empty() && rig.has_keys());
    match second.does {
        multi_viewer::tree::suggest::Does::Search(text) => assert_eq!(rig.app.tree.search, text),
        does => assert!(rig.app.tree.filters.group.is_some(), "{does:?}"),
    }

    // Escape leaves them and then clears the field, which keeps the keys.
    rig.app.tree.filters = Default::default();
    rig.app.tree.search.clear();
    rig.settle();
    rig.write("oi");
    assert!(!rig.shown().is_empty());
    rig.press(Key::Escape);
    assert!(rig.shown().is_empty() && rig.has_keys());
    assert_eq!(rig.app.tree.search, "oi");
    rig.press(Key::Escape);
    assert_eq!((rig.app.tree.search.as_str(), rig.has_keys()), ("", true));
    // A click beside them leaves them too.
    rig.write("oi");
    assert!(!rig.shown().is_empty());
    rig.click(Pos2::new(SIZE.x / 2.0, SIZE.y / 2.0));
    assert!(rig.shown().is_empty());
    assert_eq!(rig.app.tree.search, "oi");
}
