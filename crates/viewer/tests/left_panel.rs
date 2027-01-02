//! The left panel, as a user works it: what is over the list, what arranges the channels, and that
//! none of it makes the panel another width or plots what nobody asked for.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use multi_viewer::app::{Action, App, Selection, SeriesData};
use multi_viewer::carbon;
use multi_viewer::channels::{Arranged, By, Dimension, FilterChipKind, Levels};
use multi_viewer::files::{FileId, SeriesKey, Status};
use multi_viewer::settings::{LeftPanel, Settings, Theme};
use multi_viewer::tree::arrange::Which;
use multi_viewer::tree::Row;

use Dimension::{Channel, File, Group, Unit};

const SIZE: Vec2 = Vec2::new(1500.0, 900.0);

struct Rig {
    ctx: egui::Context,
    app: App,
    files: Vec<FileId>,
    time: f64,
    size: Vec2,
    /// What was painted last.
    shapes: Vec<egui::epaint::ClippedShape>,
}

/// A file with these series, each with a unit, in a group.
fn file(test: &str, name: &str, series: &[(&str, &str)]) -> PathBuf {
    file_of(test, name, "run", series)
}

fn file_of(test: &str, name: &str, group: &str, series: &[(&str, &str)]) -> PathBuf {
    file_with(test, name, &[(group, series)])
}

fn file_with(test: &str, name: &str, groups: &[(&str, &[(&str, &str)])]) -> PathBuf {
    let mut file = hdf5_pure::FileBuilder::new();
    let times: Vec<f64> = (0..50).map(|i| f64::from(i) * 0.1).collect();
    for (group, series) in groups {
        let mut group = file.create_group(group);
        group.create_dataset("time").with_f64_data(&times);
        for (name, unit) in *series {
            let samples: Vec<f64> = times.iter().map(|t| t.sin()).collect();
            let made = group.create_dataset(name).with_f64_data(&samples);
            made.set_attr("unit", hdf5_pure::AttrValue::String((*unit).to_owned()));
        }
        file.add_group(group.finish());
    }
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("left panel").join(test);
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, file.finish().unwrap()).unwrap();
    path
}

const MONDAY: [(&str, &str); 4] = [("speed", "km/h"), ("torque", "Nm"), ("force", "N"), ("b", "N")];
const TUESDAY: [(&str, &str); 3] = [("speed", "km/h"), ("Force", "N"), ("a", "bar")];

impl Rig {
    /// Without any files.
    fn empty() -> Rig {
        let mut rig = Rig {
            ctx: egui::Context::default(),
            app: App::new(),
            files: Vec::new(),
            time: 0.0,
            size: SIZE,
            shapes: Vec::new(),
        };
        rig.ctx.options_mut(|options| options.warn_on_id_clash = true);
        rig.frame(vec![]);
        rig
    }

    /// With two files, in a panel that is so wide.
    fn new(test: &str, wide: f32) -> Rig {
        let mut rig = Rig::empty();
        for (name, series) in [("tuesday.h5", &TUESDAY[..]), ("monday.h5", &MONDAY)] {
            rig.open(file(test, name, series));
        }
        rig.widen(wide);
        rig
    }

    fn open(&mut self, path: PathBuf) -> FileId {
        let id = self.app.open(path);
        self.files.push(id);
        self.settle();
        id
    }

    /// What the row of each series in sight says.
    fn said(&self) -> Vec<String> {
        self.app.tree.drawn.series.iter().map(|(.., text)| text.clone()).collect()
    }

    /// Turn the wheel over what is under the pointer.
    fn wheel(&mut self, by: f32) {
        self.frame(vec![Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: Vec2::new(0.0, by),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Modifiers::default(),
        }]);
        self.settle();
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.05;
        let modifiers = events.iter().find_map(|event| match event {
            Event::PointerButton { modifiers, .. } | Event::Key { modifiers, .. } => {
                Some(*modifiers)
            }
            _ => None,
        });
        let modified = [Event::ModifiersChanged(modifiers.unwrap_or_default())];
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.time),
            events: modified.into_iter().chain(events).collect(),
            ..RawInput::default()
        };
        let mut out = self.ctx.run_ui(input, |ui| self.app.draw(ui));
        self.shapes = std::mem::take(&mut out.shapes);
        out.drop_without_applying_deltas();
        let twice = multi_viewer::self_test::ids_used_twice(&self.shapes);
        assert!(twice.is_empty(), "{twice:?} by {:?}", self.app.tree.view.by);
    }

    fn settle(&mut self) {
        let start = Instant::now();
        loop {
            self.frame(vec![]);
            let reads = |f: &multi_viewer::files::OpenFile| {
                matches!(f.status, Status::Opening | Status::Loading)
            };
            let busy = self.app.jobs.busy() > 0
                || self.app.files.iter().any(reads)
                || self.app.data.values().any(|d| matches!(d, SeriesData::Loading))
                || self.app.pane.building();
            if !busy {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(60), "the viewer never settles");
            std::thread::sleep(Duration::from_millis(2));
        }
        (0..3).for_each(|_| self.frame(vec![]));
    }

    fn button(&mut self, pos: Pos2, button: PointerButton, pressed: bool, modifiers: Modifiers) {
        self.frame(vec![Event::PointerButton { pos, button, pressed, modifiers }]);
    }

    fn click_with(&mut self, pos: Pos2, modifiers: Modifiers) {
        // Long after the last one: two of them are no double click.
        self.time += 1.0;
        self.frame(vec![Event::PointerMoved(pos)]);
        self.button(pos, PointerButton::Primary, true, modifiers);
        self.button(pos, PointerButton::Primary, false, modifiers);
        (0..3).for_each(|_| self.frame(vec![]));
    }

    fn click(&mut self, rect: Rect) {
        self.click_with(rect.center(), Modifiers::NONE);
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.time += 1.0;
        self.frame(vec![Event::PointerMoved(from)]);
        self.button(from, PointerButton::Primary, true, Modifiers::NONE);
        for part in 1..=8 {
            let at = from + (to - from) * (part as f32 / 8.0);
            self.frame(vec![Event::PointerMoved(at)]);
        }
        self.button(to, PointerButton::Primary, false, Modifiers::NONE);
        (0..3).for_each(|_| self.frame(vec![]));
    }

    fn key(&mut self, key: Key) {
        for pressed in [true, false] {
            let modifiers = Modifiers::NONE;
            let event = Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
            self.frame(vec![event]);
        }
        (0..3).for_each(|_| self.frame(vec![]));
    }

    fn write(&mut self, text: &str) {
        for c in text.chars() {
            self.frame(vec![Event::Text(c.to_string())]);
        }
        (0..2).for_each(|_| self.frame(vec![]));
    }

    /// Where the panel ends, as the window has it.
    fn right(&self) -> f32 {
        self.app.tree.drawn.panel.unwrap().right()
    }

    /// Drag the panel's edge until it is so wide.
    fn widen(&mut self, wide: f32) {
        let edge = Pos2::new(self.right(), SIZE.y * 0.8);
        self.drag(edge, Pos2::new(wide, edge.y));
        self.settle();
        let now = self.right();
        assert!((now - wide).abs() < 2.0, "{now} is not {wide}");
    }

    fn view(&mut self, by: By) {
        let tab = self.app.tree.drawn.arrange.view(by).expect("the tab");
        self.click(tab);
        assert_eq!(self.app.tree.view.by.view, by);
    }

    fn block(&self, which: Which, dimension: Dimension) -> Rect {
        self.app.tree.drawn.arrange.block(which, dimension).expect("the block")
    }

    /// Open one of the two lists and take an entry of it.
    fn pick(&mut self, sort: bool, entry: &str) {
        let drawn = &self.app.tree.drawn.arrange;
        let field = if sort { drawn.sort } else { drawn.tabs }.expect("the field");
        self.click(field);
        let entries = &self.app.tree.drawn.arrange.entries;
        let at = entries.iter().find(|(name, _)| name == entry).expect("the entry").1;
        self.click(at);
    }

    /// What is listed, each a dot further in than what it is in.
    fn outline(&self) -> Vec<String> {
        let app = &self.app;
        let name = |key: &SeriesKey| app.info(*key).unwrap().name.clone();
        let file = |id: FileId| app.file(id).unwrap().name();
        let line = |depth: usize, name: String| format!("{}{name}", ".".repeat(depth));
        let row = |row: &Row| match row {
            Row::File { file: id, .. } => line(0, file(*id)),
            Row::Group { depth, .. } => line(*depth, "run".into()),
            Row::Dim { name, depth, .. } => line(*depth, name.clone()),
            Row::Series { key, depth, label } => {
                // Their units aside: what is said of those and of groups has tests of its own.
                let says = label.said(|part| matches!(part, Channel | File));
                let says = says.into_iter().map(|part| match part {
                    File => file(key.file),
                    _ => name(key),
                });
                line(*depth, says.collect::<Vec<_>>().join(" · "))
            }
            Row::Empty { .. } => "nothing".into(),
        };
        app.tree.rows.iter().map(row).collect()
    }

    fn series(&self, file: FileId, name: &str) -> SeriesKey {
        let ds = self.app.dataset(file).unwrap();
        SeriesKey { file, series: ds.series.iter().find(|s| s.name == name).unwrap().id }
    }

    fn at(&self, key: SeriesKey) -> Rect {
        let rows = &self.app.tree.drawn.series;
        rows.iter().find(|(is, ..)| *is == key).expect("in sight").1
    }
}

#[test]
fn enter_in_the_search_plots_nothing() {
    let mut rig = Rig::new("enter", 320.0);
    let speed = rig.series(rig.files[0], "speed");
    let at = rig.at(speed).center() + Vec2::new(40.0, 0.0);
    rig.click_with(at, Modifiers::NONE);
    assert!(rig.app.tree.chosen.contains(&speed));
    // Enter is for what is chosen as long as the search does not have the keys.
    rig.key(Key::Enter);
    rig.settle();
    assert_eq!(rig.app.plotted_here(), [speed]);
    rig.key(Key::Enter);
    assert_eq!(rig.app.plotted_here(), []);

    let field = rig.app.tree.drawn.head.unwrap();
    rig.click_with(field.left_center() + Vec2::new(60.0, 0.0), Modifiers::NONE);
    let has_keys = |rig: &Rig| {
        let field = rig.app.tree.drawn.search.unwrap();
        rig.ctx.memory(|m| m.has_focus(field))
    };
    assert!(has_keys(&rig));
    for text in ["", "sp", "eed", " nothing"] {
        rig.write(text);
        for _ in 0..3 {
            rig.key(Key::Enter);
            assert_eq!(rig.app.plotted_here(), [], "after {:?}", rig.app.tree.search);
            assert!(has_keys(&rig), "the search keeps the keys");
            assert!(!rig.app.tree.suggest.open, "what it suggests is gone");
        }
    }
    // What was chosen is so still, though the search does not find it.
    assert!(rig.app.tree.rows.iter().all(|row| matches!(row, Row::Empty { .. })));
    assert!(rig.app.tree.chosen.contains(&speed));
    rig.app.tree.search.clear();
    rig.settle();
    assert!(rig.app.tree.chosen.contains(&speed));
}

#[test]
fn nothing_in_the_panel_changes_its_width() {
    for (test, wide) in [("narrow", 200.0), ("first", 320.0), ("wide", 600.0)] {
        let mut rig = Rig::new(test, wide);
        let stays = |rig: &Rig, what: &str| {
            let now = rig.right();
            assert!((now - wide).abs() < 1.5, "{now} instead of {wide} after {what}");
            // And all of it is in that.
            let drawn = &rig.app.tree.drawn;
            let mut all: Vec<Rect> = drawn.arrange.blocks.iter().map(|(.., rect)| *rect).collect();
            all.extend(drawn.arrange.views.iter().map(|(_, rect)| *rect));
            all.extend(drawn.values.iter().map(|(_, rect)| *rect));
            all.extend(drawn.scopes.iter().map(|(_, rect)| *rect));
            all.extend(drawn.chips.iter().map(|(_, rect)| *rect));
            all.extend([drawn.arrange.sort, drawn.arrange.tabs].into_iter().flatten());
            all.extend(drawn.fold_all.map(|(rect, _)| rect));
            // That a block can be dragged is to be seen on it whatever room there is.
            let (blocks, grips) = (&drawn.arrange.blocks, &drawn.arrange.grips);
            assert_eq!(blocks.len(), grips.len());
            for ((.., block), (.., grip)) in blocks.iter().zip(grips) {
                assert!(block.contains(grip.center()), "{grip:?} is not on {block:?} after {what}");
            }
            for rect in all {
                let inside = rect.left() >= -0.5 && rect.right() <= wide + 1.5;
                assert!(inside, "{rect:?} is not in {wide} after {what}");
            }
        };
        stays(&rig, "opening files");
        for by in By::there(true) {
            rig.view(by);
            stays(&rig, "a tab");
        }
        for dimension in Dimension::ALL {
            let block = rig.block(Which::View, dimension);
            rig.click(block);
            stays(&rig, "a block");
        }
        for entry in ["Files", "Groups", "Units", "Channels", "Custom", "Descending"] {
            rig.pick(true, entry);
            stays(&rig, entry);
        }
        for entry in ["Files", "Groups", "Units", "Channels"] {
            rig.pick(false, entry);
            stays(&rig, entry);
            let value = rig.app.tree.drawn.values[1].1;
            rig.click(value);
            stays(&rig, "a value");
        }
        for dimension in Dimension::ALL {
            let scopes = rig.app.tree.drawn.scopes.clone();
            rig.click(scopes.iter().find(|(is, _)| *is == dimension).unwrap().1);
            stays(&rig, "what the search looks at");
        }
        let options = rig.app.tree.drawn.options.unwrap();
        rig.click(options);
        stays(&rig, "the options");
        for which in [Which::Color, Which::Label] {
            let block = rig.block(which, Unit);
            rig.click(block);
            stays(&rig, "a color or a label");
        }
        let options = rig.app.tree.drawn.options.unwrap();
        rig.click(options);
        for i in 0..6 {
            let name = format!("a unit that is called something long, {i}");
            rig.app.tree.view.filter.hide(Unit, name);
        }
        rig.settle();
        stays(&rig, "filters");
        rig.app.tree.search = "a text that is longer than the field is wide".into();
        rig.settle();
        stays(&rig, "a long search");
    }
}

/// In a window as low as it can be there is some of the list whatever is over it, and a gap between
/// the two: they are scrolled each by itself.
#[test]
fn in_a_low_window_the_list_keeps_its_place() {
    let mut rig = Rig::new("low", 320.0);
    rig.view(By::Custom);
    rig.pick(true, "Custom");
    rig.pick(false, "Units");
    let options = rig.app.tree.drawn.options.unwrap();
    rig.click(options);
    rig.app.tree.view.filter.hide(Unit, "bar".into());
    for (tall, scrolled) in [(1400.0, false), (500.0, true)] {
        rig.size = Vec2::new(SIZE.x, tall);
        rig.settle();
        rig.settle();
        let drawn = &rig.app.tree.drawn;
        let (controls, list) = (drawn.controls.unwrap(), drawn.list.unwrap());
        let gap = list.top() - controls.bottom();
        assert!(gap >= if scrolled { 8.0 } else { 0.0 }, "{controls:?} and {list:?}");
        assert!(list.height() > 71.0 && list.bottom() < tall - 40.0, "{list:?} of {tall}");
    }
}

#[test]
fn each_tab_lists_the_channels_its_way() {
    let mut rig = Rig::new("tabs", 320.0);
    assert_eq!(rig.app.tree.view.by, Arranged::default());
    // At first it is a list, as the files were opened.
    let list = rig.outline();
    assert_eq!(list[..2], ["a · tuesday.h5", "Force · tuesday.h5"]);
    assert_eq!(list.len(), 9);
    let tops = |rig: &Rig| -> Vec<String> {
        rig.outline().into_iter().filter(|line| !line.starts_with('.')).collect()
    };
    rig.view(By::One(File));
    assert_eq!(tops(&rig), ["tuesday.h5", "monday.h5"]);
    rig.view(By::One(Unit));
    assert_eq!(tops(&rig), ["(no unit)", "bar", "km/h", "N", "Nm"]);
    rig.view(By::One(Channel));
    assert_eq!(tops(&rig), ["a", "b", "Force", "force", "speed", "time", "torque"]);

    // By the user's own: units and the channels in them, whatever file they are of.
    rig.view(By::Custom);
    assert_eq!(rig.app.tree.view.by.groups(), [Unit, Channel]);
    let all = rig.outline();
    let n = all.iter().position(|line| line == "N").unwrap();
    assert_eq!(all[n..n + 4], ["N", ".Force · tuesday.h5", ".b · monday.h5", ".force · monday.h5"]);
    // With the files on they are what is above that, and with nothing on it is the list again.
    let files = rig.block(Which::View, File);
    rig.click(files);
    assert_eq!(rig.app.tree.view.by.groups(), [File, Unit, Channel]);
    assert_eq!(tops(&rig), ["tuesday.h5", "monday.h5"]);
    for dimension in [File, Unit, Channel] {
        let block = rig.block(Which::View, dimension);
        rig.click(block);
    }
    assert_eq!(rig.outline(), list);
    // Only the files are what the tab for files is.
    let files = rig.block(Which::View, File);
    rig.click(files);
    let own = rig.outline();
    rig.view(By::One(File));
    assert_eq!(rig.outline(), own);
}

#[test]
fn pills_are_dragged_into_an_order_and_moved_by_the_arrows() {
    let mut rig = Rig::new("blocks", 320.0);
    rig.view(By::Custom);
    let order = |rig: &Rig| rig.app.tree.view.by.view_custom.0.map(|(dimension, _)| dimension);
    assert_eq!(order(&rig), [File, Group, Unit, Channel]);
    let on = rig.app.tree.view.by.view_custom.on();
    // To the front of the others, and behind some of them again.
    let (from, to) = (rig.block(Which::View, Channel), rig.block(Which::View, File));
    rig.drag(from.center(), to.left_center());
    assert_eq!(order(&rig), [Channel, File, Group, Unit]);
    assert_eq!(on.len(), rig.app.tree.view.by.view_custom.on().len(), "a drag is no click");
    let (from, to) = (rig.block(Which::View, Channel), rig.block(Which::View, File));
    rig.drag(from.center(), to.right_center() + Vec2::new(6.0, 0.0));
    assert_eq!(order(&rig), [File, Channel, Group, Unit]);
    // Let go of where it was it stays there.
    let from = rig.block(Which::View, Channel).center();
    rig.drag(from, from + Vec2::new(8.0, 30.0));
    assert_eq!(order(&rig), [File, Channel, Group, Unit]);

    // The one that has the focus goes where the arrows say.
    let has_focus = |rig: &Rig| {
        let id = rig.ctx.memory(|m| m.focused())?;
        rig.ctx.read_response(id).map(|response| response.rect)
    };
    for _ in 0..300 {
        if has_focus(&rig) == Some(rig.block(Which::View, Unit)) {
            break;
        }
        rig.key(Key::Tab);
    }
    let was = order(&rig);
    rig.key(Key::ArrowLeft);
    assert_eq!(was, [File, Channel, Group, Unit]);
    assert_eq!(order(&rig), [File, Channel, Unit, Group]);
    assert_eq!(has_focus(&rig), Some(rig.block(Which::View, Unit)), "and keeps the focus");
    // Space is a click on it.
    assert!(rig.app.tree.view.by.view_custom.on().contains(&Unit));
    rig.key(Key::Space);
    assert!(!rig.app.tree.view.by.view_custom.on().contains(&Unit));
}

#[test]
fn channels_are_sorted_by_what_is_picked() {
    let mut rig = Rig::new("sort", 320.0);
    let first = |rig: &Rig, n: usize| rig.outline()[..n].to_vec();
    rig.pick(true, "Channels");
    assert_eq!(
        first(&rig, 4),
        ["a · tuesday.h5", "b · monday.h5", "Force · tuesday.h5", "force · monday.h5"]
    );
    rig.pick(true, "Descending");
    assert_eq!(first(&rig, 1), ["torque · monday.h5"]);
    rig.pick(true, "Ascending");
    rig.pick(true, "Files");
    assert_eq!(first(&rig, 2), ["b · monday.h5", "force · monday.h5"]);
    // By the user's own there are the blocks for it.
    assert!(rig.app.tree.drawn.arrange.block(Which::Sort, File).is_none());
    rig.pick(true, "Custom");
    assert_eq!(rig.app.tree.view.by.sorts(), [File, Group, Unit, Channel]);
    let (from, to) = (rig.block(Which::Sort, Unit), rig.block(Which::Sort, File));
    rig.drag(from.center(), to.left_center());
    assert_eq!(rig.app.tree.view.by.sorts(), [Unit, File, Group, Channel]);
    assert_eq!(first(&rig, 3), ["time · monday.h5", "time · tuesday.h5", "a · tuesday.h5"]);
    rig.pick(true, "None");
    assert_eq!(first(&rig, 2), ["a · tuesday.h5", "Force · tuesday.h5"]);
}

#[test]
fn the_values_take_all_of_the_width_and_scroll_where_the_list_does() {
    let mut rig = Rig::new("values", 320.0);
    let many: Vec<String> = (0..80).map(|i| format!("channel {i}")).collect();
    let many: Vec<(&str, &str)> = many.iter().map(|name| (name.as_str(), "N")).collect();
    rig.app.open(file("values", "many.h5", &many));
    rig.settle();
    rig.pick(false, "Channels");
    let tree = &rig.app.tree;
    let (values, head) = (tree.drawn.values_in.unwrap(), tree.drawn.head.unwrap());
    let row = tree.drawn.rows[0].1;
    // Both have a scroll bar, at the right edge of the panel's content.
    assert!((values.right() - row.right()).abs() < 0.5, "{values:?} and {row:?}");
    assert!((values.left() - head.left()).abs() < 0.5 && values.width() > head.width() - 16.0);
    // No more are drawn than are in sight.
    assert!(tree.drawn.values.len() < 40, "{}", tree.drawn.values.len());
    assert_eq!(tree.tabs.len(), 87);

    // One of them is what is listed then, and with Ctrl another one too.
    rig.pick(false, "Files");
    let value = |rig: &Rig, name: Option<&str>| {
        let values = &rig.app.tree.drawn.values;
        values.iter().find(|(is, _)| is.as_deref() == name).expect("the value").1
    };
    let at = value(&rig, Some("monday.h5"));
    rig.click(at);
    assert_eq!(rig.outline().len(), 5);
    // There is one file only: nothing says which.
    assert_eq!(rig.outline()[0], "b");
    let at = value(&rig, Some("tuesday.h5"));
    rig.click_with(at.center(), Modifiers::COMMAND);
    assert_eq!(rig.outline().len(), 9);
    let at = value(&rig, None);
    rig.click(at);
    assert_eq!(rig.outline().len(), 9 + 81);
    // What was picked of something else is no value of this.
    let at = value(&rig, Some("monday.h5"));
    rig.click(at);
    rig.pick(false, "Units");
    assert!(rig.app.tree.view.tab_selection.is_empty());
}

#[test]
fn what_is_hidden_has_a_tag_that_brings_it_back() {
    let mut rig = Rig::new("chips", 320.0);
    rig.app.tree.view.filter.allow_only(Unit, "N".into());
    rig.settle();
    assert_eq!(rig.outline().len(), 3);
    rig.app.tree.view.filter.hide(Unit, "N".into());
    rig.settle();
    assert_eq!(rig.outline(), ["nothing"], "the last one that was allowed is hidden");
    let chip = |rig: &Rig, hide: bool| {
        let is = |(chip, _): &&(FilterChipKind, Rect)| matches!(chip, FilterChipKind::Dimension { hide: is, .. } if *is == hide);
        rig.app.tree.drawn.chips.iter().find(is).expect("the tag").1
    };
    let at = chip(&rig, true);
    rig.click(at);
    assert_eq!(rig.outline().len(), 3);
    let at = chip(&rig, false);
    rig.click(at);
    assert_eq!(rig.outline().len(), 9);

    // What was hidden or shown alone of a file is forgotten with that.
    let key = rig.series(rig.files[0], "speed");
    rig.app.tree.view.filter.allow_only_channels(&[key]);
    rig.app.tree.chosen.insert(key);
    rig.settle();
    assert_eq!(rig.outline().len(), 1);
    rig.app.act(Action::CloseFile(rig.files[0]));
    rig.settle();
    assert_eq!(rig.outline().len(), 5);
    assert!(rig.app.tree.chosen.is_empty());
}

#[test]
fn a_result_is_found_by_its_name_and_goes_where_its_source_goes() {
    // Without Python there are none to look for; postprocessing.rs has those that there are.
    let mut rig = Rig::new("selection", 320.0);
    let speed = rig.series(rig.files[1], "speed");
    rig.app.act(Action::Plot(speed));
    rig.settle();
    rig.app.tree.filters.only_plotted = true;
    rig.settle();
    assert_eq!(rig.outline(), ["speed · monday.h5"]);
    assert_eq!(rig.app.tree.matches, 1);
}

#[test]
fn the_open_files_are_over_the_search_unless_they_are_switched_off() {
    let mut rig = Rig::new("open files", 320.0);
    let (files, head) = (rig.app.tree.drawn.open_files.unwrap(), rig.app.tree.drawn.head.unwrap());
    // A ground from edge to edge, and something between that and the search.
    assert!(files.left() <= 0.5 && (files.right() - rig.right()).abs() < 1.5, "{files:?}");
    assert!(head.top() - files.bottom() >= 8.0, "{files:?} {head:?}");
    // Folded away by what they are called, and there again.
    let called = rig.app.tree.drawn.open_files_head.unwrap();
    rig.click(called);
    let folded = rig.app.tree.drawn.open_files.unwrap();
    assert!(folded.height() < called.height() + 1.0 && rig.app.tree.drawn.files.is_empty());
    assert!(rig.app.tree.drawn.head.unwrap().top() < head.top());
    rig.click(called);
    assert_eq!(rig.app.tree.drawn.open_files, Some(files));
    // The × of one closes it, and no other, at the right edge wherever the file is listed.
    rig.view(By::Custom);
    rig.app.tree.view.by.view_custom = Levels::of(&[Unit, File]);
    rig.settle();
    let edge = |rect: &Rect| rect.right() > 290.0 && rect.width() == 24.0;
    let closes = &rig.app.tree.drawn.closes;
    assert!(closes.len() > 4 && closes.iter().all(|(_, rect)| edge(rect)), "{closes:?}");
    let [tuesday, monday] = rig.files[..] else { panic!("two files") };
    let close = rig.app.tree.drawn.closes.iter().find(|(id, _)| *id == tuesday).unwrap().1;
    rig.click(close);
    let left: Vec<FileId> = rig.app.files.iter().map(|file| file.id).collect();
    assert_eq!(left, [monday]);
    let settings = Settings {
        left_panel: LeftPanel { open_files: false, ..LeftPanel::default() },
        ..rig.app.settings.clone()
    };
    rig.app.set_settings(settings);
    rig.settle();
    assert!(rig.app.tree.drawn.open_files.is_none());
    assert!(rig.app.tree.drawn.files.is_empty());
    assert!(rig.app.tree.drawn.head.unwrap().top() < files.bottom());
}

/// However the channels are put into groups, each thing in the panel is one of its own to egui: a file is
/// in as many groups as it has units, and each of its rows has an ×. [`Rig::frame`] looks at every frame.
#[test]
fn no_two_things_in_the_panel_have_one_id() {
    let mut rig = Rig::empty();
    rig.size = Vec2::new(1500.0, 2400.0);
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated");
    for path in ["rpc3/many_channels.rsp", "hdf5/runs.h5", "mdf/v410_numeric.mf4"] {
        rig.open(data.join(path));
    }
    rig.open(file("ids", "monday.h5", &MONDAY));
    // Every choice of them, in every order.
    let mut ways: Vec<Vec<Dimension>> = vec![Vec::new()];
    let mut from = 0;
    while from < ways.len() {
        for dimension in Dimension::ALL {
            if !ways[from].contains(&dimension) {
                let more = ways[from].iter().copied().chain([dimension]).collect();
                ways.push(more);
            }
        }
        from += 1;
    }
    assert_eq!(ways.len(), 1 + 4 + 12 + 24 + 24);
    let mut several = 0;
    for way in ways {
        rig.app.tree.view.group_by(&way);
        (0..2).for_each(|_| rig.frame(vec![]));
        let (fold, open) = rig.app.tree.drawn.fold_all.unwrap();
        if open == Some(true) {
            rig.click(fold);
        }
        if open.is_some() {
            let (fold, _) = rig.app.tree.drawn.fold_all.unwrap();
            rig.click(fold);
        }
        let closes = &rig.app.tree.drawn.closes;
        several += usize::from(rig.files.iter().any(|id| {
            let rows = closes.iter().filter(|(of, _)| of == id).count();
            rows > 2
        }));
    }
    assert!(several > 10, "files were in several groups at once in {several} of them");
}

/// Two series of one name in two groups of a file are told apart, by what their groups do not have in
/// common, as long as the tree does not say that above them.
#[test]
fn a_row_says_what_the_tree_does_not() {
    let mut rig = Rig::empty();
    let all: [(&str, &str); 2] = [("oil", "K"), ("fan", "rpm")];
    rig.open(file_with("labels", "a.h5", &[("run 1", &all), ("run 2", &all)]));
    rig.widen(600.0);
    let hides = |rig: &mut Rig| {
        rig.app.tree.filters.hide_unplottable = true;
        rig.app.tree.search = "oil".into();
        rig.settle();
    };
    hides(&mut rig);
    assert_eq!(rig.said(), ["oil · run 1K", "oil · run 2K"], "the unit is set apart by a gap");
    rig.view(By::One(Unit));
    assert_eq!(rig.said(), ["oil · run 1", "oil · run 2"]);
    rig.view(By::One(Group));
    assert_eq!(rig.said(), ["oilK", "oilK"]);
    rig.view(By::One(File));
    assert_eq!(rig.said(), ["oilK", "oilK"], "its groups are in the tree with a file");
    rig.view(By::One(Channel));
    assert_eq!(rig.said(), ["run 1K", "run 2K"]);

    // Of several files that is said too.
    rig.open(file_with("labels", "b.h5", &[("run 1", &all)]));
    rig.view(By::Nothing);
    let three = ["oil · a.h5 · run 1K", "oil · a.h5 · run 2K", "oil · b.h5 · run 1K"];
    assert_eq!(rig.said(), three);
    rig.view(By::One(Unit));
    assert_eq!(rig.said(), three.map(|said| &said[..said.len() - 1]));

    // What is said, and in what order, is set among the options.
    rig.view(By::Nothing);
    let options = rig.app.tree.drawn.options.unwrap();
    rig.click(options);
    let block = rig.block(Which::Label, File);
    rig.click(block);
    assert_eq!(rig.said()[..2], ["oil · run 1K", "oil · run 2K"]);
    let (group, channel) = (rig.block(Which::Label, Group), rig.block(Which::Label, Channel));
    rig.drag(group.center(), channel.left_center());
    assert_eq!(rig.said()[..2], ["run 1 · oilK", "run 2 · oilK"]);
    // With nothing of it on they have their names.
    for dimension in [Channel, Group, Unit] {
        let block = rig.block(Which::Label, dimension);
        rig.click(block);
    }
    assert_eq!(rig.said()[..2], ["oil", "oil"]);
}

/// Where there is no room for all of it, each part is cut, and what tells two apart is still there.
#[test]
fn in_a_narrow_panel_a_row_still_says_the_groups() {
    let mut rig = Rig::empty();
    let all = [("temperature of the oil in the gearbox", "degC")];
    let groups = [("run 1", &all[..]), ("run 2", &all)];
    rig.open(file_with("narrow labels", "a file with a long name.h5", &groups));
    rig.open(file_with("narrow labels", "another one of the same.h5", &groups));
    rig.app.tree.search = "oil".into();
    rig.widen(420.0);
    let said = rig.said();
    assert_eq!(said.len(), 4, "{said:?}");
    for (i, one) in said.iter().enumerate() {
        assert!(one.contains(["run 1", "run 2"][i % 2]), "{said:?}");
        assert!(one.contains('…') && one.ends_with("degC"), "{said:?}");
        assert!(!said[..i].contains(one), "{said:?}");
    }
    rig.widen(200.0);
    assert!(rig.said().iter().all(|one| one.starts_with("t") && !one.starts_with("…")));
}

/// What opens the options has a ground under the pointer: it is as far from what is over it, whatever
/// that is, and touches nothing.
#[test]
fn what_opens_the_options_touches_nothing() {
    let mut rig = Rig::new("options", 320.0);
    let gap = |rig: &Rig| {
        let drawn = &rig.app.tree.drawn;
        let fields = [drawn.arrange.sort, drawn.arrange.tabs].into_iter().flatten();
        let blocks = drawn.arrange.blocks.iter().filter(|(of, ..)| *of == Which::Sort);
        let above = fields.chain(blocks.map(|(.., rect)| *rect));
        let above = above.chain(drawn.values.iter().map(|(_, rect)| *rect));
        let bottom = above.map(|rect| rect.bottom()).fold(0.0, f32::max);
        drawn.options.unwrap().top() - bottom
    };
    let at_first = gap(&rig);
    assert!(at_first >= 8.0, "{at_first}");
    rig.pick(true, "Custom");
    assert!((gap(&rig) - at_first).abs() < 0.5, "{} under the blocks", gap(&rig));
    rig.pick(false, "Units");
    assert!((gap(&rig) - at_first).abs() < 0.5, "{} under the tabs", gap(&rig));
}

/// Every chevron is there, and those are faint that are no step in the order of what is on.
#[test]
fn chevrons_lead_from_one_block_that_is_on_to_the_next() {
    let mut rig = Rig::new("chevrons", 320.0);
    rig.view(By::Custom);
    let steps = |rig: &Rig| {
        let steps = &rig.app.tree.drawn.arrange.steps;
        steps.iter().filter(|(of, ..)| *of == Which::View).map(|(_, on, _)| *on).collect::<Vec<_>>()
    };
    rig.app.tree.view.by.view_custom =
        Levels([(File, false), (Group, true), (Unit, false), (Channel, true)]);
    rig.settle();
    assert_eq!(steps(&rig), [false, true, true]);
    let block = rig.block(Which::View, Channel);
    rig.click(block);
    assert_eq!(steps(&rig), [false; 3]);
    let block = rig.block(Which::View, File);
    rig.click(block);
    assert_eq!(steps(&rig), [true, false, false]);
}

/// What is said of a series under the pointer is on the ground that all such hints have, which is the
/// inverse of the window's, in both themes.
#[test]
fn the_card_of_a_series_is_on_the_ground_of_all_hints() {
    for theme in [Theme::Light, Theme::Dark] {
        let mut rig = Rig::new("card", 320.0);
        rig.app.set_settings(Settings { theme, ..rig.app.settings.clone() });
        rig.settle();
        let ground = carbon::tokens(theme == Theme::Dark).background_inverse;
        let card = |rig: &Rig| {
            let of = |shape: &egui::Shape| match shape {
                egui::Shape::Rect(r) if r.fill == ground => Some(r.rect),
                _ => None,
            };
            rig.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Vec(shapes) => shapes.iter().find_map(of),
                shape => of(shape),
            })
        };
        let speed = rig.series(rig.files[0], "speed");
        let hover = |rig: &mut Rig, at: Pos2| {
            rig.frame(vec![Event::PointerMoved(at)]);
            (0..60).for_each(|_| rig.frame(vec![]));
        };
        hover(&mut rig, Pos2::new(900.0, 890.0));
        assert_eq!(card(&rig), None, "{theme:?}");
        let row = rig.at(speed).center() + Vec2::new(40.0, 0.0);
        hover(&mut rig, row);
        let card = card(&rig).expect("the card");
        // As wide as all hints are at the most, whatever there is to say of its time.
        assert!(card.width() > 100.0 && card.width() <= 290.0, "{theme:?}: {card:?}");
    }
}

#[test]
fn what_the_dialog_sets_is_there_at_once_and_at_the_next_start() {
    let mut rig = Rig::new("dialog", 320.0);
    let options = rig.app.chrome.options.unwrap();
    rig.click(options);
    let item = rig.app.chrome.left_panel_item.expect("the item in the menu");
    rig.click(item);
    let geom = |rig: &Rig| rig.app.chrome.left_panel_settings.clone().expect("the dialog");

    // It is where it stays, and does not grow into it.
    let opened = geom(&rig).rect;
    rig.settle();
    let now = geom(&rig).rect;
    assert!((now.height() - opened.height()).abs() < 1.0, "{opened:?}, and then {now:?}");
    // A channel is shown as it would be listed. In a list it says all there is to say of it.
    assert_eq!(geom(&rig).example, ["speed · test_drive.h5 · run_1 · km/h"]);
    // The same controls as in the panel, which stays as it is meanwhile.
    let at = geom(&rig).arrange.view(By::Custom).unwrap();
    rig.click(at);
    let at = geom(&rig).arrange.block(Which::View, File).unwrap();
    rig.click(at);
    let at = geom(&rig).arrange.sort.unwrap();
    rig.click(at);
    let entry = geom(&rig).arrange.entries.iter().find(|(name, _)| name == "Custom").unwrap().1;
    rig.click(entry);
    let (from, to) = (Channel, File);
    let block = |rig: &Rig, of| geom(rig).arrange.block(Which::Sort, of).unwrap();
    let (from, to) = (block(&rig, from), block(&rig, to));
    rig.drag(from.center(), to.left_center());
    // What the folders say is not in the row, and the folders are there to be seen.
    assert_eq!(geom(&rig).example, ["test_drive.h5", "km/h", "speed · run_1"]);
    // In a window as low as this the last of it is scrolled to.
    let middle = geom(&rig).rect.center();
    rig.frame(vec![Event::PointerMoved(middle)]);
    rig.wheel(-2000.0);
    for which in [Which::Color, Which::Label] {
        let at = geom(&rig).arrange.block(which, Unit).unwrap();
        assert!(at.bottom() < geom(&rig).apply.top(), "{which:?} at {at:?}");
        rig.click(at);
    }
    assert_eq!(geom(&rig).example, ["test_drive.h5", "km/h", "speed · run_1"]);
    rig.frame(vec![Event::PointerMoved(middle)]);
    rig.wheel(2000.0);
    let at = geom(&rig).open_files;
    rig.click(at);
    assert_eq!(rig.app.tree.view.by, Arranged::default());
    assert!(rig.app.tree.drawn.open_files.is_some());

    let want = LeftPanel {
        open_files: false,
        by: Arranged {
            view: By::Custom,
            view_custom: Levels([(File, true), (Group, false), (Unit, true), (Channel, true)]),
            sort: By::Custom,
            sort_custom: Levels::of(&[Channel, File, Group, Unit]),
            color: Levels([(File, false), (Group, false), (Unit, true), (Channel, false)]),
            label: Levels([(Channel, true), (File, true), (Group, true), (Unit, false)]),
            ..Arranged::default()
        },
    };
    let at = geom(&rig).apply;
    rig.click(at);
    assert!(rig.app.chrome.left_panel_settings.is_none());
    assert_eq!(rig.app.settings.left_panel, want);
    assert_eq!(rig.app.tree.view.by, want.by);
    assert!(rig.app.tree.drawn.open_files.is_none());

    // Written and read, as it is from one run to the next.
    let text = serde_json::to_string(&rig.app.settings).unwrap();
    let read: Settings = serde_json::from_str(&text).unwrap();
    let mut next = App::new();
    next.set_settings(read);
    assert_eq!(next.tree.view.by, want.by);
    // What the user does in the panel then is for that run, and no setting changes it.
    next.tree.view.open(By::Nothing);
    next.set_settings(Settings { only_seconds: true, ..next.settings.clone() });
    assert_eq!(next.tree.view.by.view, By::Nothing);

    // Escape leaves everything as it is.
    rig.app.left_panel_draft = Some(LeftPanel::default());
    rig.settle();
    rig.key(Key::Escape);
    assert!(rig.app.left_panel_draft.is_none());
    assert_eq!(rig.app.settings.left_panel, want);
}

#[test]
fn a_selected_line_has_an_outline_only_if_that_is_set() {
    let mut rig = Rig::new("outline", 320.0);
    let [a, b] = ["speed", "force"].map(|name| rig.series(rig.files[1], name));
    for key in [a, b] {
        rig.app.act(Action::Plot(key));
    }
    rig.settle();
    let front = |rig: &Rig, key| {
        let (row, line) = rig.app.pane.line_of(key).unwrap();
        rig.app.pane.figure(row).unwrap().line_bool(line, "front").unwrap()
    };
    rig.app.act(Action::Pick(a));
    rig.settle();
    assert_eq!([front(&rig, a), front(&rig, b)], [true, false]);
    rig.app.set_settings(Settings { outline_selected: false, ..rig.app.settings.clone() });
    rig.settle();
    assert_eq!(rig.app.selection, Selection::Series(a));
    assert_eq!([front(&rig, a), front(&rig, b)], [false, false], "it is drawn as it was");
}

#[test]
fn a_drag_brings_what_is_chosen_and_one_that_is_called_off_leaves_nothing() {
    let mut rig = Rig::new("drag", 320.0);
    let [a, b, c] = ["b", "force", "speed"].map(|name| rig.series(rig.files[1], name));
    let row = |rig: &Rig, key| rig.at(key).center() + Vec2::new(40.0, 0.0);
    let at = row(&rig, a);
    rig.click_with(at, Modifiers::NONE);
    let at = row(&rig, b);
    rig.click_with(at, Modifiers::COMMAND);
    assert_eq!(rig.app.tree.chosen.len(), 2);
    // Let go over the list, where nothing takes them.
    let (from, to) = (row(&rig, a), row(&rig, c));
    rig.drag(from, to);
    assert!(rig.app.plotted_here().is_empty());
    assert!(rig.app.tree.drag_keys.is_empty(), "they are not carried any more");
    rig.drag(from, Pos2::new(700.0, 400.0));
    rig.settle();
    assert_eq!(rig.app.plotted_here(), [a, b]);
    // Hidden they are not chosen any more.
    let at = row(&rig, a);
    rig.time += 1.0;
    rig.button(at, PointerButton::Secondary, true, Modifiers::NONE);
    rig.button(at, PointerButton::Secondary, false, Modifiers::NONE);
    (0..3).for_each(|_| rig.frame(vec![]));
    let menu = &rig.app.tree.drawn.menu;
    let hide = menu.iter().find(|(name, _)| name == "Hide").expect("Hide").1;
    rig.click(hide);
    assert!(rig.app.tree.chosen.is_empty());
    assert_eq!(rig.outline().len(), 7);
}

/// Groups are there as files, units and channels are, as long as a file that is open has some.
#[test]
fn groups_are_offered_while_a_file_has_some() {
    let mut rig = Rig::new("groups", 320.0);
    for id in std::mem::take(&mut rig.files) {
        rig.app.act(Action::CloseFile(id));
    }
    // All series of a table are in one group, which says nothing.
    let table = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("left panel/groups/table.csv");
    std::fs::write(&table, "t [s],a [N],b [N]\n0,1,2\n1,2,3\n2,3,4\n").unwrap();
    let table = rig.app.open(table);
    rig.settle();
    assert_eq!(rig.app.files.len(), 1);
    let offered = |rig: &Rig| {
        let drawn = &rig.app.tree.drawn;
        [
            drawn.arrange.view(By::One(Group)).is_some(),
            drawn.scopes.iter().any(|(scope, _)| *scope == Group),
        ]
    };
    assert_eq!(offered(&rig), [false; 2]);
    rig.view(By::Custom);
    assert!(rig.app.tree.drawn.arrange.block(Which::View, Group).is_none());

    let front = rig.app.open(file_of("groups", "a.h5", "Front", &[("x", "m"), ("y", "m")]));
    let rear = rig.app.open(file_of("groups", "b.h5", "Rear", &[("x", "m"), ("z", "m")]));
    rig.settle();
    assert_eq!(offered(&rig), [true; 2]);
    rig.view(By::One(Group));
    let all = rig.outline();
    let tops: Vec<&str> =
        all.iter().filter(|line| !line.starts_with('.')).map(String::as_str).collect();
    assert_eq!(tops, ["(no group)", "Front", "Rear"]);
    // The details are those of the group, which is of one file.
    let (_, at) = rig.app.tree.drawn.dims[1];
    rig.click(at);
    assert!(matches!(rig.app.selection, Selection::Group(file, _) if file == front));

    // The search, the tabs and the colors have them too.
    let scopes = rig.app.tree.drawn.scopes.clone();
    rig.click(scopes.iter().find(|(scope, _)| *scope == Group).unwrap().1);
    rig.app.tree.search = "rea".into();
    rig.settle();
    assert_eq!(rig.app.tree.matches, 3);
    rig.app.tree.search.clear();
    rig.pick(false, "Groups");
    assert_eq!(rig.app.tree.tabs, ["(no group)", "Front", "Rear"]);
    let front_tab = rig.app.tree.drawn.values[2].1;
    rig.click(front_tab);
    assert_eq!(rig.outline(), ["Front", ".time · a.h5", ".x · a.h5", ".y · a.h5"]);
    rig.app.tree.view.by.color = Levels::of(&[Group]);
    rig.settle();

    // Without them it is a list again, of everything; and once there are some it is as it was.
    rig.app.act(Action::CloseFile(front));
    rig.app.act(Action::CloseFile(rear));
    rig.settle();
    assert_eq!(offered(&rig), [false; 2]);
    assert_eq!(rig.app.tree.rows.len(), rig.app.dataset(table).unwrap().series.len());
    assert!(rig.app.tree.rows.iter().all(|row| matches!(row, Row::Series { depth: 0, .. })));
    rig.app.open(file_of("groups", "a.h5", "Front", &[("x", "m"), ("y", "m")]));
    rig.settle();
    assert_eq!(rig.app.tree.view.arranged().view, By::One(Group));
}

/// Not the format says whether there are groups, but what is in the file.
#[test]
fn what_is_in_a_file_says_whether_it_has_groups() {
    let testdata = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated");
    for (name, has) in [
        ("hdf5/runs.h5", true),
        ("hdf5/types.h5", false),
        ("mdf/can_bus_logging.mf4", true),
        ("rpc3/many_channels.rsp", false),
        ("parquet/pyarrow_types.parquet", false),
    ] {
        let mut rig = Rig::new("which", 320.0);
        for id in std::mem::take(&mut rig.files) {
            rig.app.act(Action::CloseFile(id));
        }
        rig.app.open(testdata.join(name));
        rig.settle();
        let groups = &rig.app.files[0].dataset.as_ref().unwrap().groups;
        assert_eq!(rig.app.has_groups(), has, "{name}: {groups:?}");
        assert_eq!(rig.app.tree.drawn.arrange.view(By::One(Group)).is_some(), has, "{name}");
    }
}
