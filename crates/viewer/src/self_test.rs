//! `multi-viewer --self-test`: the viewer driven headless through egui, as a user would,
//! on the test files. Every check prints a line; the exit status counts the failures.
//!
//! It opens one file of each format, plots series whose time bases differ, and checks what
//! UI.md asks of the plot pane: that every plot's time axis spans the same pixels and the
//! overview lines up with them, that zooming one plot zooms all, that plots group and
//! ungroup by dragging, that a group's modes are plotcore's, that the right panel's shift,
//! offset and scale reach the plot, that an unclear time can be set, and that a DBC file
//! decodes a CAN log into series that plot.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{Event, Modifiers, MouseWheelUnit, PointerButton, Pos2, RawInput, Rect, Vec2};
use tsmodel::{TimeKind, TimeOverride};

use crate::app::{Action, App, Selection, SeriesData, Transform};
use crate::files::{DbcSource, FileId, SeriesKey, Status};
use crate::layout::{Dragged, GroupMode};
use crate::pane::rows_of;
use crate::settings::{LineMode, Theme};
use crate::tree::Row;

pub fn default_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated")
}

const SIZE: Vec2 = Vec2::new(1500.0, 900.0);

struct Walk {
    ctx: egui::Context,
    app: App,
    failed: usize,
}

impl Walk {
    fn frame(&mut self, events: Vec<Event>) {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)),
            events,
            ..RawInput::default()
        };
        let pointer = self.ctx.input(|i| i.pointer.latest_pos());
        self.app.wheel_zooms_time(&mut input, pointer);
        let app = &mut self.app;
        let output = self.ctx.run_ui(input, |ui| app.draw(ui));
        output.drop_without_applying_deltas();
    }

    fn idle(&self) -> bool {
        self.app.jobs.busy() == 0
            && self
                .app
                .files
                .iter()
                .all(|f| !matches!(f.status, Status::Opening | Status::Loading) && !f.dbc_busy)
            && !self.app.data.values().any(|d| matches!(d, SeriesData::Loading))
            && !self.app.pane.building()
    }

    /// Frames until every job has reported, then a few more for the layout to settle. The
    /// first frame applies what was asked; the plots see it in the next.
    fn settle(&mut self) {
        let start = Instant::now();
        self.frame(vec![]);
        loop {
            self.frame(vec![]);
            if self.idle() {
                break;
            }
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

    fn check(&mut self, ok: bool, what: &str) {
        println!("{}{what}", if ok { "  ok    " } else { "  FAIL  " });
        self.failed += usize::from(!ok);
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        let button = |pressed, pos| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(from)]);
        self.frame(vec![button(true, from)]);
        for k in 1..=6 {
            let t = k as f32 / 6.0;
            self.frame(vec![Event::PointerMoved(from + (to - from) * t)]);
        }
        self.frame(vec![button(false, to)]);
        self.frame(vec![Event::PointerMoved(to + Vec2::new(0.0, 1.0))]);
        self.settle();
    }

    fn wheel(&mut self, at: Pos2, notches: f32) {
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: Vec2::new(0.0, notches),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Modifiers::NONE,
        }]);
        self.settle();
    }

    fn double_click(&mut self, at: Pos2) {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
        self.settle();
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

pub fn run(dir: &Path) -> usize {
    println!("multi-viewer self-test, data from {}", dir.display());
    let ctx = egui::Context::default();
    // A character no font can draw would show as a box: fail on it instead.
    ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Panic);
    let mut walk = Walk { ctx, app: App::new(), failed: 0 };
    walk.frame(vec![]);

    // --- opening ----------------------------------------------------------------------
    let names = [
        "rpc3/int16_sine_ramp.rsp",
        "mdf/v410_numeric.mf4",
        "parquet/pandas_wide_snappy.parquet",
        "parquet/pyarrow_types.parquet",
        "mdf/can_bus_logging.mf4",
        "rpc3/many_channels.rsp",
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
    let [rpc, mdf, wide, types, can, many] = ids[..] else { unreachable!() };
    let file_rows = walk.app.tree.rows.iter().filter(|r| matches!(r, Row::File { .. })).count();
    walk.check(file_rows == names.len(), "the tree lists every file");

    // --- search -------------------------------------------------------------------------
    let some = walk.series(rpc, 0).expect("an RPC III channel");
    let name = walk.app.info(some).unwrap().name.clone();
    let middle: String = name.chars().skip(1).take(3).collect();
    walk.app.tree.search =
        format!("{}*{}", &middle[..middle.len().min(2)], name.chars().last().unwrap());
    walk.settle();
    let hit =
        walk.app.tree.rows.iter().any(
            |r| matches!(r, Row::Series { key, hits, .. } if *key == some && !hits.is_empty()),
        );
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
    walk.wheel(pane0.center(), 3.0);
    let x = walk.app.pane.x_view.unwrap();
    let w = whole.unwrap();
    walk.check(x[1] - x[0] < (w[1] - w[0]) * 0.9, "the wheel over a plot zooms time");
    walk.check(walk.views_agree(), "…and every other plot follows");
    walk.check(walk.aligned().is_ok(), "…and the time axes still line up");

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
    let ext = walk.app.pane.figure(row).unwrap().line_extent(line).unwrap();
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
    if let Some((dbc_name, bytes)) = embedded {
        let before = walk.app.dataset(can).unwrap().series.len();
        walk.act(Action::ApplyDbc(can, dbc_name, DbcSource::Bytes(bytes)));
        let after = walk.app.dataset(can).unwrap().series.len();
        walk.check(after > before, &format!("the DBC adds {} decoded series", after - before));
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
    let header = g.items[0].header.right_center() - Vec2::new(60.0, 0.0);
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
    let other = plotcore::palette_names().into_iter().find(|n| n != "safe").unwrap();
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

    // --- a long series ------------------------------------------------------------------
    // Its lines take longer to make than a frame should: they are made on another thread,
    // the figure shown as it was meanwhile, and made again when the series changes.
    long_series(&mut walk);

    // --- closing ------------------------------------------------------------------------
    walk.act(Action::CloseFile(many));
    walk.check(
        walk.app.pane.model.is_empty() && walk.app.file(many).is_none(),
        "closing a file removes its plots",
    );

    println!("{} failed", walk.failed);
    walk.failed
}

fn long_series(walk: &mut Walk) {
    let n = 1_500_000;
    let ramp: Vec<f64> = (0..n).map(|i| (i % 1000) as f64 / 100.0).collect();
    let chans = [rpc3::writer::WriteChannel { name: "long", unit: "V", data: &ramp }];
    let o = rpc3::writer::WriteOptions { delta_t: 0.001, ..Default::default() };
    let dir = std::env::temp_dir().join(format!("multi-viewer-self-test-{}", std::process::id()));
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
        Some((f.line_length(line), f.line_extent(line).ok()?))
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
    walk.act(Action::CloseFile(id));
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_viewer_walks_through_every_feature() {
        assert_eq!(super::run(&super::default_dir()), 0);
    }
}
