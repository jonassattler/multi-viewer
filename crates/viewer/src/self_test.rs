//! `multi-viewer --self-test`: the viewer driven headless through egui, as a user would,
//! on the test files. Every check prints a line; the exit status counts the failures.
//!
//! It opens one file of each format, plots series whose time bases differ, and checks what
//! is asked of the plot pane: that every plot's time axis spans the same pixels and the
//! overview lines up with them, that zooming one plot zooms all in time while the plot under
//! the pointer keeps its y (and the others fit theirs as Auto Fit Other says), that plots
//! group and ungroup by dragging, that a group's modes are plotcore's, that the right panel's
//! shift, offset and scale reach the plot, that a plot's options mark its samples and draw it
//! as a staircase, that an unclear time can be set, that Select All plots what a search found,
//! that a DBC file for all files decodes a CAN log into series that plot, that the right
//! panel keeps a series' name in sight and scrolls its Information first when it is short,
//! and that Options ▸ Units Menu opens in line, ticks and picks without a widget ID clash,
//! and converts a test file's own speed units to the units it picked; and that the mouse does
//! what Options ▸ Controls says it does, whatever the keys it sets, a plot moved by hand
//! staying under the pointer that moves it; and that a series is post processed from its icon
//! in the tree or its chip over a plot, with a script whose settings are set from the result's
//! -- or, where there is no Python with numpy, that the menu says so; and that the bar over the
//! plots, the cursors, the Issues of the right panel and the watermark do what they say; and
//! that plots are copied, saved and exported as the pictures that are asked for, which are read
//! again from what was written, with the cursors that were pinned in them; and that a file and a
//! series get an alias, which legends say as Plot settings and the Export window have it; and
//! that Recent opens a file again; and that Options ▸ About shows the licences to their end; and
//! that the Geospatial tab asks where series were recorded, draws their paths on a map with what
//! the plots show of them, and moves the plots by sliders along those; and that what went wrong is on
//! cards that go again; and that the time of a series is counted by an index; and that several series
//! are chosen for an expression over a group.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{vec2, Event, Modifiers, MouseWheelUnit, PointerButton, Pos2, RawInput, Rect, Vec2};
use tsmodel::{TimeKind, TimeOverride};

use crate::app::{Action, App, Selection, SeriesData, Transform};
use crate::carbon;
use crate::channels::{By, Dimension};
use crate::colourmap::{ColourMap, Scheme, Swatch};
use crate::controls::{Axes, Controls, Key, Role, Snap};
use crate::export::{Board, Choices, Format};
use crate::files::{DbcSource, FileId, SeriesKey, Status};
use crate::geo::maps::Colours;
use crate::geo::Kind;
use crate::i18n::{self, Decimal, Lang, Locale, Pick};
use crate::layout::{Arrangement, Dragged, GroupMode};
use crate::names::{FilePart, Legend, Named, SeriesPart};
use crate::pane::rows_of;
use crate::settings::{LineMode, Theme};
use crate::style::{self, Interp, LineStyle, Marks};
use crate::tab::Tab;
use crate::tr;
use crate::tree::{Node, Row};
use crate::units::{self, UnitConvert};

/// The test files, seen from the repository's root. Not from `CARGO_MANIFEST_DIR`, which would
/// write where it was built into every executable that is released.
pub fn default_dir() -> PathBuf {
    PathBuf::from("testdata/generated")
}

const SIZE: Vec2 = Vec2::new(1500.0, 900.0);

struct Walk {
    ctx: egui::Context,
    app: App,
    failed: usize,
    /// The window's size.
    size: Vec2,
    /// The pointer's look after the last frame.
    cursor: egui::CursorIcon,
    /// Whether a file is held over the window.
    holds_file: bool,
    /// Texts that were painted with a mark for a quote that is not a straight one.
    misquoted: BTreeSet<String>,
    /// What egui says of things it knows by one id.
    ids_twice: BTreeSet<String>,
    /// What is spoken in it.
    lang: Lang,
    /// The app's own texts, but for what is told by numbers and names, and those of them that were
    /// shortened, or cut off at the edge of what they are in.
    own: BTreeSet<&'static str>,
    cut_off: BTreeSet<&'static str>,
    /// Texts that were written over one another, two and two.
    overlapping: BTreeSet<[String; 2]>,
}

/// What egui writes over things it knows by one id, which then take each other's clicks. It looks for
/// them where its options have `warn_on_id_clash`.
pub fn ids_used_twice(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
    fn of(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| of(s, out)),
            egui::Shape::Text(t) if t.galley.text().starts_with("🔥") => {
                out.push(format!("{} at {:?}", t.galley.text(), t.pos));
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    shapes.iter().for_each(|s| of(&s.shape, &mut out));
    out
}

/// The texts in a shape that quote with anything but ' and ".
fn misquoted(shape: &egui::Shape, out: &mut BTreeSet<String>) {
    match shape {
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| misquoted(s, out)),
        egui::Shape::Text(t) if t.galley.text().contains(['`', '´', '‘', '’', '“', '”']) =>
        {
            out.insert(t.galley.text().to_owned());
        }
        _ => {}
    }
}

/// Those of `own` in a shape that are not to be read whole: shortened, or wider than `clip`.
fn cut_off(
    shape: &egui::Shape,
    clip: Rect,
    own: &BTreeSet<&'static str>,
    out: &mut BTreeSet<&'static str>,
) {
    match shape {
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| cut_off(s, clip, own, out)),
        egui::Shape::Text(t) => {
            let Some(text) = own.get(t.galley.job.text.as_str()) else { return };
            let rect = t.visual_bounding_rect();
            // One that scrolls into view is out of it for a while.
            let over = rect.width() > clip.width() + 1.5 && rect.intersects(clip);
            if t.galley.elided || over {
                out.insert(text);
            }
        }
        _ => {}
    }
}

/// Find texts that are over others, line by line. `before` are those that can still be seen where a
/// shape is drawn: what is filled hides them, also while it fades in.
fn overlapping(
    shape: &egui::Shape,
    clip: Rect,
    before: &mut Vec<(Rect, String)>,
    out: &mut BTreeSet<[String; 2]>,
) {
    match shape {
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| overlapping(s, clip, before, out)),
        egui::Shape::Rect(r) if r.fill.a() > 0 => {
            let hides = r.rect.intersect(clip);
            before.retain(|(rect, _)| !rect.intersects(hides));
        }
        egui::Shape::Text(t) if t.angle == 0.0 && !t.galley.job.text.trim().is_empty() => {
            let text = &t.galley.job.text;
            let from = before.len();
            for row in &t.galley.rows {
                let row =
                    row.row.visuals.mesh_bounds.translate(t.pos.to_vec2() + row.pos.to_vec2());
                let rect = row.intersect(clip);
                if !rect.is_positive() {
                    continue;
                }
                for (other, says) in &before[..from] {
                    let both = rect.intersect(*other);
                    if both.width() > 3.0 && both.height() > 5.0 && says != text {
                        out.insert([says.clone(), text.clone()]);
                    }
                }
                before.push((rect, text.clone()));
            }
        }
        _ => {}
    }
}

/// The texts in a shape, each with what of it is in italics.
fn texts(shape: &egui::Shape, out: &mut Vec<(String, String)>) {
    match shape {
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| texts(s, out)),
        egui::Shape::Text(t) => {
            let job = &t.galley.job;
            let slanted = [carbon::sans(1.0), carbon::semibold(1.0)].map(|f| carbon::italic(&f));
            let italic = job
                .sections
                .iter()
                .filter(|s| slanted.iter().any(|f| f.family == s.format.font_id.family));
            let italic = italic.map(|s| &job.text[s.byte_range.start.0..s.byte_range.end.0]);
            out.push((job.text.clone(), italic.collect()));
        }
        _ => {}
    }
}

impl Walk {
    /// What the names of its files and folders end in: there may be a walk in each language at once.
    fn mark(&self) -> String {
        format!("{} {}", self.lang.is().code, std::process::id())
    }

    /// What the next frame writes: each text, and what of it is in italics.
    fn written(&mut self) -> Vec<(String, String)> {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            ..RawInput::default()
        };
        let app = &mut self.app;
        let output = self.ctx.run_ui(input, |ui| app.draw(ui));
        let mut out = Vec::new();
        output.shapes.iter().for_each(|s| texts(&s.shape, &mut out));
        output.drop_without_applying_deltas();
        out
    }

    fn frame(&mut self, events: Vec<Event>) {
        // The settings are set in more than one place, and by default they have the system's.
        let mut locale = self.app.settings.locale;
        locale.language = Pick::Of(self.lang);
        // With the comma where that is usual, though it does not come with the language.
        locale.decimal = match self.lang {
            Lang::ENGLISH => Decimal::Point,
            _ => Decimal::Comma,
        };
        if self.app.settings.locale != locale {
            let settings = crate::settings::Settings { locale, ..self.app.settings.clone() };
            self.app.set_settings(settings);
        }
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            hovered_files: vec![Default::default(); usize::from(self.holds_file)],
            ..RawInput::default()
        };
        let app = &mut self.app;
        let output = self.ctx.run_ui(input, |ui| app.draw(ui));
        self.cursor = output.platform_output.cursor_icon;
        output.shapes.iter().for_each(|s| misquoted(&s.shape, &mut self.misquoted));
        self.ids_twice.extend(ids_used_twice(&output.shapes));
        let mut before = Vec::new();
        for s in &output.shapes {
            cut_off(&s.shape, s.clip_rect, &self.own, &mut self.cut_off);
            overlapping(&s.shape, s.clip_rect, &mut before, &mut self.overlapping);
        }
        output.drop_without_applying_deltas();
    }

    fn idle(&self) -> bool {
        self.app.jobs.busy() == 0
            && !self.app.post.busy()
            && !self.app.ai.busy()
            && self
                .app
                .files
                .iter()
                .all(|f| !matches!(f.status, Status::Opening | Status::Loading) && !f.dbc_busy)
            && !self.app.data.values().any(|d| matches!(d, SeriesData::Loading))
            && !self.app.pane.building()
            && !self.app.analysis.building()
            && (self.app.tab != Tab::Geospatial
                || !self.app.geo.loading() && !self.app.map.last.loading)
    }

    /// Frames until every job has reported, then a few more for the layout to settle. The
    /// first frame applies what was asked; the plots see it in the next. What a job sent just
    /// before it ended is only taken in by the frame after that: so it is asked twice.
    fn settle(&mut self) {
        let start = Instant::now();
        self.frame(vec![]);
        let mut idle = 0;
        while idle < 2 {
            self.frame(vec![]);
            if self.idle() {
                idle += 1;
                continue;
            }
            idle = 0;
            if start.elapsed() > Duration::from_secs(60) {
                self.check(false, "everything asked for arrives within a minute");
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        for _ in 0..4 {
            self.frame(vec![]);
        }
    }

    fn act(&mut self, action: Action) {
        self.app.act(action);
        self.settle();
    }

    /// What is there so many seconds later.
    fn wait(&mut self, seconds: f64) {
        let time = self.ctx.input(|i| i.time) + seconds;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(time),
            ..RawInput::default()
        };
        let app = &mut self.app;
        self.ctx.run_ui(input, |ui| app.draw(ui)).drop_without_applying_deltas();
        self.settle();
    }

    fn check(&mut self, ok: bool, what: &str) {
        println!("{}{what}", if ok { "  ok    " } else { "  FAIL  " });
        self.failed += usize::from(!ok);
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.drag_with(from, to, PointerButton::Primary, Modifiers::NONE);
    }

    fn drag_with(&mut self, from: Pos2, to: Pos2, button: PointerButton, modifiers: Modifiers) {
        let button = |pressed, pos| Event::PointerButton { pos, button, pressed, modifiers };
        self.frame(vec![Event::ModifiersChanged(modifiers), Event::PointerMoved(from)]);
        self.frame(vec![button(true, from)]);
        for k in 1..=6 {
            let t = k as f32 / 6.0;
            self.frame(vec![Event::PointerMoved(from + (to - from) * t)]);
        }
        self.frame(vec![button(false, to)]);
        self.frame(vec![
            Event::ModifiersChanged(Modifiers::NONE),
            Event::PointerMoved(to + Vec2::new(0.0, 1.0)),
        ]);
        self.settle();
    }

    /// The X pressed, with some modifiers held already, or let go of, as a window tells egui:
    /// with Ctrl it is a cut, and not a key pressed.
    fn x_key(&mut self, pressed: bool, modifiers: Modifiers) {
        let event = if pressed && modifiers.command {
            Event::Cut
        } else {
            let key = egui::Key::X;
            Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }
        };
        self.frame(vec![Event::ModifiersChanged(modifiers), event]);
    }

    fn click(&mut self, at: Pos2, button: PointerButton) {
        let event =
            |pressed| Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::NONE };
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![event(true)]);
        self.frame(vec![event(false)]);
        self.settle();
    }

    fn wheel(&mut self, at: Pos2, notches: f32) {
        self.wheel_with(at, notches, Modifiers::NONE);
    }

    fn wheel_with(&mut self, at: Pos2, notches: f32, modifiers: Modifiers) {
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: Vec2::new(0.0, notches),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers,
        }]);
        self.settle();
    }

    /// The y view of every figure shown.
    fn ys(&self) -> Vec<[f64; 2]> {
        self.app
            .pane
            .last
            .rows()
            .filter_map(|r| self.app.pane.figure(r.id))
            .map(|f| {
                let v = f.view();
                [v[2], v[3]]
            })
            .collect()
    }

    /// The range in time and in value of the samples of a plotted series that are in `view`.
    fn points_in(&self, key: SeriesKey, view: [f64; 4]) -> Option<[f64; 4]> {
        let Some(SeriesData::Ready(p)) = self.app.data.get(&key) else { return None };
        let t = self.app.transform(key);
        let points = (0..p.len()).map(|i| (p.x_at(i) + t.shift, t.y(p.y_at(i))));
        points
            .filter(|(x, y)| *x >= view[0] && *x <= view[1] && *y >= view[2] && *y <= view[3])
            .fold(None, |r: Option<[f64; 4]>, (x, y)| {
                let [a, b, lo, hi] = r.unwrap_or([x, x, y, y]);
                Some([a.min(x), b.max(x), lo.min(y), hi.max(y)])
            })
    }

    fn set_auto_fit_other(&mut self, on: bool) {
        let mut s = self.app.settings.clone();
        s.auto_fit_other = on;
        self.app.set_settings(s);
        self.settle();
    }

    fn double_click(&mut self, at: Pos2) {
        self.double_click_with(at, Modifiers::NONE);
    }

    fn double_click_with(&mut self, at: Pos2, modifiers: Modifiers) {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers,
        };
        // Long enough after the last click not to be one more of the same.
        for _ in 0..40 {
            self.frame(vec![]);
        }
        self.frame(vec![Event::ModifiersChanged(modifiers), Event::PointerMoved(at)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
        self.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
        self.settle();
    }

    /// The window a series' figure shows: x, then y.
    fn view_of(&self, key: SeriesKey) -> [f64; 4] {
        let f = self.app.pane.line_of(key).and_then(|(row, _)| self.app.pane.figure(row));
        f.map_or([f64::NAN; 4], |f| f.view())
    }

    /// The pane a series is drawn in, and its line there, in window coordinates.
    fn drawn(&self, key: SeriesKey) -> Option<(Rect, Vec<Pos2>)> {
        let (id, line) = self.app.pane.line_of(key)?;
        let row = self.app.pane.last.rows().find(|r| r.id == id)?;
        let scene = self.app.pane.scene(id)?;
        let line = scene.lines.iter().find(|l| l.line == line && !l.casing)?;
        let at = |p: &[f64; 2]| row.figure.min + Vec2::new(p[0] as f32, p[1] as f32);
        Some((row.pane?, line.runs.iter().flatten().map(at).collect()))
    }

    /// A plottable series of a file, the n-th, that is not its time.
    fn series(&self, file: FileId, n: usize) -> Option<SeriesKey> {
        let ds = self.app.dataset(file)?;
        ds.series
            .iter()
            .filter(|s| s.dtype.is_plottable() && !s.is_master && s.len > 1)
            .nth(n)
            .map(|s| SeriesKey { file, series: s.id })
    }

    /// The x view of every figure shown.
    fn views(&self) -> Vec<[f64; 2]> {
        self.app
            .pane
            .last
            .rows()
            .filter_map(|r| self.app.pane.figure(r.id))
            .map(|f| {
                let v = f.view();
                [v[0], v[1]]
            })
            .collect()
    }

    fn views_agree(&self) -> bool {
        let Some(x) = self.app.pane.x_view else { return false };
        let views = self.views();
        !views.is_empty()
            && views.iter().all(|v| {
                let span = (x[1] - x[0]).abs();
                (v[0] - x[0]).abs() <= span * 1e-6 && (v[1] - x[1]).abs() <= span * 1e-6
            })
    }

    /// Every figure's pane spans the same pixels, and so does the overview's track.
    fn aligned(&self) -> Result<(), String> {
        let g = &self.app.pane.last;
        let panes: Vec<Rect> = g.rows().filter_map(|r| r.pane).collect();
        if panes.len() != g.rows().count() || panes.is_empty() {
            return Err(format!("{} of {} figures drew", panes.len(), g.rows().count()));
        }
        let (l, r) = (panes[0].left(), panes[0].right());
        for p in &panes {
            if (p.left() - l).abs() > 0.5 || (p.right() - r).abs() > 0.5 {
                return Err(format!("pane {:?} against {l}..{r}", p.x_range()));
            }
        }
        if (g.track.left() - l).abs() > 0.5 || (g.track.right() - r).abs() > 0.5 {
            return Err(format!("overview {:?} against {l}..{r}", g.track.x_range()));
        }
        if g.pane_x.is_none_or(|[a, b]| (a - l).abs() > 0.5 || (b - r).abs() > 0.5) {
            return Err("the pane kept differs from the panes drawn".into());
        }
        Ok(())
    }
}

/// Every feature in every language; how much of it failed.
pub fn run(dir: &Path) -> usize {
    println!("multi-viewer self-test, data from {}", dir.display());
    Lang::all().map(|lang| run_in(dir, lang)).sum()
}

fn run_in(dir: &Path, lang: Lang) -> usize {
    println!("in {}", lang.is().english);
    let ctx = egui::Context::default();
    ctx.options_mut(|options| options.warn_on_id_clash = true);
    // A character no font can draw would show as a box: fail on it instead.
    ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Panic);
    let mut walk = Walk {
        ctx,
        app: App::new(),
        failed: 0,
        size: SIZE,
        cursor: Default::default(),
        holds_file: false,
        misquoted: BTreeSet::new(),
        ids_twice: BTreeSet::new(),
        lang,
        own: i18n::with(Locale { lang, ..Locale::ENGLISH }, i18n::own),
        cut_off: BTreeSet::new(),
        overlapping: BTreeSet::new(),
    };
    // What whoever runs this has on the clipboard stays there.
    walk.app.export.board = Arc::new(Mutex::new(Board::Own(None)));
    // And no file dialog opens: each is called off until it has an answer.
    walk.app.export.answer = Some(None);
    walk.frame(vec![]);

    // --- opening ----------------------------------------------------------------------
    let names = [
        "rpc3/int16_sine_ramp.rsp",
        "mdf/v410_numeric.mf4",
        "parquet/pandas_wide_snappy.parquet",
        "parquet/pyarrow_types.parquet",
        "mdf/can_bus_logging.mf4",
        "rpc3/many_channels.rsp",
        "hdf5/runs.h5",
    ];
    let ids: Vec<FileId> = names.iter().map(|n| walk.app.open(dir.join(n))).collect();
    walk.settle();
    let ready = walk.app.files.iter().filter(|f| f.status == Status::Ready).count();
    walk.check(ready == names.len(), &format!("{ready} of {} files open and read", names.len()));
    if ready != names.len() {
        for f in &walk.app.files {
            println!("        {}: {:?}", f.name(), f.status);
        }
        return walk.failed;
    }
    let [rpc, mdf, wide, types, can, many, hdf5] = ids[..] else { unreachable!() };
    let list = walk.app.tree.rows.iter().all(|r| matches!(r, Row::Series { .. }));
    walk.check(list, "the channels are a list at first");
    walk.app.tree.view.open(By::One(Dimension::File));
    walk.settle();
    let file_rows = walk.app.tree.rows.iter().filter(|r| matches!(r, Row::File { .. })).count();
    walk.check(file_rows == names.len(), "the tree lists every file");

    // An HDF5 file's datasets are read when they are looked at, however small it is.
    let cached = |walk: &Walk, id| walk.app.handle_of(id).map_or(0, |h| h.cache_bytes());
    walk.check(
        cached(&walk, hdf5) == 0 && cached(&walk, rpc) > 0,
        "a small file is read whole, an HDF5 file only as it is plotted",
    );

    // --- dropping files -----------------------------------------------------------------
    walk.holds_file = true;
    walk.frame(vec![]);
    let held = walk.app.chrome.drop;
    walk.holds_file = false;
    walk.frame(vec![]);
    walk.check(
        held == Some(Rect::from_min_size(Pos2::ZERO, SIZE)) && walk.app.chrome.drop.is_none(),
        &format!("a file held over the window can be dropped anywhere on it: {held:?}"),
    );

    walk.check(
        walk.app.chrome.frame.is_some(),
        "the window, which has no decorations of the system, has a frame",
    );

    // --- search -------------------------------------------------------------------------
    let some = walk.series(rpc, 0).expect("an RPC III channel");
    let name = walk.app.info(some).unwrap().name.clone();
    let middle: String = name.chars().skip(1).take(3).collect();
    walk.app.tree.search =
        format!("{}*{}", &middle[..middle.len().min(2)], name.chars().last().unwrap());
    walk.settle();
    let hit = walk.app.tree.drawn.marked.contains(&some);
    walk.check(
        hit,
        &format!("a wildcard search ({}) finds and marks {name}", walk.app.tree.search),
    );
    walk.app.tree.search = "?".into();
    walk.settle();
    let opened: Vec<bool> = walk
        .app
        .tree
        .rows
        .iter()
        .filter_map(|r| match r {
            Row::File { open, .. } => Some(*open),
            _ => None,
        })
        .collect();
    let many_found = walk.app.tree.matches >= crate::tree::AUTO_OPEN_BELOW;
    walk.check(
        many_found && opened.iter().all(|o| !o),
        &format!("{} matches: the files stay closed", walk.app.tree.matches),
    );
    walk.app.tree.search = "zz_nothing_zz".into();
    walk.settle();
    walk.check(walk.app.tree.matches == 0, "a search for nothing finds nothing");
    let listed: Vec<bool> = walk
        .app
        .tree
        .rows
        .iter()
        .filter_map(|r| match r {
            Row::File { open, .. } => Some(*open),
            _ => None,
        })
        .collect();
    walk.check(
        listed.len() == names.len() && listed.iter().all(|o| !o),
        "…and every file is still listed, closed",
    );
    walk.app.tree.search.clear();
    walk.settle();
    suggestions(&mut walk, &name);

    // --- plotting different time bases together --------------------------------------------
    let a = walk.series(rpc, 0).unwrap();
    let b = walk.series(mdf, 0).unwrap();
    let c = walk.series(wide, 0).unwrap();
    for k in [a, b, c] {
        walk.app.act(Action::Plot(k));
    }
    walk.settle();
    let kinds: Vec<String> = [a, b, c]
        .iter()
        .map(|k| {
            let ds = walk.app.dataset(k.file).unwrap();
            let tb = ds.time_base(ds.series(k.series).unwrap().time_base).unwrap();
            match tb.kind {
                TimeKind::Uniform { .. } => "uniform".into(),
                TimeKind::Counted { .. } => "counted".into(),
                TimeKind::Series(_) => "a time series".into(),
                TimeKind::Source => "time stamps".into(),
            }
        })
        .collect();
    let drawn = walk
        .app
        .pane
        .last
        .rows()
        .filter(|r| walk.app.pane.scene(r.id).is_some_and(|s| !s.lines.is_empty()))
        .count();
    walk.check(drawn == 3, &format!("three plots drawn, their times {}", kinds.join(", ")));
    let aligned = walk.aligned();
    walk.check(
        aligned.is_ok(),
        &format!("every time axis and the overview span the same pixels {aligned:?}"),
    );
    walk.check(walk.views_agree(), "every plot shows the same time window");
    let whole = walk.app.pane.extent;
    walk.check(
        walk.app.pane.x_view == whole && whole.is_some(),
        "the window is the whole time range",
    );

    // --- one plot zooms all ---------------------------------------------------------------
    let pane0 = walk.app.pane.last.rows().next().and_then(|r| r.pane).unwrap();
    let ys = walk.ys();
    walk.wheel(pane0.center(), 3.0);
    let x = walk.app.pane.x_view.unwrap();
    let w = whole.unwrap();
    walk.check(x[1] - x[0] < (w[1] - w[0]) * 0.9, "the wheel over a plot zooms time");
    walk.check(walk.views_agree(), "…and every other plot follows");
    walk.check(walk.aligned().is_ok(), "…and the time axes still line up");
    let now = walk.ys();
    walk.check(
        now.len() == 3 && now[0] == ys[0],
        &format!("…the plot zoomed keeps its y: {:?} -> {:?}", ys.first(), now.first()),
    );
    walk.check(
        now.len() == 3 && now[1..] != ys[1..],
        &format!("…and the others fit theirs (Auto Fit Other): {:?} -> {:?}", &ys[1..], &now[1..]),
    );
    // Its y zoomed first (Control and the wheel), then its time: the y it was zoomed to stays.
    walk.wheel_with(pane0.center(), 1.0, Modifiers::CTRL);
    let y0 = walk.ys()[0];
    walk.wheel(pane0.center(), 1.0);
    walk.check(
        walk.ys()[0] == y0 && walk.views_agree(),
        &format!(
            "a plot zoomed in time keeps the y it was zoomed to: {y0:?} -> {:?}",
            walk.ys()[0]
        ),
    );
    walk.set_auto_fit_other(false);
    let ys = walk.ys();
    walk.wheel(pane0.center(), 1.0);
    walk.check(
        walk.views_agree() && walk.ys() == ys,
        "with Auto Fit Other off, every plot follows in time and keeps its y",
    );
    walk.set_auto_fit_other(true);
    let zoomed_in = walk.app.pane.x_view;
    // The plot under the pointer keeps its y whatever moves the time: here the overview. Its
    // y is zoomed first (Control and the wheel), so that a fit would show; it is the plot with
    // samples all along, as plotcore leaves a y with nothing to fit to as it is.
    let ys = walk.ys();
    walk.wheel_with(pane0.center(), 2.0, Modifiers::CTRL);
    let zoomed = walk.ys()[0];
    walk.check(zoomed != ys[0], "Control and the wheel zoom a plot's y");
    let span = w[1] - w[0];
    walk.app.pane.x_view = Some([w[0] + span * 0.2, w[0] + span * 0.45]);
    walk.app.pane.x_follow = false;
    walk.settle();
    let now = walk.ys();
    walk.check(
        walk.views_agree() && now[0] == zoomed && now.iter().zip(&ys).skip(1).any(|(a, b)| a != b),
        &format!(
            "the plot under the pointer keeps its y when the time moves elsewhere; the rest fit: \
             {ys:?} -> {now:?}"
        ),
    );
    // ...and when its lines are made again (as a staircase) under the pointer.
    let key = walk.app.pane.model.items[0].members[0];
    let style = walk.app.style(key);
    walk.act(Action::SetStyle(key, LineStyle { line: Interp::Staircase, ..style }));
    walk.check(
        walk.ys()[0] == zoomed,
        "…and keeps it when it is drawn again, as a staircase, under the pointer",
    );
    walk.act(Action::SetStyle(key, style));
    walk.frame(vec![Event::PointerMoved(Pos2::new(SIZE.x / 2.0, 4.0))]);
    walk.app.pane.x_view = zoomed_in;
    walk.settle();

    // The overview: drag the window, double click for everything.
    let track = walk.app.pane.last.track;
    let before = walk.app.pane.x_view.unwrap();
    let to_px = |t: f64| track.left() + ((t - w[0]) / (w[1] - w[0])) as f32 * track.width();
    let grab = Pos2::new(to_px((before[0] + before[1]) / 2.0), track.center().y);
    walk.drag(grab, grab + Vec2::new(track.width() * 0.1, 0.0));
    let after = walk.app.pane.x_view.unwrap();
    let moved = after[0] - before[0];
    walk.check(
        moved > 0.0
            && ((after[1] - after[0]) - (before[1] - before[0])).abs()
                < (before[1] - before[0]) * 1e-6,
        "dragging the overview's window moves the time window, keeping its width",
    );
    walk.check(walk.views_agree(), "…and every plot follows it");
    walk.double_click(track.center());
    walk.check(
        walk.app.pane.x_view == walk.app.pane.extent,
        "a double click on the overview shows everything",
    );
    // A window at one end of the range, and past it: its edges still resize it.
    let span = w[1] - w[0];
    walk.app.pane.x_view = Some([w[0] + span * 0.6, w[1] + span * 0.3]);
    walk.app.pane.x_follow = false;
    walk.settle();
    let right_edge = Pos2::new(track.right() - 1.0, track.center().y);
    walk.drag(right_edge, right_edge - Vec2::new(track.width() * 0.2, 0.0));
    let v = walk.app.pane.x_view.unwrap();
    walk.check(
        (v[0] - (w[0] + span * 0.6)).abs() < span * 0.01
            && (v[1] - (w[1] - span * 0.2)).abs() < span * 0.02,
        &format!(
            "the right edge of a window past the end drags from where it is drawn: {:.3}..{:.3} \
             of 0..1",
            (v[0] - w[0]) / span,
            (v[1] - w[0]) / span
        ),
    );
    walk.app.pane.x_view = Some([w[0], w[0] + span * 0.3]);
    walk.settle();
    let left_edge = Pos2::new(track.left() + 1.0, track.center().y);
    walk.drag(left_edge, left_edge + Vec2::new(track.width() * 0.1, 0.0));
    let v = walk.app.pane.x_view.unwrap();
    walk.check(
        (v[0] - (w[0] + span * 0.1)).abs() < span * 0.02
            && (v[1] - (w[0] + span * 0.3)).abs() < span * 0.01,
        "the left edge of a window at the start resizes it",
    );
    let inner_edge = Pos2::new(track.left() + track.width() * 0.3, track.center().y);
    walk.drag(inner_edge, inner_edge + Vec2::new(track.width() * 0.2, 0.0));
    let v = walk.app.pane.x_view.unwrap();
    walk.check((v[1] - (w[0] + span * 0.5)).abs() < span * 0.02, "…and so does its right edge");
    walk.act(Action::FitAll);
    walk.wheel(pane0.center(), 2.0);
    walk.act(Action::FitAll);
    walk.check(
        walk.app.pane.x_view == walk.app.pane.extent && walk.views_agree(),
        "Fit all shows everything",
    );

    // Zoomed in near an end and out again, step by step: the window never hangs over an end
    // it did not hang over before, and ends as everything, however the plots' files differ.
    let near_end = Pos2::new(pane0.right() - 12.0, pane0.center().y);
    walk.wheel(near_end, 8.0);
    let mut inside = walk.app.pane.x_view.is_some_and(|v| v[1] - v[0] < (w[1] - w[0]) * 0.6);
    for _ in 0..14 {
        walk.wheel(Pos2::new(pane0.left() + 12.0, pane0.center().y), -1.0);
        let v = walk.app.pane.x_view.unwrap();
        let slack = (w[1] - w[0]) * 1e-9;
        inside &= v[0] >= w[0] - slack && v[1] <= w[1] + slack && walk.views_agree();
    }
    walk.check(
        inside && walk.app.pane.x_view == walk.app.pane.extent,
        &format!(
            "zooming out ends at the whole time range in every plot: {:?} of {:?}",
            walk.app.pane.x_view, walk.app.pane.extent
        ),
    );
    walk.act(Action::FitAll);

    // --- the overview's steps and times ----------------------------------------------------
    timeline(&mut walk);

    // --- resizing: the line between two plots ----------------------------------------------
    let heights = |walk: &Walk| -> Vec<f32> {
        walk.app.pane.last.rows().map(|r| r.column.height()).collect()
    };
    let before = heights(&walk);
    let items = walk.app.pane.last.items.clone();
    let line =
        Pos2::new(items[0].rect.center().x, (items[0].rect.bottom() + items[1].rect.top()) / 2.0);
    walk.drag(line, line + Vec2::new(0.0, 40.0));
    let after = heights(&walk);
    walk.check(
        before.len() == 3
            && after.len() == 3
            && (after[0] - before[0] - 40.0).abs() < 1.5
            && (before[1] - after[1] - 40.0).abs() < 1.5
            && (after[2] - before[2]).abs() < 0.5,
        &format!(
            "dragging the line under the first plot down 40 px: {before:?} -> {after:?}, \
             only the two plots beside it change"
        ),
    );
    walk.check(walk.aligned().is_ok(), "…and the time axes still line up");

    // --- grouping by dragging --------------------------------------------------------------
    let items = walk.app.pane.last.items.clone();
    walk.drag(items[1].handle.center(), items[0].rect.center());
    let items = &walk.app.pane.model.items;
    walk.check(
        items.len() == 2 && items[0].members == vec![a, b],
        "dropping a plot onto another groups them",
    );
    let usual = walk.app.settings.grouped.over_time;
    walk.check(
        usual == GroupMode::Shared && items_mode(&walk) == Some(usual),
        "…in one window with a y axis each, as Plot Settings have it",
    );
    picked_over_time(&mut walk);
    let group = walk.app.pane.model.items[0].id;
    let g = walk.app.pane.last.items.first().cloned();
    walk.check(
        g.as_ref().is_some_and(|g| g.chips.len() == 2),
        "the group's header has a chip for each plot",
    );
    for mode in GroupMode::ALL {
        walk.act(Action::SetMode(group, mode));
        let item = walk.app.pane.model.item(group).unwrap().clone();
        let rows = rows_of(&item);
        let shown =
            walk.app.pane.last.items.iter().find(|i| i.id == group).map_or(0, |i| i.rows.len());
        let ok = match mode {
            GroupMode::Separate => {
                rows.len() == 2
                    && shown == 2
                    && rows.iter().all(|r| {
                        walk.app.pane.figure(*r).is_some_and(|f| {
                            f.line_count() == 1 && !f.get_bool("stacked").unwrap_or(false)
                        })
                    })
            }
            GroupMode::Same | GroupMode::Shared => {
                let f = walk.app.pane.item_figure(group).unwrap();
                let own = (0..f.line_count()).all(|l| f.line_bool(l, "ownAxis").unwrap_or(false));
                rows.len() == 1 && f.line_count() == 2 && own == (mode == GroupMode::Shared)
            }
        };
        walk.check(ok, &format!("{}: {} figure(s), {shown} shown", mode.label(), rows.len()));
        walk.check(walk.aligned().is_ok(), "…and its time axes line up with the plots'");
    }
    // Minimised, the group is its header; opened again, it is as it was.
    let ids = |walk: &Walk| -> Vec<u64> { walk.app.pane.last.items.iter().map(|i| i.id).collect() };
    let order = ids(&walk);
    let before = walk.app.pane.last.items[0].clone();
    walk.click(before.collapse.center(), PointerButton::Primary);
    let g = walk.app.pane.last.items[0].clone();
    walk.check(
        walk.app.pane.model.items[0].collapsed
            && g.rows.is_empty()
            && g.chips.len() == 2
            && g.rect.height() < 40.0
            && ids(&walk) == order,
        &format!("minimised, a group is its header alone, {:.0} px of it", g.rect.height()),
    );
    walk.check(walk.aligned().is_ok(), "…and the plots left still line up");
    walk.click(g.collapse.center(), PointerButton::Primary);
    let g = walk.app.pane.last.items[0].clone();
    walk.check(
        g.rows.len() == before.rows.len() && (g.rect.height() - before.rect.height()).abs() < 1.0,
        "…and the same click opens it again, as high as it was",
    );
    // Detached by the icon at the end of its chip, and grouped again.
    let (key, icon) = g.detach[1];
    walk.frame(vec![Event::PointerMoved(icon.center())]);
    walk.frame(vec![]);
    let cursor = walk.cursor;
    walk.frame(vec![Event::PointerMoved(Pos2::new(g.chips[1].1.left() + 30.0, icon.center().y))]);
    walk.frame(vec![]);
    let beside = walk.cursor;
    walk.check(
        cursor == egui::CursorIcon::PointingHand && beside == egui::CursorIcon::Grab,
        &format!("over the detach icon the pointer is {cursor:?}, over its chip {beside:?}"),
    );
    walk.click(icon.center(), PointerButton::Primary);
    let shape: Vec<usize> = walk.app.pane.model.items.iter().map(|i| i.members.len()).collect();
    walk.check(
        shape == [1, 1, 1] && walk.app.pane.model.items[1].members == vec![key],
        "the detach icon gives a plot of a group a place of its own, right below it",
    );
    let items = walk.app.pane.last.items.clone();
    walk.drag(items[1].handle.center(), items[0].rect.center());
    // Drag the first chip out, below everything.
    let chip = walk.app.pane.last.items[0].chips[0].1;
    let last = walk.app.pane.last.items.last().unwrap().rect;
    walk.drag(chip.center(), Pos2::new(last.center().x, last.bottom() - 3.0));
    let shape: Vec<usize> = walk.app.pane.model.items.iter().map(|i| i.members.len()).collect();
    walk.check(
        shape == [1, 1, 1] && walk.app.pane.model.items[2].members == vec![a],
        "a plot dragged out of a group stands alone where it was dropped",
    );
    // Reorder: the last plot to the top, by its chip.
    let items = walk.app.pane.last.items.clone();
    walk.drag(
        items[2].chips[0].1.center(),
        Pos2::new(items[0].rect.center().x, items[0].rect.top() + 4.0),
    );
    walk.check(
        walk.app.pane.model.items[0].members == vec![a],
        "a plot dragged by its chip above another moves there",
    );
    // A series dragged from the tree onto a plot joins it.
    let d = walk.series(wide, 1).unwrap();
    walk.app.pane.start_drag(Dragged::Series(d), "d".into(), None);
    let target = walk.app.pane.last.items[1].rect.center();
    walk.drag(target + Vec2::new(0.0, 2.0), target);
    walk.check(
        walk.app.pane.model.items.iter().any(|i| i.members.contains(&d) && i.members.len() == 2),
        "a series dragged from the tree onto a plot joins it",
    );

    // --- transform ----------------------------------------------------------------------
    walk.act(Action::Select(Selection::Series(a)));
    let Some(SeriesData::Ready(p)) = walk.app.data.get(&a).cloned() else {
        walk.check(false, "the series' samples are there");
        return walk.failed;
    };
    let (lo, hi) = p
        .y()
        .iter()
        .filter(|v| v.is_finite())
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), &v| (l.min(v), h.max(v)));
    walk.act(Action::SetTransform(a, Transform { shift: 0.0, offset: 10.0, scale: 2.0 }));
    let (row, line) = walk.app.pane.line_of(a).unwrap();
    let ext = crate::figure::drawn_extent(walk.app.pane.figure(row).unwrap(), line).unwrap();
    let want = ((lo + 10.0) * 2.0, (hi + 10.0) * 2.0);
    walk.check(
        (ext.0 - want.0).abs() < 1e-9 * want.0.abs().max(1.0)
            && (ext.1 - want.1).abs() < 1e-9 * want.1.abs().max(1.0),
        &format!("offset 10 then scale 2: the line spans {ext:?}, wanted {want:?}"),
    );
    let before = walk.app.pane.extent.unwrap();
    let xr = p.x_range.unwrap();
    walk.act(Action::SetTransform(a, Transform { shift: 1000.0, offset: 10.0, scale: 2.0 }));
    let after = walk.app.pane.extent.unwrap();
    walk.check(
        (after[1] - (xr[1] + 1000.0)).abs() < 1e-6 && after[1] > before[1],
        "a shift of 1000 s moves the series along the time axis",
    );
    walk.act(Action::SetTransform(a, Transform::default()));
    walk.act(Action::FitAll);

    // --- units ----------------------------------------------------------------------------
    // A unit assigned by hand classifies the series, and a conversion by the chosen units
    // multiplies what is drawn: 1000 m to mm spans ten times as much.
    walk.act(Action::SetUnit(a, Some(tsmodel::Unit::from_raw("m"))));
    walk.check(walk.app.measure(a) == Some(units::Measure::Displacement), "m is displacement");
    walk.act(Action::SetConvert(
        a,
        UnitConvert { enabled: true, pick: units::UnitPick::Displacement(units::LengthUnit::Mm) },
    ));
    let (row, line) = walk.app.pane.line_of(a).unwrap();
    let ext = crate::figure::drawn_extent(walk.app.pane.figure(row).unwrap(), line).unwrap();
    walk.check(
        (ext.0 - lo * 1e3).abs() < 1e-6 * lo.abs().max(1.0) + 1e-6
            && (ext.1 - hi * 1e3).abs() < 1e-6 * hi.abs().max(1.0) + 1e-6,
        &format!("m to mm: the line spans {ext:?}, wanted {} to {}", lo * 1e3, hi * 1e3),
    );
    // Marks are painted from the samples by hand, not taken from the line: while a
    // conversion is in force they must follow the scaled line.
    let style = walk.app.style(a);
    walk.act(Action::SetStyle(a, LineStyle { marks: Marks::On, ..style }));
    let [x0, step] = [p.x_at(0), p.x_at(1) - p.x_at(0)];
    walk.app.pane.x_view = Some([x0 + 10.5 * step, x0 + 30.5 * step]);
    walk.app.pane.x_follow = false;
    walk.settle();
    let marks = walk.app.pane.marks_of(a);
    walk.check(
        marks == Some(20),
        &format!(
            "a converted line still gets a mark on every one of its 20 samples shown: {marks:?}"
        ),
    );
    walk.app.pane.x_follow = true;
    walk.act(Action::FitAll);
    walk.act(Action::SetStyle(a, walk.app.default_style(a)));
    // A pick of another quantity converts nothing.
    walk.act(Action::SetConvert(
        a,
        UnitConvert { enabled: true, pick: units::UnitPick::Force(units::ForceUnit::kN) },
    ));
    let (row, line) = walk.app.pane.line_of(a).unwrap();
    let ext = walk.app.pane.figure(row).unwrap().line_extent(line).unwrap();
    walk.check(
        (ext.0 - lo).abs() < 1e-9 * lo.abs().max(1.0) + 1e-9
            && (ext.1 - hi).abs() < 1e-9 * hi.abs().max(1.0) + 1e-9,
        &format!("a force unit on a length leaves it: the line spans {ext:?}"),
    );
    // Reset by hand: the unit taken back, the conversion off; the file's own unit counts.
    walk.act(Action::SetConvert(
        a,
        UnitConvert { enabled: false, pick: units::UnitPick::default() },
    ));
    walk.act(Action::SetUnit(a, None));
    let file_measure = units::classify(&walk.app.info(a).map(|s| s.unit.clone()).unwrap());
    walk.check(
        walk.app.measure(a) == file_measure,
        "without the assignment the file's own unit counts again",
    );
    let (row, line) = walk.app.pane.line_of(a).unwrap();
    let ext = walk.app.pane.figure(row).unwrap().line_extent(line).unwrap();
    walk.check(
        (ext.0 - lo).abs() < 1e-9 * lo.abs().max(1.0) + 1e-9
            && (ext.1 - hi).abs() < 1e-9 * hi.abs().max(1.0) + 1e-9,
        &format!("the conversion off draws the samples as they are: {ext:?}"),
    );
    walk.act(Action::FitAll);

    // --- Plot Options: marks and the line ------------------------------------------------
    plot_options(&mut walk, a, &p);
    walk.act(Action::FitAll);

    // --- an unclear time, set by hand --------------------------------------------------
    let unclear = walk.app.files.iter().find_map(|f| {
        let ds = f.dataset.as_ref()?;
        ds.series
            .iter()
            .find(|s| {
                s.dtype.is_plottable()
                    && s.len > 1
                    && ds.time_base(s.time_base).is_some_and(|t| t.confidence.needs_attention())
            })
            .map(|s| (SeriesKey { file: f.id, series: s.id }, s.time_base, s.len))
    });
    match unclear {
        None => walk.check(false, "a test file has a series whose time is unclear"),
        Some((key, tb, len)) => {
            walk.act(Action::Plot(key));
            walk.act(Action::SetTime(
                key.file,
                tb,
                TimeOverride::Uniform { start: 100.0, step: 0.5 },
            ));
            let x = match walk.app.data.get(&key) {
                Some(SeriesData::Ready(p)) => p.x_range,
                _ => None,
            };
            let want = [100.0, 100.0 + 0.5 * (len - 1) as f64];
            walk.check(
                x == Some(want),
                &format!("a time set to start 100 s, step 0.5 s is plotted at {x:?}"),
            );
            let ds = walk.app.dataset(key.file).unwrap();
            walk.check(
                !ds.time_base(tb).unwrap().confidence.needs_attention(),
                "…and is no longer flagged",
            );
            walk.act(Action::SetTime(key.file, tb, TimeOverride::Reset));
            let ds = walk.app.dataset(key.file).unwrap();
            walk.check(
                ds.time_base(tb).unwrap().confidence.needs_attention(),
                "resetting gives the file's back",
            );
            walk.act(Action::Unplot(key));
        }
    }
    let _ = types;

    // --- DBC ----------------------------------------------------------------------------
    let f = walk.app.file(can).unwrap();
    let embedded = f.embedded_dbcs.first().cloned();
    walk.check(f.has_can && embedded.is_some(), "the CAN log has frames and a DBC attached");
    let can_files: Vec<FileId> =
        walk.app.files.iter().filter(|f| f.has_can).map(|f| f.id).collect();
    walk.check(can_files == [can], "only the CAN log has a DBC button");
    if let Some((dbc_name, bytes)) = embedded {
        let before = walk.app.dataset(can).unwrap().series.len();
        // Options › Load DBC for all files.
        walk.act(Action::ApplyDbcAll(dbc_name.clone(), DbcSource::Bytes(bytes.clone())));
        let after = walk.app.dataset(can).unwrap().series.len();
        walk.check(
            after > before && walk.app.file(can).is_some_and(|f| f.dbcs.len() == 1),
            &format!(
                "a DBC for all files adds {} decoded series to the CAN log; its button is green",
                after - before
            ),
        );
        walk.act(Action::ApplyDbcAll(dbc_name, DbcSource::Bytes(bytes)));
        walk.check(
            walk.app.dataset(can).unwrap().series.len() == after
                && walk.app.file(can).is_some_and(|f| f.dbcs.len() == 1),
            "…and the same DBC again for all files leaves it as it is",
        );
        let decoded = walk
            .app
            .dataset(can)
            .unwrap()
            .series
            .iter()
            .find(|s| s.source > 0 && s.len > 1)
            .map(|s| s.id);
        if let Some(sid) = decoded {
            let key = SeriesKey { file: can, series: sid };
            walk.act(Action::Plot(key));
            let ok = walk.app.pane.line_of(key).is_some();
            walk.check(ok, "a decoded signal plots");
        }
    }

    // --- many plots page rather than scroll ---------------------------------------------
    walk.act(Action::RemoveAll);
    walk.check(
        walk.app.pane.model.is_empty() && walk.app.pane.last.items.is_empty(),
        "Remove All empties the pane",
    );
    select_all(&mut walk, many);
    for n in 0..14 {
        if let Some(k) = walk.series(many, n) {
            walk.app.act(Action::Plot(k));
        }
    }
    walk.settle();
    let g = walk.app.pane.last.clone();
    walk.check(
        g.hidden > 0,
        &format!(
            "{} plots: {} shown, {} paged away",
            walk.app.pane.model.items.len(),
            g.items.len(),
            g.hidden
        ),
    );
    walk.check(
        g.items.iter().all(|c| g.stack.contains_rect(c.rect)),
        "every plot shown is shown whole",
    );
    let newest = walk.app.pane.model.items.last().map(|i| i.id);
    walk.check(
        g.items.iter().any(|c| Some(c.id) == newest),
        "the plot added last is paged into view",
    );
    let header = g.items[0].options.left_center() - Vec2::new(12.0, 0.0);
    let first = walk.app.pane.first;
    walk.wheel(header, 1.0);
    walk.check(walk.app.pane.first + 1 == first, "the wheel over a header pages up a plot");
    walk.wheel(header, -1.0);
    walk.check(walk.app.pane.first == first, "…and down again");
    let hidden = walk.app.pane.model.items[0].members[0];
    walk.act(Action::Select(Selection::Series(hidden)));
    walk.check(
        walk.app.pane.last.items.first().map(|c| c.id) == walk.app.pane.model.item_of(hidden),
        "selecting a plotted series pages its plot into view",
    );
    walk.check(walk.aligned().is_ok(), "paged plots line up too");

    // --- the Options menu's settings -------------------------------------------------------
    let row = walk.app.pane.last.rows().next().map(|r| r.id);
    let drawing = |walk: &Walk| row.and_then(|r| walk.app.pane.drawing_of(r));
    walk.check(
        drawing(&walk).is_some_and(|(s, d)| {
            s == plotcore_egui::Strokes::Feathered && d == LineMode::Adaptive.name()
        }),
        &format!("by default lines are antialiased and adaptive: {:?}", drawing(&walk)),
    );
    let mut s = walk.app.settings.clone();
    s.antialias = false;
    s.line_mode = LineMode::Bars;
    walk.app.set_settings(s);
    walk.settle();
    walk.check(
        drawing(&walk).is_some_and(|(s, d)| {
            s == plotcore_egui::Strokes::Triangles && d == LineMode::Bars.name()
        }),
        &format!("…and the settings reach every figure: {:?}", drawing(&walk)),
    );
    let key = walk.app.pane.model.items[0].members[0];
    let before = walk.app.colour_of(key);
    let other = plotcore::palette_names().into_iter().next().unwrap();
    let mut s = walk.app.settings.clone();
    s.palette = other.clone();
    walk.app.set_settings(s);
    walk.settle();
    let line_colour = walk
        .app
        .pane
        .line_of(key)
        .and_then(|(r, l)| walk.app.pane.figure(r).and_then(|f| f.line_colour(l).ok()));
    walk.check(
        walk.app.colour_of(key) != before
            && line_colour.flatten().map(plotcore_egui::colour) == walk.app.colour_of(key),
        &format!("the colour scheme {other} recolours what is plotted"),
    );
    for theme in [Theme::Light, Theme::Dark, Theme::System] {
        let mut s = walk.app.settings.clone();
        s.theme = theme;
        walk.app.set_settings(s);
        walk.settle();
        let pref = walk.ctx.options(|o| o.theme_preference);
        walk.check(pref == theme.preference(), &format!("the theme is {}", theme.label()));
    }
    walk.app.set_settings(crate::settings::Settings::default());
    walk.settle();

    // --- the Units menu, opened and clicked like a person would -----------------------------
    units_menu(&mut walk);

    // --- what the mouse does, as the Controls dialog has it ----------------------------------
    controls_menu(&mut walk);
    advanced_menu(&mut walk);
    left_panel_menu(&mut walk);
    about_menu(&mut walk);
    if let (Some(a), Some(b), Some(c)) =
        (walk.series(rpc, 0), walk.series(rpc, 1), walk.series(mdf, 0))
    {
        controls(&mut walk, [a, b, c], many);
    }

    // --- the bar over the plots, and what is said of the samples under the pointer ----------
    if let (Some(a), Some(b), Some(c)) =
        (walk.series(rpc, 0), walk.series(rpc, 1), walk.series(rpc, 2))
    {
        central_bar(&mut walk, [a, b, c]);
        if let Some(timed) = walk.series(mdf, 0) {
            snapping(&mut walk, [timed, a, b]);
        }
        cursors_by_time(&mut walk, [a, b]);
        plot_colours(&mut walk, [a, b]);
        colour_maps(&mut walk, a);
    }

    // --- plots as pictures --------------------------------------------------------------------
    if let (Some(a), Some(b), Some(c)) =
        (walk.series(rpc, 0), walk.series(rpc, 1), walk.series(mdf, 0))
    {
        pins(&mut walk, [a, b, c]);
        let dir = format!("multi-viewer pictures {}", walk.mark());
        let dir = std::env::temp_dir().join(dir);
        let made = std::fs::create_dir_all(dir.join("all"));
        walk.check(made.is_ok(), &format!("there is a folder for pictures: {made:?}"));
        copies(&mut walk, [a, b, c], &dir);
        export_window(&mut walk, [a, b, c], &dir);
        export_all(&mut walk, [a, b, c], many, &dir.join("all"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // --- the left panel's rows ----------------------------------------------------------------
    tree_rows(&mut walk, [rpc, mdf, can, many]);
    grouped_by_channel(&mut walk, hdf5);

    // --- aliases, and what legends say ---------------------------------------------------------
    if let (Some(a), Some(b)) = (walk.series(rpc, 0), walk.series(mdf, 0)) {
        aliases(&mut walk, a);
        legends(&mut walk, [a, b]);
    }
    counted_time(&mut walk, dir.join("parquet/index_with_gaps.parquet"));
    cards(&mut walk);
    recent_files(&mut walk, ["hdf5/virtual_latest.h5", "hdf5/virtual.h5"].map(|f| dir.join(f)));
    file_dialogs(&mut walk, &dir.join("hdf5/virtual.h5"));

    // --- the watermark ------------------------------------------------------------------------
    if let Some(key) = walk.series(rpc, 0) {
        watermark(&mut walk, key);
    }

    // --- post processing --------------------------------------------------------------------
    if let (Some(key), Some(other)) = (walk.series(rpc, 0), walk.series(rpc, 1)) {
        post_processing(&mut walk, key, other);
    }

    // --- a long series ------------------------------------------------------------------
    // Its lines take longer to make than a frame should: they are made on another thread,
    // the figure shown as it was meanwhile, and made again when the series changes.
    long_series(&mut walk);

    // --- the right panel, in a window short and shorter -----------------------------------
    if let Some(key) = walk.series(rpc, 0) {
        right_panel(&mut walk, key);
        let unit = |k: &SeriesKey| walk.app.unit_of(*k).is_none();
        match (0..20).filter_map(|n| walk.series(wide, n)).find(unit) {
            Some(bare) => {
                right_panel_sets(&mut walk, key, bare);
                right_panel_keeps(&mut walk);
                ai_chat(&mut walk, key);
            }
            None => walk.check(false, "a test file has a series without a unit"),
        }
    }

    // --- the Geospatial tab ----------------------------------------------------------------
    geospatial(&mut walk, &dir.join("geo"));
    maps(&mut walk, &dir.join("geo"));

    // --- closing ------------------------------------------------------------------------
    walk.act(Action::CloseFile(many));
    walk.check(
        walk.app.pane.model.is_empty() && walk.app.file(many).is_none(),
        "closing a file removes its plots",
    );

    // The search says in a narrow panel only how what it finds can be written begins.
    let mut cut_off = std::mem::take(&mut walk.cut_off);
    cut_off.remove(tr!("tree-search"));
    walk.check(cut_off.is_empty(), &format!("no text of the app's own is cut off: {cut_off:?}"));
    let over = std::mem::take(&mut walk.overlapping);
    walk.check(over.is_empty(), &format!("no text is written over another one: {over:?}"));
    let misquoted = std::mem::take(&mut walk.misquoted);
    walk.check(
        misquoted.is_empty(),
        &format!("nothing that was shown quotes with anything but ' and \": {misquoted:?}"),
    );
    let twice = std::mem::take(&mut walk.ids_twice);
    walk.check(twice.is_empty(), &format!("no two things egui knows have one id: {twice:?}"));
    println!("{} failed", walk.failed);
    walk.failed
}

/// The Geospatial tab: its dialog, which lists the channels of a file and finds those that say
/// where it was; the map of that; the sliders along the paths, and the marks on them.
fn geospatial(walk: &mut Walk, dir: &Path) {
    walk.act(Action::RemoveAll);
    let names = ["decimal_degrees.mf4", "two_drives.h5", "displacement.rsp"];
    let files = names.map(|n| walk.app.open(dir.join(n)));
    walk.settle();
    let find = |walk: &Walk, file: FileId, name: &str| {
        let ds = walk.app.dataset(file)?;
        let s = ds.series.iter().find(|s| s.name == name)?;
        Some(SeriesKey { file, series: s.id })
    };
    let [drive, two, rig] = files;
    let found = [(drive, "VehicleSpeed"), (two, "speed"), (rig, "Force_Z")]
        .map(|(file, name)| find(walk, file, name));
    let [Some(speed), Some(other), Some(force)] = found else {
        walk.check(false, "the files with positions are open");
        return;
    };
    walk.act(Action::Plot(speed));
    let before = walk.app.pane.last.stack;
    let [plots, map, ..] = walk.app.chrome.tabs;
    walk.click(map.center(), PointerButton::Primary);
    let last = walk.app.map.last.clone();
    walk.check(
        walk.app.tab == Tab::Geospatial
            && walk.app.pane.last.stack.height() < before.height()
            && last.pane.is_none()
            && last.dialog.is_some(),
        "the Geospatial tab has a map over the plots, and asks where the series was recorded",
    );
    let says: Vec<String> = walk.written().into_iter().map(|(text, _)| text).collect();
    walk.check(
        says.iter().any(|t| t == tr!("map-position-none"))
            && says
                .iter()
                .any(|t| t.starts_with(&format!("VehicleSpeed: {}", tr!("map-no-position")))),
        "…which the plot says too",
    );

    // Another latitude, from the list, by its name; and back.
    let no_angle = tr!("map-no-angle", name = "", unit = "m/s²");
    let no_angle = no_angle.split("m/s²").last().unwrap_or_default().to_owned();
    let Some(asks) = walk.app.geo.last.map.clone() else { return };
    let latitude = asks.fields[1][0].center();
    walk.click(latitude, PointerButton::Primary);
    let options = walk.app.geo.last.map.as_ref().map_or(0, |g| g.options.len());
    walk.frame(vec![Event::Text("Lat_".into())]);
    walk.settle();
    let listed = walk.app.geo.last.map.as_ref().map(|g| g.options.clone()).unwrap_or_default();
    let name = |walk: &Walk, series| {
        walk.app.info(SeriesKey { file: drive, series }).map(|s| s.name.clone())
    };
    walk.check(
        options > listed.len()
            && listed.len() == 1
            && name(walk, listed[0].0).as_deref() == Some("Lat_Acceleration"),
        &format!("its lists of channels are searched by typing: {options}, then {listed:?}"),
    );
    if let Some((_, at)) = listed.first() {
        walk.click(at.center(), PointerButton::Primary);
    }
    let set = |walk: &Walk| walk.app.geo.last.map.as_ref().and_then(|g| g.set);
    if let Some((at, _)) = set(walk) {
        walk.click(at.center(), PointerButton::Primary);
    }
    let says: Vec<String> = walk.written().into_iter().map(|(text, _)| text).collect();
    walk.check(
        walk.app.path_of(speed).is_some()
            && walk.app.map.last.dialog.is_some()
            && says.iter().any(|t| t.contains(no_angle.trim())),
        "an acceleration is no latitude, which is said",
    );
    // What it says now is longer, and the field further down.
    let Some(asks) = walk.app.geo.last.map.clone() else { return };
    walk.click(asks.fields[1][0].center(), PointerButton::Primary);
    walk.frame(vec![Event::Text("GPS_Lat".into())]);
    walk.settle();
    let listed = walk.app.geo.last.map.as_ref().map(|g| g.options.clone()).unwrap_or_default();
    if let Some((_, at)) = listed.first() {
        walk.click(at.center(), PointerButton::Primary);
    }
    if let Some((at, _)) = set(walk) {
        walk.click(at.center(), PointerButton::Primary);
    }
    let last = walk.app.map.last.clone();
    walk.check(
        last.dialog.is_none() && last.kind == Some(Kind::LatLon) && last.sliders.len() == 1,
        "with a latitude and a longitude there is a map, and a slider along the path",
    );
    let Some((pane, slider)) = last.pane.zip(last.sliders.first().cloned()) else { return };
    walk.frame(vec![Event::PointerMoved(pane.center())]);
    walk.settle();
    let last = walk.app.map.last.clone();
    let written: Vec<String> = walk.written().into_iter().map(|(text, _)| text).collect();
    let long = last.scale.map(|(_, bar)| bar.label());
    walk.check(
        [&long, &last.says].into_iter().all(|s| s.as_ref().is_some_and(|s| written.contains(s))),
        &format!("the map says how long something is and where: {long:?}, {:?}", last.says),
    );

    // One slider moves the others.
    let top = Pos2::new(slider.window.center().x, slider.window.top());
    let half = Pos2::new(top.x, slider.track.center().y);
    walk.drag(top, half);
    let now = walk.app.map.last.sliders[0].clone();
    let view = walk.app.pane.x_view.unwrap_or_default();
    let whole = walk.app.pane.extent.unwrap_or_default();
    walk.check(
        (now.window.top() - half.y).abs() < 1.5
            && view[0] == whole[0]
            && view[1] < whole[1]
            && now.says.is_some(),
        &format!("the slider along the path moves the plots' window to {view:?} of {whole:?}"),
    );
    let track = walk.app.pane.last.track;
    walk.double_click(track.center());
    let now = walk.app.map.last.sliders[0].clone();
    walk.check(
        (now.window.height() - slider.window.height()).abs() < 0.5,
        "…and a double click on the timeline shows all of the path again",
    );

    // Where it was at the time that is pointed at.
    let row = walk.app.pane.last.rows().next().and_then(|r| r.pane);
    if let Some(row) = row {
        walk.frame(vec![Event::PointerMoved(row.center())]);
        walk.settle();
        let marks = walk.app.map.last.marks.clone();
        walk.check(
            marks.len() == 1 && marks[0].2 && pane.contains(marks[0].1),
            &format!("pointing at a plot marks where that was: {marks:?}"),
        );
    }

    // Two more files: another path beside this one, and a map of its own for an x and a y.
    walk.app.act(Action::Plot(other));
    walk.act(Action::Plot(force));
    for _ in 0..2 {
        if let Some((at, true)) = set(walk) {
            walk.click(at.center(), PointerButton::Primary);
        }
    }
    let last = walk.app.map.last.clone();
    walk.check(
        last.legend.len() == 2 && last.sliders.len() == 2 && last.tabs.len() == 2,
        "two drives are on one map, and what moved in metres is on another",
    );
    // A plot dragged onto the map is beside its path there, in the colours of its values.
    // Which of the plots is in sight does not matter, but that it is one with a path here.
    let mut chips = walk.app.pane.last.items.iter().flat_map(|i| &i.chips);
    let chip = chips.find(|c| [speed, other].contains(&c.0)).map(|c| (c.0, c.1));
    let dragged = chip.map_or(speed, |(key, _)| key);
    if let Some(((_, chip), map)) = chip.zip(last.pane) {
        walk.drag(chip.center(), map.center());
    }
    let there = walk.app.map.last.clone();
    let several = |colours: &[egui::Color32]| colours.iter().any(|c| *c != colours[0]);
    walk.check(
        walk.app.geo.on_map() == [dragged]
            && there.bands.len() == 1
            && several(&there.bands[0].colours)
            && there.sliders.iter().all(|s| {
                s.path != there.bands[0].path || s.track.left() > there.bands[0].track.right()
            }),
        "a plot dragged onto the map is beside its path, with a slider in its colours",
    );
    walk.check(
        matches!(walk.app.swatch(dragged), Some(Swatch::Many(_)))
            && walk.app.colour_map(dragged).in_plot,
        "…which its plot and the dots beside its name are in too",
    );
    walk.act(Action::TakeOffMap(dragged));
    walk.check(walk.app.map.last.bands.is_empty(), "…and it is taken off it again");
    let outlined: Vec<bool> =
        walk.app.pane.last.items.iter().map(|i| !i.outlines.is_empty()).collect();
    let all = !outlined.is_empty() && outlined.iter().all(|&o| o);
    walk.check(all, "…and every plot has an outline in the colour of its path");
    if let Some((_, at)) = last.tabs.get(1) {
        walk.click(at.center(), PointerButton::Primary);
    }
    let view = walk.app.map.view(Kind::Plane).zip(walk.app.map.last.pane);
    let per = view.map(|([x0, x1, y0, y1], pane)| {
        [f64::from(pane.width()) / (x1 - x0), f64::from(pane.height()) / (y1 - y0)]
    });
    walk.check(
        walk.app.map.last.kind == Some(Kind::Plane)
            && per.is_some_and(|[x, y]| (x / y - 1.0).abs() < 1e-3),
        &format!("a metre is as long across as up: {per:?} points"),
    );

    // The right panel has where a series was recorded beside its time.
    walk.size = Vec2::new(SIZE.x, 1300.0);
    walk.act(Action::Select(Selection::Series(speed)));
    if let Some((at, false)) = walk.app.inspector.position {
        walk.click(at.center(), PointerButton::Primary);
    }
    let remove = walk.app.geo.last.panel.as_ref().and_then(|g| g.remove);
    walk.check(remove.is_some(), "the right panel has the position beside the time");
    if let Some(at) = remove {
        walk.click(at.center(), PointerButton::Primary);
    }
    walk.check(
        walk.app.path_of(speed).is_none() && walk.app.map.last.dialog.is_some(),
        "…where it is taken away again",
    );

    // In a window as narrow as there is one the tabs are icons.
    let wide = walk.app.chrome.tabs;
    walk.size = Vec2::new(800.0, SIZE.y);
    walk.settle();
    let narrow = walk.app.chrome.tabs;
    let buttons = walk.app.chrome.window_buttons;
    walk.check(
        narrow[0].width() < wide[0].width() && narrow[2].right() <= buttons[0].left(),
        "the tabs are icons alone where there is no room for their names",
    );
    walk.size = SIZE;
    walk.settle();
    walk.click(plots.center(), PointerButton::Primary);
    walk.check(
        walk.app.tab == Tab::TimeSeries
            && walk.app.unplaced(speed).is_none()
            && walk.app.pane.last.stack.height() == before.height(),
        "Time Series has the plots alone, wherever they were recorded",
    );
    for file in files {
        walk.act(Action::CloseFile(file));
    }
    walk.check(walk.app.geo.shown().is_empty(), "closed files leave no path");
}

/// Options ▸ Geospatial Settings by clicks: a map is copied, shown under a path, renamed and deleted
/// while it is shown; one is used where it is; and all are cleared, but for the files they came from.
fn maps(walk: &mut Walk, dir: &Path) {
    let left = PointerButton::Primary;
    let before = walk.app.notices.len();
    let folder = std::env::temp_dir().join(format!("multi-viewer self-test maps {}", walk.mark()));
    let _ = std::fs::remove_dir_all(&folder);
    walk.act(Action::RemoveAll);
    walk.app.keep_maps_in(&folder);
    let file = walk.app.open(dir.join("decimal_degrees.mf4"));
    walk.settle();
    let found = walk.app.dataset(file).and_then(|ds| {
        let s = ds.series.iter().find(|s| s.name == "VehicleSpeed")?;
        let of = crate::geo::guess::guess(ds, s.time_base, Kind::LatLon, |s| s.unit.clone())?;
        Some((SeriesKey { file, series: s.id }, s.time_base, of))
    });
    let Some((speed, time, position)) = found else {
        walk.check(false, "the drive through the made-up town is open");
        return;
    };
    walk.app.act(Action::Plot(speed));
    walk.app.act(Action::ShowTab(Tab::Geospatial));
    walk.act(Action::SetPosition(file, time, Some(position), true));
    let switcher = walk.app.map.last.lists.map;
    walk.check(
        switcher.is_some() && walk.app.map.last.sight.is_none() && !folder.exists(),
        "there is no map at first, and no folder made for any",
    );

    // --- the dialog
    let open = |walk: &mut Walk| {
        for of in [|c: &crate::chrome::Last| c.options, |c: &crate::chrome::Last| c.maps_item] {
            if let Some(at) = of(&walk.app.chrome) {
                walk.click(at.center(), left);
            }
        }
        walk.app.maps.last.clone()
    };
    let geom = |walk: &Walk| walk.app.maps.last.clone().unwrap_or_default();
    let click = |walk: &mut Walk, at: Option<Rect>| match at {
        Some(at) => walk.click(at.center(), left),
        None => walk.check(false, "there is something to click on"),
    };
    let window = Rect::from_min_size(Pos2::ZERO, SIZE);
    let dialog = open(walk);
    walk.check(
        dialog.as_ref().and_then(|g| g.rect).is_some_and(|r| window.contains_rect(r))
            && dialog.is_some_and(|g| g.rows.is_empty() && g.add.is_some()),
        "Options > Geospatial Settings opens its dialog, which lists none",
    );
    // The other page: roads are merged, or not, and what the plots show is on top, or not.
    let page = |walk: &mut Walk, n: usize| {
        let at = geom(walk).pages.get(n).copied();
        click(walk, at);
    };
    page(walk, 1);
    let (merge, on_top) = (geom(walk).merge, geom(walk).on_top);
    let is = |walk: &Walk| walk.app.settings.merge_roads;
    let was = is(walk);
    click(walk, merge.map(|r| r.with_max_x(r.left() + 16.0)));
    let off = is(walk);
    click(walk, merge.map(|r| r.with_max_x(r.left() + 16.0)));
    walk.check(
        merge.is_some() && geom(walk).add.is_none() && [was, off, is(walk)] == [true, false, true],
        "Map Settings has the merging of roads, which is on, and is switched off and on",
    );
    let is = |walk: &Walk| walk.app.settings.selected_on_top;
    let was = is(walk);
    click(walk, on_top.map(|r| r.with_max_x(r.left() + 16.0)));
    let off = is(walk);
    click(walk, on_top.map(|r| r.with_max_x(r.left() + 16.0)));
    walk.check(
        on_top.is_some() && [was, off, is(walk)] == [true, false, true],
        "and whether the selected timespan is drawn on top, which is so as well",
    );
    page(walk, 0);
    let town = dir.join("made_up.mbtiles");
    walk.act(Action::AddMap(town.clone(), true));
    let size = |path: &Path| std::fs::metadata(path).map_or(0, |m| m.len());
    let map = walk.app.shown_map().cloned();
    let copy = map.as_ref().map(|m| m.path.clone()).unwrap_or_default();
    walk.check(
        geom(walk).rows.len() == 1 && copy.starts_with(&folder) && size(&copy) == size(&town),
        &format!("a map is copied into the folder, and shown: {}", copy.display()),
    );
    walk.act(Action::AddMap(dir.join("two_drives.h5"), true));
    let says: Vec<String> = walk.written().into_iter().map(|(text, _)| text).collect();
    walk.check(
        geom(walk).rows.len() == 1 && says.iter().any(|t| t.contains("it is no MBTiles file")),
        "a file that is no map is not, which is said",
    );
    let rename = geom(walk).rows.first().map(|r| r.rename);
    click(walk, rename);
    let all = Modifiers::COMMAND;
    let select = Event::Key {
        key: egui::Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: all,
    };
    walk.frame(vec![select]);
    walk.frame(vec![Event::Text("The town".into())]);
    walk.frame(vec![key(egui::Key::Enter)]);
    walk.settle();
    let name = |walk: &Walk| walk.app.shown_map().map(|m| m.name.clone());
    walk.check(
        name(walk).as_deref() == Some("The town") && walk.app.maps.dialog.is_some(),
        &format!("it is given another name: {:?}", name(walk)),
    );
    let close = geom(walk).close;
    click(walk, close);
    let says: Vec<String> = walk.written().into_iter().map(|(text, _)| text).collect();
    let last = walk.app.map.last.clone();
    walk.check(
        walk.app.maps.dialog.is_none()
            && last.sight == Some(basemap::Sight::Map)
            && last.credit.as_ref().is_some_and(|credit| says.contains(credit)),
        &format!("the map is under the path, and names who made it: {:?}", last.credit),
    );

    // --- the list over the map
    let pick = |walk: &mut Walk, id: Option<i64>| {
        click(walk, walk.app.map.last.lists.map);
        let entries = walk.app.map.last.lists.maps.clone();
        click(walk, entries.iter().find(|(other, _)| *other == id).map(|(_, at)| *at));
    };
    let id = map.map(|m| m.id);
    pick(walk, None);
    let none = walk.app.map.last.sight;
    pick(walk, id);
    walk.check(
        none.is_none() && walk.app.map.last.sight == Some(basemap::Sight::Map),
        "the list over the map takes it away and brings it back",
    );

    // --- deleting, while its file is open
    open(walk);
    let remove = |walk: &Walk| walk.app.maps.last.as_ref()?.rows.first().map(|r| r.remove);
    let at = remove(walk);
    click(walk, at);
    let keep = geom(walk).keep;
    click(walk, keep);
    walk.check(
        geom(walk).rows.len() == 1 && copy.is_file() && geom(walk).keep.is_none(),
        "the x of a copy asks first, and Cancel keeps it",
    );
    let at = remove(walk);
    click(walk, at);
    let delete = geom(walk).delete;
    click(walk, delete);
    walk.check(
        geom(walk).rows.is_empty() && !copy.exists() && walk.app.map.last.sight.is_none(),
        "…and Delete deletes it, though it was shown",
    );
    walk.act(Action::AddMap(town.clone(), false));
    walk.act(Action::AddMap(town.clone(), true));
    let copies: Vec<bool> = walk.app.maps.list.iter().map(|m| m.copied).collect();
    let clear = geom(walk).clear;
    click(walk, clear);
    let delete = geom(walk).delete;
    click(walk, delete);
    let left_there = std::fs::read_dir(&folder).map_or(0, |files| files.flatten().count());
    walk.check(
        copies == [false, true]
            && walk.app.maps.list.is_empty()
            && left_there == 1
            && size(&town) > 0,
        &format!("Clear all deletes the copies, not the file used in place: {copies:?}"),
    );
    walk.frame(vec![key(egui::Key::Escape)]);
    walk.settle();
    walk.check(walk.app.maps.dialog.is_none(), "Escape closes the dialog");

    // --- a map of vector tiles
    walk.act(Action::AddMap(dir.join("made_up_vector.mbtiles"), true));
    open(walk);
    let seen = [Colours::Dark, Colours::Light, Colours::Viewer].map(|of| {
        let picks = geom(walk).colours;
        click(walk, picks.iter().find(|(other, _)| *other == of).map(|(_, at)| *at));
        (walk.app.map.last.sight, walk.app.map.last.theme)
    });
    let close = geom(walk).close;
    click(walk, close);
    let viewer = if walk.app.dark { egui::Theme::Dark } else { egui::Theme::Light };
    let all = [egui::Theme::Dark, egui::Theme::Light, viewer];
    walk.check(
        seen == all.map(|theme| (Some(basemap::Sight::Map), Some(theme))),
        &format!("a map of vector tiles is drawn in the colours that the dialog picks: {seen:?}"),
    );
    let names: Vec<&str> = walk.app.map.last.names.iter().map(|(text, _)| text.as_str()).collect();
    walk.check(
        ["Made-up Town", "East Side", "Main Road"].iter().all(|name| names.contains(name)),
        &format!("the names of places and streets are on it: {names:?}"),
    );
    walk.act(Action::ClearMaps);
    walk.check(walk.app.maps.list.is_empty(), "…and is deleted as any other");
    let failure = walk.app.notices.iter().skip(before).find(|n| n.error).cloned();
    walk.check(failure.is_none(), &format!("nothing went wrong with the maps: {failure:?}"));
    walk.act(Action::ShowTab(Tab::TimeSeries));
    walk.act(Action::CloseFile(file));
    let gone = std::fs::remove_dir_all(&folder);
    walk.check(gone.is_ok(), &format!("no file of them is open any more: {gone:?}"));
}

/// A series in the right panel as the window gets shorter: its name stays at the top; the
/// Information gives up its room first, and Transform Data scrolls only once the Information
/// is down to its least.
fn right_panel(walk: &mut Walk, key: SeriesKey) {
    walk.act(Action::Select(Selection::Series(key)));
    let least = crate::inspector::INFO_LEAST;
    for height in [900.0, 500.0, 300.0] {
        walk.size = Vec2::new(SIZE.x, height);
        walk.settle();
        let d = walk.app.inspector;
        let (Some(title), Some((t, t_content)), Some((i, i_content))) =
            (d.title, d.transform, d.information)
        else {
            walk.check(false, &format!("{height} px: the right panel shows the series: {d:?}"));
            continue;
        };
        let stacked = title.bottom() <= t.top() && t.bottom() <= i.top() && i.bottom() <= height;
        walk.check(
            stacked && title.top() >= 0.0,
            &format!(
                "{height} px: the name, Transform Data and Information are stacked in the \
                 window: {:?} {:?} {:?}",
                title.y_range(),
                t.y_range(),
                i.y_range()
            ),
        );
        let t_whole = t.height() >= t_content - 0.5;
        let i_whole = i.height() >= i_content - 0.5;
        let ok = if height >= 500.0 {
            // Transform Data whole; the Information scrolls once it does not fit.
            t_whole && (i_whole || i.height() >= least - 0.5)
        } else {
            // Too short for both: the Information is down to its least, Transform Data scrolls.
            !t_whole && !i_whole && (i.height() - least).abs() < 1.5
        };
        walk.check(
            ok,
            &format!(
                "{height} px: Transform Data shows {:.0} of {t_content:.0} px, Information {:.0} \
                 of {i_content:.0} px",
                t.height(),
                i.height()
            ),
        );
    }
    walk.size = SIZE;
    walk.act(Action::Select(Selection::None));
}

/// The Units menu from Options, driven by clicks and not by actions: its table drawn in
/// line, every dropdown its own widget (one shared id had egui shouting "first use of"),
/// ticks and picks landing on the right row, a test file's own km/h series then converted
/// to the menu's m/min, and the left panel's quantity filter finding the speeds by unit.
fn units_menu(walk: &mut Walk) {
    let row = |walk: &Walk, m: units::Measure| -> Option<units::RowGeom> {
        walk.app.chrome.units.as_ref()?.rows.iter().find(|r| r.measure == m).cloned()
    };

    let Some(options) = walk.app.chrome.options else {
        walk.check(false, "the header remembers where its Options button is");
        return;
    };
    walk.click(options.center(), PointerButton::Primary);
    walk.check(egui::Popup::is_any_open(&walk.ctx), "Options opens its menu");
    let Some(item) = walk.app.chrome.units_item else {
        walk.check(false, "the open menu shows its Units Menu item");
        walk.frame(vec![key(egui::Key::Escape)]);
        walk.settle();
        return;
    };
    walk.click(item.center(), PointerButton::Primary);
    walk.settle();
    walk.check(
        walk.app.units_draft.is_some() && !egui::Popup::is_any_open(&walk.ctx),
        "the item puts the Units window over the plots and closes the menu",
    );
    let geom = walk.app.chrome.units.clone().unwrap_or_default();
    walk.check(
        geom.rows.len() == units::Measure::MENU.len(),
        &format!("the Units window draws a row for each of the six: {}", geom.rows.len()),
    );
    let middle = Rect::from_min_size(Pos2::ZERO, walk.size).center();
    walk.check(
        geom.rect.is_some_and(|r| r.is_finite() && r.center().distance(middle) < 2.0),
        &format!("the window floats over everything, in the middle at {middle:?}: {:?}", geom.rect),
    );

    // In line: the rows that start their Units cell with a dropdown all begin it at the
    // same x — the frequency's `1 /` comes before its own — and every tick sits on its
    // dropdowns' centre line.
    let left = |m: units::Measure| -> Option<f32> {
        geom.rows.iter().find(|r| r.measure == m)?.combos.first().map(|c| c.button.left())
    };
    let xs: Vec<f32> = [
        units::Measure::Displacement,
        units::Measure::Speed,
        units::Measure::Acceleration,
        units::Measure::Force,
        units::Measure::Torque,
    ]
    .iter()
    .filter_map(|m| left(*m))
    .collect();
    let centred = geom
        .rows
        .iter()
        .all(|r| r.combos.iter().all(|c| (c.button.center().y - r.check.center().y).abs() < 1.5));
    walk.check(
        xs.len() == 5 && xs.windows(2).all(|w| (w[0] - w[1]).abs() < 0.5) && centred,
        &format!("rows line up: dropdowns from x {xs:?}, ticks on their line: {centred}"),
    );
    // What does not fit into one line makes a row higher than the others.
    let ys: Vec<f32> = geom.rows.iter().map(|r| r.check.center().y).collect();
    let high: Vec<f32> = ys.windows(2).map(|w| w[1] - w[0]).collect();
    walk.check(
        high.iter().all(|h| (h - high[0]).abs() < 1.0),
        &format!("every row is one line, the acceleration's too: {high:?} high"),
    );

    // Two dropdowns sharing one id is the egui error: it draws "First use of widget ID",
    // and the menu ends up answering to the wrong row.
    let ids: std::collections::HashSet<egui::Id> =
        geom.rows.iter().flat_map(|r| r.combos.iter().flat_map(|c| c.id)).collect();
    let total: usize = geom.rows.iter().map(|r| r.combos.len()).sum();
    walk.check(
        total > units::Measure::MENU.len() && ids.len() == total,
        &format!("every dropdown is its own widget: {}/{} ids distinct", ids.len(), total),
    );

    // A tick turns its row's Auto Convert on — and only that row's.
    let Some(disp) = row(walk, units::Measure::Displacement) else {
        walk.check(false, "the Displacement row is there");
        return;
    };
    let draft = |walk: &Walk| walk.app.units_draft.clone().unwrap_or_default();
    walk.click(disp.check.center(), PointerButton::Primary);
    walk.check(
        draft(walk).displacement.auto && !draft(walk).speed.auto,
        "a tick turns Auto Convert on for its row alone",
    );
    walk.check(
        !walk.app.settings.units.displacement.auto,
        "…in the dialog, which converts nothing before it is applied",
    );
    walk.click(disp.check.center(), PointerButton::Primary);
    walk.check(!draft(walk).displacement.auto, "…and off again");

    // Speed: tick it on, open the time dropdown, and pick the minutes.
    let Some(speed) = row(walk, units::Measure::Speed) else {
        walk.check(false, "the Speed row is there");
        return;
    };
    walk.click(speed.check.center(), PointerButton::Primary);
    let Some(time) = speed.combos.get(1).cloned() else {
        walk.check(false, "the Speed row's time dropdown is drawn");
        return;
    };
    walk.click(time.button.center(), PointerButton::Primary);
    walk.settle();
    let items: Vec<(String, Rect)> = row(walk, units::Measure::Speed)
        .and_then(|r| r.combos.get(1).map(|c| c.items.clone()))
        .unwrap_or_default();
    let labels: Vec<&str> = items.iter().map(|(t, _)| t.as_str()).collect();
    walk.check(
        labels == ["s", "min", "h"],
        &format!("the time dropdown offers minutes between the seconds and the hours: {labels:?}"),
    );
    if let Some((_, r)) = items.iter().find(|(t, _)| t == "min") {
        walk.click(r.center(), PointerButton::Primary);
        let picked = draft(walk).speed.pick.clone();
        walk.check(
            picked == units::UnitPick::Speed(units::LengthUnit::M, units::TimeUnit::Min),
            &format!("clicking min makes the menu's speed unit {picked:?}"),
        );
    } else {
        walk.check(false, "the time dropdown offers minutes");
    }
    walk.check(!egui::Popup::is_any_open(&walk.ctx), "picking a unit closes its dropdown");

    // An acceleration in g: one of the units in its first dropdown, and nothing after it.
    let accel = |walk: &Walk| row(walk, units::Measure::Acceleration).unwrap_or(speed.clone());
    walk.click(accel(walk).check.center(), PointerButton::Primary);
    let was = draft(walk).acceleration.pick.clone();
    for (unit, dropdowns) in [("g", 1), ("m", 2)] {
        let first = accel(walk).combos.first().cloned();
        walk.click(first.map_or(Pos2::ZERO, |c| c.button.center()), PointerButton::Primary);
        walk.settle();
        let items = accel(walk).combos.first().map(|c| c.items.clone()).unwrap_or_default();
        let labels: Vec<&str> = items.iter().map(|(t, _)| t.as_str()).collect();
        walk.check(
            labels == ["m", "mm", "km", "g"],
            &format!("an acceleration can be in g as in lengths: {labels:?}"),
        );
        let at = items.iter().find(|(t, _)| t == unit).map_or(Pos2::ZERO, |(_, r)| r.center());
        walk.click(at, PointerButton::Primary);
        walk.settle();
        let (picked, drawn) = (draft(walk).acceleration.pick.clone(), accel(walk).combos.len());
        let as_picked = match unit {
            "g" => picked.label() == "g",
            _ => picked == was,
        };
        walk.check(
            as_picked && drawn == dropdowns,
            &format!("{unit} makes it {picked:?}, with {drawn} dropdowns"),
        );
    }
    let chosen = draft(walk);
    walk.frame(vec![key(egui::Key::Escape)]);
    walk.settle();
    walk.check(
        walk.app.units_draft.is_none() && !walk.app.settings.units.speed.auto,
        "…and Escape closes the Units window and discards what was chosen in it",
    );
    // Again, to the same choice, and this time applied. Nothing but the dialog answers
    // meanwhile: a press on Options does not open its menu.
    walk.app.units_draft = Some(chosen.clone());
    walk.settle();
    walk.click(options.center(), PointerButton::Primary);
    walk.check(
        !egui::Popup::is_any_open(&walk.ctx) && walk.app.units_draft.is_some(),
        "while the Units window is open, nothing behind it can be clicked",
    );
    let Some(apply) = walk.app.chrome.units.as_ref().map(|g| g.apply) else { return };
    walk.click(apply.center(), PointerButton::Primary);
    walk.check(
        walk.app.units_draft.is_none() && walk.app.settings.units == chosen,
        "Apply closes it and takes what was chosen over",
    );

    // A test file's own speed unit: with the menu on it converts of its own accord, and
    // what is plotted spans that much more.
    let sp = walk.app.files.iter().find_map(|f| {
        let ds = f.dataset.as_ref()?;
        ds.series
            .iter()
            .find(|s| {
                s.dtype.is_plottable()
                    && !s.is_master
                    && s.len > 1
                    && units::classify(&s.unit) == Some(units::Measure::Speed)
            })
            .map(|s| SeriesKey { file: f.id, series: s.id })
    });
    match sp {
        None => walk.check(false, "a test file has a series whose own unit is a speed"),
        Some(k) => {
            let c = walk.app.conversion(k);
            walk.check(
                c.as_ref()
                    .is_some_and(|c| (c.factor - 50.0 / 3.0).abs() < 1e-9 && c.label == "m/min"),
                &format!("a km/h series converts to the menu's m/min of its own accord: {c:?}"),
            );
            walk.act(Action::Plot(k));
            let Some(SeriesData::Ready(p)) = walk.app.data.get(&k).cloned() else {
                walk.check(false, "the speed series' samples are ready");
                return;
            };
            let (lo, hi) = p
                .y()
                .iter()
                .filter(|v| v.is_finite())
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), &v| (l.min(v), h.max(v)));
            let (row, line) = walk.app.pane.line_of(k).unwrap();
            let ext =
                crate::figure::drawn_extent(walk.app.pane.figure(row).unwrap(), line).unwrap();
            let (w0, w1) = (lo * 50.0 / 3.0, hi * 50.0 / 3.0);
            walk.check(
                (ext.0 - w0).abs() < 1e-6 * w0.abs().max(1.0) + 1e-6
                    && (ext.1 - w1).abs() < 1e-6 * w1.abs().max(1.0) + 1e-6,
                &format!("plotted, its line spans {ext:?}, the km/h range 50/3 times over"),
            );
            walk.check(
                !walk.app.unit_picks.contains_key(&k),
                "…and the series itself was never told: it follows the menu",
            );
            walk.act(Action::Unplot(k));
        }
    }

    // The left panel's quantity filter: the six, and the Unknown, by the same rules.
    let count = |walk: &Walk, want: Option<units::Measure>| -> usize {
        walk.app
            .files
            .iter()
            .filter_map(|f| f.dataset.as_ref())
            .flat_map(|d| d.series.iter())
            .filter(|s| units::classify(&s.unit) == want)
            .count()
    };
    let speeds = count(walk, Some(units::Measure::Speed));
    let unknown = count(walk, None);
    walk.app.tree.filters.quantity = Some(units::QuantityFilter::Measure(units::Measure::Speed));
    walk.settle();
    walk.check(
        speeds > 0 && walk.app.tree.matches == speeds,
        &format!("the quantity filter finds the {speeds} series whose unit is a speed"),
    );
    walk.app.tree.filters.quantity = Some(units::QuantityFilter::Unknown);
    walk.settle();
    walk.check(
        unknown > 0 && walk.app.tree.matches == unknown,
        &format!("…and the {unknown} whose unit nothing could read out of"),
    );
    walk.app.tree.filters.quantity = None;
    walk.settle();

    // Back to the defaults for the sections that follow.
    let mut s = walk.app.settings.clone();
    s.units = units::UnitsSettings::default();
    walk.app.set_settings(s);
    walk.settle();
}

/// Whether a series' line holds each value until the next sample.
fn steps_of(walk: &Walk, key: SeriesKey) -> Option<bool> {
    let (row, line) = walk.app.pane.line_of(key)?;
    walk.app.pane.figure(row)?.line_bool(line, "steps").ok()
}

/// A plot's options, as its ⚙, a right click and the actions set them: marks that appear when
/// zoomed in, and a straight line or a staircase.
fn plot_options(walk: &mut Walk, a: SeriesKey, p: &crate::files::Prepared) {
    let length = |walk: &Walk, key: SeriesKey| {
        let (row, line) = walk.app.pane.line_of(key)?;
        let f = walk.app.pane.figure(row)?;
        Some((f.line_length(line), f.line_extent(line).ok()?))
    };
    let n = p.len() as i64;
    let straight = length(walk, a);
    walk.check(
        walk.app.style(a).line == Interp::Straight && straight.is_some_and(|(len, _)| len == n),
        &format!("decimal numbers are drawn straight, a point a sample: {straight:?} of {n}"),
    );
    let style = walk.app.style(a);
    walk.act(Action::SetStyle(a, LineStyle { line: Interp::Staircase, ..style }));
    let stairs = length(walk, a);
    walk.check(
        stairs.is_some_and(|(len, ext)| {
            len == n && Some(ext) == straight.map(|s| s.1) && steps_of(walk, a) == Some(true)
        }),
        &format!("…and as a staircase, its points the samples still: {stairs:?}"),
    );

    // Marks: none zoomed out, every sample's zoomed in, as Auto would have it.
    walk.check(walk.app.pane.marks_of(a).is_none(), "Auto marks nothing zoomed out");
    let [x0, step] = [p.x_at(0), p.x_at(1) - p.x_at(0)];
    walk.app.pane.x_view = Some([x0 + 10.5 * step, x0 + 30.5 * step]);
    walk.app.pane.x_follow = false;
    walk.settle();
    let marks = walk.app.pane.marks_of(a);
    walk.check(
        marks == Some(20),
        &format!(
            "…and each of the 20 samples shown zoomed in, not a staircase's corners: {marks:?}"
        ),
    );
    walk.act(Action::SetStyle(a, LineStyle { marks: Marks::Off, ..walk.app.style(a) }));
    walk.check(walk.app.pane.marks_of(a).is_none(), "marks off: none");
    // 1000 samples shown: too close together for Auto, not too many for On.
    walk.app.pane.x_view = Some([x0 + 0.5 * step, x0 + 1000.5 * step]);
    walk.settle();
    walk.act(Action::SetStyle(a, LineStyle { marks: Marks::Auto, ..walk.app.style(a) }));
    let auto = walk.app.pane.marks_of(a);
    walk.act(Action::SetStyle(a, LineStyle { marks: Marks::On, ..walk.app.style(a) }));
    let on = walk.app.pane.marks_of(a);
    walk.check(
        auto.is_none() && on == Some(1000),
        &format!("1000 samples shown: Auto marks none ({auto:?}), On every one ({on:?})"),
    );
    walk.act(Action::FitAll);
    let marks = walk.app.pane.marks_of(a);
    walk.check(
        n as usize <= style::MAX_MARKS || marks.is_none(),
        &format!("…but not all {n} at once, too many to tell apart: {marks:?}"),
    );
    walk.act(Action::SetStyle(a, walk.app.default_style(a)));
    walk.check(walk.app.styles.is_empty(), "options set back to the defaults are forgotten");

    // Integers are a staircase unless told otherwise.
    let int = walk.app.files.iter().find_map(|f| {
        f.dataset.as_ref()?.series.iter().find_map(|s| {
            (s.dtype.is_integer() && s.len > 1 && !s.is_master)
                .then_some((SeriesKey { file: f.id, series: s.id }, s.len as i64))
        })
    });
    match int {
        None => walk.check(false, "a test file has a series of integers"),
        Some((key, len)) => {
            walk.act(Action::Plot(key));
            let made = length(walk, key);
            walk.check(
                made.is_some_and(|(l, _)| l == len) && steps_of(walk, key) == Some(true),
                &format!("a series of integers is drawn as a staircase: {made:?} of {len}"),
            );
            walk.act(Action::Unplot(key));
        }
    }

    // The ⚙ opens the Plot Options; a right click on a chip, the Plot Settings.
    let Some(item) = walk.app.pane.last.items.first().cloned() else { return };
    walk.click(item.options.center(), PointerButton::Primary);
    walk.check(egui::Popup::is_any_open(&walk.ctx), "the ⚙ of a plot opens its Plot Options");
    walk.frame(vec![key(egui::Key::Escape)]);
    walk.settle();
    walk.check(!egui::Popup::is_any_open(&walk.ctx), "…and Escape closes them");
    walk.click(item.chips[0].1.center(), PointerButton::Secondary);
    walk.check(egui::Popup::is_any_open(&walk.ctx), "a right click on a plot's chip opens a menu");
    walk.frame(vec![key(egui::Key::Escape)]);
    walk.settle();
}

fn key(key: egui::Key) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

/// The overview: its steps are the time axis's own when everything is shown, its window's
/// times appear once it is not, and both are a clock or seconds as the settings have it.
fn timeline(walk: &mut Walk) {
    let axis_steps = |walk: &Walk| -> Vec<String> {
        let Some(row) = walk.app.pane.last.rows().last().map(|r| r.id) else { return vec![] };
        let Some(f) = walk.app.pane.figure(row) else { return vec![] };
        let [x0, x1, ..] = f.view();
        let width = walk.app.pane.last.track.width();
        f.ticks_between(plotcore::Axis::X, x0, x1, f64::from(width))
            .map(|t| t.into_iter().map(|(_, text)| text).collect())
            .unwrap_or_default()
    };
    let steps = |walk: &Walk| -> Vec<String> {
        walk.app.pane.last.steps.iter().map(|(_, text)| text.clone()).collect()
    };
    let (want, got) = (axis_steps(walk), steps(walk));
    walk.check(
        want == got && got.len() > 2 && walk.app.pane.last.shown.is_none(),
        &format!("zoomed out, the overview has the steps of the plots' axis: {got:?}"),
    );
    let [e0, e1] = walk.app.pane.extent.unwrap();
    walk.app.pane.x_view = Some([e0 + (e1 - e0) * 0.5, e0 + (e1 - e0) * 0.6]);
    walk.app.pane.x_follow = false;
    walk.settle();
    let clock = walk.app.pane.last.shown.clone();
    walk.check(
        steps(walk) == got && clock.as_ref().is_some_and(|[a, b]| a != b),
        &format!("zoomed in, the steps stay and the window says where it is: {clock:?}"),
    );
    let mut s = walk.app.settings.clone();
    s.only_seconds = true;
    walk.app.set_settings(s.clone());
    walk.settle();
    let seconds = walk.app.pane.last.shown.clone();
    let reads = |walk: &Walk| {
        let row = walk.app.pane.last.rows().next()?.id;
        walk.app.pane.figure(row)?.get_bool("xClock").ok()
    };
    walk.check(
        seconds.as_ref().is_some_and(|t| t.iter().all(|t| t.ends_with(" s")))
            && reads(walk) == Some(false),
        &format!("with Only Seconds, in seconds: {seconds:?}"),
    );
    s.only_seconds = false;
    walk.app.set_settings(s);
    walk.settle();
    walk.check(
        reads(walk) == Some(true) && walk.app.pane.last.shown == clock,
        "…and without it, as a clock again, on the plots' axes too",
    );
    walk.act(Action::FitAll);
}

/// What the search suggests while the name of a series is typed, and that one of them completes it.
fn suggestions(walk: &mut Walk, name: &str) {
    use crate::typeahead::Kind;
    let head = walk.app.tree.drawn.head.map_or(Pos2::ZERO, |r| r.center());
    walk.click(head, PointerButton::Primary);
    let begins: String = name.chars().take(3).collect();
    walk.frame(vec![Event::Text(begins.clone())]);
    walk.settle();
    let offered = walk.app.tree.drawn.suggested.clone();
    let the_one = offered.iter().find(|(kind, says, _)| *kind == Kind::Series && says == name);
    walk.check(
        the_one.is_some() && offered.len() <= crate::tree::suggest::MOST,
        &format!("typing {begins} suggests {name}, a series, and {} in all", offered.len()),
    );
    if let Some((.., row)) = the_one {
        walk.click(row.center(), PointerButton::Primary);
    }
    walk.settle();
    let search = walk.app.tree.search.clone();
    walk.check(
        search.contains(name) && walk.app.tree.drawn.suggested.is_empty(),
        &format!("the suggestion completes the search: {search}"),
    );
    walk.app.tree.search.clear();
    walk.settle();
}

/// Select All: every series found by a search, and nothing else, plotted.
fn select_all(walk: &mut Walk, many: FileId) {
    let Some(some) = walk.series(many, 0) else { return };
    // All but its last character: the series named alike.
    let mut name = walk.app.info(some).unwrap().name.clone();
    name.pop();
    walk.app.tree.search = name.clone();
    walk.settle();
    let found = crate::tree::select_all(&walk.app);
    walk.act(Action::PlotAll(found.clone()));
    let plotted: Vec<SeriesKey> = walk.app.pane.model.plotted().collect();
    walk.check(
        found.len() > 1 && found.contains(&some) && plotted == found,
        &format!("Select All with a search for {name} plots the {} series found", found.len()),
    );
    walk.check(crate::tree::select_all(&walk.app).is_empty(), "…and then has nothing left to");
    walk.app.tree.search.clear();
    walk.act(Action::RemoveAll);
}

fn long_series(walk: &mut Walk) {
    let n = 1_500_000;
    let ramp: Vec<f64> = (0..n).map(|i| (i % 1000) as f64 / 100.0).collect();
    let chans = [rpc3::writer::WriteChannel { name: "long", unit: "V", data: &ramp }];
    let o = rpc3::writer::WriteOptions { delta_t: 0.001, ..Default::default() };
    let dir = std::env::temp_dir().join(format!("multi-viewer-self-test-{}", walk.mark()));
    let path = dir.join("long.rsp");
    let written = std::fs::create_dir_all(&dir)
        .map_err(|e| e.to_string())
        .and_then(|()| rpc3::writer::to_bytes(&chans, &o).map_err(|e| e.to_string()))
        .and_then(|b| std::fs::write(&path, b).map_err(|e| e.to_string()));
    walk.check(written.is_ok(), &format!("a file of {n} samples is written: {written:?}"));
    if written.is_err() {
        return;
    }
    let id = walk.app.open(path);
    walk.settle();
    let key = SeriesKey { file: id, series: tsmodel::SeriesId(0) };
    walk.act(Action::Plot(key));
    let line = |walk: &Walk| {
        let (row, line) = walk.app.pane.line_of(key)?;
        let f = walk.app.pane.figure(row)?;
        Some((f.line_length(line), crate::figure::drawn_extent(f, line).ok()?))
    };
    let made = line(walk);
    walk.check(
        made.is_some_and(|(len, _)| len == n as i64),
        &format!("a series of {n} samples is plotted whole: {made:?}"),
    );
    walk.act(Action::SetTransform(key, Transform { shift: 0.0, offset: 5.0, scale: 1.0 }));
    let moved = line(walk);
    walk.check(
        moved.is_some_and(|(len, (lo, hi))| {
            len == n as i64 && lo == 5.0 && (hi - 14.99).abs() < 1e-5
        }),
        &format!("…and made again when its offset changes: {moved:?}"),
    );
    // Moved by hand, it is where the pointer left it once its lines are made, and the view,
    // zoomed in on a part of it, is the one it was moved in.
    let pane = |walk: &Walk| {
        walk.app.pane.last.rows().next().and_then(|r| r.pane).unwrap_or(Rect::NOTHING)
    };
    walk.wheel_with(pane(walk).center(), 3.0, Modifiers::SHIFT);
    let view = walk.view_of(key);
    // What is at a place in a pane, which may be another size by the end of the drag: the
    // series is selected by it, and its details can widen the right panel.
    let at = |pane: Rect, p: Pos2| {
        let part = (p - pane.min) / pane.size();
        [
            view[0] + f64::from(part.x) * (view[1] - view[0]),
            view[3] - f64::from(part.y) * (view[3] - view[2]),
        ]
    };
    let from = pane(walk).center();
    let to = from + Vec2::new(120.0, -30.0);
    let held = at(pane(walk), from);
    walk.drag_with(from, to, PointerButton::Primary, Modifiers::ALT);
    let t = walk.app.transform(key);
    let (pane, there) = (pane(walk), at(pane(walk), to));
    let off = [
        (held[0] + t.shift - there[0]) / (view[1] - view[0]) * f64::from(pane.width()),
        (held[1] + t.offset - 5.0 - there[1]) / (view[3] - view[2]) * f64::from(pane.height()),
    ]
    .map(f64::abs);
    let hi = line(walk).map_or(f64::NAN, |(_, (_, hi))| hi);
    walk.check(
        off[0] < 0.1 && off[1] < 0.1 && (hi - 9.99 - t.offset).abs() < 1e-5,
        &format!("…and moved by hand it stays under the pointer, off by {off:?} px: {t:?}"),
    );
    let now = walk.view_of(key);
    walk.check(
        changed(view, now) == [false, false],
        &format!("…the view staying where it was: {view:?} -> {now:?}"),
    );
    walk.act(Action::CloseFile(id));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The keys of some roles, held at once.
fn held(c: &Controls, roles: &[Role]) -> Modifiers {
    roles.iter().fold(Modifiers::NONE, |m, &r| {
        m | match c.key(r) {
            Key::Ctrl => Modifiers::CTRL | Modifiers::COMMAND,
            Key::Shift => Modifiers::SHIFT,
            Key::Alt => Modifiers::ALT,
            // No modifier: Walk::x_key holds it.
            Key::X => Modifiers::NONE,
        }
    })
}

/// Options ▸ Controls, clicked like a person would: a key taken from another thing is swapped
/// for it, the table follows what is picked, Discard throws it away and Apply takes it over.
fn controls_menu(walk: &mut Walk) {
    let open = |walk: &mut Walk| {
        let Some(options) = walk.app.chrome.options else { return false };
        walk.click(options.center(), PointerButton::Primary);
        let Some(item) = walk.app.chrome.controls_item else { return false };
        walk.click(item.center(), PointerButton::Primary);
        walk.app.controls_draft.is_some() && !egui::Popup::is_any_open(&walk.ctx)
    };
    let geom = |walk: &Walk| walk.app.chrome.controls.clone().unwrap_or_default();
    let opened = open(walk);
    walk.check(opened, "Options › Controls opens its dialog and closes the menu");
    let g = geom(walk);
    let window = Rect::from_min_size(Pos2::ZERO, walk.size);
    walk.check(
        window.contains_rect(g.rect) && g.rect.center().distance(window.center()) < 2.0,
        &format!("…in the middle of the window: {:?}", g.rect),
    );
    walk.check(
        g.keys.len() == 3 && g.table.len() == 16,
        &format!("…with {} keys to choose and {} gestures listed", g.keys.len(), g.table.len()),
    );
    // The vertical modifier becomes Shift, which the horizontal one has.
    let pick = |walk: &mut Walk, role: usize, key: Key| {
        let at = geom(walk).keys.get(role).map_or(Rect::NOTHING, |k| k.button);
        walk.click(at.center(), PointerButton::Primary);
        let items = geom(walk).keys.get(role).map(|k| k.items.clone()).unwrap_or_default();
        if let Some((_, r)) = items.iter().find(|(text, _)| text == key.label()) {
            walk.click(r.center(), PointerButton::Primary);
        }
    };
    pick(walk, 0, Key::Shift);
    let d = walk.app.controls_draft.unwrap_or_default();
    walk.check(
        (d.vertical, d.horizontal, d.transform) == (Key::Shift, Key::Ctrl, Key::Alt),
        &format!("Shift for the vertical modifier leaves Ctrl to the horizontal one: {d:?}"),
    );
    walk.click(geom(walk).both.center(), PointerButton::Primary);
    walk.click(geom(walk).reverse.center(), PointerButton::Primary);
    let g = geom(walk);
    let says = |what: &str| g.table.iter().find(|(k, _)| k == what).map(|(_, d)| *d);
    walk.check(
        says(&with("options-key-shift", "options-mouse-left")) == Some(tr!("options-drag-view-y"))
            && says(tr!("options-mouse-wheel")) == Some(tr!("options-zoom-view"))
            && says(&with("options-key-ctrl", "options-mouse-wheel"))
                == Some(tr!("options-zoom-view-x")),
        "…and the table says so, and what the wheel does now",
    );
    walk.click(g.discard.center(), PointerButton::Primary);
    walk.check(
        walk.app.controls_draft.is_none() && walk.app.settings.controls == Controls::default(),
        "Discard closes the dialog and changes nothing",
    );
    let opened = open(walk);
    pick(walk, 2, Key::Ctrl);
    walk.click(geom(walk).apply.center(), PointerButton::Primary);
    let want = Controls { vertical: Key::Alt, transform: Key::Ctrl, ..Controls::default() };
    walk.check(
        opened && walk.app.controls_draft.is_none() && walk.app.settings.controls == want,
        &format!("Apply takes over what was picked: {:?}", walk.app.settings.controls),
    );
    // The X is the transform modifier's alone to have; what it is given up for leaves its
    // owner the modifier that is free.
    let opened = open(walk);
    let offered = [0, 1, 2].map(|role: usize| {
        let at = geom(walk).keys.get(role).map_or(Rect::NOTHING, |k| k.button);
        walk.click(at.center(), PointerButton::Primary);
        let items = geom(walk).keys.get(role).map(|k| k.items.clone()).unwrap_or_default();
        walk.click(at.center(), PointerButton::Primary);
        items.into_iter().map(|(text, _)| text).collect::<Vec<_>>().join(" ")
    });
    let all = [Key::Ctrl, Key::Shift, Key::Alt].map(Key::label).join(" ");
    walk.check(
        opened && offered == [all.clone(), all.clone(), format!("{all} X")],
        &format!("X can be picked for the transform modifier alone: {offered:?}"),
    );
    pick(walk, 2, Key::X);
    let g = geom(walk);
    let d = walk.app.controls_draft.unwrap_or_default();
    walk.check(
        d == Controls { transform: Key::X, ..want }
            && g.table.iter().any(|(k, _)| *k == format!("X + {}", tr!("options-mouse-left"))),
        &format!("…and the table names it: {d:?}"),
    );
    pick(walk, 2, Key::Alt);
    let d = walk.app.controls_draft.unwrap_or_default();
    walk.check(
        (d.vertical, d.horizontal, d.transform) == (Key::Ctrl, Key::Shift, Key::Alt),
        &format!("…and Alt in its place leaves Ctrl, the free one, to the vertical one: {d:?}"),
    );
    // The other tab, as high as this one.
    let before = geom(walk);
    let tab = before.tabs.get(1).copied().unwrap_or(Rect::NOTHING);
    walk.click(tab.center(), PointerButton::Primary);
    let g = geom(walk);
    let turned = with("options-key-shift", "options-mouse-wheel");
    walk.check(
        g.table.iter().any(|(k, does)| {
            *k == turned
                && [tr!("options-rotate-center"), tr!("options-rotate-cursor")].contains(does)
        }) && (g.rect.height() - before.rect.height()).abs() < 2.0
            && g.tabs == before.tabs,
        &format!(
            "the Geospatial tab lists what the mouse does on a map: {:?} after {:?}, {:?}",
            g.rect, before.rect, g.table
        ),
    );
    walk.click(g.rotate.button.center(), PointerButton::Primary);
    let items = geom(walk).rotate.items;
    if let Some((_, r)) = items.iter().find(|(text, _)| text == Key::Ctrl.label()) {
        walk.click(r.center(), PointerButton::Primary);
    }
    walk.check(
        items.len() == 2
            && walk.app.controls_draft.map(|d| d.rotate) == Some(Key::Ctrl)
            && geom(walk)
                .table
                .iter()
                .any(|(k, _)| *k == with("options-key-ctrl", "options-mouse-wheel")),
        "…and has Shift or Ctrl for turning it",
    );
    let first = geom(walk).tabs.first().copied().unwrap_or(Rect::NOTHING);
    walk.click(first.center(), PointerButton::Primary);
    let at = geom(walk).snap.button;
    walk.click(at.center(), PointerButton::Primary);
    let items = geom(walk).snap.items;
    if let Some((_, r)) = items.last() {
        walk.click(r.center(), PointerButton::Primary);
    }
    let said: Vec<&str> = items.iter().map(|(text, _)| text.as_str()).collect();
    walk.check(
        said == [tr!("options-snap-nearest"), tr!("options-snap-time")]
            && walk.app.controls_draft.map(|d| d.snap) == Some(Snap::Time),
        &format!("the sample the cursor is on can be picked there: {said:?}"),
    );
    walk.click(geom(walk).discard.center(), PointerButton::Primary);
    // In the smallest window the table scrolls, and the buttons are still there.
    let size = std::mem::replace(&mut walk.size, Vec2::new(800.0, 500.0));
    walk.app.controls_draft = Some(want);
    walk.settle();
    let g = geom(walk);
    let window = Rect::from_min_size(Pos2::ZERO, walk.size);
    walk.check(
        window.contains_rect(g.rect) && g.rect.contains_rect(g.apply),
        &format!("the dialog fits the smallest window: {:?}", g.rect),
    );
    walk.frame(vec![key(egui::Key::Escape)]);
    walk.size = size;
    walk.settle();
    walk.check(walk.app.controls_draft.is_none(), "…and Escape closes it");
    set_controls(walk, Controls::default());
}

/// Where the widgets of Options ▸ Plot Settings are, while it is open.
fn plot_settings_at(walk: &Walk) -> crate::plot_settings::Geom {
    walk.app.chrome.plot_settings.clone().unwrap_or_default()
}

/// How the first group over time is drawn.
fn items_mode(walk: &Walk) -> Option<GroupMode> {
    walk.app.pane.model.items.iter().find(|item| item.is_group()).map(|item| item.mode)
}

/// How a group over time is drawn is picked from the list in its header, in which each way has a
/// drawing; and Plot Settings have the same list for the groups to come.
fn picked_over_time(walk: &mut Walk) {
    let left = PointerButton::Primary;
    let was = items_mode(walk);
    let whole = Rect::from_min_size(Pos2::ZERO, walk.size);
    for mode in GroupMode::ALL {
        let Some(field) = walk.app.pane.last.items.first().and_then(|item| item.mode) else {
            return walk.check(false, "a group has the list in its header");
        };
        walk.click(field.center(), left);
        let menu = walk.app.pane.last.menu.clone();
        let names = menu.iter().map(|(name, _)| name.as_str());
        let apart = menu.windows(2).all(|two| two[0].1.bottom() <= two[1].1.top());
        walk.check(
            names.eq(GroupMode::ALL.map(GroupMode::label))
                && menu.iter().all(|(_, rect)| rect.height() > 40.0 && whole.contains_rect(*rect))
                && apart,
            "the list in its header has the three ways there are over time, a drawing with each",
        );
        let at = menu.iter().find(|(name, _)| name == mode.label()).map(|(_, rect)| *rect);
        walk.click(at.unwrap_or(Rect::NOTHING).center(), left);
        walk.check(items_mode(walk) == Some(mode), &format!("…and {} is picked", mode.label()));
    }

    // The same lists in Plot Settings, for those to come: the group that is there stays as it is.
    let grouped = walk.app.settings.grouped;
    plot_settings(walk, |walk| {
        for (n, name) in [GroupMode::Same.label(), tr!("analysis-beside")].into_iter().enumerate() {
            walk.click(plot_settings_at(walk).grouped[n].center(), left);
            let list = plot_settings_at(walk).grouped_list;
            let at = list.iter().find(|(entry, _)| entry == name).map(|(_, rect)| *rect);
            walk.check(
                at.is_some_and(|at| whole.contains_rect(at)),
                &format!("Plot Settings have {name} for groups: {list:?}"),
            );
            walk.click(at.unwrap_or(Rect::NOTHING).center(), left);
        }
    });
    let now = walk.app.settings.grouped;
    walk.check(
        now.over_time == GroupMode::Same && now.analysis == Arrangement::Beside,
        &format!("…and with Apply groups are drawn like that from now on: {now:?}"),
    );
    walk.check(items_mode(walk) == Some(GroupMode::Shared), "…but not the one there is");
    walk.app.settings.grouped = grouped;
    if let (Some(was), Some(item)) = (was, walk.app.pane.model.items.first().map(|item| item.id)) {
        walk.act(Action::SetMode(item, was));
    }
}

/// Open Options ▸ Plot Settings, do something in it, and apply that.
fn plot_settings(walk: &mut Walk, does: impl FnOnce(&mut Walk)) {
    if let Some(options) = walk.app.chrome.options {
        walk.click(options.center(), PointerButton::Primary);
    }
    if let Some(item) = walk.app.chrome.plot_settings_item {
        walk.click(item.center(), PointerButton::Primary);
    }
    walk.check(
        walk.app.plot_settings_draft.is_some() && !egui::Popup::is_any_open(&walk.ctx),
        "Options › Plot Settings opens its dialog and closes the menu",
    );
    does(walk);
    walk.click(plot_settings_at(walk).apply.center(), PointerButton::Primary);
    walk.settle();
    walk.check(walk.app.plot_settings_draft.is_none(), "…and Apply closes it");
}

/// Options ▸ Left Panel Settings: what is set there is how the panel is as soon as it is applied, and
/// not before; and in the smallest window its buttons are there.
fn left_panel_menu(walk: &mut Walk) {
    let left = PointerButton::Primary;
    let open = |walk: &mut Walk| {
        let Some(options) = walk.app.chrome.options else { return false };
        walk.click(options.center(), left);
        let Some(item) = walk.app.chrome.left_panel_item else { return false };
        walk.click(item.center(), left);
        walk.settle();
        walk.app.left_panel_draft.is_some() && !egui::Popup::is_any_open(&walk.ctx)
    };
    let geom = |walk: &Walk| walk.app.chrome.left_panel_settings.clone().unwrap_or_default();
    let (was, view) = (walk.app.settings.clone(), walk.app.tree.view.clone());
    let opened = open(walk);
    walk.check(opened, "Options › Left Panel Settings opens its dialog and closes the menu");
    let by = By::One(Dimension::Unit);
    let tab = geom(walk).arrange.view(by).unwrap_or(Rect::ZERO);
    walk.click(tab.center(), left);
    walk.click(geom(walk).open_files.left_center() + Vec2::new(8.0, 0.0), left);
    let before =
        walk.app.tree.view.by.view == view.by.view && walk.app.tree.drawn.open_files.is_some();
    walk.click(geom(walk).apply.center(), left);
    walk.settle();
    let kept = walk.app.settings.left_panel;
    walk.check(
        before && walk.app.left_panel_draft.is_none() && kept.by.view == by && !kept.open_files,
        &format!("…and Apply keeps what was set in it: {kept:?}"),
    );
    walk.check(
        walk.app.tree.view.by.view == by && walk.app.tree.drawn.open_files.is_none(),
        "…which the panel is like at once",
    );
    let size = std::mem::replace(&mut walk.size, Vec2::new(800.0, 500.0));
    let opened = open(walk);
    let (g, window) = (geom(walk), Rect::from_min_size(Pos2::ZERO, walk.size));
    walk.check(
        opened && window.contains_rect(g.rect) && g.rect.contains_rect(g.apply),
        &format!("the dialog fits a window of 800 by 500: {:?}", g.rect),
    );
    walk.frame(vec![key(egui::Key::Escape)]);
    walk.size = size;
    walk.app.set_settings(was);
    walk.app.tree.view = view;
    walk.settle();
    walk.check(walk.app.left_panel_draft.is_none(), "…and Escape closes it");
}

/// Options ▸ Advanced: the search terms are written, one that is none cannot be applied, and they
/// are there again when it is opened the next time.
fn advanced_menu(walk: &mut Walk) {
    let left = PointerButton::Primary;
    let open = |walk: &mut Walk| {
        let Some(options) = walk.app.chrome.options else { return false };
        walk.click(options.center(), left);
        let Some(item) = walk.app.chrome.advanced_item else { return false };
        walk.click(item.center(), left);
        walk.app.advanced_draft.is_some() && !egui::Popup::is_any_open(&walk.ctx)
    };
    let geom = |walk: &Walk| walk.app.chrome.advanced.clone().unwrap_or_default();
    let write = |walk: &mut Walk, at: Option<Rect>, text: &str| {
        walk.click(at.unwrap_or(Rect::ZERO).center(), left);
        walk.frame(vec![Event::Text(text.into())]);
        walk.settle();
    };
    let opened = open(walk);
    let g = geom(walk);
    let window = Rect::from_min_size(Pos2::ZERO, walk.size);
    walk.check(
        opened && g.tabs.len() == 1 && g.parts.len() == 4 && window.contains_rect(g.rect.unwrap()),
        "Options › Advanced has a tab with the search terms for a time and a position",
    );
    write(walk, g.time, "uhr(");
    let wrong = geom(walk).wrong;
    let apply = geom(walk).apply.unwrap_or(Rect::ZERO);
    walk.click(apply.center(), left);
    walk.check(
        wrong.len() == 1 && walk.app.advanced_draft.is_some(),
        &format!("one that is no regular expression is said to be, and is not applied: {wrong:?}"),
    );
    write(walk, geom(walk).time, "zeit)");
    let add = geom(walk).parts[0].1;
    walk.click(add.center(), left);
    let fields = geom(walk).parts[0].0.clone();
    for (at, text) in fields.iter().zip(["breite_grad", "breite_rest"]) {
        write(walk, Some(*at), text);
    }
    let apply = geom(walk).apply.unwrap_or(Rect::ZERO);
    walk.click(apply.center(), left);
    let terms = walk.app.settings.terms.clone();
    walk.check(
        walk.app.advanced_draft.is_none()
            && terms.time == "uhr(zeit)"
            && terms.latitude == ["breite_grad", "breite_rest"]
            && terms.longitude.is_empty()
            && walk.app.options.time_names.as_ref().is_some_and(|t| t.is_match("Uhrzeit")),
        &format!("Apply takes them over, two channels for a latitude: {terms:?}"),
    );
    let opened = open(walk);
    let again = walk.app.advanced_draft.as_ref().map(|d| d.terms.part((Kind::LatLon, 1)).clone());
    walk.check(opened && again == Some(terms.latitude.clone()), "…and has them the next time");
    walk.frame(vec![key(egui::Key::Escape)]);
    walk.settle();
    let kept = walk.app.settings.terms == terms;
    walk.check(walk.app.advanced_draft.is_none() && kept, "Escape closes it");
    // In the smallest window it scrolls.
    let size = std::mem::replace(&mut walk.size, Vec2::new(800.0, 500.0));
    walk.app.advanced_draft = Some(crate::advanced::Draft::new(&terms));
    walk.settle();
    let g = geom(walk);
    let window = Rect::from_min_size(Pos2::ZERO, walk.size);
    let fits =
        g.rect.zip(g.apply).is_some_and(|(r, a)| window.contains_rect(r) && r.contains_rect(a));
    walk.check(fits, &format!("the dialog fits a window of 800 by 500: {:?}", g.rect));
    walk.size = size;
    walk.app.advanced_draft = None;
    walk.app.set_settings(crate::settings::Settings::default());
    walk.settle();
}

/// Options ▸ About, which is where the licences are read of an executable that comes alone: they
/// scroll to their end, in the smallest window too, and the button and Escape close it.
fn about_menu(walk: &mut Walk) {
    let open = |walk: &mut Walk| {
        let options = walk.app.chrome.options?;
        walk.click(options.center(), PointerButton::Primary);
        let mut item = walk.app.chrome.about_item?;
        if item.bottom() > walk.size.y {
            // The menu is scrolled to its end.
            walk.wheel(Pos2::new(item.center().x, 200.0), -20.0);
            item = walk.app.chrome.about_item?;
        }
        walk.click(item.center(), PointerButton::Primary);
        walk.settle();
        walk.app.chrome.about
    };
    let size = walk.size;
    for (small, at) in [(size, "the window"), (Vec2::new(800.0, 500.0), "the smallest window")] {
        walk.size = small;
        walk.settle();
        let Some(g) = open(walk) else {
            walk.check(false, &format!("Options > About opens its dialog in {at}"));
            continue;
        };
        let window = Rect::from_min_size(Pos2::ZERO, walk.size);
        walk.check(
            window.contains_rect(g.rect) && g.rect.contains_rect(g.close),
            &format!("Options > About opens its dialog in {at}: {:?}", g.rect),
        );
        let delta = Vec2::new(0.0, -1e6);
        let (unit, phase) = (MouseWheelUnit::Point, egui::TouchPhase::Move);
        let source = egui::MouseWheelSource::Unknown;
        walk.frame(vec![
            Event::PointerMoved(g.text.center()),
            Event::MouseWheel { unit, delta, phase, source, modifiers: Modifiers::NONE },
        ]);
        walk.settle();
        let [_, last, of] = walk.app.chrome.about.map_or([0; 3], |g| g.lines);
        walk.check(
            of > 1000 && last + 1 == of,
            &format!("…its licences scroll to line {last} of {of}"),
        );
        if small == size {
            walk.click(g.close.center(), PointerButton::Primary);
        } else {
            walk.frame(vec![key(egui::Key::Escape)]);
        }
        walk.settle();
        walk.check(!walk.app.about, "…and it closes");
    }
    walk.size = size;
    walk.settle();
}

/// Where an entry of the menu of scripts is, which is opened down to it: in that itself, or in the
/// folder of the Standard Tools.
fn in_menu(walk: &mut Walk, name: &str) -> Option<Pos2> {
    let at = |walk: &Walk, name: &str| {
        let items = &walk.app.post.last.items;
        items.iter().find(|(text, _)| text == name).map(|(_, rect)| *rect)
    };
    if at(walk, name).is_none() {
        let folder = at(walk, tr!("post-standard"))?;
        walk.frame(vec![Event::PointerMoved(folder.center())]);
        walk.settle();
    }
    at(walk, name).map(|rect| rect.center())
}

/// A series processed with a script, by clicks: the dialog that names the Python and the
/// folder, the examples written there from the menu of the series' icon, the result listed and
/// plotted, its settings, a result of the result, and the ×.
fn post_processing(walk: &mut Walk, source: SeriesKey, other: SeriesKey) {
    let left = PointerButton::Primary;
    let folder = std::env::temp_dir().join(format!("multi-viewer self-test {}", walk.mark()));
    let _ = std::fs::remove_dir_all(&folder);
    let python = std::env::var("MULTI_VIEWER_PYTHON").unwrap_or_default();

    // --- the dialog
    let before = walk.app.settings.clone();
    // What the AI wrote for the person at this computer is not read.
    let mut own = before.clone();
    own.ai.folder = folder.join("llm").display().to_string();
    walk.app.set_settings(own);
    if let Some(options) = walk.app.chrome.options {
        walk.click(options.center(), left);
    }
    if let Some(item) = walk.app.chrome.post_item {
        walk.click(item.center(), left);
    }
    let opened = walk.app.post.draft.is_some() && !egui::Popup::is_any_open(&walk.ctx);
    walk.check(opened, "Options › Post Processing Settings opens its dialog and closes the menu");
    for (text, python_field) in [(folder.display().to_string(), false), (python.clone(), true)] {
        let Some(g) = walk.app.post.last.dialog.clone() else { continue };
        walk.click(if python_field { g.python } else { g.folder }.center(), left);
        walk.frame(vec![Event::Text(text)]);
        walk.frame(vec![key(egui::Key::Enter)]);
        walk.settle();
    }
    let draft = walk.app.post.draft.as_ref();
    let answer = draft.and_then(|d| d.answer.clone());
    walk.check(
        draft.is_some_and(|d| d.folder == folder.display().to_string() && d.python == python),
        "…what is written in it is kept",
    );
    let said = match &answer {
        Some(Ok(hello)) => format!("Python {}, numpy {}", hello.python, hello.numpy),
        Some(Err(failure)) => failure.text.clone(),
        None => String::new(),
    };
    walk.check(!said.is_empty(), &format!("…and it says which Python that is: {said}"));
    // There may be no Python, or one without numpy. One that is there and does not start, or in
    // which the viewer's own side fails, is a mistake of the viewer's.
    let broken = match &answer {
        Some(Err(f)) => {
            !python.is_empty()
                || f.text.contains("could not be started")
                || f.detail.contains("<string>")
        }
        _ => false,
    };
    walk.check(!broken, "a Python that is there is started");
    if let Some(g) = walk.app.post.last.dialog.clone() {
        walk.click(g.apply.center(), left);
    }
    walk.check(
        walk.app.post.draft.is_none() && walk.app.settings.post.folder() == folder,
        "Apply takes both over",
    );

    // --- the menu of the series
    walk.app.tree.search = walk.app.info(source).map(|s| s.name.clone()).unwrap_or_default();
    walk.settle();
    let pick = |walk: &mut Walk, key: SeriesKey, item: &str| {
        if walk.app.post.last.items.is_empty() {
            let row = walk.app.tree.drawn.rows.iter().find(|(of, _)| *of == key.into());
            let Some((_, row)) = row.copied() else { return false };
            walk.click(row.center(), left);
            let adds = walk.app.post.last.adds.clone();
            let Some((_, add)) = adds.first() else { return false };
            walk.click(add.center(), left);
        }
        let Some(at) = in_menu(walk, item) else { return false };
        walk.click(at, left);
        true
    };
    let finish = |walk: &mut Walk| {
        walk.app.tree.search.clear();
        walk.app.set_settings(before.clone());
        walk.settle();
        let _ = std::fs::remove_dir_all(&folder);
    };
    let added = pick(walk, source, tr!("post-add-standard"));
    if !matches!(answer, Some(Ok(_))) {
        let says = walk.app.post.last.says.clone().unwrap_or_default();
        walk.check(
            !added && says == said,
            &format!("without a Python to run them the menu of scripts says why: {says}"),
        );
        walk.frame(vec![key(egui::Key::Escape)]);
        return finish(walk);
    }
    let folder_is = walk.app.post.last.items.iter().any(|(name, _)| name == tr!("post-standard"));
    walk.check(folder_is, "the menu under a series has their folder, though there is no other");
    in_menu(walk, &called(walk, "timeseries/Standard Tools/clean"));
    let names: Vec<String> = walk.app.post.scripts().iter().map(|s| s.name.to_string()).collect();
    let is_script = |(name, _): &&(&str, &str)| name.ends_with(".py") && !name.contains("/_");
    let scripts = crate::post::STANDARD.iter().filter(is_script).count();
    // One takes a group, one a file, one either, and one only compounds.
    let of_it = walk.app.scripts_for(source);
    let all = of_it.len() == names.len() - 4;
    let mut series = of_it.iter().filter(|s| s.kind == crate::post::ScriptKind::TimeSeries);
    let listed = series.all(|s| walk.app.post.last.items.iter().any(|(i, _)| i == &*s.name));
    walk.check(
        added && names.len() == scripts && all && listed,
        &format!(
            "the Standard Tools are added from the menu under a series, which lists them: {names:?}"
        ),
    );

    // --- a result
    pick(walk, source, &called(walk, "timeseries/Standard Tools/moving_window"));
    let Some(id) = walk.app.post.results.first().map(|d| d.id) else {
        walk.check(false, "a script picked from the menu makes a result");
        return finish(walk);
    };
    let result = SeriesKey { file: id, series: tsmodel::SeriesId(0) };
    let at = |walk: &Walk, key: SeriesKey| {
        walk.app.post.last.names.iter().find(|(k, ..)| *k == key).copied()
    };
    let blue = crate::carbon::tokens(walk.app.dark).post_series;
    let below = match (at(walk, source), at(walk, result)) {
        (Some((_, above, ink)), Some((_, below, result_ink))) => {
            below.x > above.x && below.y > above.y && result_ink == blue && ink != blue
        }
        _ => false,
    };
    walk.check(
        below && !egui::Popup::is_any_open(&walk.ctx),
        "a script picked from the menu makes a result, listed in blue under its series, in from it",
    );
    let samples = |walk: &Walk, key: SeriesKey| match walk.app.data.get(&key) {
        Some(SeriesData::Ready(p)) => p.y().to_vec(),
        _ => Vec::new(),
    };
    let (first, colour) = (samples(walk, result), walk.app.colour_of(result));
    walk.check(
        walk.drawn(result).is_some()
            && Some(first.len() as u64) == walk.app.info(source).map(|s| s.len)
            && colour.is_some_and(|c| c != blue),
        "…and plotted over the same samples, in a colour of the palette",
    );

    // --- its settings
    let gear = walk.app.post.last.gears.iter().find(|(i, _)| *i == id).map(|(_, r)| r.center());
    if let Some(gear) = gear {
        walk.click(gear, left);
    }
    let field = |walk: &Walk, name: &str| {
        walk.app.post.last.fields.iter().find(|(n, _)| n == name).map(|(_, r)| r.center())
    };
    walk.check(
        field(walk, "window").is_some() && field(walk, "ends").is_some(),
        "its settings icon opens the fields its script declares",
    );
    if let Some(window) = field(walk, "window") {
        walk.click(window, left);
        walk.frame(vec![
            Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::COMMAND,
            },
            Event::Text("5".into()),
        ]);
        walk.frame(vec![key(egui::Key::Enter)]);
        walk.settle();
    }
    let label = walk.app.result(id).map(|d| d.label()).unwrap_or_default();
    let mean = walk.app.post.script("timeseries/Standard Tools/moving_window").cloned();
    let told = |name: &str, value: serde_json::Value| {
        let setting = mean.iter().flat_map(|s| s.settings.iter()).find(|s| s.name == name);
        setting.map(|s| s.told(&value)).unwrap_or_default()
    };
    let name = called(walk, "timeseries/Standard Tools/moving_window");
    walk.check(
        label == format!("{name} ({})", told("window", 5.0.into()))
            && samples(walk, result) != first,
        &format!("a setting written there makes it anew: {label}"),
    );
    if let Some(ends) = field(walk, "ends") {
        // Its list hangs below the field: the second of two.
        walk.click(ends, left);
        walk.click(ends + Vec2::new(0.0, 12.0 + 24.0 * 1.5), left);
    }
    let label = walk.app.result(id).map(|d| d.label()).unwrap_or_default();
    walk.check(
        label.contains(&told("ends", "cut".into())) && field(walk, "window").is_some(),
        &format!("one is picked from its list, and the menu stays open: {label}"),
    );
    if let Some(reset) = walk.app.post.last.reset {
        walk.click(reset.center(), left);
    }
    let label = walk.app.result(id).map(|d| d.label()).unwrap_or_default();
    walk.check(
        label == name && samples(walk, result) == first,
        "Reset to defaults makes it what it was",
    );
    walk.click(Pos2::new(walk.size.x * 0.5, walk.size.y * 0.5), left);
    walk.check(field(walk, "window").is_none(), "a click beside the menu closes it");

    // --- a result of it, and the end of both
    pick(walk, result, &called(walk, "timeseries/Standard Tools/derivative"));
    let second = walk.app.post.results.get(1).map(|d| d.key());
    let deeper = match (at(walk, result), second.and_then(|k| at(walk, k))) {
        (Some((_, a, _)), Some((_, b, _))) => b.x > a.x && b.y > a.y,
        _ => false,
    };
    walk.check(
        deeper && walk.app.pane.model.plotted().count() == 2,
        "a result can be processed too, and is listed one deeper",
    );
    let last = &walk.app.post.last;
    let close = last.closes.iter().find(|(i, _)| *i == id).map(|(_, r)| *r);
    let gear = last.gears.iter().find(|(i, _)| *i == id).map(|(_, r)| *r);
    let placed = close.zip(gear).is_some_and(|(close, gear)| gear.right() <= close.left());
    walk.check(placed, "its × is the last icon of its row, at the right edge");
    if let Some(close) = close {
        walk.click(close.center(), left);
    }
    walk.check(
        walk.app.post.results.is_empty() && walk.app.pane.model.is_empty(),
        "its × removes it, what was made from it, and their plots",
    );

    // --- from the chip over a plot: the result below that plot, or below its group
    walk.app.tree.search.clear();
    walk.settle();
    let from_chip = |walk: &mut Walk, key: SeriesKey, path: &[&str]| {
        let chips = walk.app.pane.last.items.iter().flat_map(|i| i.chips.clone());
        let Some((_, chip)) = chips.into_iter().find(|(k, _)| *k == key) else { return false };
        walk.click(chip.center(), PointerButton::Secondary);
        for (n, name) in path.iter().enumerate() {
            let menu = walk.app.pane.last.menu.clone();
            let Some((_, at)) = menu.iter().find(|(text, _)| text == name) else { return false };
            if n + 1 == path.len() {
                walk.click(at.center(), left);
            } else {
                // A submenu opens under the pointer; along its item, or others would.
                walk.frame(vec![Event::PointerMoved(at.center())]);
                walk.settle();
                walk.frame(vec![Event::PointerMoved(at.right_center() - Vec2::new(4.0, 0.0))]);
                walk.settle();
            }
        }
        true
    };
    walk.act(Action::Plot(source));
    walk.act(Action::Plot(other));
    let members = |walk: &Walk| -> Vec<Vec<SeriesKey>> {
        walk.app.pane.model.items.iter().map(|i| i.members.clone()).collect()
    };
    let name = walk.app.label(source).to_string();
    let ran = from_chip(
        walk,
        source,
        &[
            tr!("chrome-post"),
            tr!("post-standard"),
            &called(walk, "timeseries/Standard Tools/clean"),
        ],
    );
    let made = walk.app.post.results.last().map(|d| d.key()).unwrap_or(source);
    walk.check(
        ran && members(walk) == [vec![source], vec![made], vec![other]] && made != source,
        "a script picked from a chip's menu makes a result, plotted right below that plot",
    );
    walk.act(Action::RemoveAll);
    walk.act(Action::PlotGroup(vec![source, other], GroupMode::Shared));
    walk.act(Action::Plot(made));
    walk.act(Action::AddResult(other.into(), "timeseries/Standard Tools/derivative".into()));
    let second = walk.app.post.results.last().map(|d| d.key()).unwrap_or(source);
    walk.check(
        members(walk) == [vec![source, other], vec![second], vec![made]],
        "…and what is made of a plot in a group is below that group",
    );
    // Over the group's plot the series are asked for first.
    let pane = walk.drawn(source).map(|(pane, _)| pane.center());
    if let Some(at) = pane {
        walk.click(at, PointerButton::Secondary);
        let menu = walk.app.pane.last.menu.clone();
        if let Some((_, r)) = menu.iter().find(|(text, _)| text == tr!("chrome-post")) {
            walk.frame(vec![Event::PointerMoved(r.center())]);
            walk.settle();
        }
    }
    let listed = walk.app.pane.last.menu.iter().any(|(text, _)| *text == name);
    walk.check(listed, &format!("the menu of a group's plot lists its series: {name}"));
    walk.frame(vec![key(egui::Key::Escape)]);
    walk.frame(vec![key(egui::Key::Escape)]);
    walk.settle();

    // --- what made it, in the right panel, and its source
    let (full, size) = (Vec2::new(SIZE.x, 1600.0), walk.size);
    walk.size = full;
    walk.act(Action::Select(Selection::Series(made)));
    let folded = walk.app.inspector.folds[0];
    walk.check(
        folded.is_some_and(|(_, open)| !open) && walk.app.inspector.source.is_none(),
        "what made a result is folded away at first",
    );
    if let Some((row, _)) = folded {
        walk.click(row.center(), left);
    }
    let shown = walk.app.post.source.text().map(str::to_owned);
    walk.check(
        walk.app.inspector.source.is_some() && shown.is_ok_and(|s| s.contains("def process")),
        "…and opened it shows the script that made it",
    );
    // Folded again: other scripts have texts that quote in ways of their own.
    if let Some((row, true)) = walk.app.inspector.folds[0] {
        walk.click(row.center(), left);
    }
    walk.act(Action::Select(Selection::None));
    walk.size = size;
    walk.settle();

    // --- the details of highlights: what was found, and nothing that they do not have
    walk.act(Action::AddResult(source.into(), "highlights/Standard Tools/extremes".into()));
    let marks = walk.app.post.results.last().map(|d| d.key()).unwrap_or(source);
    walk.act(Action::Select(Selection::Series(marks)));
    let shown = walk.app.inspector;
    walk.check(
        shown.transform.is_none()
            && shown.convert.is_none()
            && shown.folds[1..] == [None, None]
            && shown.folds[0].is_some(),
        "highlights have no transform, no unit, no time and no metadata in their details",
    );
    if let Some((row, None)) = shown.highlights {
        walk.click(row.center(), left);
    }
    let list = walk.app.inspector.highlights.and_then(|(_, list)| list);
    let found = walk.app.result(marks.file).map_or(0, |d| d.highlights().len());
    walk.check(
        found == 2 && list.is_some_and(|r| r.height() > 40.0),
        &format!("…but a list of the {found} that were found: {list:?}"),
    );
    walk.act(Action::RemoveResult(marks.file));
    walk.act(Action::Select(Selection::None));

    // --- the scripts in the dialog
    walk.act(Action::PostDialog);
    let of = |walk: &Walk| {
        let draft = walk.app.post.draft.as_ref()?;
        Some((draft.script(), draft.source.text().ok()?.to_owned()))
    };
    let options = walk.app.post.last.dialog.clone().map(|g| g.options).unwrap_or_default();
    walk.check(
        options.iter().map(|(name, _)| name.as_str()).take(3).eq(["take_out", "lower", "upper"]),
        &format!("the dialog shows what there is to set of the first script: {options:?}"),
    );
    if let Some(g) = walk.app.post.last.dialog.clone() {
        walk.click(g.pages[1].center(), left);
    }
    let first = of(walk);
    walk.check(
        first.as_ref().is_some_and(|(name, text)| {
            name == "timeseries/Standard Tools/clean.py" && text.contains("upper")
        }),
        &format!("…and its text: {:?}", first.map(|f| f.0)),
    );
    if let Some(g) = walk.app.post.last.dialog.clone() {
        walk.click(g.list.scripts[1].1.center(), left);
    }
    let second = of(walk);
    walk.check(
        second.as_ref().is_some_and(|(name, text)| {
            name == "timeseries/Standard Tools/derivative.py" && !text.is_empty()
        }),
        &format!("…and another once it is picked: {:?}", second.map(|s| s.0)),
    );
    walk.frame(vec![key(egui::Key::Escape)]);
    walk.settle();
    walk.act(Action::RemoveAll);
    let results: Vec<FileId> = walk.app.post.results.iter().map(|d| d.id).collect();
    for id in results {
        walk.act(Action::RemoveResult(id));
    }
    analyses(walk, source, other);
    kpis(walk, source, other);
    expressions(walk);
    finish(walk);
}

/// The Analysis tab, with the Standard Tools: what is made of a series there, how plots are put
/// beside one another, and a picture of them.
fn analyses(walk: &mut Walk, source: SeriesKey, other: SeriesKey) {
    let left = PointerButton::Primary;
    let [plots, _, tab, _] = walk.app.chrome.tabs;
    walk.click(tab.center(), left);
    walk.check(
        walk.app.tab == Tab::Analysis && walk.app.analysis.last.items.is_empty(),
        "the Analysis tab opens, with nothing in it",
    );
    // A series is selected, and what can be made of it is under that.
    let row = |walk: &Walk, key: SeriesKey| {
        let mut rows = walk.app.tree.drawn.series.iter();
        rows.find(|(of, ..)| *of == key).map(|(_, tick, _)| tick.right_center() + vec2(40.0, 0.0))
    };
    if let Some(at) = row(walk, source) {
        walk.click(at, left);
    }
    let adds = walk.app.post.last.adds.clone();
    let kinds: Vec<_> = adds.iter().map(|(kind, _)| kind.folder()).collect();
    walk.check(
        kinds == ["timeseries", "analysis", "highlights"],
        &format!("a series that is selected says what can be made of it: {kinds:?}"),
    );
    if let Some((_, rect)) = adds.get(1) {
        walk.click(rect.center(), left);
    }
    if let Some(at) = in_menu(walk, &called(walk, "analysis/Standard Tools/spectrum")) {
        walk.click(at, left);
    }
    let made = |walk: &Walk, n: usize| {
        let d = walk.app.post.results.get(n)?;
        d.failure.is_none().then(|| d.key())
    };
    let Some(spectrum) = made(walk, 0) else {
        walk.check(false, "…and a spectrum picked there is made");
        return;
    };
    let plotted =
        walk.app.analysis.last.items.iter().any(|it| it.chips.iter().any(|c| c.0 == spectrum));
    let name = walk.app.legend(spectrum);
    let says: Vec<_> = name.of_scripts().collect();
    walk.check(
        plotted
            && says
                == [(
                    &*called(walk, "analysis/Standard Tools/spectrum"),
                    crate::post::ScriptKind::Analysis,
                )],
        &format!("…and a spectrum picked there is plotted, with its name in its color: {says:?}"),
    );

    // The dialog of Detailed Post Processing: nothing is made before Add.
    walk.act(Action::DeriveDialog(source.into(), None));
    let script = |walk: &Walk, key: &str| {
        let geom = walk.app.post.last.derive.as_ref()?;
        geom.list.scripts.iter().find(|(of, _)| of == key).map(|(_, rect)| rect.center())
    };
    // Of its kind alone, for it to be in sight: there are more scripts than the list has room for.
    let kinds = walk.app.post.last.derive.as_ref().map(|geom| geom.list.kinds.clone());
    let mut kinds = kinds.into_iter().flatten();
    if let Some((_, rect, _)) = kinds.find(|(k, ..)| *k == crate::post::ScriptKind::Analysis) {
        walk.click(rect.center(), left);
    }
    if let Some(at) = script(walk, "analysis/Standard Tools/histogram") {
        walk.click(at, left);
    }
    let before = walk.app.post.results.len();
    if let Some(geom) = walk.app.post.last.derive.clone() {
        walk.click(geom.add.center(), left);
    }
    let histogram = made(walk, 1);
    walk.check(
        before == 1 && histogram.is_some(),
        "Detailed Post Processing makes a histogram once Add is pressed, and not before",
    );
    let Some(histogram) = histogram else { return };

    // Plots are dragged: from the list to the side of one, and by the header elsewhere.
    let rect = |walk: &Walk, key: SeriesKey| {
        let item = walk.app.analysis.pages.active().item_of(key)?;
        walk.app.analysis.last.items.iter().find(|it| it.id == item).map(|it| it.rect)
    };
    if let (Some(at), Some(to)) = (row(walk, other), rect(walk, spectrum)) {
        // Beside its y axis: on that it would be put on that one.
        walk.drag(at, to.left_center() + vec2(to.width() * 0.2, 0.0));
    }
    let beside = rect(walk, other)
        .zip(rect(walk, spectrum))
        .is_some_and(|(a, b)| a.right() < b.left() && a.height() == b.height());
    walk.check(beside, "a series dropped at the left side of a plot is plotted there");
    let area = walk.app.analysis.last.area;
    let grip = rect(walk, histogram).map(|r| r.left_top() + vec2(10.0, 16.0));
    if let Some(at) = grip {
        walk.drag(at, area.center_bottom() - vec2(0.0, 4.0));
    }
    let below = rect(walk, histogram).is_some_and(|r| {
        (r.width() - area.width()).abs() < 1.0 && r.bottom() > area.bottom() - 2.0
    });
    walk.check(below, "a plot dropped at the edge of the page is as wide as all of it");

    // All of it in one picture, with what the plots are drawn in.
    walk.act(Action::CopyAll);
    let picture = copied(walk);
    let lines: Vec<_> =
        [other, spectrum, histogram].map(|k| walk.app.colour_in(k, walk.app.dark)).into();
    walk.check(
        picture.as_ref().is_some_and(|(_, rgba)| lines.iter().all(|&ink| has(rgba, ink))),
        &format!("the tab is copied as one picture: {:?}", picture.as_ref().map(|p| p.0)),
    );
    walk.act(Action::ExportAll);
    let window = walk.app.export.window.as_ref().map(|w| w.page(0).plots);
    walk.check(window == Some(0..3), "…and the Export window has all of its plots");
    walk.frame(vec![key(egui::Key::Escape)]);
    walk.settle();
    walk.app.close_export();

    walk.act(Action::RemoveResult(histogram.file));
    walk.act(Action::RemoveResult(spectrum.file));
    let there = walk.app.analysis.pages.active().plotted();
    walk.check(there == [other], "plots of what is removed are gone from the page");
    walk.act(Action::RemoveAll);
    walk.click(plots.center(), left);
    walk.check(walk.app.tab == Tab::TimeSeries, "…and the Time Series tab is back");
}

/// An expression over a group: its menu asks for the series, which have a number, an alias and a name
/// each, and are moved, called something and taken out; and what it makes of them is a series.
fn expressions(walk: &mut Walk) {
    let left = PointerButton::Primary;
    let group = walk.app.files.iter().find_map(|f| {
        let groups = &walk.app.dataset(f.id)?.groups;
        Some((f.id, groups.iter().find(|g| g.name == "run_1")?.id))
    });
    let Some((file, group)) = group else { return walk.check(false, "a file has runs") };
    // With the other files closed in the list it is in sight.
    let others: Vec<FileId> =
        walk.app.files.iter().map(|f| f.id).filter(|id| *id != file).collect();
    others.iter().for_each(|id| walk.app.tree.toggle(Node::File(*id), true));
    walk.act(Action::Select(Selection::Group(file, group)));
    walk.app.tree.filters.file = Some(file);
    walk.settle();
    let adds: Vec<_> = walk.app.post.last.adds.clone();
    if let Some((_, rect)) = adds.first() {
        walk.click(rect.center(), left);
    }
    let script = "timeseries/Standard Tools/expression";
    if let Some(at) = in_menu(walk, &called(walk, script)) {
        walk.click(at, left);
    }
    let kinds: Vec<_> = adds.iter().map(|(kind, _)| kind.folder()).collect();
    let before = walk.app.post.results.len();
    walk.check(
        walk.app.post.derive.is_some() && before == 0,
        &format!("a group has scripts too ({kinds:?}), and an expression asks for its series"),
    );
    let click = |walk: &mut Walk, name: &str| {
        let geom = walk.app.post.last.derive.as_ref();
        let at = geom.and_then(|g| g.options.iter().find(|(is, _)| is == name).map(|(_, r)| *r));
        match at {
            Some(rect) => walk.click(rect.center(), left),
            None => {
                let has = geom.map(|g| g.options.iter().map(|(is, _)| is).collect::<Vec<_>>());
                walk.check(false, &format!("the dialog has {name}: {has:?}"))
            }
        }
    };
    click(walk, "add");
    let add = walk.app.post.last.derive.as_ref().map(|geom| geom.add);
    if let Some(add) = add {
        walk.click(add.center(), left);
    }
    walk.check(
        walk.app.post.derive.is_some(),
        "…an entry is empty at first, and nothing is made of it without a series",
    );
    for (i, name) in ["speed_1", "Engine/slow", "Engine/temperature"].iter().enumerate() {
        if i > 0 {
            click(walk, "add");
        }
        click(walk, &format!("series {i}"));
        click(walk, name);
    }
    let rows: Vec<String> = walk.written().into_iter().map(|(text, _)| text).collect();
    let has = |text: &str| rows.iter().any(|row| row == text);
    walk.check(
        ["[0]", "[1]", "[2]", "speed_1", "Engine/temperature"].iter().all(|text| has(text)),
        "…each of them has a row with its number and its name",
    );
    // The one with other times is taken out, the last one is dragged to the top and called something.
    click(walk, "take 1");
    let grips = walk.app.post.last.derive.as_ref().map(|geom| {
        let grip = |name: &str| geom.options.iter().find(|(is, _)| is == name).map(|(_, r)| *r);
        (grip("grip 1"), grip("grip 0"))
    });
    if let Some((Some(from), Some(to))) = grips {
        walk.drag(from.center(), to.center_top() + vec2(0.0, 2.0));
    }
    click(walk, "alias 0");
    walk.frame(vec![Event::Text("oil".to_owned())]);
    if let Some(geom) = walk.app.post.last.derive.clone() {
        walk.click(geom.source.center(), left);
    }
    let geom = walk.app.post.last.derive.clone();
    let field = geom.and_then(|g| g.fields.into_iter().find(|(name, _)| name == "expression"));
    if let Some((_, rect)) = field {
        walk.click(rect.right_center() - vec2(30.0, 0.0), left);
        let all = Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        };
        let held = Event::ModifiersChanged;
        walk.frame(vec![held(Modifiers::COMMAND), all, held(Modifiers::NONE)]);
        walk.frame(vec![Event::Text("oil + series['speed_1']".to_owned())]);
    }
    walk.settle();
    if let Some(geom) = walk.app.post.last.derive.clone() {
        walk.click(geom.add.center(), left);
    }
    let made = walk.app.post.results.last().map(|d| (d.key(), d.failure.clone(), d.label()));
    let drawn = made.as_ref().is_some_and(|(key, ..)| walk.app.pane.line_of(*key).is_some());
    walk.check(
        drawn && made.as_ref().is_some_and(|(_, failure, _)| failure.is_none()),
        &format!("…and what is made of them is plotted: {:?}", made.as_ref().map(|m| &m.2)),
    );
    if let Some((key, ..)) = made {
        walk.act(Action::RemoveResult(key.file));
    }
}

/// The KPIs tab, with the Standard Tools: a table of two rows, made relative to one of them and
/// drawn as bars and as donuts in both themes, and what is copied of it.
fn kpis(walk: &mut Walk, source: SeriesKey, other: SeriesKey) {
    use crate::kpi::table::{By, Shown};
    let left = PointerButton::Primary;
    let [plots, .., tab] = walk.app.chrome.tabs;
    walk.click(tab.center(), left);
    walk.check(
        walk.app.tab == Tab::Kpi && walk.app.kpi.last.tables.is_empty(),
        "the KPIs tab opens, with nothing in it",
    );
    // Of a series that is selected only KPIs are made here, and nothing is ticked.
    let mut rows = walk.app.tree.drawn.rows.iter();
    let row = rows.find(|(of, _)| *of == source.into()).map(|(_, rect)| *rect);
    if let Some(rect) = row {
        walk.click(rect.left_center() + vec2(100.0, 0.0), left);
    }
    let adds = walk.app.post.last.adds.clone();
    walk.check(adds.len() == 1, "a series that is selected has only KPIs to add");
    if let Some((_, rect)) = adds.first() {
        walk.click(rect.center(), left);
    }
    if let Some(at) = in_menu(walk, &called(walk, "kpi/Standard Tools/statistics")) {
        walk.click(at, left);
    }
    // The other one is in a unit that does not convert into that of the first.
    walk.act(Action::AddResult(other.into(), "kpi/Standard Tools/statistics".into()));
    let tables = walk.app.kpi.last.tables.clone();
    let one = tables.len() == 1 && tables[0].heads[0].0 == "Minimum";
    walk.check(one, "KPIs in a unit that does not convert are in the same table, with their units");
    if let Some(id) = walk.app.post.results.last().map(|d| d.id) {
        walk.act(Action::RemoveResult(id));
    }
    walk.act(Action::AddResult(source.into(), "kpi/Standard Tools/statistics".into()));
    let ids: Vec<FileId> = walk.app.post.results.iter().map(|d| d.id).collect();
    let table = walk.app.kpi.last.tables.first().cloned();
    let Some(table) = table.filter(|table| ids.len() == 2 && table.labels.len() == 2) else {
        walk.check(false, "two results with the same KPIs are one table");
        walk.click(plots.center(), left);
        return;
    };
    walk.check(
        walk.app.kpi.last.tables.len() == 1 && table.heads[0].0.starts_with("Minimum ["),
        &format!("two results with the same KPIs are one table: {:?}", table.heads),
    );
    walk.act(Action::CopyPlot(table.id));
    let ink = |walk: &Walk, id: FileId| {
        let d = walk.app.result(id)?;
        Some(walk.app.row_colours(d)[usize::from(walk.app.dark)])
    };
    let inks: Vec<_> = ids.iter().filter_map(|&id| ink(walk, id)).collect();
    let picture = copied(walk);
    let there = |picture: &Option<([usize; 2], Vec<u8>)>, inks: &[egui::Color32]| {
        picture.as_ref().is_some_and(|(_, rgba)| inks.iter().all(|&ink| has(rgba, ink)))
    };
    walk.check(there(&picture, &inks), "a table is copied as a picture, with a color for each row");

    // Relative to a row, from the menu of its label.
    walk.click(table.labels[0].2.center(), PointerButton::Secondary);
    let menu = walk.app.kpi.last.menu.clone();
    if let Some((_, rect)) = menu.iter().find(|(name, _)| name == tr!("kpi-relative")) {
        walk.click(rect.center(), left);
    }
    let table = walk.app.kpi.last.tables[0].clone();
    let ones = table.cells.iter().filter(|(id, ..)| *id == table.labels[0].0);
    walk.check(
        table.relative.is_some() && ones.clone().all(|(.., text, _)| text == "1" || text == "NaN"),
        "…and everything is relative to a row by a right click on it",
    );

    // As charts, in both themes. The donuts are of what is positive: how the values are spread.
    let settings = walk.app.settings.clone();
    for theme in [Theme::Light, Theme::Dark] {
        walk.app.set_settings(crate::settings::Settings { theme, ..settings.clone() });
        walk.settle();
        for (shown, by) in
            [(Shown::Bars, By::Row), (Shown::Bars, By::Kpi), (Shown::Donuts, By::Kpi)]
        {
            let view = crate::kpi::table::View { shown, by, ..Default::default() };
            walk.act(Action::SetView(table.id, view));
            let drawn = walk.app.kpi.last.tables[0].cells.len();
            walk.act(Action::CopyPlot(table.id));
            let picture = copied(walk);
            let inks: Vec<_> = match by {
                By::Row => vec![walk.app.column_colours(0)[usize::from(walk.app.dark)]],
                By::Kpi => ids.iter().filter_map(|&id| ink(walk, id)).collect(),
            };
            walk.check(
                drawn > 0 && there(&picture, &inks),
                &format!("the KPIs are drawn as a {}, {}, {theme:?}", shown.label(), by.label()),
            );
        }
    }
    walk.app.set_settings(settings);
    walk.settle();
    walk.act(Action::RemoveAll);
    walk.check(
        walk.app.post.results.is_empty() && walk.app.kpi.last.tables.is_empty(),
        "Remove All takes the tables away, and the KPIs with them",
    );
    walk.click(plots.center(), left);
}

/// A plot's colour, from the menu a right click on it opens: another, one of the palette, and one
/// of the user's own.
fn plot_colours(walk: &mut Walk, [a, b]: [SeriesKey; 2]) {
    let left = PointerButton::Primary;
    walk.act(Action::RemoveAll);
    walk.act(Action::Plot(a));
    walk.act(Action::Plot(b));
    let colour = |walk: &Walk, key| walk.app.colour_of(key).unwrap_or_default();
    let item = |walk: &Walk, name: &str| {
        walk.app.pane.last.menu.iter().find(|(text, _)| text == name).map(|(_, r)| *r)
    };
    let (first, other) = (colour(walk, a), colour(walk, b));
    if let Some((pane, _)) = walk.drawn(a) {
        walk.click(pane.center(), PointerButton::Secondary);
    }
    // The menus down to the colours, then what is clicked in them.
    for name in [tr!("plots-settings"), tr!("plots-other-color")] {
        if let Some(r) = item(walk, name) {
            walk.click(r.center(), left);
        }
    }
    let different = colour(walk, a);
    let line = walk.app.pane.line_of(a);
    let drawn = line.and_then(|(r, l)| walk.app.pane.figure(r)?.line_colour(l).ok()?);
    walk.check(
        ![first, other].contains(&different)
            && drawn.map(plotcore_egui::colour) == Some(different)
            && colour(walk, b) == other,
        &format!("Different Color gives a plot a colour no other has: {first:?}, {different:?}"),
    );
    if let Some(r) = item(walk, tr!("plots-choose-color")) {
        walk.click(r.center(), left);
    }
    let choices = walk.app.colour_choices();
    let order: Vec<f32> = std::iter::once(tr!("plots-custom"))
        .chain(choices.iter().map(|(name, ..)| name.as_str()))
        .filter_map(|name| item(walk, name))
        .map(|r| r.top())
        .collect();
    walk.check(
        order.len() == choices.len() + 1 && order.windows(2).all(|w| w[0] < w[1]),
        "Choose Color lists Custom, and under it the colours of the palette",
    );
    let (name, _, want) = choices[5].clone();
    if let Some(r) = item(walk, &name) {
        walk.click(r.center(), left);
    }
    walk.check(colour(walk, a) == want, &format!("…and one of them is taken by a click: {name}"));
    if let Some(r) = item(walk, tr!("plots-custom")) {
        walk.click(r.center(), left);
        walk.frame(vec![]);
    }
    if let Some(r) = item(walk, tr!("plots-custom-color")) {
        walk.drag(r.center(), r.center() + Vec2::new(20.0, 20.0));
    }
    let own = colour(walk, a);
    walk.check(
        choices.iter().all(|(.., c)| *c != own),
        &format!("…and Custom picks one that is not among them: {own:?}"),
    );
    for _ in 0..4 {
        walk.frame(vec![key(egui::Key::Escape)]);
    }
    walk.settle();
    walk.act(Action::RemoveAll);
}

/// A plot drawn in the colours of its values, from its menu: which, which values they stand for,
/// and back to one colour.
fn colour_maps(walk: &mut Walk, key: SeriesKey) {
    let left = PointerButton::Primary;
    walk.act(Action::RemoveAll);
    walk.act(Action::Plot(key));
    let item = |walk: &Walk, name: &str| {
        walk.app.pane.last.menu.iter().find(|(text, _)| text == name).map(|(_, r)| *r)
    };
    let click = |walk: &mut Walk, name: &str| {
        let at = item(walk, name).map(|r| Pos2::new(r.left() + 8.0, r.center().y));
        if let Some(at) = at {
            walk.click(at, left);
        }
        at.is_some()
    };
    // Its line: how wide it is, and in how many colours.
    let line = |walk: &Walk| {
        let (row, line) = walk.app.pane.line_of(key)?;
        let scene = walk.app.pane.scene(row)?;
        let line = scene.lines.iter().find(|l| l.line == line && !l.casing)?;
        Some((line.width, line.shades.len()))
    };
    let thin = line(walk);
    let pane = walk.drawn(key).map(|(pane, _)| pane);
    if let Some(pane) = pane {
        walk.click(pane.center(), PointerButton::Secondary);
    }
    let there = click(walk, tr!("plots-settings"))
        && click(walk, tr!("plots-color-map"))
        && click(walk, "Plasma");
    let map = walk.app.colour_map(key);
    let thick = line(walk);
    let wide = |of: Option<(f64, usize)>| of.map_or(0.0, |(width, _)| width);
    walk.check(
        there
            && map.in_plot
            && map.scheme == Scheme::Plasma
            && thin.is_some_and(|(_, colours)| colours == 0)
            && thick.is_some_and(|(_, colours)| colours > 2)
            && wide(thick) > wide(thin),
        &format!("Color Map draws a plot in the colours of its values: {thin:?}, then {thick:?}"),
    );
    let narrower =
        walk.drawn(key).zip(pane).is_some_and(|((now, _), was)| now.width() < was.width());
    walk.check(narrower, "…which a bar beside the numbers of its axis says the values of");
    let whole = walk.app.plot_scale(key).map(|s| s.range);
    click(walk, tr!("plots-range-until"));
    walk.frame(vec![Event::Text("1".into())]);
    walk.frame(vec![self::key(egui::Key::Enter)]);
    walk.settle();
    let range = walk.app.colour_map(key).range;
    walk.check(
        range.is_some_and(|[_, to]| (to - 1.0).abs() < 1e-9),
        &format!("the values they stand for are typed: {range:?} in place of {whole:?}"),
    );
    click(walk, tr!("plots-whole-series"));
    walk.check(
        walk.app.colour_map(key).range.is_none()
            && walk.app.plot_scale(key).map(|s| s.range) == whole,
        "…and those of the whole series again",
    );
    click(walk, tr!("plots-one-color"));
    walk.check(
        line(walk) == thin && !walk.app.colour_map(key).in_plot,
        "One Color draws it as it was",
    );
    for _ in 0..4 {
        walk.frame(vec![self::key(egui::Key::Escape)]);
    }
    walk.settle();
    walk.act(Action::SetColourMap(key, ColourMap { in_plot: true, ..ColourMap::default() }));
    let mapped = line(walk).map_or(0, |(_, colours)| colours);
    walk.act(Action::OtherColour(key));
    walk.check(
        mapped > 2 && line(walk) == thin,
        "a plot that is given a colour is in that, and in no colour map",
    );
    walk.act(Action::RemoveAll);
}

/// The bar over the plots: Fit, Equalize and Multi Cursor; what the cursors say; and a group's
/// y, fitted again when its axes are others.
fn central_bar(walk: &mut Walk, [a, b, c]: [SeriesKey; 3]) {
    let left = PointerButton::Primary;
    walk.act(Action::RemoveAll);
    walk.act(Action::Plot(a));
    walk.act(Action::PlotGroup(vec![b, c], GroupMode::Same));
    let [fit, equalize, _, multi] = walk.app.pane.last.bar;
    let stack = walk.app.pane.last.stack;
    walk.check(
        fit.right() <= equalize.left() && (multi.right() - stack.right()).abs() < 1.0,
        "Fit and Equalize are at the left of the bar, Multi Cursor at its right end",
    );

    // Fit.
    walk.act(Action::FitAll);
    let whole = [walk.view_of(a), walk.view_of(b)];
    if let Some((pane, _)) = walk.drawn(a) {
        let at = |x: f32, y: f32| pane.min + pane.size() * Vec2::new(x, y);
        walk.drag_with(at(0.3, 0.2), at(0.6, 0.7), PointerButton::Secondary, Modifiers::NONE);
    }
    let zoomed = changed(whole[0], walk.view_of(a)) == [true, true];
    walk.click(fit.center(), left);
    let back = changed(whole[0], walk.view_of(a)) == [false, false]
        && changed(whole[1], walk.view_of(b)) == [false, false];
    walk.check(zoomed && back, "Fit shows everything in every plot again");

    // Equalize, after the line between two plots was dragged.
    let heights = |walk: &Walk| -> Vec<f32> {
        walk.app.pane.last.rows().map(|r| r.column.height()).collect()
    };
    let between = walk.app.pane.last.items[0].rect.bottom() + 1.0;
    let from = Pos2::new(walk.app.pane.last.items[0].rect.center().x, between);
    walk.drag(from, from + Vec2::new(0.0, 120.0));
    let uneven = heights(walk);
    walk.click(equalize.center(), left);
    let even = heights(walk);
    walk.check(
        (uneven[0] - uneven[1]).abs() > 50.0 && (even[0] - even[1]).abs() < 1.0,
        &format!("Equalize makes the plots as high as one another: {uneven:?} then {even:?}"),
    );

    // The axes of a group: each kind shows all there is, also once it was zoomed.
    let group = walk.app.pane.model.items[1].id;
    for mode in [GroupMode::Shared, GroupMode::Same] {
        // Only y: what is fitted is what the time shown has in it.
        let before = walk.view_of(b);
        if let Some((pane, _)) = walk.drawn(b) {
            let upright = held(&walk.app.settings.controls, &[Role::Vertical]);
            walk.wheel_with(pane.center(), 5.0, upright);
        }
        let zoomed = changed(before, walk.view_of(b)) == [false, true];
        walk.act(Action::SetMode(group, mode));
        let switched = walk.view_of(b);
        walk.act(Action::FitAll);
        let fitted = walk.view_of(b);
        walk.check(
            zoomed && !changed(switched, fitted)[1],
            &format!("switched to {}, a group fits its y axes again", mode.label()),
        );
    }

    // The readouts. The pointer a third along a plot.
    let over = |walk: &mut Walk, key: SeriesKey| {
        if let Some((pane, _)) = walk.drawn(key) {
            let at = pane.min + pane.size() * Vec2::new(0.33, 0.5);
            walk.frame(vec![Event::PointerMoved(at)]);
            walk.frame(vec![]);
        }
        walk.app.pane.last.cursors.clone()
    };
    // What a series is at, at a time.
    let said = |walk: &Walk, key: SeriesKey, time: f64| -> Option<(f64, String)> {
        let Some(SeriesData::Ready(p)) = walk.app.data.get(&key) else { return None };
        let i = p.nearest(time)?;
        let unit = units::shown(walk.app.unit_of(key).label());
        Some((p.x_at(i), format!("{} {unit}", crate::text::reading(p.y_at(i))).trim().to_owned()))
    };
    let lines = |said: &crate::figure::Said| -> Vec<String> {
        said.boxes.iter().flat_map(|b| &b.lines).map(|l| l.text.clone()).collect()
    };
    let [first, second] = [a, b].map(|k| walk.app.pane.line_of(k).map(|(row, _)| row));
    let cursors = over(walk, b);
    walk.check(
        cursors.len() == 1 && Some(cursors[0].row) == second && lines(&cursors[0]).len() == 1,
        &format!(
            "without Multi Cursor one sample is said, of a group's plot too: {:?}",
            cursors.first().map(lines)
        ),
    );
    walk.click(multi.center(), left);
    walk.check(walk.app.settings.multi_cursor, "Multi Cursor is switched on in the bar");
    let (on, off) = ([a, b], [second, first]);
    for (key, other) in on.into_iter().zip(off) {
        let cursors = over(walk, key);
        let x = cursors.first().map_or(f64::NAN, |c| c.x);
        let all: Vec<SeriesKey> = [a, b, c].into();
        let want: Vec<(f64, String)> = all.iter().filter_map(|k| said(walk, *k, x)).collect();
        let got: Vec<String> = cursors.iter().flat_map(lines).collect();
        walk.check(
            cursors.len() == 2
                && Some(cursors[1].row) == other
                && got.len() == want.len()
                && want.iter().all(|(_, w)| got.contains(w)),
            &format!(
                "…then every plot says what all of its series are at {x} s: {got:?}, {want:?}"
            ),
        );
        // The time of each is that of its own sample, on its x axis under its crosshair.
        let times = cursors.iter().all(|c| {
            let row = walk.app.pane.last.rows().find(|r| r.id == c.row);
            let Some((row, pane)) = row.and_then(|r| Some((r, r.pane?))) else { return false };
            let [x0, x1] = walk.app.pane.x_view.unwrap_or([0.0, 1.0]);
            let figure = walk.app.pane.figure(c.row);
            let text = figure.and_then(|f| f.axis_text(plotcore::Axis::X, c.x, x0, x1).ok());
            let text = text.unwrap_or_default();
            let at = pane.left() + ((c.x - x0) / (x1 - x0)) as f32 * pane.width();
            c.time.lines[0].text == text
                && c.time.rect.top() >= pane.bottom()
                && row.figure.expand(0.5).contains_rect(c.time.rect)
                && (c.time.rect.center().x - at).abs() < 1.0
                && (c.at.x - at).abs() < 1.0
                && want.iter().any(|(x, _)| *x == c.x)
        });
        walk.check(times, "…and at what time, where its crosshair meets the x axis");
        let pointer = walk.ctx.input(|i| i.pointer.latest_pos());
        let inside = cursors.iter().all(|c| {
            let pane = walk.app.pane.last.rows().find(|r| r.id == c.row).and_then(|r| r.pane);
            let boxes = &c.boxes;
            let apart = |(n, b): (usize, &crate::cursor::Readout)| {
                boxes[n + 1..].iter().all(|o| !o.rect.intersects(b.rect))
                    && !b.rect.contains(c.at)
                    && pointer.is_none_or(|p| !b.rect.contains(p))
            };
            pane.is_some_and(|p| boxes.iter().all(|b| p.contains_rect(b.rect)))
                && boxes.iter().enumerate().all(apart)
        });
        walk.check(
            inside,
            "…in boxes in their plots, off one another, the crosshair's sample and the pointer",
        );
    }

    cursors_in_drags(walk, a, b);

    // Without units.
    let with = over(walk, a).iter().flat_map(lines).collect::<Vec<_>>();
    plot_settings(walk, |walk| {
        let tick = plot_settings_at(walk).units_in_readout;
        walk.click(tick.center(), left);
        walk.check(
            walk.app.settings.units_in_readout,
            "Plot Settings changes nothing before it is applied",
        );
    });
    let without = over(walk, a).iter().flat_map(lines).collect::<Vec<_>>();
    let bare: Vec<&str> = with.iter().filter_map(|t| t.split(' ').next()).collect();
    walk.check(
        !walk.app.settings.units_in_readout && with != without && without == bare,
        &format!("Options can leave the units out of the readouts: {with:?}, then {without:?}"),
    );
    walk.app.settings.units_in_readout = true;

    // How wide lines are, which is dragged there, and is only so once it is applied.
    let was = walk.app.settings.lines;
    let wider = |walk: &mut Walk| {
        for at in plot_settings_at(walk).widths {
            walk.drag(at.center(), at.center() + Vec2::new(30.0, 0.0));
        }
    };
    plot_settings(walk, |walk| {
        wider(walk);
        let discard = plot_settings_at(walk).discard;
        walk.click(discard.center(), left);
        let gone = walk.app.plot_settings_draft.is_none() && walk.app.settings.lines == was;
        walk.check(gone, "Discard closes Plot Settings, and lines are as wide as they were");
        walk.app.plot_settings_draft = Some(crate::plot_settings::Draft::new(&walk.app.settings));
        walk.settle();
        wider(walk);
    });
    let is = walk.app.settings.lines;
    walk.check(
        is.one > was.one && is.mapped > was.mapped,
        &format!("…and with Apply they are wider: {was:?}, then {is:?}"),
    );
    walk.app.settings.lines = was;
    walk.settle();
    walk.click(multi.center(), left);
    let cursors = over(walk, a);
    walk.check(
        cursors.len() == 1 && Some(cursors[0].row) == first,
        "with Multi Cursor off again only the plot under the pointer says something",
    );
    walk.act(Action::RemoveAll);
}

/// Which sample the cursor is on, in a plot of several lines: the one plotcore finds nearest, or
/// that nearest in time, as Options ▸ Controls has it. The first of them has times of its own, so
/// that one above another time can be nearer.
fn snapping(walk: &mut Walk, all: [SeriesKey; 3]) {
    walk.act(Action::RemoveAll);
    walk.act(Action::PlotGroup(all.into(), GroupMode::Shared));
    // With no steps in them, every point of the lines is a sample.
    let styles = all.map(|key| (key, walk.app.style(key)));
    for (key, style) in styles {
        walk.act(Action::SetStyle(key, LineStyle { line: Interp::Straight, ..style }));
    }
    walk.act(Action::FitAll);
    // So few samples that they are apart from one another.
    let few = match walk.app.data.get(&all[0]) {
        Some(SeriesData::Ready(p)) => [p.x_at(20), p.x_at(32.min(p.len() - 1))],
        _ => [0.0, 1.0],
    };
    walk.app.pane.x_view = Some(few);
    walk.app.pane.x_follow = false;
    walk.settle();
    let places: Vec<Vec2> = [0.07, 0.28, 0.46, 0.63, 0.81]
        .into_iter()
        .flat_map(|x| [0.03, 0.5, 0.97].map(|y| Vec2::new(x, y)))
        .collect();
    let [nearest, in_time] = Snap::ALL.map(|snap| {
        set_controls(walk, Controls { snap, ..Controls::default() });
        let mut taken = Vec::new();
        for &place in &places {
            let Some((pane, _)) = walk.drawn(all[0]) else { break };
            let pointer = pane.min + pane.size() * place;
            walk.frame(vec![Event::PointerMoved(pointer)]);
            walk.frame(vec![]);
            let row = walk.app.pane.line_of(all[0]).map(|(row, _)| row);
            let own = row.and_then(|row| walk.app.pane.scene(row)).map(|s| s.reading.is_some());
            let cursors = &walk.app.pane.last.cursors;
            let at = cursors.first().filter(|_| cursors.len() == 1).map(|c| (c.key, c.at));
            // Of each line the sample in view that is nearest in time, and of those the one that
            // is nearest to the pointer in height.
            let of_each = all.iter().filter_map(|key| {
                let line =
                    walk.drawn(*key)?.1.into_iter().filter(|p| pane.expand(0.5).contains(*p));
                let off = |p: &Pos2| (p.x - pointer.x).abs();
                Some((*key, line.min_by(|a, b| off(a).total_cmp(&off(b)))?))
            });
            let off = |p: Pos2| (p.y - pointer.y).abs();
            let want = of_each.min_by(|a, b| off(a.1).total_cmp(&off(b.1)));
            taken.push((own, at, want));
        }
        taken
    });
    let same = |a: Option<(SeriesKey, Pos2)>, b: Option<(SeriesKey, Pos2)>| {
        a.zip(b).is_some_and(|(a, b)| a.0 == b.0 && a.1.distance(b.1) < 1.0)
    };
    let right = in_time.iter().filter(|(_, at, want)| same(*at, *want)).count();
    walk.check(
        right == places.len() && in_time.iter().all(|(own, ..)| *own == Some(false)),
        &format!("Cursor Snaps to Time: {right} of {} samples are so", places.len()),
    );
    let others = nearest.iter().zip(&in_time).filter(|(a, b)| !same(a.1, b.1)).count();
    walk.check(
        nearest.len() == places.len()
            && nearest.iter().all(|(own, at, _)| *own == Some(true) && at.is_some())
            && others > 0,
        &format!("Cursor Snaps to Nearest: {others} are others, and plotcore's"),
    );
    for (key, style) in styles {
        walk.act(Action::SetStyle(key, style));
    }
    set_controls(walk, Controls::default());
    walk.act(Action::RemoveAll);
}

/// Multi Cursor while the cursor snaps to the time.
fn cursors_by_time(walk: &mut Walk, [a, b]: [SeriesKey; 2]) {
    walk.act(Action::Plot(a));
    walk.act(Action::Plot(b));
    walk.act(Action::MultiCursor(true));
    set_controls(walk, Controls { snap: Snap::Time, ..Controls::default() });
    cursors_in_drags(walk, a, b);
    set_controls(walk, Controls::default());
    walk.act(Action::MultiCursor(false));
    walk.act(Action::RemoveAll);
}

/// With Multi Cursor on, every plot keeps its cursor while that of `a` is dragged, whatever the
/// drag does and wherever it goes; `b` is in another plot.
fn cursors_in_drags(walk: &mut Walk, a: SeriesKey, b: SeriesKey) {
    let (left, right) = (PointerButton::Primary, PointerButton::Secondary);
    let rows = [a, b].map(|k| walk.app.pane.line_of(k).map(|(row, _)| row));
    let controls = walk.app.settings.controls;
    for (what, button, roles) in [
        ("the view is dragged", left, &[][..]),
        ("the view is dragged up and down", left, &[Role::Vertical]),
        ("a region is drawn", right, &[]),
        ("a region is drawn along the time", right, &[Role::Horizontal]),
        ("a plot is moved by hand", left, &[Role::Transform]),
    ] {
        walk.act(Action::FitAll);
        let Some((pane, _)) = walk.drawn(a) else { return };
        let modifiers = held(&controls, roles);
        let at = |x: f32, y: f32| pane.min + pane.size() * Vec2::new(x, y);
        let press = |pressed, pos| Event::PointerButton { pos, button, pressed, modifiers };
        let from = at(0.5, 0.5);
        walk.frame(vec![Event::ModifiersChanged(modifiers), Event::PointerMoved(from)]);
        walk.frame(vec![press(true, from)]);
        // In the plot, then off it: past its right end, and over the header above it.
        let way = [at(0.52, 0.52), at(0.6, 0.6), at(0.7, 0.65), at(1.02, 0.5), at(0.6, -0.05)];
        let mut missing = Vec::new();
        for (n, to) in way.into_iter().enumerate() {
            walk.frame(vec![Event::PointerMoved(to)]);
            // The other plots follow the one that is dragged a frame later.
            walk.frame(vec![]);
            let cursors = &walk.app.pane.last.cursors;
            let all = rows.iter().all(|r| cursors.iter().any(|c| Some(c.row) == *r));
            // As far along the time as the pointer is, or as the drag leaves it, in its plot.
            let upright = button == left && roles.contains(&Role::Vertical);
            let x = if upright { from.x } else { to.x.clamp(pane.left(), pane.right()) };
            let on = cursors.iter().find(|c| Some(c.row) == rows[0]);
            let there = on.is_some_and(|c| (c.at.x - x).abs() < 12.0);
            if !all || !there || cursors.len() != rows.len() {
                missing.push((n, cursors.iter().map(|c| (c.row, c.at.x - x)).collect::<Vec<_>>()));
            }
        }
        walk.frame(vec![press(false, way[4])]);
        walk.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
        walk.settle();
        walk.act(Action::SetTransform(a, Transform::default()));
        walk.check(
            missing.is_empty(),
            &format!("with Multi Cursor on every plot keeps its cursor while {what}: {missing:?}"),
        );
    }
    // What is dragged from elsewhere has them out of its way.
    walk.act(Action::FitAll);
    let chip = walk.app.pane.last.items.first().and_then(|i| i.chips.first()).map(|c| c.1);
    if let (Some(chip), Some((pane, _))) = (chip, walk.drawn(b)) {
        let press = |pressed, pos| Event::PointerButton {
            pos,
            button: left,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let from = chip.center();
        walk.frame(vec![Event::PointerMoved(from)]);
        walk.frame(vec![press(true, from)]);
        for t in [0.3, 0.6, 1.0] {
            walk.frame(vec![Event::PointerMoved(from + (pane.center() - from) * t)]);
        }
        let few = walk.app.pane.last.cursors.len() < rows.len();
        walk.check(few && walk.app.pane.drag.is_some(), "…and not while a plot is put elsewhere");
        // Back where it was, or it would be in the other plot.
        walk.frame(vec![Event::PointerMoved(from)]);
        walk.frame(vec![press(false, from)]);
        walk.settle();
    }
    walk.act(Action::FitAll);
}

/// An entry of the plots' menu that is open.
fn entry(walk: &Walk, name: &str) -> Pos2 {
    let seen = walk.app.pane.last.menu.iter().find(|(n, _)| n == name);
    seen.map_or(Pos2::ZERO, |(_, rect)| rect.center())
}

/// Cursors that are pinned from a plot's menu: where the pointer was, there when the view moves,
/// in every plot with Multi Cursor on, and gone when they are taken away.
fn pins(walk: &mut Walk, [a, b, c]: [SeriesKey; 3]) {
    let (left, right) = (PointerButton::Primary, PointerButton::Secondary);
    walk.act(Action::RemoveAll);
    walk.act(Action::Plot(a));
    walk.act(Action::PlotGroup(vec![b, c], GroupMode::Separate));
    walk.act(Action::FitAll);
    let over = |walk: &Walk, key, x: f32| {
        walk.drawn(key).map_or(Pos2::ZERO, |(pane, _)| pane.min + pane.size() * Vec2::new(x, 0.5))
    };
    let away = |walk: &mut Walk| {
        walk.frame(vec![Event::PointerMoved(Pos2::new(SIZE.x / 2.0, 4.0))]);
        walk.settle();
    };
    let at = over(walk, a, 0.4);
    walk.frame(vec![Event::PointerMoved(at)]);
    walk.frame(vec![]);
    let cursor = walk.app.pane.last.cursors.first().cloned();
    walk.click(at, right);
    let pin = entry(walk, tr!("plots-pin"));
    walk.click(pin, left);
    away(walk);
    let pinned = walk.app.pane.last.pinned.clone();
    let same = match (&cursor, &pinned[..]) {
        (Some(c), [p]) => (c.row, c.x, &c.time.lines) == (p.row, p.x, &p.time.lines),
        _ => false,
    };
    walk.check(
        same && walk.app.pane.last.cursors.is_empty(),
        "Pin Cursor keeps the crosshair where the click was, with its time and its value",
    );
    let before = pinned.first().map(|p| (p.x, p.at.x));
    walk.wheel(over(walk, b, 0.35), 2.0);
    away(walk);
    let after = walk.app.pane.last.pinned.first().map(|p| (p.x, p.at.x));
    let stays = before.zip(after).is_some_and(|(b, a)| b.0 == a.0 && (b.1 - a.1).abs() > 2.0);
    walk.check(stays, &format!("it stays at its time when the view moves: {before:?} {after:?}"));
    walk.act(Action::FitAll);

    walk.act(Action::MultiCursor(true));
    walk.click(over(walk, b, 0.7), right);
    let pin = entry(walk, tr!("plots-pin"));
    walk.click(pin, left);
    walk.act(Action::MultiCursor(false));
    away(walk);
    let rows = |walk: &Walk| walk.app.pane.last.pinned.iter().map(|p| p.row).collect::<Vec<_>>();
    let all = walk.app.pane.last.rows().count();
    walk.check(
        rows(walk).len() == all + 1 && walk.app.pane.pins.len() == 2,
        &format!("pinned with Multi Cursor on it is in all {all} plots: {:?}", rows(walk)),
    );
    let apart = walk.app.pane.last.rows().all(|row| {
        let said = walk.app.pane.last.pinned.iter().filter(|p| p.row == row.id);
        let boxes: Vec<Rect> = said.flat_map(|p| p.boxes.iter().map(|b| b.rect)).collect();
        boxes.iter().enumerate().all(|(n, b)| boxes[n + 1..].iter().all(|o| !o.intersects(*b)))
    });
    walk.check(apart, "…and what two of them say is not on top of one another");

    walk.click(over(walk, b, 0.5), right);
    let remove = entry(walk, tr!("plots-unpin"));
    walk.click(remove, left);
    away(walk);
    walk.check(
        rows(walk).len() == 1 && walk.app.pane.pins.len() == 1,
        "Remove Pinned Cursors takes away those in that plot, and no other",
    );
    walk.act(Action::Unplot(a));
    walk.check(walk.app.pane.pins.is_empty(), "a plot takes its pinned cursors with it");
}

/// The size and the pixels of the last copy.
fn copied(walk: &Walk) -> Option<([usize; 2], Vec<u8>)> {
    match &*walk.app.export.board.lock().ok()? {
        Board::Own(copy) => copy.clone(),
        Board::System(_) => None,
    }
}

/// Whether a colour is in some pixels, give or take what a JPG makes of it.
fn has(rgba: &[u8], colour: egui::Color32) -> bool {
    let want = [colour.r(), colour.g(), colour.b()];
    rgba.chunks_exact(4).any(|p| p.iter().zip(want).all(|(p, w)| p.abs_diff(w) < 6))
}

/// The ground of a picture: its first pixel.
fn ground(rgba: &[u8], dark: bool) -> bool {
    let c = crate::carbon::tokens(dark).background;
    rgba.iter().zip([c.r(), c.g(), c.b(), 255]).all(|(p, w)| p.abs_diff(w) < 6)
}

/// What a file has in it, as a program that opens it sees it: its size, and its pixels if it is
/// made of them.
fn picture_in(path: &Path) -> Result<([usize; 2], Vec<u8>), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    match path.extension().and_then(|e| e.to_str()) {
        Some("svg") => {
            let tree = resvg::usvg::Tree::from_data(
                &bytes,
                &resvg::usvg::Options::default(),
                &resvg::usvg::Resolvers::default(),
            );
            let size = tree.map_err(|e| e.to_string())?.size();
            Ok(([size.width(), size.height()].map(|s| s.round() as usize), Vec::new()))
        }
        Some("pdf") => {
            let whole = bytes.starts_with(b"%PDF-") && bytes.trim_ascii_end().ends_with(b"%%EOF");
            whole.then(|| ([0, 0], Vec::new())).ok_or("it is no PDF".to_owned())
        }
        _ => {
            let image = image::load_from_memory(&bytes).map_err(|e| e.to_string())?.to_rgba8();
            Ok(([image.width(), image.height()].map(|s| s as usize), image.into_raw()))
        }
    }
}

/// Copy Plot, Ctrl+C and Save Plot: a plot as it is on the screen.
fn copies(walk: &mut Walk, [a, b, c]: [SeriesKey; 3], dir: &Path) {
    let left = PointerButton::Primary;
    walk.act(Action::RemoveAll);
    walk.act(Action::Plot(a));
    walk.act(Action::PlotGroup(vec![b, c], GroupMode::Same));
    walk.act(Action::FitAll);
    let items = walk.app.pane.last.items.clone();
    let beside = items.iter().all(|i| {
        let (e, o) = (i.export, i.options);
        e.width() > 0.0 && e.right() <= o.left() && e.center().y == o.center().y
    });
    walk.check(items.len() == 2 && beside, "every plot and group has Export left of its options");

    walk.click(items[0].export.center(), left);
    let names: Vec<String> = walk.app.pane.last.menu.iter().map(|(n, _)| n.clone()).collect();
    walk.check(
        names == [tr!("plots-copy"), tr!("plots-save"), tr!("plots-export")],
        &format!("its menu copies, saves and exports: {names:?}"),
    );
    let copy = entry(walk, tr!("plots-copy"));
    walk.click(copy, left);
    let dark = walk.app.dark;
    let ink = walk.app.colour_of(a).unwrap_or_default();
    let on_screen = |item: &crate::plot_header::ItemRects| {
        let (first, last) = (item.rows[0].column, item.rows[item.rows.len() - 1].column);
        [first.width(), last.bottom() - first.top()].map(|s| s.round() as usize)
    };
    // The panels beside it are some fraction of a point wide.
    let as_large = |size: &[usize; 2], item: &crate::plot_header::ItemRects| {
        size.iter().zip(on_screen(item)).all(|(a, b)| a.abs_diff(b) <= 1)
    };
    let one = copied(walk);
    walk.check(
        one.as_ref()
            .is_some_and(|(size, p)| as_large(size, &items[0]) && ground(p, dark) && has(p, ink)),
        &format!(
            "Copy Plot has it on the clipboard as large as it is: {:?}, {:?}",
            one.as_ref().map(|(size, _)| size),
            on_screen(&items[0])
        ),
    );
    walk.check(
        walk.app.notices.last().is_some_and(|n| !n.error && n.text.contains(" × ")),
        "…and a card says so",
    );

    // Ctrl+C: what the pointer is over, a group as a whole.
    let over = items[1].rows[0].pane.map_or(Pos2::ZERO, |p| p.center());
    walk.frame(vec![Event::PointerMoved(over)]);
    walk.frame(vec![Event::Copy]);
    walk.settle();
    let group = copied(walk);
    let inks = [b, c].map(|k| walk.app.colour_of(k).unwrap_or_default());
    walk.check(
        group
            .as_ref()
            .is_some_and(|(size, p)| as_large(size, &items[1]) && inks.iter().all(|i| has(p, *i))),
        "Ctrl+C over a group copies the group",
    );
    walk.app.tree.search = "find me".into();
    let search = walk.app.tree.drawn.head.map_or(Pos2::ZERO, |r| r.center());
    walk.click(search, left);
    walk.frame(vec![Event::PointerMoved(over)]);
    let before = walk.app.notices.len();
    walk.frame(vec![Event::Copy]);
    walk.settle();
    walk.check(walk.app.notices.len() == before, "…but a text that is being written is copied");
    walk.app.tree.search.clear();
    walk.frame(vec![key(egui::Key::Escape)]);
    walk.click(Pos2::new(SIZE.x / 2.0, 4.0), left);
    let items = walk.app.pane.last.items.clone();

    // Save Plot, as each kind: a file is what its ending says, a PNG if it has none.
    for (name, file) in [
        ("plot", "plot.png"),
        ("plot", "plot (2).png"),
        ("plot.JPG", "plot.JPG"),
        ("plot.svg", "plot.svg"),
        ("plot.pdf", "plot.pdf"),
    ] {
        walk.app.export.answer = Some(Some(dir.join(name)));
        walk.click(items[0].export.center(), left);
        let save = entry(walk, tr!("plots-save"));
        walk.click(save, left);
        let read = picture_in(&dir.join(file));
        let right = read.as_ref().is_ok_and(|(size, p)| {
            // A thin line has not quite its colour in a JPG.
            let drawn = || ground(p, dark) && (file.ends_with("JPG") || has(p, ink));
            (p.is_empty() || drawn()) && (as_large(size, &items[0]) || file.ends_with("pdf"))
        });
        let size = read.map(|(size, _)| size);
        walk.check(right, &format!("Save Plot as {name:?} writes {file:?}: {size:?}"));
    }
    walk.check(
        walk.app.settings.export.folder == dir.display().to_string(),
        "the folder is the one the next file dialog begins in",
    );
    let nowhere = dir.join("not there").join("plot.png");
    walk.app.export.answer = Some(Some(nowhere));
    walk.act(Action::SavePlot(items[0].id));
    let last = walk.app.notices.last().cloned();
    walk.check(
        last.as_ref().is_some_and(|n| {
            n.error && n.text.starts_with(&tr!("export-not-saved", noun = "plot", e = ""))
        }),
        &format!("a file that cannot be written is said: {last:?}"),
    );
    walk.app.export.answer = Some(None);
    walk.app.notices.clear();
}

/// Export Plot: its window, and that the picture is what was set in it.
fn export_window(walk: &mut Walk, [a, b, _]: [SeriesKey; 3], dir: &Path) {
    let left = PointerButton::Primary;
    let open = |walk: &mut Walk, n: usize| {
        let at = walk.app.pane.last.items[n].export.center();
        walk.click(at, left);
        let export = entry(walk, tr!("plots-export"));
        walk.click(export, left);
        walk.app.chrome.export.clone().unwrap_or_default()
    };
    let geom = |walk: &Walk| walk.app.chrome.export.clone().unwrap_or_default();
    let pick = |walk: &mut Walk, field: Rect, name: &str| {
        walk.click(field.center(), left);
        let list = geom(walk).list;
        let there = list.iter().find(|(n, _)| n == name).map(|(_, r)| r.center());
        if let Some(at) = there {
            walk.click(at, left);
        }
        there.is_some()
    };
    let write = |walk: &mut Walk, field: Rect, text: &str| {
        walk.click(field.center(), left);
        walk.frame(vec![Event::Text(text.to_owned())]);
    };
    let g = open(walk, 0);
    let previewed = |walk: &Walk| walk.app.export.window.as_ref().and_then(|w| w.previewed());
    let first = previewed(walk);
    let wide = first.is_some_and(|s| (s.x / s.y - 16.0 / 9.0).abs() < 0.02);
    walk.check(
        wide && Rect::from_min_size(Pos2::ZERO, SIZE).contains_rect(g.rect),
        &format!("Export Plot opens its window, with a preview of the picture: {first:?}"),
    );
    walk.frame(vec![key(egui::Key::Escape)]);
    walk.settle();
    walk.check(walk.app.export.window.is_none(), "Escape closes it");

    // Everything there is set in pixels.
    let g = open(walk, 0);
    let picked = pick(walk, g.preset, "4K");
    let sides = |walk: &Walk| {
        walk.app.export.window.as_ref().map(|w| {
            let s = w.choices.size;
            (s.preset(), [s.sides().width, s.sides().height])
        })
    };
    let uhd = sides(walk);
    walk.check(
        picked && uhd == Some((Some("4K"), [3840.0, 2160.0])),
        &format!("a size is picked by its name: {uhd:?}"),
    );
    // Written, and right away on to the next: it is taken as it was written.
    write(walk, g.sides[0], "1280");
    walk.click(g.title.center(), left);
    let hd = sides(walk);
    walk.check(
        hd == Some((Some("HD"), [1280.0, 720.0])),
        &format!("a width that is written takes the height along, and is HD: {hd:?}"),
    );
    walk.frame(vec![Event::Text("The first plot".into())]);
    walk.click(g.themes[1].center(), left);
    let field = g.names.iter().find(|(k, _)| *k == a).map(|(_, r)| *r).unwrap_or(Rect::NOTHING);
    write(walk, field, " renamed");
    walk.click(g.save.center(), left);
    walk.check(
        walk.app.export.window.is_some() && walk.app.export.doing.is_none(),
        "calling off the file dialog leads back to the window",
    );
    let seen = previewed(walk);
    walk.app.export.answer = Some(Some(dir.join("window.png")));
    // A number that is still being written when Save is clicked counts too.
    write(walk, g.sides[1], "600");
    walk.click(g.save.center(), left);
    let read = picture_in(&dir.join("window.png"));
    let size = read.as_ref().map(|(size, _)| *size);
    walk.check(
        read.as_ref().is_ok_and(|(size, p)| *size == [1067, 600] && ground(p, true))
            && walk.app.export.window.is_none(),
        &format!("Save writes what is set, on the dark ground, and closes it: {size:?} {seen:?}"),
    );
    let renamed = walk.app.export.names.get(&a).cloned();
    walk.check(
        renamed.as_ref().is_some_and(|n| n.contains("renamed")),
        &format!("a series keeps the name it is given for pictures: {renamed:?}"),
    );

    // The next time: as it was left, but for the title.
    let g = open(walk, 1);
    let window = walk.app.export.window.as_ref();
    let kept = window.map(|w| (w.title.clone(), w.choices.dark, w.choices.size.in_pixels()));
    walk.check(
        kept == Some((String::new(), true, [1067, 600])),
        &format!("what was set is there the next time, and no title: {kept:?}"),
    );

    // Copied from here it stays open.
    let count = |walk: &Walk| walk.app.notices.len();
    let before = count(walk);
    walk.click(g.copy.center(), left);
    let plain = copied(walk);
    walk.check(
        plain.as_ref().is_some_and(|(size, _)| *size == [1067, 600])
            && walk.app.export.window.is_some()
            && count(walk) == before,
        "Copy to Clipboard copies it, and leaves the window open",
    );
    // The watermark, which is off in Options, but can be had here.
    walk.click(g.watermark.left_center() + Vec2::new(8.0, 0.0), left);
    walk.click(g.copy.center(), left);
    let marked = copied(walk);
    let differ = plain.zip(marked).map(|((_, a), (_, b))| {
        a.iter().zip(&b).filter(|(a, b)| a != b).count() as f32 / a.len() as f32
    });
    walk.check(
        differ.is_some_and(|d| d > 0.02) && !walk.app.settings.watermark.enabled,
        &format!("with the watermark ticked it is all over the picture: {differ:?}"),
    );

    // On paper: millimetres, and the resolution in the file.
    walk.click(g.units[1].left_center() + Vec2::new(8.0, 0.0), left);
    let picked = pick(walk, g.preset, "A4");
    walk.app.export.answer = Some(Some(dir.join("paper.png")));
    walk.click(g.save.center(), left);
    let file = std::fs::read(dir.join("paper.png")).unwrap_or_default();
    let reader = png::Decoder::new(std::io::Cursor::new(&file)).read_info();
    let info = reader.map(|r| (r.info().width, r.info().height, r.info().pixel_dims));
    let right = info.as_ref().is_ok_and(|(w, h, dims)| {
        let a_metre = dims.map(|d| (d.xppu, d.yppu));
        (*w, *h) == (3508, 2480) && a_metre == Some((11811, 11811))
    });
    walk.check(
        picked && right,
        &format!("an A4 page at 300 DPI has its pixels, and says so: {info:?}"),
    );

    // A watermark that is on in Options is on here too, each time.
    walk.app.settings.watermark.enabled = true;
    open(walk, 0);
    let on = walk.app.export.window.as_ref().is_some_and(|w| w.watermark);
    walk.app.settings.watermark.enabled = false;
    walk.frame(vec![key(egui::Key::Escape)]);
    walk.settle();
    walk.check(on, "a watermark that is switched on is ticked when the window opens");

    // In every size the window can have.
    for size in [Vec2::new(800.0, 500.0), Vec2::new(2560.0, 1440.0)] {
        walk.size = size;
        walk.settle();
        let g = open(walk, 0);
        let whole = Rect::from_min_size(Pos2::ZERO, size);
        let fits = whole.contains_rect(g.rect) && g.rect.contains_rect(g.preview);
        walk.check(
            fits && g.preview.width() > 200.0 && previewed(walk).is_some(),
            &format!("in a window of {size:?} it fits: {:?}, {:?}", g.rect, g.preview),
        );
        walk.frame(vec![key(egui::Key::Escape)]);
        walk.settle();
    }
    walk.size = SIZE;
    walk.settle();
    walk.check(walk.app.info(b).is_some(), "the series are as they were");
    walk.app.settings.export = Choices::default();
    walk.app.export.names.clear();
    walk.app.export.answer = Some(None);
}

/// Export All: every plot as one picture, or as a file each, but for those that are minimised.
fn export_all(walk: &mut Walk, [a, b, c]: [SeriesKey; 3], many: FileId, dir: &Path) {
    let left = PointerButton::Primary;
    walk.act(Action::RemoveAll);
    let more = (0..9).filter_map(|n| walk.series(many, n)).collect::<Vec<_>>();
    for key in [a, b, c].into_iter().chain(more) {
        walk.act(Action::Plot(key));
    }
    let last = walk.app.pane.model.items.last().map(|i| i.id);
    if let Some(last) = last {
        walk.act(Action::SetCollapsed(last, true));
    }
    let plots = walk.app.pane.model.items.len() - 1;
    let shown = walk.app.pane.last.items.len();
    let open = |walk: &mut Walk| {
        let at = walk.app.pane.last.bar[2].center();
        walk.click(at, left);
        walk.app.chrome.export.clone().unwrap_or_default()
    };
    let g = open(walk);
    walk.app.export.answer = Some(Some(dir.join("one.jpg")));
    walk.click(g.save.center(), left);
    let size = picture_in(&dir.join("one.jpg")).map(|(size, _)| size);
    walk.check(
        size.as_ref().is_ok_and(|[w, h]| *w == 1920 && *h > 1080),
        &format!(
            "Export All has {plots} plots, {shown} of them in sight, in one picture that is \
                  as high as they need: {size:?}"
        ),
    );

    let g = open(walk);
    walk.click(g.each[1].left_center() + Vec2::new(8.0, 0.0), left);
    let kind = walk.app.export.window.as_mut().map(|w| w.choices.format = Format::Svg);
    walk.settle();
    let before = copied(walk).map(|(size, _)| size);
    walk.click(g.copy.center(), left);
    let same = copied(walk).map(|(size, _)| size) == before;
    walk.app.export.answer = Some(Some(dir.to_owned()));
    walk.click(g.save.center(), left);
    let mut files: Vec<String> = std::fs::read_dir(dir)
        .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    files.retain(|f| f.ends_with(".svg"));
    files.sort();
    let name = walk.app.info(a).map_or_else(String::new, |s| s.name.clone());
    let sizes = files.iter().map(|f| picture_in(&dir.join(f)).map(|(size, _)| size));
    let right = sizes.collect::<Result<Vec<_>, _>>();
    walk.check(
        kind.is_some()
            && same
            && files.len() == plots
            && files[0].starts_with(&format!("01 {}", name.replace('/', "_")))
            && right.as_ref().is_ok_and(|all| all.iter().all(|s| *s == [1920, 1080])),
        &format!("…or a file each, numbered and by name: {files:?}"),
    );
    walk.check(walk.app.export.window.is_none(), "…after which the window is closed");
    walk.act(Action::RemoveAll);
    let at = walk.app.pane.last.bar[2].center();
    walk.click(at, left);
    walk.check(walk.app.export.window.is_none(), "without plots there is nothing to export");
    walk.app.settings.export = Choices::default();
    walk.app.export.answer = Some(None);
    walk.app.notices.clear();
}
/// The rows of the left panel: one column for badges, icons and boxes, units that stay in
/// sight, and a file with many series closed until it is opened.
fn tree_rows(walk: &mut Walk, [rpc, mdf, can, many]: [FileId; 4]) {
    let total = walk.app.dataset(many).map_or(0, |d| d.series.len());
    let open = walk.app.tree.rows.iter().find_map(|r| match r {
        Row::File { file, open, .. } if *file == many => Some(*open),
        _ => None,
    });
    walk.check(
        open == Some(total <= crate::tree::AUTO_OPEN_BELOW),
        &format!("a file is listed open unless it has many series: {total}, {open:?}"),
    );

    walk.app.tree.filters.file = Some(rpc);
    walk.settle();
    let drawn = walk.app.tree.drawn.clone();
    let under = !drawn.series.is_empty()
        && drawn.series.iter().all(|(_, r, _)| r.size() == Vec2::splat(16.0));
    walk.check(under, "the marks of the series are one size, as the badges are");
    walk.app.tree.filters.file = Some(can);
    walk.settle();
    let drawn = walk.app.tree.drawn.clone();
    // Each series is right below another, or below the icon of its group.
    let icons: Vec<Rect> = drawn.groups.iter().map(|(.., r)| *r).collect();
    let first = |icon: &Rect| {
        let below = |r: &Rect| (r.top() - icon.top() - 24.0).abs() < 0.5;
        drawn.series.iter().map(|(_, r, _)| *r).find(below)
    };
    let pairs: Vec<(Rect, Rect)> = icons.iter().filter_map(|i| Some((*i, first(i)?))).collect();
    walk.check(
        !pairs.is_empty()
            && pairs
                .iter()
                .all(|(i, b)| (b.left() - i.left() - 16.0).abs() < 0.5 && i.size() == b.size()),
        &format!("so are the icon of a group and the boxes in it: {} groups", pairs.len()),
    );

    // As narrow as the panel gets.
    walk.app.tree.filters.file = Some(mdf);
    let size = std::mem::replace(&mut walk.size, Vec2::new(600.0, SIZE.y));
    walk.settle();
    walk.settle();
    let rows = walk.app.tree.drawn.series.clone();
    let whole = rows
        .iter()
        .all(|(key, _, text)| text.ends_with(&units::shown(walk.app.unit_of(*key).label())));
    let widest = rows.iter().map(|(_, _, text)| text.as_str()).max_by_key(|t| t.len());
    walk.check(!rows.is_empty() && whole, &format!("a narrow panel keeps the units: {widest:?}"));
    walk.size = size;
    walk.app.tree.filters.file = None;
    walk.settle();
}

/// Grouped by channel, the same names of several files are together.
fn grouped_by_channel(walk: &mut Walk, hdf5: FileId) {
    let selection = walk.app.selection;
    walk.act(Action::RemoveAll);
    walk.app.tree.filters.file = Some(hdf5);
    walk.app.tree.view.open(By::One(Dimension::Channel));
    walk.app.tree.open_groups.clear();
    walk.settle();
    let names: Vec<String> = walk
        .app
        .tree
        .rows
        .iter()
        .filter_map(|row| match row {
            Row::Dim { name, depth: 0, .. } => Some(name.clone()),
            _ => None,
        })
        .collect();
    walk.check(
        names.iter().any(|n| n == "speed_1"),
        &format!("grouped by channel, the tree begins with the names: {names:?}"),
    );
    walk.app.tree.view.open(By::One(Dimension::File));
    walk.app.tree.filters.file = None;
    walk.app.tree.open_groups.clear();
    walk.settle();
    walk.act(Action::Select(selection));
}

/// A series and its file get another name, from the menu of their rows and from the right panel:
/// in italics before their own, and found by the search.
fn aliases(walk: &mut Walk, a: SeriesKey) {
    let left = PointerButton::Primary;
    let named = |walk: &Walk, of| walk.app.aliases.of(of).map(str::to_owned);
    let name = walk.app.info(a).map_or_else(String::new, |s| s.name.clone());
    let file = walk.app.file(a.file).map_or_else(String::new, |f| f.name());
    walk.act(Action::RemoveAll);
    walk.act(Action::Plot(a));
    let row = |walk: &Walk, of| {
        let drawn = &walk.app.tree.drawn;
        let at = match of {
            Named::File(id) => drawn.files.iter().find(|(f, _)| *f == id).map(|(_, r)| *r),
            Named::Series(key) => drawn.series.iter().find(|(k, ..)| *k == key).map(|(_, r, _)| *r),
        };
        // To the right of its badge or box, where its name is.
        at.map_or(Pos2::ZERO, |r| r.right_center() + Vec2::new(30.0, 0.0))
    };
    let pick = |walk: &mut Walk, of, what: &str| {
        let at = row(walk, of);
        walk.click(at, PointerButton::Secondary);
        let entry = walk.app.tree.drawn.menu.iter().find(|(n, _)| n == what).map(|(_, r)| *r);
        if let Some(entry) = entry {
            walk.click(entry.center(), left);
        }
        entry.is_some()
    };

    let asked = pick(walk, Named::Series(a), tr!("tree-set-alias"));
    walk.frame(vec![Event::Text("Front left".into())]);
    walk.frame(vec![key(egui::Key::Enter)]);
    walk.settle();
    walk.check(
        asked
            && named(walk, Named::Series(a)).as_deref() == Some("Front left")
            && walk.app.tree.drawn.alias.is_none(),
        "a right click on a series' row asks for its alias, and Enter sets it",
    );
    pick(walk, Named::File(a.file), tr!("tree-set-alias"));
    walk.frame(vec![Event::Text("Monday".into())]);
    let set = walk.app.tree.drawn.alias.map_or(Pos2::ZERO, |[.., set]| set.center());
    walk.click(set, left);
    walk.check(
        named(walk, Named::File(a.file)).as_deref() == Some("Monday"),
        "…and one on a file's row for that of the file",
    );
    let written = walk.written();
    let series = format!("Front left • {name}");
    let file_bar = format!("Monday • {file}");
    walk.check(
        written.iter().any(|(text, italic)| *text == series && italic == "Front left"),
        "the series alias is in italics before its name",
    );
    walk.check(
        written.iter().any(|(text, italic)| *text == file_bar && italic == "Monday"),
        "the file bar keeps the alias before the file name",
    );
    walk.check(
        written.iter().any(|(text, italic)| text == "Monday" && italic == "Monday"),
        "the overview shows the file alias",
    );

    walk.app.tree.search = "fr*left".into();
    walk.settle();
    let found = walk.app.tree.matches;
    let tick = |walk: &mut Walk| {
        let at = walk.app.tree.drawn.by_alias.map_or(Pos2::ZERO, |r| r.center());
        walk.click(at, left);
        walk.settle();
    };
    let more = walk.app.tree.drawn.options.map_or(Pos2::ZERO, |r| r.center());
    walk.click(more, left);
    walk.settle();
    tick(walk);
    let (off, by_name) = (!walk.app.settings.search_aliases, walk.app.tree.matches);
    tick(walk);
    let on = walk.app.settings.search_aliases;
    walk.click(more, left);
    walk.app.tree.search.clear();
    walk.settle();
    walk.check(found == 1, &format!("a search finds a series by its alias: {found}"));
    walk.check(
        off && on && by_name == 0,
        &format!("…unless the Additional Options have it not to: {by_name}"),
    );

    // The dialog holds what there is, all of it selected, and leaves it when it is called off.
    pick(walk, Named::Series(a), tr!("tree-set-alias"));
    walk.frame(vec![Event::Text("Not this".into())]);
    walk.frame(vec![key(egui::Key::Escape)]);
    walk.settle();
    walk.check(
        named(walk, Named::Series(a)).as_deref() == Some("Front left")
            && walk.app.tree.drawn.alias.is_none(),
        "Escape leaves the alias as it was",
    );

    // In the right panel it is written where it is shown.
    for (selected, of) in
        [(Selection::Series(a), Named::Series(a)), (Selection::File(a.file), Named::File(a.file))]
    {
        walk.act(Action::Select(selected));
        let field = walk.app.inspector.alias.unwrap_or(Rect::NOTHING);
        let before = named(walk, of);
        walk.click(field.center(), left);
        walk.frame(vec![key(egui::Key::End)]);
        walk.frame(vec![Event::Text(" 2".into())]);
        walk.settle();
        let after = named(walk, of);
        walk.check(
            before.as_ref().map(|b| format!("{b} 2")) == after && after.is_some(),
            &format!("the right panel sets an alias as it is written: {before:?}, {after:?}"),
        );
    }
    walk.frame(vec![key(egui::Key::Escape)]);
    walk.act(Action::SetAlias(Named::File(a.file), "Monday".into()));
    let removed = pick(walk, Named::Series(a), tr!("tree-remove-alias"));
    walk.check(
        removed && named(walk, Named::Series(a)).is_none(),
        "the menu takes an alias away again",
    );
    walk.act(Action::SetAlias(Named::Series(a), "Front left".into()));
}

/// What legends call a series that has an alias, as its file has: as Options says over the plots,
/// and as the Export window says in a picture.
fn legends(walk: &mut Walk, [a, b]: [SeriesKey; 2]) {
    let left = PointerButton::Primary;
    let name = walk.app.info(a).map_or_else(String::new, |s| s.name.clone());
    let unit = walk.app.info(a).map_or_else(String::new, |s| units::in_brackets(s.unit.label()));
    let file = walk.app.file(a.file).map_or_else(String::new, |f| f.name());
    let other = walk.app.file(b.file).map_or_else(String::new, |f| f.name());
    walk.act(Action::RemoveAll);
    walk.act(Action::PlotGroup(vec![a, b], GroupMode::Shared));
    walk.check(
        walk.app.legend(a) == format!("Front left{unit}").as_str(),
        &format!("a legend says the alias, and no file: {}", walk.app.legend(a)),
    );

    let choose = |walk: &mut Walk, n: usize, what: &str| {
        let field = plot_settings_at(walk).legend[n].center();
        walk.click(field, left);
        let list = plot_settings_at(walk).legend_list;
        if let Some((_, at)) = list.iter().find(|(text, _)| text == what) {
            walk.click(at.center(), left);
        }
        list.into_iter().map(|(text, _)| text).collect::<Vec<_>>()
    };
    let (mut files, mut series) = (Vec::new(), Vec::new());
    plot_settings(walk, |walk| {
        files = choose(walk, 0, tr!("options-legend-file-name"));
        series = choose(walk, 1, tr!("options-legend-series-name"));
    });
    let names = walk.app.legend(a).to_string();
    walk.check(
        files
            == [
                tr!("options-legend-file-none"),
                tr!("options-legend-file-name"),
                tr!("options-legend-file-alias"),
            ]
            && series == [tr!("options-legend-series-name"), tr!("options-legend-series-alias")]
            && names == format!("{file} › {name}{unit}"),
        &format!("Plot Settings has legends say the names: {names}"),
    );
    plot_settings(walk, |walk| {
        choose(walk, 0, tr!("options-legend-file-alias"));
        choose(walk, 1, tr!("options-legend-series-alias"));
    });
    let both = [a, b].map(|k| walk.app.legend(k).to_string());
    walk.check(
        both[0] == format!("Monday › Front left{unit}") && both[1].starts_with(&other),
        &format!("…or the aliases, and the names of what has none: {both:?}"),
    );

    // A picture starts with that, and can say something else.
    let at = walk.app.pane.last.items[0].export.center();
    walk.click(at, left);
    let export = entry(walk, tr!("plots-export"));
    walk.click(export, left);
    let called = |walk: &Walk| walk.app.export.window.as_ref().map(|w| w.called);
    let geom = |walk: &Walk| walk.app.chrome.export.clone().unwrap_or_default();
    let first = called(walk);
    let picture = |walk: &mut Walk| {
        let copy = geom(walk).copy.center();
        walk.click(copy, left);
        copied(walk)
    };
    let before = picture(walk);
    for (n, what) in [(0, tr!("options-legend-file-none")), (1, tr!("options-legend-series-name"))]
    {
        let field = geom(walk).called[n].center();
        walk.click(field, left);
        let list = geom(walk).list;
        if let Some((_, at)) = list.iter().find(|(text, _)| text == what) {
            walk.click(at.center(), left);
        }
    }
    let after = picture(walk);
    let same_size = before.as_ref().map(|(s, _)| s) == after.as_ref().map(|(s, _)| s);
    walk.check(
        first == Some(walk.app.settings.legend)
            && called(walk) == Some(Legend { file: FilePart::None, series: SeriesPart::Name })
            && before.is_some()
            && same_size
            && before != after
            && walk.app.settings.legend.file == FilePart::Alias,
        "the Export window says it for its picture alone, starting with what Options says",
    );
    walk.frame(vec![key(egui::Key::Escape)]);
    walk.settle();
    walk.app.settings.legend = Legend::default();
    walk.act(Action::SetAlias(Named::Series(a), String::new()));
    walk.act(Action::SetAlias(Named::File(a.file), String::new()));
    walk.act(Action::RemoveAll);
}

/// The Recent menu: the files that were opened, the last one first, each opened again by a click.
fn recent_files(walk: &mut Walk, paths: [PathBuf; 2]) {
    let left = PointerButton::Primary;
    let open = |walk: &mut Walk| {
        let button = walk.app.chrome.recent.button.center();
        walk.click(button, left);
        walk.app.chrome.recent.files.clone()
    };
    for path in &paths {
        let id = walk.app.open(path.clone());
        walk.settle();
        walk.act(Action::CloseFile(id));
    }
    let [first, path] = paths.map(|p| std::path::absolute(&p).unwrap_or(p));
    let files = open(walk);
    walk.check(
        files.len() == walk.app.settings.recent.len()
            && files.iter().map(|(p, _)| p).take(2).eq([&path, &first]),
        &format!("Recent lists the files that were opened, the last first: {}", files.len()),
    );
    let count = walk.app.files.len();
    walk.click(files.first().map_or(Pos2::ZERO, |(_, r)| r.center()), left);
    let opened = walk.app.files.last().map(|f| (f.id, f.path == path, f.status == Status::Ready));
    walk.check(
        walk.app.files.len() == count + 1 && opened.is_some_and(|(_, it, ready)| it && ready),
        &format!("a click on one opens it: {opened:?}"),
    );
    if let Some((id, true, _)) = opened {
        walk.act(Action::CloseFile(id));
    }
    open(walk);
    let clear = walk.app.chrome.recent.clear.map_or(Pos2::ZERO, |r| r.center());
    walk.click(clear, left);
    walk.check(walk.app.settings.recent.is_empty(), "Clear List empties the list");
    walk.frame(vec![key(egui::Key::Escape)]);
    walk.settle();
}

/// While the system's file dialog is open the viewer waits for it. In place of that there is one
/// here that answers when it is told to.
fn file_dialogs(walk: &mut Walk, path: &Path) {
    let left = PointerButton::Primary;
    let ask = |walk: &Walk| {
        let (answer, answers) = std::sync::mpsc::channel::<Vec<PathBuf>>();
        walk.app.jobs.ask(
            move |_| answers.recv().ok(),
            |paths, send| {
                let paths = paths.unwrap_or_default();
                send(crate::files::Msg::Picked { paths, purpose: crate::files::Pick::Open });
            },
        );
        answer
    };
    // As settle does, which would wait until it is answered.
    let frames = |walk: &mut Walk, events: Vec<Event>| {
        walk.frame(events);
        (0..4).for_each(|_| walk.frame(vec![]));
    };
    let click = |walk: &mut Walk, at: Pos2| {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: left,
            pressed,
            modifiers: Modifiers::NONE,
        };
        walk.frame(vec![Event::PointerMoved(at)]);
        walk.frame(vec![button(true)]);
        frames(walk, vec![button(false)]);
    };
    let (count, tab) = (walk.app.files.len(), walk.app.tab);
    let answer = ask(walk);
    frames(walk, vec![]);
    walk.check(walk.app.chrome.asks.is_some(), "the viewer waits for the system's file dialog");
    // No key and no click does anything, and no second one is asked.
    let other = walk.app.chrome.tabs[2].center();
    click(walk, other);
    let options = walk.app.chrome.options.map_or(Pos2::ZERO, |r| r.center());
    click(walk, options);
    let open = Event::Key {
        key: egui::Key::O,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    };
    frames(walk, vec![Event::ModifiersChanged(Modifiers::COMMAND), open]);
    frames(walk, vec![Event::ModifiersChanged(Modifiers::NONE), key(egui::Key::Escape)]);
    walk.holds_file = true;
    frames(walk, vec![]);
    let over = walk.app.chrome.drop;
    walk.holds_file = false;
    frames(walk, vec![]);
    walk.check(
        walk.app.tab == tab
            && !egui::Popup::is_any_open(&walk.ctx)
            && over.is_none()
            && walk.app.jobs.busy() == 1
            && walk.app.chrome.asks.is_some(),
        &format!("…and hears nothing until then: {:?}, {over:?}", walk.app.tab),
    );
    // Nothing is being read, and nothing says so.
    let time = walk.ctx.input(|i| i.time);
    for later in [2.0, 4.0] {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, walk.size)),
            time: Some(time + later),
            ..RawInput::default()
        };
        let app = &mut walk.app;
        walk.ctx.run_ui(input, |ui| app.draw(ui)).drop_without_applying_deltas();
    }
    walk.check(
        walk.app.jobs.loud() == 0 && walk.app.toasts.last.working.is_none(),
        "…and does not say that it reads anything",
    );
    let _ = answer.send(vec![path.to_owned()]);
    walk.settle();
    let opened = walk.app.files.last().filter(|_| walk.app.files.len() == count + 1);
    let opened = opened.map(|f| (f.id, f.status == Status::Ready));
    walk.check(
        opened.is_some_and(|(_, ready)| ready) && walk.app.chrome.asks.is_none(),
        "what is chosen there is opened, and the viewer goes on",
    );
    if let Some((id, _)) = opened {
        walk.act(Action::CloseFile(id));
    }
    // Aborted.
    let answer = ask(walk);
    frames(walk, vec![]);
    drop(answer);
    walk.settle();
    walk.check(
        walk.app.files.len() == count && walk.app.chrome.asks.is_none(),
        "…as it does when nothing is chosen",
    );
    // Given up here.
    let answer = ask(walk);
    frames(walk, vec![]);
    let leave = walk.app.chrome.asks.map_or(Pos2::ZERO, |r| r.center());
    click(walk, leave);
    let gone = walk.app.chrome.asks.is_none();
    let _ = answer.send(vec![path.to_owned()]);
    walk.settle();
    walk.check(
        gone && walk.app.files.len() == count,
        "one that is lost can be given up, and what it says later is not heard",
    );
    // What goes wrong with one is no reason to wait for ever.
    walk.app.jobs.ask(|_| -> Option<()> { panic!("a dialog that fails") }, |_, _| ());
    walk.settle();
    walk.check(walk.app.chrome.asks.is_none(), "…and one that fails is not waited for");
    walk.wait(20.0);
}

/// The time of a series set in its details to what an index says that leaves samples out.
fn counted_time(walk: &mut Walk, path: PathBuf) {
    let left = PointerButton::Primary;
    let file = walk.app.open(path);
    walk.settle();
    let key =
        (0..9).filter_map(|n| walk.series(file, n)).find(|k| walk.app.legend(*k).text() == "slow");
    let Some(key) = key else { return walk.check(false, "the file with an index has a series") };
    // The Issues are below all that is known of a series.
    let size = std::mem::replace(&mut walk.size, vec2(SIZE.x, 1500.0));
    walk.act(Action::Plot(key));
    walk.act(Action::Select(Selection::Series(key)));
    let ways = walk.app.inspector.time.from;
    if let Some(way) = ways[1] {
        walk.click(way.left_center() + vec2(8.0, 0.0), left);
    }
    walk.check(
        ways.iter().all(Option::is_some) && walk.app.inspector.time.index.is_some(),
        "an unclear time is set in one of three ways, one of them by what counts the samples",
    );
    if let Some(apply) = walk.app.inspector.time.apply {
        walk.click(apply.center(), left);
    }
    let times = match walk.app.data.get(&key) {
        Some(SeriesData::Ready(p)) => [0, p.len() - 1].map(|i| p.x_at(i)),
        _ => [f64::NAN; 2],
    };
    walk.check(times == [0.003, 0.193], &format!("…its index times a step is its time: {times:?}"));
    walk.size = size;
    walk.act(Action::CloseFile(file));
}

/// The cards at the bottom left: they come, count what is said again, are dismissed, and go by
/// themselves, but not under the pointer.
fn cards(walk: &mut Walk) {
    let left = PointerButton::Primary;
    walk.wait(20.0);
    walk.check(walk.app.toasts.last.cards.is_empty(), "nothing is said for ever");
    let long =
        "'/a/group/of/a/file/x' cannot be read: ".to_owned() + &"it is wrong with it ".repeat(9);
    walk.app.notify("One thing", false);
    for _ in 0..3 {
        walk.app.notify(long.clone(), true);
    }
    walk.settle();
    let all = Rect::from_min_size(Pos2::ZERO, walk.size);
    let there = walk.app.toasts.last.cards.clone();
    let apart = there.windows(2).all(|two| two[0].rect.bottom() < two[1].rect.top());
    walk.check(
        there.len() == 2
            && there[1].times == 3
            && apart
            && there.iter().all(|c| all.contains_rect(c.rect)),
        &format!("what is said is on cards below one another: {there:?}"),
    );
    if let Some(card) = there.first() {
        walk.click(card.close.center(), left);
    }
    let there = walk.app.toasts.last.cards.clone();
    walk.check(there.len() == 1 && there[0].error, "…that are dismissed with their ×");
    // Under the pointer they stay, however long.
    if let Some(card) = there.first() {
        walk.frame(vec![Event::PointerMoved(card.rect.center())]);
    }
    walk.wait(30.0);
    let stays = walk.app.toasts.last.cards.len() == 1;
    walk.frame(vec![Event::PointerMoved(walk.size.to_pos2() / 2.0)]);
    walk.wait(30.0);
    walk.check(
        stays && walk.app.toasts.last.cards.is_empty(),
        "…or go after a while, once the pointer is not on them",
    );
}

/// The right panel as wide as it was whatever is selected, at its usual width and at its least;
/// and what is folded in it, closed until it is opened, and then for every series.
fn right_panel_keeps(walk: &mut Walk) {
    let left = PointerButton::Primary;
    let before = walk.size;
    // One series of every unit there is, and every file and a group.
    let mut seen: Vec<String> = Vec::new();
    let mut selections = vec![Selection::None];
    for f in &walk.app.files {
        selections.push(Selection::File(f.id));
        let Some(ds) = f.dataset.as_ref() else { continue };
        selections.extend(ds.groups.first().map(|g| Selection::Group(f.id, g.id)));
        for s in ds.series.iter().filter(|s| s.dtype.is_plottable()).take(400) {
            let unit = s.unit.label().to_owned();
            if !seen.contains(&unit) {
                seen.push(unit);
                selections.push(Selection::Series(SeriesKey { file: f.id, series: s.id }));
            }
        }
    }
    let series: Vec<SeriesKey> = selections
        .iter()
        .filter_map(|s| if let Selection::Series(k) = s { Some(*k) } else { None })
        .collect();
    for width in [SIZE.x, 660.0] {
        walk.size = Vec2::new(width, SIZE.y);
        walk.settle();
        if let Some(head) = walk.app.inspector.head.filter(|_| width == SIZE.x) {
            // Narrow windows left it narrow: as wide as it is at first again, 340 px.
            let edge = Pos2::new(head.left() - crate::inspector::MARGIN, 500.0);
            walk.drag(edge, Pos2::new(width - 340.0, 500.0));
            walk.settle();
        }
        let mut widths: Vec<f32> = Vec::new();
        let mut over: Vec<(f32, Selection)> = Vec::new();
        for s in &selections {
            walk.act(Action::Select(*s));
            walk.settle();
            widths.extend(walk.app.inspector.head.map(|r| r.width()));
            over.push((walk.app.inspector.over, *s));
        }
        // And with units to convert to beside the tick, an acceleration's among them.
        for measure in [units::Measure::Acceleration, units::Measure::Torque] {
            let unit = units::unit_for(&units::UnitPick::default_for(measure));
            walk.act(Action::Select(Selection::Series(series[0])));
            walk.act(Action::SetUnit(series[0], Some(unit)));
            walk.settle();
            widths.extend(walk.app.inspector.head.map(|r| r.width()));
            over.push((walk.app.inspector.over, Selection::Series(series[0])));
            walk.act(Action::SetUnit(series[0], None));
        }
        let same = widths.iter().all(|w| (w - widths[0]).abs() < 0.5);
        walk.check(
            same && widths.len() == selections.len() + 2,
            &format!(
                "in a window {width} px wide the right panel stays {} px wide through {} \
                 selections, in {} units",
                widths[0],
                widths.len(),
                seen.len()
            ),
        );
        over.retain(|(by, _)| *by > 0.5);
        walk.check(over.is_empty(), &format!("…and nothing in it is cut off: {over:?}"));
    }

    walk.size = Vec2::new(SIZE.x, 1600.0);
    let time = |walk: &Walk| walk.app.inspector.folds[1];
    walk.act(Action::Select(Selection::Series(series[0])));
    let shut = time(walk);
    if let Some((row, _)) = shut {
        walk.click(row.center(), left);
    }
    let opened = time(walk);
    walk.act(Action::Select(Selection::Series(series[1])));
    let next = time(walk);
    walk.check(
        [shut, opened, next].map(|f| f.map(|(_, open)| open))
            == [Some(false), Some(true), Some(true)],
        "Time is folded away until it is opened, and then open for the next series too",
    );
    if let Some((row, _)) = next {
        walk.click(row.center(), left);
    }
    walk.act(Action::Select(Selection::None));
    walk.size = before;
    walk.settle();
}

/// The AI Chat beside the details, which are a panel of their own: in a window with the room for both,
/// and in one without it, where the details give way until they are opened all the same.
fn chat_beside(walk: &mut Walk) {
    let left = PointerButton::Primary;
    let before = walk.size;
    let toggle = |walk: &mut Walk| {
        if let Some(button) = walk.app.chrome.chat {
            walk.click(button.center(), left);
        }
        walk.settle();
    };
    let collapse = |walk: &mut Walk| {
        if let Some(button) = walk.app.inspector.collapse {
            walk.click(button.center(), left);
        }
        walk.settle();
    };
    // The details, the chat's first line, and how wide the plots are.
    let there = |walk: &Walk| {
        let open = walk.app.inspector.title.is_some();
        (open, walk.app.ai.last.close.is_some(), walk.app.pane.last.stack.width())
    };
    // Whatever the panels were left at, they do not all fit into the first.
    for (width, room) in [(1000.0, false), (1920.0, true)] {
        walk.size = Vec2::new(width, SIZE.y);
        walk.settle();
        let alone = there(walk);
        toggle(walk);
        let both = there(walk);
        walk.check(
            (alone.0, alone.1) == (true, false) && (both.0, both.1) == (room, true),
            &format!("{width} px: the AI Chat opens, and the details are open beside it: {room}"),
        );
        walk.check(
            both.2 >= width / 3.0 - 60.0 && walk.app.ai.last.over < 0.5,
            &format!("…and the plots have {:.0} px of it", both.2),
        );
        let [close, info] = [walk.app.ai.last.close, walk.app.inspector.head];
        walk.check(
            close.zip(info).is_some_and(|(close, info)| {
                info.right() < close.left() && close.right() >= width - 0.5
            }),
            "…and is at the edge of the window, at the right of the details",
        );
        if !room {
            collapse(walk);
            walk.check(there(walk).0 && there(walk).1, "…which open beside it all the same");
            // The least window there may be, with everything open in it.
            let was = walk.size;
            walk.size = Vec2::new(800.0, 500.0);
            walk.settle();
            let least = there(walk);
            walk.check(
                least.0 && least.1 && least.2 > 0.0,
                &format!("…also in the least window: {:.0} px for the plots", least.2),
            );
            walk.size = was;
            walk.settle();
            collapse(walk);
            walk.check(!there(walk).0, "…and are collapsed again");
        } else if let Some(head) = info {
            // Its edge is dragged as far as it goes, and to where it is at first, 400 px: narrow windows
            // left it narrow.
            let edge = Pos2::new(head.right() + crate::inspector::MARGIN, 500.0);
            walk.drag(edge, Pos2::new(700.0, 500.0));
            walk.settle();
            let far = there(walk);
            let chat = walk.app.ai.last.close.map_or(0.0, |c| c.right())
                - walk.app.inspector.head.map_or(0.0, |h| h.right() + crate::inspector::MARGIN);
            walk.check(
                far.0 && far.2 < both.2 && far.2 >= width / 3.0 - 60.0 && chat > 400.0,
                &format!("…and is {chat:.0} px wide at most: {:.0} px for the plots", far.2),
            );
            walk.drag(Pos2::new(width - chat, 500.0), Pos2::new(width - 400.0, 500.0));
            walk.settle();
        }
        if let Some(close) = walk.app.ai.last.close {
            walk.click(close.center(), left);
        }
        walk.settle();
        let after = there(walk);
        walk.check(
            (after.0, after.1) == (true, false) && !walk.app.settings.info_collapsed,
            "…and once it is closed the details are as they were",
        );
    }
    walk.size = before;
    walk.settle();
}

/// The AI chat, with a server that says what it is given to: asked for the first time, a series
/// plotted by it, and that undone.
fn ai_chat(walk: &mut Walk, series: SeriesKey) {
    use crate::ai::chat::Entry;
    use crate::ai::Link;
    use llm::fake::{Answer, Fake};
    use serde_json::json;

    let left = PointerButton::Primary;
    let folder = std::env::temp_dir().join(format!("multi-viewer self-test ai {}", walk.mark()));
    let _ = std::fs::remove_dir_all(&folder);
    let before = walk.app.settings.clone();
    let mut own = before.clone();
    own.ai = crate::ai::AiSettings { folder: folder.display().to_string(), ..Default::default() };
    walk.app.set_settings(own);
    walk.settle();
    chat_beside(walk);
    if let Some(button) = walk.app.chrome.chat {
        walk.click(button.center(), left);
    }
    let form = walk.app.ai.last.setup.clone();
    walk.check(
        walk.app.settings.chat_open && form.is_some() && walk.app.ai.link == Link::Unset,
        "the AI Chat opens, and asks for a server before it does anything",
    );
    let Ok(fake) = Fake::new() else {
        walk.check(false, "a server for the chat listens on this computer");
        return;
    };
    let api = llm::Api::OpenAi;
    fake.models(Answer::whole(200, &json!({"data": [{"id": "self-test"}]})));
    if let Some(draft) = &mut walk.app.ai.setup {
        (draft.api, draft.address) = (api, fake.connection(api).address);
        draft.keep = crate::ai::setup::Keep::Settings;
    }
    if let Some(connect) = form.and_then(|form| form.connect) {
        walk.click(connect.center(), left);
    }
    let ready = walk.app.ai.link == Link::Ready;
    walk.check(ready, "…and is connected to the one that is entered");

    walk.act(Action::RemoveAll);
    let id = format!("{}:{}", series.file, series.series.0);
    fake.aside("This is from the viewer", Answer::reply(api, "One series, plotted", &[]));
    fake.answers([
        Answer::reply(api, "", &[("plot", json!({"series": [id]}))]),
        Answer::reply(api, "It is **plotted**.", &[]),
    ]);
    if let Some(input) = walk.app.ai.last.input {
        walk.click(input.center(), left);
    }
    walk.frame(vec![Event::Text("Plot it".into())]);
    walk.frame(vec![key(egui::Key::Enter)]);
    walk.settle();
    let entries = walk.app.ai.chat.as_ref().map(|chat| chat.entries.clone()).unwrap_or_default();
    walk.check(
        matches!(&entries[..], [Entry::User { .. }, Entry::Did(_), Entry::Said(_)])
            && walk.app.pane.model.item_of(series).is_some(),
        &format!("what is asked for is done, and told: {} entries", entries.len()),
    );
    let undo = walk.app.ai.last.undo.first().copied();
    if let Some((_, undo)) = undo {
        walk.click(undo.center(), left);
    }
    walk.check(undo.is_some() && walk.app.pane.model.is_empty(), "…and Undo takes it back");

    let title = |walk: &Walk| walk.app.ai.chat.as_ref().map(|c| c.head.title.clone());
    let named = title(walk);
    if let Some(chats) = walk.app.ai.last.chats {
        walk.click(chats.center(), left);
    }
    walk.settle();
    let pencil = walk.app.ai.last.rename.first().copied();
    if let Some(pencil) = pencil {
        walk.click(pencil.center(), left);
    }
    walk.frame(vec![Event::Text("Mine".into())]);
    walk.frame(vec![key(egui::Key::Enter)]);
    walk.settle();
    walk.check(
        named.as_deref() == Some("One series, plotted") && title(walk).as_deref() == Some("Mine"),
        &format!("the chat is named by the model, {named:?}, and then by the user"),
    );
    walk.app.ai.act(crate::ai::Act::List(false));
    walk.app.ai.act(crate::ai::Act::New);
    walk.app.set_settings(before);
    walk.settle();
    let _ = std::fs::remove_dir_all(&folder);
}

/// The right panel: collapsed and opened; Shift, Offset and Scale set back one by one; and
/// `bare`, which has no unit, not converted until it is given one in the Issues.
fn right_panel_sets(walk: &mut Walk, key: SeriesKey, bare: SeriesKey) {
    let left = PointerButton::Primary;
    let stack = walk.app.pane.last.stack;
    let there = walk.app.inspector.collapse;
    // The first line of each panel, the plots' being its bar.
    let heads = |walk: &Walk| {
        let bar = walk.app.pane.last.bar[0];
        let [tree, info] = [walk.app.tree.drawn.head, walk.app.inspector.head];
        [tree, Some(bar), info].map(|r| r.map(|r| [r.top(), r.bottom()]))
    };
    for open in [false, true] {
        let first = heads(walk);
        walk.check(
            first[1].is_some() && first[1] == first[2] && first[0].is_some(),
            &format!("the plot bar and the details start on one line: {first:?}"),
        );
        if let Some(button) = walk.app.inspector.collapse {
            walk.click(button.center(), left);
        }
        walk.settle();
        walk.check(
            there.is_some() && walk.app.inspector.collapse == there,
            "…and the button that collapses the right one stays where it is",
        );
        let now = walk.app.pane.last.stack;
        let wider = now.width() > stack.width() + 100.0;
        walk.check(
            walk.app.settings.info_collapsed != open && wider != open,
            &format!("its button {} the right panel", if open { "opens" } else { "collapses" }),
        );
    }

    walk.size = Vec2::new(SIZE.x, 1600.0);
    walk.act(Action::Select(Selection::Series(key)));
    let moved = Transform { shift: 2.0, offset: 3.0, scale: 4.0 };
    walk.act(Action::SetTransform(key, moved));
    let mut want = moved;
    for n in 0..3 {
        let ready = walk.app.inspector.resets[n].filter(|(_, on)| *on);
        if let Some((button, _)) = ready {
            walk.click(button.center(), left);
        }
        match n {
            0 => want.shift = 0.0,
            1 => want.offset = 0.0,
            _ => want.scale = 1.0,
        }
        let off = walk.app.inspector.resets[n].is_some_and(|(_, on)| !on);
        let what = ["Shift", "Offset", "Scale"][n];
        walk.check(
            ready.is_some() && off && walk.app.transform(key) == want,
            &format!("the button beside {what} sets it back, and nothing else"),
        );
    }
    let nothing = walk.app.inspector.assign.is_none();
    walk.check(nothing, "a series with a unit is asked for none");

    walk.act(Action::Select(Selection::Series(bare)));
    let tick = walk.app.inspector.convert;
    if let Some((tick, _)) = tick {
        walk.click(tick.center(), left);
    }
    walk.check(
        tick.is_some_and(|(_, can)| !can) && !walk.app.conversion_of(bare).enabled,
        "a series without a unit cannot be converted",
    );
    let pick = units::UnitPick::default_for(units::Measure::Speed);
    if let Some((of, draft)) = &mut walk.app.assign {
        assert_eq!(*of, bare);
        (draft.measure, draft.pick) = (Some(units::Measure::Speed), pick.clone());
    }
    walk.settle();
    if let Some((_, button)) = walk.app.inspector.assign {
        walk.click(button.center(), left);
    }
    let unit = walk.app.unit_of(bare).label().to_owned();
    let d = walk.app.inspector;
    walk.check(
        unit == pick.label() && d.convert.is_some_and(|(_, can)| can) && d.assign.is_none(),
        &format!("its Issues assign it one, {unit}, and then it can"),
    );
    walk.act(Action::SetUnit(bare, None));
    walk.act(Action::Select(Selection::None));
    walk.size = SIZE;
    walk.settle();
}

/// Options ▸ Watermarking: off until it is switched on, seen while it is being set, thrown away
/// or kept; and what is under it answers to the mouse.
fn watermark(walk: &mut Walk, key: SeriesKey) {
    use crate::watermark::{Direction, Ink, Watermark};
    let left = PointerButton::Primary;
    walk.act(Action::RemoveAll);
    walk.check(
        walk.app.settings.watermark == Watermark::default() && !walk.app.settings.watermark.enabled,
        "there is no watermark until one is asked for",
    );
    let open = |walk: &mut Walk| {
        if let Some(options) = walk.app.chrome.options {
            walk.click(options.center(), left);
        }
        if let Some(item) = walk.app.chrome.watermark_item {
            walk.click(item.center(), left);
        }
        walk.settle();
        walk.app.watermark_draft.is_some() && !egui::Popup::is_any_open(&walk.ctx)
    };
    let shown = open(walk);
    let draft = |walk: &Walk| walk.app.watermark_draft.clone().unwrap_or_default();
    walk.check(
        shown && draft(walk) == Watermark { enabled: true, ..Watermark::default() },
        "Options › Watermarking opens its dialog, and what is set there is seen",
    );
    let set = |walk: &mut Walk| {
        let Some(g) = walk.app.chrome.watermark else { return };
        walk.click(g.inks[3].center(), left);
        walk.click(g.directions[2].left_center() + Vec2::new(8.0, 0.0), left);
        walk.click(g.opacity.right_center() - Vec2::new(8.0, 0.0), left);
        walk.click(g.density.left_center() + Vec2::new(8.0, 0.0), left);
    };
    set(walk);
    let want = Watermark {
        enabled: true,
        ink: Ink::Blue,
        direction: Direction::Rising,
        opacity: 100,
        density: 1,
        ..Watermark::default()
    };
    let got = draft(walk);
    walk.check(got == want, &format!("a colour, a direction and two sliders: {got:?}"));
    walk.frame(vec![crate::self_test::key(egui::Key::Escape)]);
    walk.settle();
    walk.check(
        walk.app.watermark_draft.is_none() && !walk.app.settings.watermark.enabled,
        "Escape throws it away",
    );
    open(walk);
    set(walk);
    if let Some(g) = walk.app.chrome.watermark {
        walk.click(g.apply.center(), left);
    }
    walk.check(walk.app.settings.watermark == want, "Apply keeps it");

    // The text all over the window, in a size of its own.
    open(walk);
    if let Some(g) = walk.app.chrome.watermark {
        walk.click(g.kinds[1].left_center() + Vec2::new(8.0, 0.0), left);
    }
    walk.settle();
    let sized = walk.app.chrome.watermark.is_some_and(|g| g.font_size.is_positive());
    let repeated = draft(walk).kind == crate::watermark::Kind::Repeated;
    walk.check(repeated && sized, "a text is repeated, in a font size that can be set");
    walk.frame(vec![crate::self_test::key(egui::Key::Escape)]);
    walk.settle();

    // Over everything, and under no click.
    let tick = walk.app.tree.drawn.series.iter().find(|(k, ..)| *k == key).map(|(_, r, _)| *r);
    if let Some(tick) = tick {
        walk.double_click(tick.center());
    }
    walk.check(walk.app.pane.model.contains(key), "with it on, a series is plotted as ever");
    // Written here, as a packaged app has no source tree to read one from.
    let logo = std::env::temp_dir().join(format!("multi-viewer self-test {}.png", walk.mark()));
    let written = std::fs::write(&logo, include_bytes!("../../../packaging/multi-viewer.png"));
    walk.check(written.is_ok(), &format!("an image is written: {written:?}"));
    for there in [true, false] {
        let kind = crate::watermark::Kind::Image;
        let image = if there { logo.clone() } else { logo.with_extension("none.png") };
        let notices = walk.app.notices.len();
        let watermark = Watermark { kind, image: image.display().to_string(), ..want.clone() };
        let s = crate::settings::Settings { watermark, ..walk.app.settings.clone() };
        walk.app.set_settings(s);
        walk.settle();
        walk.settle();
        let said = walk.app.notices.len() > notices;
        walk.check(
            said != there,
            &format!("an image {}", if there { "is read" } else { "that is not there is said" }),
        );
    }
    let _ = std::fs::remove_file(&logo);
    if let Some(options) = walk.app.chrome.options {
        walk.click(options.center(), left);
    }
    if let Some(on) = walk.app.chrome.watermark_on {
        walk.click(on.center(), left);
    }
    walk.check(!walk.app.settings.watermark.enabled, "the Options menu switches it off");
    walk.frame(vec![crate::self_test::key(egui::Key::Escape)]);
    walk.app.set_settings(crate::settings::Settings::default());
    walk.act(Action::RemoveAll);
}

fn set_controls(walk: &mut Walk, controls: Controls) {
    let s = crate::settings::Settings { controls, ..walk.app.settings.clone() };
    walk.app.set_settings(s);
    walk.settle();
}

/// Every gesture the Controls dialog lists, done on a plot of `a` and held against what the
/// list says of it, for the keys as they are by default and for others; then plots moved and
/// scaled by hand, alone and in groups.
fn controls(walk: &mut Walk, [a, b, c]: [SeriesKey; 3], many: FileId) {
    walk.act(Action::RemoveAll);
    for key in [a, b, c] {
        walk.act(Action::Plot(key));
    }
    let other = Controls {
        vertical: Key::Alt,
        horizontal: Key::Ctrl,
        transform: Key::Shift,
        scroll_both: true,
        box_zoom: false,
        reverse_scroll: true,
        snap: Snap::Time,
        rotate: Key::Ctrl,
    };
    for controls in [Controls::default(), other] {
        set_controls(walk, controls);
        view_gestures(walk, a, &controls);
    }
    // Reversed, the wheel zooms the timeline the other way too, and still pages through plots
    // as the system turns it.
    walk.act(Action::FitAll);
    let track = walk.app.pane.last.track;
    let whole = walk.view_of(a);
    walk.wheel(track.center(), -2.0);
    let v = walk.view_of(a);
    walk.check(
        v[1] - v[0] < (whole[1] - whole[0]) * 0.9,
        "Reverse Scrolling turns the wheel over the timeline round",
    );
    for n in 0..14 {
        if let Some(k) = walk.series(many, n) {
            walk.app.act(Action::Plot(k));
        }
    }
    walk.settle();
    let first = walk.app.pane.first;
    let header = walk.app.pane.last.items[0].options.left_center() - Vec2::new(12.0, 0.0);
    walk.wheel(header, 1.0);
    walk.check(first > 0 && walk.app.pane.first + 1 == first, "…but not the paging of the plots");

    // --- a plot moved by hand
    set_controls(walk, Controls::default());
    walk.act(Action::RemoveAll);
    for key in [a, b, c] {
        walk.act(Action::Plot(key));
    }
    moved_by_hand(walk, a, "a plot", Axes::Both);
    moved_by_hand(walk, a, "a plot", Axes::Y);
    moved_by_hand(walk, a, "a plot", Axes::X);
    by_the_x(walk, a);
    // ...off its figure too, over those below: its view holds there as well.
    let view = walk.view_of(a);
    let below = walk.drawn(c).map_or(Pos2::ZERO, |(pane, _)| pane.center());
    let from = walk.drawn(a).map_or(Pos2::ZERO, |(pane, _)| pane.center());
    walk.drag_with(from, below, PointerButton::Primary, Modifiers::ALT);
    let t = walk.app.transform(a);
    walk.check(
        t.offset != 0.0 && changed(view, walk.view_of(a)) == [false, false],
        &format!("dragged onto another plot, it keeps its view and that one is left alone: {t:?}"),
    );
    walk.check(walk.app.transform(c).is_identity(), "…as is its transform");
    walk.act(Action::SetTransform(a, Transform::default()));
    // ...while the window, and the plots with it, change their size.
    walk.act(Action::FitAll);
    let (pane, _) = walk.drawn(a).unwrap_or((Rect::NOTHING, Vec::new()));
    let value = |walk: &Walk, p: Pos2| {
        let ((pane, _), v) = (walk.drawn(a)?, walk.view_of(a));
        let at = (p - pane.min) / pane.size();
        let along = |i: usize, k: f32| v[i] + (v[i + 1] - v[i]) * f64::from(k);
        Some([along(0, at.x), along(2, 1.0 - at.y)])
    };
    let button = |pressed, pos| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::ALT,
    };
    let (from, to) = (pane.center(), pane.center() + Vec2::new(60.0, 25.0));
    let held = value(walk, from);
    walk.frame(vec![Event::ModifiersChanged(Modifiers::ALT), Event::PointerMoved(from)]);
    walk.frame(vec![button(true, from)]);
    walk.frame(vec![Event::PointerMoved(from + Vec2::new(30.0, 10.0))]);
    let size = std::mem::replace(&mut walk.size, Vec2::new(1200.0, 800.0));
    for _ in 0..3 {
        walk.frame(vec![Event::PointerMoved(to)]);
    }
    walk.frame(vec![button(false, to), Event::ModifiersChanged(Modifiers::NONE)]);
    walk.settle();
    let (t, now, v) = (walk.app.transform(a), value(walk, to), walk.view_of(a));
    let off = held.zip(now).map(|(h, n)| {
        let part = |i: usize, by: f64| (n[i] - h[i] - by) / (v[2 * i + 1] - v[2 * i]);
        [part(0, t.shift), part(1, t.offset)]
    });
    walk.check(
        off.is_some_and(|o| o.iter().all(|o| o.abs() < 5e-4)) && walk.drawn(a).is_some_and(|d| d.0 != pane),
        &format!("what was taken hold of stays under the pointer as the window shrinks: {off:?} of the pane off"),
    );
    walk.size = size;
    walk.act(Action::SetTransform(a, Transform::default()));
    // ...that is scaled and shown in another unit already: an offset is worth that much more.
    walk.act(Action::SetTransform(a, Transform { shift: 0.0, offset: 0.0, scale: -2.0 }));
    walk.act(Action::SetUnit(a, Some(tsmodel::Unit::from_raw("m"))));
    let pick = units::UnitPick::Displacement(units::LengthUnit::Mm);
    walk.act(Action::SetConvert(a, UnitConvert { enabled: true, pick }));
    moved_by_hand(walk, a, "a plot scaled by -2 and shown in mm", Axes::Both);
    walk.act(Action::SetUnit(a, None));
    walk.act(Action::SetTransform(a, Transform::default()));

    // Its neighbours stay as they are, though the range of everything grows.
    walk.act(Action::FitAll);
    let others = |walk: &Walk| [walk.view_of(b), walk.view_of(c)];
    if let Some((pane, _)) = walk.drawn(b) {
        walk.wheel_with(pane.center(), 2.0, Modifiers::CTRL);
    }
    let (before, extent) = (others(walk), walk.app.pane.extent);
    if let Some((pane, _)) = walk.drawn(a) {
        let (from, to) = (pane.center(), pane.center() + Vec2::new(300.0, 0.0));
        walk.drag_with(from, to, PointerButton::Primary, Modifiers::ALT);
    }
    let close = |x: &[f64; 4], y: &[f64; 4]| {
        let near = |i: usize, span: f64| (x[i] - y[i]).abs() <= span.abs() * 1e-9;
        (0..2).all(|i| near(i, x[1] - x[0])) && (2..4).all(|i| near(i, x[3] - x[2]))
    };
    let after = others(walk);
    walk.check(
        before.iter().zip(&after).all(|(x, y)| close(x, y)) && walk.app.pane.extent != extent,
        &format!("the other plots keep their views meanwhile: {before:?} -> {after:?}"),
    );
    // The wheel scales it, and only that; down again it is as it was.
    let t = walk.app.transform(a);
    if let Some((pane, _)) = walk.drawn(a) {
        let view = walk.view_of(a);
        walk.wheel_with(pane.center(), 2.0, Modifiers::ALT);
        let up = walk.app.transform(a);
        walk.check(
            up == Transform { scale: 1.21, ..t } && walk.view_of(a) == view,
            &format!("the transform modifier and the wheel scale a plot: {t:?} -> {up:?}"),
        );
        walk.wheel_with(pane.center(), -1.0, Modifiers::ALT);
        walk.wheel_with(pane.center(), -1.0, Modifiers::ALT);
        walk.check(walk.app.transform(a) == t, "…and back to where it was");
        // A click that moves nothing is one that selects.
        walk.act(Action::Select(Selection::None));
        let view = walk.view_of(a);
        walk.double_click_with(pane.center(), Modifiers::ALT);
        walk.check(
            walk.app.transform(a) == t && walk.view_of(a) == view,
            "a double click with the transform modifier moves and resets nothing",
        );
    }
    walk.act(Action::SetTransform(a, Transform::default()));

    // --- a group whose plots have a y axis each, fitted to what is seen: each to its own
    walk.act(Action::RemoveAll);
    walk.act(Action::PlotGroup(vec![a, b], GroupMode::Shared));
    if let Some((pane, _)) = walk.drawn(a) {
        let at = |x: f32, y: f32| pane.min + pane.size() * Vec2::new(x, y);
        walk.drag_with(at(0.3, 0.1), at(0.6, 0.7), PointerButton::Secondary, Modifiers::NONE);
        let x = walk.view_of(a);
        let axes = [a, b].map(|k| walk.app.pane.axis_of(k).unwrap_or_default());
        let shown = [a, b].map(|k| {
            let [lo, hi] = walk.app.pane.axis_of(k).unwrap_or_default();
            walk.points_in(k, [x[0], x[1], lo, hi])
        });
        walk.double_click_with(at(0.5, 0.5), Modifiers::CTRL);
        let fitted = [a, b].map(|k| walk.app.pane.axis_of(k).unwrap_or_default());
        let right = shown.iter().zip(&fitted).zip(&axes).all(|((shown, [lo, hi]), was)| {
            let want = match shown {
                Some([.., a, b]) => [a - (b - a) * 0.05, b + (b - a) * 0.05],
                None => *was,
            };
            let near = |p: f64, q: f64| (p - q).abs() < 1e-6 * (want[1] - want[0]);
            near(*lo, want[0]) && near(*hi, want[1])
        });
        // The same window, but for how the width of the plot rounds it.
        let now = walk.view_of(a);
        let same = (0..2).all(|i| (now[i] - x[i]).abs() < 1e-9 * (x[1] - x[0]));
        walk.check(
            right && shown.iter().any(Option::is_some) && same,
            &format!("with an axis each, every one is fitted to its own points: {fitted:?}"),
        );
        walk.double_click(at(0.5, 0.5));
        let whole = walk.app.pane.axis_of(a);
        walk.act(Action::FitAll);
        let reset = whole == walk.app.pane.axis_of(a);
        walk.check(reset, "…and a double click alone resets them");
    }

    // --- one of a group in one figure: the line under the pointer
    for mode in [GroupMode::Same, GroupMode::Shared] {
        walk.act(Action::RemoveAll);
        walk.act(Action::PlotGroup(vec![a, b], mode));
        walk.act(Action::FitAll);
        for key in [a, b] {
            let what = format!("a line of a group ({})", mode.label());
            moved_by_hand(walk, key, &what, Axes::Both);
        }
        // Where there is no line it is the selected one that is moved; then, nothing.
        let free = |walk: &Walk| -> Option<Pos2> {
            let (pane, la) = walk.drawn(a)?;
            let (_, lb) = walk.drawn(b)?;
            let clear = |p: Pos2| {
                [&la, &lb].iter().all(|l| {
                    l.windows(2).all(|w| {
                        crate::figure::off_segment(p.to_vec2(), w[0].to_vec2(), w[1].to_vec2())
                            > 12.0
                    })
                })
            };
            let at = |i: usize, k: usize| {
                pane.min + pane.size() * Vec2::new(i as f32 / 80.0, k as f32 / 40.0)
            };
            (4..76)
                .flat_map(|i| (4..36).map(move |k| (i, k)))
                .map(|(i, k)| at(i, k))
                .find(|&p| clear(p))
        };
        match free(walk) {
            None => walk.check(false, "a group's figure has a place without a line"),
            Some(p) => {
                walk.act(Action::Select(Selection::Series(b)));
                let to = p + Vec2::new(20.0, 10.0);
                walk.drag_with(p, to, PointerButton::Primary, Modifiers::ALT);
                let moved = |walk: &Walk| [a, b].map(|k| !walk.app.transform(k).is_identity());
                let selected = moved(walk);
                walk.act(Action::SetTransform(b, Transform::default()));
                walk.act(Action::Select(Selection::None));
                walk.act(Action::FitAll);
                if let Some(p) = free(walk) {
                    let to = p + Vec2::new(20.0, 10.0);
                    walk.drag_with(p, to, PointerButton::Primary, Modifiers::ALT);
                }
                walk.check(
                    selected == [false, true] && moved(walk) == [false, false],
                    &format!("beside every line, the selected one is moved, or none: {selected:?}"),
                );
            }
        }
    }
    walk.act(Action::RemoveAll);
}

/// A plot moved and scaled with the X, which is no modifier to egui: with Ctrl, which makes a
/// cut of it, without, and not where it is a letter.
fn by_the_x(walk: &mut Walk, a: SeriesKey) {
    set_controls(walk, Controls { transform: Key::X, ..Controls::default() });
    for axes in [Axes::Both, Axes::Y, Axes::X] {
        moved_by_hand(walk, a, "a plot, with the X,", axes);
    }
    let (from, to) = match walk.drawn(a) {
        Some((pane, _)) => (pane.center(), pane.center() + Vec2::new(60.0, 25.0)),
        None => return walk.check(false, "a plot to move with the X"),
    };
    let drag = |walk: &mut Walk| {
        walk.act(Action::FitAll);
        let view = walk.view_of(a);
        walk.drag_with(from, to, PointerButton::Primary, Modifiers::NONE);
        let moved = !walk.app.transform(a).is_identity();
        walk.act(Action::SetTransform(a, Transform::default()));
        (moved, changed(view, walk.view_of(a)))
    };
    let did = drag(walk);
    walk.check(did == (false, [true, true]), &format!("let go of, a drag is the view's: {did:?}"));
    walk.act(Action::FitAll);
    let view = walk.view_of(a);
    walk.x_key(true, Modifiers::NONE);
    walk.wheel(from, 2.0);
    let (up, cursor) = (walk.app.transform(a), walk.cursor);
    walk.wheel(from, -2.0);
    walk.x_key(false, Modifiers::NONE);
    walk.check(
        up == Transform { scale: 1.21, ..Transform::default() }
            && walk.app.transform(a).is_identity()
            && walk.view_of(a) == view
            && cursor == egui::CursorIcon::Move,
        &format!("the X and the wheel scale it, the pointer says so: {up:?}, {cursor:?}"),
    );
    // In the search it is a letter, and the plots are left alone.
    let search = walk.app.tree.drawn.head.map_or(Pos2::new(160.0, 56.0), |r| r.center());
    walk.click(search, PointerButton::Primary);
    let writing = walk.ctx.text_edit_focused();
    walk.x_key(true, Modifiers::NONE);
    walk.wheel(from, 2.0);
    let left = walk.app.transform(a).is_identity();
    walk.x_key(false, Modifiers::NONE);
    walk.check(writing && left, "an X written into the search does nothing to a plot");
    walk.click(from, PointerButton::Primary);
    walk.check(!walk.ctx.text_edit_focused(), "…and a click on a plot ends the writing");
    walk.act(Action::FitAll);
    set_controls(walk, Controls::default());
}

/// Which of x and y a view changed in.
fn changed(before: [f64; 4], after: [f64; 4]) -> [bool; 2] {
    let axis = |i: usize| {
        let span = (before[i + 1] - before[i]).abs();
        (0..2).any(|k| (before[i + k] - after[i + k]).abs() > span * 1e-6)
    };
    [axis(0), axis(2)]
}

/// What a script is called in the menus.
fn called(walk: &Walk, script: &str) -> String {
    walk.app.post.script(script).map(|s| s.name.to_string()).unwrap_or_default()
}

/// A key with what is done with the mouse, as the lists of the Controls dialog have it.
fn with(key: &'static str, does: &'static str) -> String {
    format!("{} + {}", i18n::text(key), i18n::text(does))
}

/// The gestures of the view that `controls` lists, one after the other on a series' plot.
fn view_gestures(walk: &mut Walk, key: SeriesKey, controls: &Controls) {
    let [view, _] = controls.table();
    let up = ["options-drag-view-y", "options-zoom-view-y", "options-region-y", "options-fit-y"];
    let across =
        ["options-drag-view-x", "options-zoom-view-x", "options-region-x", "options-fit-x"];
    let (up, across) = (up.map(i18n::text), across.map(i18n::text));
    walk.act(Action::FitAll);
    let whole = walk.view_of(key);
    let turn = if controls.reverse_scroll { -2.0 } else { 2.0 };
    for (n, (gesture, does)) in view.into_iter().enumerate() {
        let want = match does {
            d if up.contains(&d) => [false, true],
            d if across.contains(&d) => [true, false],
            _ => [true, true],
        };
        let m = match n % 3 {
            0 => Modifiers::NONE,
            1 => held(controls, &[Role::Vertical]),
            _ => held(controls, &[Role::Horizontal]),
        };
        // From a window that is a part of the whole in both axes.
        walk.act(Action::FitAll);
        let Some((pane, _)) = walk.drawn(key) else { continue };
        let at = |x: f32, y: f32| pane.min + pane.size() * Vec2::new(x, y);
        walk.drag_with(at(0.2, 0.2), at(0.8, 0.8), PointerButton::Secondary, Modifiers::NONE);
        let before = walk.view_of(key);
        let part = |v: [f64; 4], i: usize| (v[i + 1] - v[i]) / (before[i + 1] - before[i]);
        let close = |a: f64, b: f64| (a - b).abs() < 0.02;
        let (from, to) = (at(0.3, 0.3), at(0.55, 0.8));
        let (after, right) = match n / 3 {
            0 => {
                walk.drag_with(from, to, PointerButton::Primary, m);
                // As far as the pointer, and no narrower.
                let v = walk.view_of(key);
                let by = |i: usize| (v[i] - before[i]) / (before[i + 1] - before[i]);
                let ok = (!want[0] || close(by(0), -0.25)) && (!want[1] || close(by(2), 0.5));
                (v, ok && close(part(v, 0), 1.0) && close(part(v, 2), 1.0))
            }
            1 => {
                walk.wheel_with(at(0.5, 0.5), turn, m);
                let v = walk.view_of(key);
                let zoomed = |i: usize| !want[i / 2] || close(part(v, i), 0.64);
                (v, zoomed(0) && zoomed(2))
            }
            2 => {
                walk.drag_with(from, to, PointerButton::Secondary, m);
                let v = walk.view_of(key);
                let ok =
                    (!want[0] || close(part(v, 0), 0.25)) && (!want[1] || close(part(v, 2), 0.5));
                (v, ok)
            }
            _ => {
                let points = walk.points_in(key, before);
                walk.double_click_with(at(0.5, 0.5), m);
                let v = walk.view_of(key);
                // Everything, or along one axis the points there were in view: time from the
                // first of them to the last, the values with a little air around them.
                let right = match (points, want) {
                    (_, [true, true]) => changed(whole, v) == [false, false],
                    (Some([a, b, ..]), [true, false]) => {
                        changed([a, b, before[2], before[3]], v) == [false, false]
                    }
                    (Some([.., lo, hi]), [false, true]) => {
                        let air = (hi - lo) * 0.05;
                        let to = [before[0], before[1], lo - air, hi + air];
                        changed(to, v) == [false, false]
                    }
                    _ => false,
                };
                (v, right)
            }
        };
        let got = changed(before, after);
        walk.check(
            got == want && right && walk.views_agree(),
            &format!("{gesture}: {does} (x, y changed: {got:?})"),
        );
    }
    walk.act(Action::FitAll);
}

/// Move a series' plot with the transform modifier by its line, along `axes`, and check that
/// the line as drawn went with the pointer, to a pixel, and nothing else changed.
fn moved_by_hand(walk: &mut Walk, key: SeriesKey, what: &str, axes: Axes) {
    let c = walk.app.settings.controls;
    walk.act(Action::FitAll);
    let Some((pane, line)) = walk.drawn(key) else {
        walk.check(false, &format!("{what} is drawn"));
        return;
    };
    // A point of the line with room around it, as near the middle as there is.
    let from = line
        .iter()
        .copied()
        .filter(|p| pane.shrink(8.0).contains(*p))
        .min_by(|a, b| a.distance(pane.center()).total_cmp(&b.distance(pane.center())));
    let Some(from) = from else {
        walk.check(false, &format!("{what} has a point to take hold of"));
        return;
    };
    let way = |p: f32, middle: f32, by: f32| if p < middle { by } else { -by };
    let d = Vec2::new(way(from.x, pane.center().x, 43.0), way(from.y, pane.center().y, 17.0));
    let keys = held(
        &c,
        match axes {
            Axes::Both => &[Role::Transform][..],
            Axes::Y => &[Role::Vertical, Role::Transform],
            Axes::X => &[Role::Horizontal, Role::Transform],
        },
    );
    let (view, t) = (walk.view_of(key), walk.app.transform(key));
    let x = c.transform == Key::X;
    if x {
        walk.x_key(true, keys);
    }
    walk.drag_with(from, from + d, PointerButton::Primary, keys);
    if x {
        walk.x_key(false, Modifiers::NONE);
    }
    let now = walk.app.transform(key);
    let went = Vec2::new(if axes.x() { d.x } else { 0.0 }, if axes.y() { d.y } else { 0.0 });
    let after = walk.drawn(key).map(|(_, l)| l).unwrap_or_default();
    let off = line
        .iter()
        .map(|p| *p + went)
        .filter(|p| pane.shrink(2.0).contains(*p))
        .map(|p| {
            after
                .windows(2)
                .map(|w| crate::figure::off_segment(p.to_vec2(), w[0].to_vec2(), w[1].to_vec2()))
                .fold(f32::MAX, f32::min)
        })
        .fold(0.0, f32::max);
    walk.check(
        off < 1.0
            && now.scale == t.scale
            && (now.shift != t.shift) == axes.x()
            && (now.offset != t.offset) == axes.y()
            && changed(view, walk.view_of(key)) == [false, false],
        &format!(
            "{what} moved by {went:?} goes with the pointer, {off:.2} px off: {t:?} -> {now:?}"
        ),
    );
    walk.check(
        walk.app.selection == Selection::Series(key),
        "…and is the one the right panel shows",
    );
    walk.act(Action::SetTransform(key, t));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walk_in(lang: Lang) {
        // Tests run in the crate's folder.
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        assert_eq!(run_in(&root.join(default_dir()), lang), 0);
    }

    #[test]
    fn the_viewer_walks_through_every_feature() {
        walk_in(Lang::ENGLISH);
    }

    #[test]
    fn the_viewer_walks_through_every_feature_in_german() {
        walk_in(Lang::GERMAN);
    }
}
