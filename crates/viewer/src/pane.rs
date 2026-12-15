//! The plot pane: a vertical stack of plots and groups of plots, each a plotcore figure,
//! all on one time axis, with an overview of the whole time range beneath them.
//!
//! The stack is made of rows, each one figure: a plot of one series, a group drawn in one
//! figure (one y axis, or a y axis for each series), or one plot of a group whose series are
//! drawn apart. A header of chips names what each plot or group shows; a line between two
//! rows can be dragged to give one of them room from the other. Each plot or group has its
//! Plot Options (the settings icon, or a right click on a plot or its chip): marks, and a straight line or a
//! staircase, series by series (see [`crate::style`]).
//!
//! Three things hold the stack together:
//!
//! - **One x view.** Whatever moves the time axis of one figure -- a drag, the wheel, a band,
//!   a double click, the overview -- becomes the view of every figure. A figure that is told
//!   a new x fits its y to what is in it (plotcore's `set_x_view`) when Auto Fit Other is on,
//!   and keeps its y when it is off. The figure under the pointer never fits its y: a zoom
//!   there changes only what the user asked it to.
//! - **One pane width.** plotcore measures each figure's left gutter from its own y numbers,
//!   so figures laid out in the same rectangle would not share an x pixel for a time. Each
//!   frame, every figure is placed so that its pane starts at the widest left gutter and ends
//!   at the widest right one, measured from the scenes of the frame before. The overview's
//!   track spans exactly that pane, so it lines up with every time axis.
//! - **Whole plots only.** A figure takes egui's pointer events wherever its rectangle is,
//!   even where a scroll area hides it, so the stack never shows part of a plot: when the
//!   plots do not fit, it pages through them, a plot (or a group) at a time.
//!
//! A plot keeps plotcore's colours but for its ground, which is the ground it is on: the
//! panel's, or the tile of its group.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use egui::layers::ShapeIdx;
use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, Id, LayerId, Order, Pos2, Rect, Sense,
    Stroke, StrokeKind, Ui, UiBuilder, Vec2,
};
use plotcore::Figure;
use plotcore_egui::{PlotView, Strokes};
use tsmodel::TimeData;

use crate::app::{Action, App, Selection, SeriesData, Transform};
use crate::carbon::{self, Icon};
use crate::chrome;
use crate::files::{FileId, Prepared, SeriesKey};
use crate::layout::{Dragged, GroupMode, Item, ItemId, Pane, Target};
use crate::settings::LineMode;
use crate::style::{self, Interp, Marks};
use crate::text;

/// The chips above a plot or a group.
const HEADER_H: f32 = 22.0;
/// The grip right of a plot.
const HANDLE_W: f32 = 12.0;
/// Between two plots or groups: the line that resizes them.
const SEP: f32 = 6.0;
/// Between the plots of a group drawn apart.
const ROW_GAP: f32 = 5.0;
/// A group's lines at its top and its bottom.
const GROUP_EDGE: f32 = 3.0;
/// The overview: one line, the track and its times.
const OVERVIEW_H: f32 = 24.0;
const SCROLL_W: f32 = 10.0;
/// plotcore's gutter right of a pane (its `s9`, 24 by default): the handle sits close.
const RIGHT_GUTTER: f32 = 14.0;
/// What a figure's gutters are taken to be before it has drawn.
const GUTTERS: [f32; 2] = [56.0, RIGHT_GUTTER];
/// The least a figure is given: room for some data and its x numbers.
const ROW_MIN: f32 = 72.0;
const SHARED_ROW_MIN: f32 = 104.0;
/// A grab on a line between rows reaches this far into a header below it; it stays off the
/// figures, which take a press for themselves wherever their rectangle is.
const DIVIDER_REACH: f32 = 4.0;

/// A plot, group or series being dragged.
#[derive(Clone, Debug)]
pub struct Drag {
    pub what: Dragged,
    pub label: String,
    pub colour: Option<Color32>,
}

/// One figure of the stack: an item's only one (`member` none), or one plot of a group
/// drawn apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RowId {
    pub item: ItemId,
    pub member: Option<SeriesKey>,
}

/// Where everything was drawn last frame: for the drop targets, the wheel, and the tests.
#[derive(Clone, Debug)]
pub struct Geometry {
    pub stack: Rect,
    pub items: Vec<ItemRects>,
    /// The pane every figure's time axis spans, left and right, in window coordinates.
    pub pane_x: Option<[f32; 2]>,
    /// The overview's track.
    pub track: Rect,
    /// Items not shown because the stack is paged.
    pub hidden: usize,
}

impl Default for Geometry {
    fn default() -> Self {
        Geometry {
            stack: Rect::NOTHING,
            items: Vec::new(),
            pane_x: None,
            track: Rect::NOTHING,
            hidden: 0,
        }
    }
}

impl Geometry {
    /// Every figure shown, top to bottom.
    pub fn rows(&self) -> impl Iterator<Item = &RowRects> {
        self.items.iter().flat_map(|i| i.rows.iter())
    }
}

/// A plot or group as drawn.
#[derive(Clone, Debug)]
pub struct ItemRects {
    pub id: ItemId,
    /// All of it: its header, its figures and its handle.
    pub rect: Rect,
    pub header: Rect,
    /// The ⚙ that opens its Plot Options.
    pub options: Rect,
    pub handle: Rect,
    /// The chip of each series named in the header.
    pub chips: Vec<(SeriesKey, Rect)>,
    pub rows: Vec<RowRects>,
}

/// A figure as drawn.
#[derive(Clone, Debug)]
pub struct RowRects {
    pub id: RowId,
    /// Where the figure may go before it is moved to line its pane up with the others.
    pub column: Rect,
    pub figure: Rect,
    /// plotcore's pane inside the figure, as it drew it, in window coordinates.
    pub pane: Option<Rect>,
}

struct Fig {
    view: PlotView,
    built: Option<Built>,
    lines: Vec<(SeriesKey, i32)>,
    gutters: Option<[f32; 2]>,
    fit: Option<[f64; 2]>,
    dark: Option<bool>,
    drawing: Option<LineMode>,
    /// The colour each line was given.
    colours: Vec<Option<plotcore::Rgba>>,
    /// The series whose samples were marked last frame, and how many marks each had.
    marked: HashMap<SeriesKey, usize>,
}

/// What a figure's lines were made from; when it differs, the lines are made again. Their
/// colours are not in it: a colour is set on a line as it is.
#[derive(Clone, Debug, PartialEq)]
struct Built {
    /// Each series, its samples, its transform and unit conversion, and whether it is a
    /// staircase.
    members: Vec<(SeriesKey, usize, [u64; 4], bool)>,
    /// Several series in one figure, and how.
    shared: Option<GroupMode>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    Window,
    Left,
    Right,
}

/// A drag on the overview: what was grabbed, the view then, and where the pointer was.
#[derive(Clone, Copy, Debug)]
struct OverviewGrab {
    grab: Grab,
    view: [f64; 2],
    x: f32,
}

#[derive(Default)]
pub struct PaneState {
    pub model: Pane,
    figs: HashMap<RowId, Fig>,
    /// Each row's share of the height, as the lines between rows were dragged.
    weights: HashMap<RowId, f32>,
    /// The time window every figure shows.
    pub x_view: Option<[f64; 2]>,
    /// The whole time range of everything plotted.
    pub extent: Option<[f64; 2]>,
    /// The view is the whole range, and grows with it.
    pub x_follow: bool,
    /// Files placed on the time axis by their recording start rather than each from 0.
    pub align_starts: bool,
    /// The first item shown when the stack is paged.
    pub first: usize,
    pub drag: Option<Drag>,
    pub target: Option<Target>,
    pub last: Geometry,
    /// An item to page into view: one just plotted, or the selected series'.
    pub reveal: Option<ItemId>,
    grab: Option<OverviewGrab>,
    /// Figures whose lines are to be made again, left for a later frame or being made.
    waiting: usize,
    makers: Makers,
}

impl PaneState {
    /// Whether figures still wait for their lines: series that arrived together are taken in
    /// over several frames.
    pub fn building(&self) -> bool {
        self.waiting > 0
    }
}

/// Show the time window `x` in a figure: its y fitted to what the window holds, or, with
/// `keep_y`, left as it is.
fn show_x(figure: &mut Figure, [a, b]: [f64; 2], keep_y: bool) {
    if keep_y {
        let v = figure.view();
        let _ = figure.set_view(a, b, v[2], v[3]);
    } else {
        let _ = figure.set_x_view(a, b);
    }
}

/// Whether a figure made again draws the series it drew before: then it can keep its y.
fn same_series(before: &[(SeriesKey, i32)], now: &[(SeriesKey, i32)]) -> bool {
    !before.is_empty()
        && before.len() == now.len()
        && before.iter().zip(now).all(|((a, _), (b, _))| a == b)
}

fn close(a: f64, b: f64, span: f64) -> bool {
    (a - b).abs() <= 1e-9 * span.abs().max(f64::MIN_POSITIVE) + f64::EPSILON * a.abs().max(b.abs())
}

fn same_window(a: [f64; 2], b: [f64; 2]) -> bool {
    let span = (a[1] - a[0]).abs().max((b[1] - b[0]).abs());
    close(a[0], b[0], span) && close(a[1], b[1], span)
}

/// The figures an item is drawn as.
pub fn rows_of(item: &Item) -> Vec<RowId> {
    if item.is_group() && item.mode == GroupMode::Separate {
        item.members.iter().map(|&k| RowId { item: item.id, member: Some(k) }).collect()
    } else {
        vec![RowId { item: item.id, member: None }]
    }
}

/// The series a row draws.
fn row_members(item: &Item, row: RowId) -> Vec<SeriesKey> {
    match row.member {
        Some(k) => vec![k],
        None => item.members.clone(),
    }
}

/// Several series in one figure: how they share it.
fn row_shared(item: &Item, row: RowId) -> Option<GroupMode> {
    (row.member.is_none() && item.is_group()).then_some(item.mode)
}

/// The least height of a row's figure, and its share of what is left when none was dragged.
fn row_size(item: &Item, row: RowId) -> (f32, f32) {
    match row_shared(item, row) {
        Some(_) => (SHARED_ROW_MIN, 1.4),
        None => (ROW_MIN, 1.0),
    }
}

/// The height an item takes besides its figures: its header, a group's lines.
fn item_chrome(item: &Item, rows: usize) -> f32 {
    let edges = if item.is_group() { 2.0 * GROUP_EDGE } else { 0.0 };
    HEADER_H + edges + ROW_GAP * rows.saturating_sub(1) as f32
}

/// The least height of an item.
fn item_min(item: &Item) -> f32 {
    let rows = rows_of(item);
    item_chrome(item, rows.len()) + rows.iter().map(|&r| row_size(item, r).0).sum::<f32>()
}

/// Share `total` out by weight, giving none less than its least; when even the least do
/// not fit, each gets its least, shrunk alike.
fn distribute(total: f32, rows: &[(f32, f32)]) -> Vec<f32> {
    let least: f32 = rows.iter().map(|r| r.0).sum();
    if total <= least {
        let k = if least > 0.0 { (total / least).max(0.0) } else { 0.0 };
        return rows.iter().map(|r| r.0 * k).collect();
    }
    let mut h = vec![0.0; rows.len()];
    let mut fixed = vec![false; rows.len()];
    loop {
        let left = total
            - rows
                .iter()
                .zip(&h)
                .zip(&fixed)
                .filter(|(_, f)| **f)
                .map(|((_, h), _)| h)
                .sum::<f32>();
        let weights: f32 =
            rows.iter().zip(&fixed).filter(|(_, f)| !**f).map(|(r, _)| r.1.max(1e-3)).sum();
        let mut again = false;
        for (i, r) in rows.iter().enumerate() {
            if fixed[i] {
                continue;
            }
            h[i] = left * r.1.max(1e-3) / weights.max(1e-6);
            if h[i] < r.0 {
                h[i] = r.0;
                fixed[i] = true;
                again = true;
            }
        }
        if !again {
            return h;
        }
    }
}

impl PaneState {
    pub fn start_drag(&mut self, what: Dragged, label: String, colour: Option<Color32>) {
        self.drag = Some(Drag { what, label, colour });
        self.target = None;
    }

    /// Whether a point is over a figure: the wheel there zooms time.
    pub fn over_plot(&self, p: Pos2) -> bool {
        self.last.rows().any(|r| r.figure.contains(p))
    }

    /// Every figure back to the whole range.
    pub fn fit_all(&mut self) {
        self.x_view = self.extent;
        self.x_follow = true;
        for fig in self.figs.values_mut() {
            let _ = fig.view.figure.reset_view();
        }
    }

    /// The figure of a row, for tests.
    pub fn figure(&self, row: RowId) -> Option<&Figure> {
        self.figs.get(&row).map(|f| &f.view.figure)
    }

    /// The figure an item draws its series in, when it draws them in one.
    pub fn item_figure(&self, id: ItemId) -> Option<&Figure> {
        self.figure(RowId { item: id, member: None })
    }

    /// The plotcore line of a plotted series, and the row it is in.
    pub fn line_of(&self, key: SeriesKey) -> Option<(RowId, i32)> {
        self.figs.iter().find_map(|(id, f)| {
            f.lines.iter().find(|(k, _)| *k == key).map(|(_, line)| (*id, *line))
        })
    }

    /// How many of a plotted series' samples were marked in the last frame; None when they
    /// were not.
    pub fn marks_of(&self, key: SeriesKey) -> Option<usize> {
        self.figs.values().find_map(|f| f.marked.get(&key).copied())
    }

    pub fn scene(&self, row: RowId) -> Option<&plotcore::Scene> {
        self.figs.get(&row).and_then(|f| f.view.last_scene())
    }

    /// How the strokes are painted and the lines drawn, for tests.
    pub fn drawing_of(&self, row: RowId) -> Option<(Strokes, String)> {
        self.figs
            .get(&row)
            .map(|f| (f.view.strokes, f.view.figure.get_text("drawing").unwrap_or_default()))
    }

    fn weight(&self, item: &Item, row: RowId) -> f32 {
        self.weights.get(&row).copied().unwrap_or_else(|| row_size(item, row).1)
    }
}

/// The whole x range of what is plotted, shifts included.
fn extent(app: &App, model: &Pane, offsets: &HashMap<FileId, f64>) -> Option<[f64; 2]> {
    let mut out: Option<[f64; 2]> = None;
    for key in model.plotted() {
        let Some(SeriesData::Ready(p)) = app.data.get(&key) else { continue };
        let Some([a, b]) = p.x_range else { continue };
        let shift = app.transform(key).shift + offsets.get(&key.file).copied().unwrap_or(0.0);
        let (a, b) = (a + shift, b + shift);
        out = Some(match out {
            None => [a, b],
            Some([lo, hi]) => [lo.min(a), hi.max(b)],
        });
    }
    // A single instant still needs a window.
    out.map(|[a, b]| if a < b { [a, b] } else { [a - 0.5, b + 0.5] })
}

fn signature(
    app: &App,
    members: &[SeriesKey],
    shared: Option<GroupMode>,
    offsets: &HashMap<FileId, f64>,
) -> Built {
    let members = members
        .iter()
        .map(|&key| {
            let data = match app.data.get(&key) {
                Some(SeriesData::Ready(p)) => std::sync::Arc::as_ptr(p) as usize,
                Some(SeriesData::Loading) => 1,
                _ => 0,
            };
            let t = app.transform(key);
            let shift = t.shift + offsets.get(&key.file).copied().unwrap_or(0.0);
            let stairs = app.style(key).line == Interp::Staircase;
            let factor = app.conversion(key).map_or(1.0, |c| c.factor);
            (
                key,
                data,
                [shift.to_bits(), t.offset.to_bits(), t.scale.to_bits(), factor.to_bits()],
                stairs,
            )
        })
        .collect();
    Built { members, shared }
}

/// About what making a figure's lines takes, in nanoseconds: plotcore folds a line into its
/// pyramid at some 7 ns a sample and takes an explicit x at some 1.5 ns a sample (measured,
/// release build); a transformed or shifted copy costs a little more. A staircase is twice
/// the points, its x read through a reader.
fn build_cost(app: &App, members: &[SeriesKey]) -> u64 {
    members
        .iter()
        .map(|k| match app.data.get(k) {
            Some(SeriesData::Ready(p)) => {
                let n = p.len() as u64;
                // Samples that are not f64 are made so first.
                let convert = if p.is_f64() { 0 } else { n };
                if app.style(*k).line == Interp::Staircase {
                    return 16 * n + 6 * n + convert;
                }
                let x = if matches!(p.time, TimeData::Explicit(_)) { 2 * n } else { 0 };
                let copied = !app.transform(*k).is_identity()
                    || app.conversion(*k).is_some_and(|c| c.factor != 1.0);
                let copy = if copied { n } else { 0 };
                8 * n + x + copy + convert
            }
            _ => 0,
        })
        .sum()
}

/// How long one frame may spend making lines, beyond the first figure it makes (which it
/// always does): series that arrive together are taken in over several frames rather than
/// in one that stalls.
const BUILD_BUDGET_NS: u64 = 12_000_000;

/// A figure as every row's starts.
fn base_figure() -> Figure {
    let mut figure = Figure::new();
    // The header names the series; the right panel moves and scales them.
    let _ = figure.set_bool("legend", false);
    let _ = figure.set_bool("lineGestures", false);
    let _ = figure.set_style("s9", f64::from(RIGHT_GUTTER));
    figure
}

fn new_fig(label: &str) -> Fig {
    Fig {
        view: PlotView::new(base_figure()).with_label(label),
        built: None,
        lines: Vec::new(),
        gutters: None,
        fit: None,
        dark: None,
        drawing: None,
        colours: Vec::new(),
        marked: HashMap::new(),
    }
}

/// plotcore (at the rev pinned) folds a line's whole-line summary at one bucket a pane column
/// but makes a closer look only at two: a line against a time base of its own that is longer
/// than its pane has columns, but not twice as long, is drawn from a summary of two samples a
/// bucket however far it is zoomed in -- every other sample at its neighbour's x, the marks
/// beside the line, a staircase's steps gone. A line held at least this long is past that
/// in any pane of up to 8192 columns...
pub const HELD_AT_LEAST: usize = 2 * 8192 + 1;
/// ...and one this short is drawn sample for sample in any pane wider than it.
const PAD_FROM: usize = 128;

/// How long a line of `n` points against a time base of its own is held: padded with gaps
/// past the reach of plotcore's fault when it is within it.
pub fn held_len(n: usize) -> usize {
    if n > PAD_FROM && n < HELD_AT_LEAST {
        HELD_AT_LEAST
    } else {
        n
    }
}

/// A straight line against its own time, padded with gaps after its last sample (at that
/// sample's x) up to [`held_len`].
fn add_padded(f: &mut Figure, r: &LineRecipe, x: &[f64]) -> plotcore::Result<i32> {
    let n = x.len();
    let held = held_len(n);
    let t = r.transform;
    let fac = r.factor;
    let mut y: Vec<f64> = r.prepared.y().iter().map(|&v| t.y(v) * fac).collect();
    y.resize(held, f64::NAN);
    let line = f.add_line(&y, &r.label)?;
    drop(y);
    let last = x.last().copied().unwrap_or(0.0);
    let x: Vec<f64> =
        x.iter().chain(std::iter::repeat_n(&last, held - n)).map(|v| v + r.shift).collect();
    if let Err(e) = f.set_line_time(line, Some(&x)) {
        let _ = f.remove_line(line);
        return Err(e);
    }
    Ok(line)
}

fn set_time(f: &mut Figure, line: i32, time: &TimeData, shift: f64) {
    match time {
        TimeData::Uniform { start, step, len } => {
            // An index axis costs nothing; plotcore refuses a step of 0.
            if f.set_line_index_axis(line, start + shift, *step).is_err() {
                let v: Vec<f64> = (0..*len).map(|i| start + shift + step * i as f64).collect();
                let _ = f.set_line_time(line, Some(&v));
            }
        }
        TimeData::Explicit(v) if shift == 0.0 => {
            let _ = f.set_line_time(line, Some(v));
        }
        TimeData::Explicit(v) => {
            let shifted: Vec<f64> = v.iter().map(|x| x + shift).collect();
            let _ = f.set_line_time(line, Some(&shifted));
        }
    }
}

/// What a figure's lines are made of, taken from the app so that they can be made on
/// another thread.
struct Recipe {
    lines: Vec<LineRecipe>,
    shared: Option<GroupMode>,
}

struct LineRecipe {
    key: SeriesKey,
    label: String,
    unit: String,
    prepared: Arc<Prepared>,
    transform: Transform,
    /// What to multiply values by, last, after the transform: a unit conversion. 1.0 when
    /// the series is shown in its own units.
    factor: f64,
    /// Its shift and its file's place on the time axis.
    shift: f64,
    /// Drawn as a staircase rather than straight.
    stairs: bool,
}

fn recipe(
    app: &App,
    members: &[SeriesKey],
    shared: Option<GroupMode>,
    offsets: &HashMap<FileId, f64>,
) -> Recipe {
    let lines = members
        .iter()
        .filter_map(|&key| {
            let Some(SeriesData::Ready(p)) = app.data.get(&key) else { return None };
            let info = app.info(key)?;
            let transform = app.transform(key);
            // A unit conversion replaces the file's unit with what the values become.
            let conversion = app.conversion(key);
            let unit = match &conversion {
                Some(c) => c.label.clone(),
                None => app.unit_of(key).label().to_owned(),
            };
            Some(LineRecipe {
                key,
                label: info.label(),
                unit,
                prepared: p.clone(),
                transform,
                factor: conversion.map_or(1.0, |c| c.factor),
                shift: transform.shift + offsets.get(&key.file).copied().unwrap_or(0.0),
                stairs: app.style(key).line == Interp::Staircase,
            })
        })
        .collect();
    Recipe { lines, shared }
}

/// Make a figure's lines again from its series' samples; the lines made, by series.
fn make(f: &mut Figure, recipe: &Recipe) -> Vec<(SeriesKey, i32)> {
    let _ = f.clear();
    let mut lines = Vec::new();
    let mut units: Vec<&str> = Vec::new();
    for r in &recipe.lines {
        let explicit = match &r.prepared.time {
            TimeData::Explicit(x) if held_len(x.len()) > x.len() => Some(x),
            _ => None,
        };
        let line = if r.stairs && r.prepared.len() >= 2 {
            add_stairs(f, r)
        } else if let Some(x) = explicit.filter(|x| x.len() == r.prepared.len()) {
            add_padded(f, r, &x[..])
        } else {
            let y = r.prepared.y();
            let t = r.transform;
            let line = if t.offset == 0.0 && t.scale == 1.0 && r.factor == 1.0 {
                f.add_line(&y, &r.label)
            } else {
                let fac = r.factor;
                let y: Vec<f64> = y.iter().map(|&v| t.y(v) * fac).collect();
                f.add_line(&y, &r.label)
            };
            drop(y);
            if let Ok(line) = line {
                set_time(f, line, &r.prepared.time, r.shift);
            }
            line
        };
        let Ok(line) = line else { continue };
        if recipe.shared.is_some() {
            let _ = f.set_line_text(line, "axisLabel", &r.unit);
            let _ = f.set_line_bool(line, "ownAxis", recipe.shared == Some(GroupMode::Shared));
        }
        units.push(&r.unit);
        lines.push((r.key, line));
    }
    let common = units.first().filter(|u| units.iter().all(|x| x == *u)).copied();
    let y_label = match recipe.shared {
        None | Some(GroupMode::Same) => common.unwrap_or_default(),
        _ => "",
    };
    let _ = f.set_text("yLabel", y_label);
    lines
}

/// What a staircase's y is appended in: it is made in pieces, never whole beside the samples.
const STAIR_PIECE: usize = 1 << 16;

/// A line of `r`'s samples as a staircase: each value held from its sample to the next
/// sample's x, then a step to the next value -- 2n - 1 points, point k at the x of sample
/// (k + 1) / 2 and the value of sample k / 2. An invalid sample leaves a gap until the next.
/// Its x is read through a reader from the samples' own time, so no copy of it is made here;
/// a short one is padded with gaps up to [`held_len`].
fn add_stairs(f: &mut Figure, r: &LineRecipe) -> plotcore::Result<i32> {
    let y = r.prepared.y();
    let n = y.len();
    let count = 2 * n - 1;
    let held = held_len(count);
    let line = f.begin_line(held, &r.label)?;
    let mut fill = || -> plotcore::Result<()> {
        let t = r.transform;
        let fac = r.factor;
        let mut piece = Vec::with_capacity(STAIR_PIECE.min(count) + 1);
        for (i, &v) in y.iter().enumerate() {
            let v = t.y(v) * fac;
            piece.push(v);
            if i + 1 < n {
                piece.push(v);
            }
            if piece.len() >= STAIR_PIECE {
                f.append_line(line, &piece)?;
                piece.clear();
            }
        }
        if !piece.is_empty() {
            f.append_line(line, &piece)?;
        }
        if held > count {
            f.append_line(line, &vec![f64::NAN; held - count])?;
        }
        f.finish_line(line)?;
        let samples = r.prepared.clone();
        let shift = r.shift;
        let x = move |start: i64, out: &mut [f64]| {
            let Ok(start) = usize::try_from(start) else { return false };
            if start + out.len() > held {
                return false;
            }
            for (j, x) in out.iter_mut().enumerate() {
                // The padding after the last sample stays at its x.
                *x = samples.x_at((start + j).min(count - 1).div_ceil(2)) + shift;
            }
            true
        };
        f.set_line_time_reader(line, held, Some(Box::new(x)))
    };
    let filled = fill();
    drop(y);
    match filled {
        Ok(()) => Ok(line),
        Err(e) => {
            let _ = f.remove_line(line);
            Err(e)
        }
    }
}

/// A figure made on another thread: its lines, and what they were made from.
struct Made {
    row: RowId,
    built: Built,
    figure: Figure,
    lines: Vec<(SeriesKey, i32)>,
    look: Look,
}

/// How a figure is to look, given to one made on another thread so that it is ready to be
/// shown: a figure's first view of lines of millions of samples costs milliseconds too.
#[derive(Clone, Copy, PartialEq)]
struct Look {
    dark: bool,
    drawing: LineMode,
    fit: Option<[f64; 2]>,
    x_view: Option<[f64; 2]>,
    /// The size it was last shown at, and the pixels per point.
    size: Option<(Vec2, f32)>,
}

impl Look {
    fn apply(&self, f: &mut Figure) {
        let _ = f.set_bool("dark", self.dark);
        let _ = f.set_text("drawing", self.drawing.name());
        let [lo, hi] = self.fit.unwrap_or([f64::NAN, f64::NAN]);
        let _ = f.set_number("fitXLow", lo);
        let _ = f.set_number("fitXHigh", hi);
        match self.x_view {
            Some([a, b]) => {
                let _ = f.set_x_view(a, b);
            }
            None => {
                let _ = f.reset_view();
            }
        }
        if let Some((size, ppp)) = self.size {
            let _ = f.set_size(f64::from(size.x), f64::from(size.y), f64::from(ppp));
            let _ = f.scene();
        }
    }
}

/// Figures made on other threads: those whose lines take longer than a frame should.
struct Makers {
    tx: Sender<Made>,
    rx: Receiver<Made>,
    /// Rows a figure is being made for; one at a time each.
    running: HashSet<RowId>,
}

impl Default for Makers {
    fn default() -> Makers {
        let (tx, rx) = channel();
        Makers { tx, rx, running: HashSet::new() }
    }
}

/// Lines that take longer than this to make are made on another thread, the figure shown
/// as it was until they are there; shorter ones in the frame, under [`BUILD_BUDGET_NS`].
const INLINE_NS: u64 = 6_000_000;

pub fn show(ui: &mut Ui, app: &mut App) {
    let mut pane = std::mem::take(&mut app.pane);
    let mut acts = Vec::new();
    pane.frame(ui, app, &mut acts);
    app.pane = pane;
    for a in acts {
        app.act(a);
    }
}

/// The colours of the stack, Carbon's: a plot alone on the panel's ground, a group a tile
/// on `layer-01` with its plots on it, a subtle line between them.
struct Ink {
    ground: Color32,
    group: Color32,
    divider: Color32,
}

impl Ink {
    fn of(ui: &Ui) -> Ink {
        let t = carbon::of(ui);
        Ink { ground: t.background, group: t.layer_01, divider: t.border_subtle_00 }
    }
}

/// plotcore paints a figure's ground first, black or white, across the figure; painted over
/// in `behind`, the figure sits on what it is on. Only that rectangle is changed: the lines,
/// the grid and the text keep plotcore's colours.
fn reground(
    ui: &Ui,
    layer: LayerId,
    from: ShapeIdx,
    figure: Rect,
    ground: Color32,
    behind: Color32,
) {
    ui.ctx().graphics_mut(|g| {
        let list = g.entry(layer);
        let end = list.next_idx().0;
        // The ground is the first shape; a few more are looked at, should anything ever come
        // before it.
        for i in from.0..end.min(from.0 + 4) {
            let mut found = false;
            list.mutate_shape(ShapeIdx(i), |c| {
                if let egui::Shape::Rect(r) = &mut c.shape {
                    let whole = (r.rect.size() - figure.size()).length() < 1.0;
                    if r.fill == ground && whole {
                        r.fill = behind;
                        found = true;
                    }
                }
            });
            if found {
                break;
            }
        }
    });
}

impl PaneState {
    fn frame(&mut self, ui: &mut Ui, app: &App, acts: &mut Vec<Action>) {
        let full = ui.available_rect_before_wrap();
        ui.allocate_rect(full, Sense::hover());
        let offsets = app.file_offsets(self.align_starts);

        // The time range, and the view when it follows it.
        self.extent = extent(app, &self.model, &offsets);
        if self.model.is_empty() {
            self.x_view = None;
            self.x_follow = true;
        } else if (self.x_view.is_none() || self.x_follow) && self.extent.is_some() {
            self.x_view = self.extent;
            self.x_follow = true;
        }

        // A figure for every row, its lines as its series are.
        let dark = ui.visuals().dark_mode;
        let strokes = if app.settings.antialias { Strokes::Feathered } else { Strokes::Triangles };
        let rows: Vec<(usize, RowId)> = self
            .model
            .items
            .iter()
            .enumerate()
            .flat_map(|(i, item)| rows_of(item).into_iter().map(move |r| (i, r)))
            .collect();
        let gone: Vec<Fig> = self
            .figs
            .extract_if(|id, _| !rows.iter().any(|(_, r)| r == id))
            .map(|(_, f)| f)
            .collect();
        if !gone.is_empty() {
            crate::app::let_go(gone);
        }
        self.weights.retain(|id, _| rows.iter().any(|(_, r)| r == id));
        // The figure under the pointer, as laid out last frame: it never fits its y.
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let under = pointer.and_then(|p| self.last.rows().find(|r| r.figure.contains(p)));
        let under = under.map(|r| r.id);
        let auto_fit = app.settings.auto_fit_other;
        // A figure made again of the series it drew keeps its y where it would not fit it to
        // a new x; one that draws other series now is fitted to them.
        let keeps_y = |row: RowId, before: &[(SeriesKey, i32)], now: &[(SeriesKey, i32)]| {
            (under == Some(row) || !auto_fit) && same_series(before, now)
        };
        // Figures made on other threads take the place of those shown. One whose series
        // changed meanwhile is shown all the same, and made again from there.
        while let Ok(made) = self.makers.rx.try_recv() {
            self.makers.running.remove(&made.row);
            let Some(fig) = self.figs.get_mut(&made.row) else { continue };
            let kept = keeps_y(made.row, &fig.lines, &made.lines).then(|| fig.view.figure.view());
            // A view of its own: the old one's memory of what it painted is of the old figure.
            let old = std::mem::replace(&mut fig.view, PlotView::new(made.figure));
            crate::app::let_go(old);
            fig.lines = made.lines;
            fig.built = Some(made.built);
            fig.colours.clear();
            // As it was made to look; the rows below set what changed since.
            fig.dark = Some(made.look.dark);
            fig.drawing = Some(made.look.drawing);
            fig.fit = made.look.fit;
            if let (Some([a, b]), Some(v)) = (self.x_view, kept) {
                let _ = fig.view.figure.set_view(a, b, v[2], v[3]);
            } else if let Some([a, b]) = self.x_view.filter(|&x| made.look.x_view != Some(x)) {
                let _ = fig.view.figure.set_x_view(a, b);
            } else if self.x_view.is_none() && made.look.x_view.is_some() {
                let _ = fig.view.figure.reset_view();
            }
        }
        let mut built_now = 0u64;
        self.waiting = 0;
        for &(i, row) in &rows {
            let item = &self.model.items[i];
            let members = row_members(item, row);
            let shared = row_shared(item, row);
            let label = members
                .iter()
                .filter_map(|&k| app.info(k).map(|s| s.label()))
                .collect::<Vec<_>>()
                .join(", ");
            let fig = self.figs.entry(row).or_insert_with(|| new_fig(&label));
            fig.view.set_label(Some(label));
            fig.view.strokes = strokes;
            if fig.dark != Some(dark) {
                let _ = fig.view.figure.set_bool("dark", dark);
                fig.dark = Some(dark);
            }
            if fig.drawing != Some(app.settings.line_mode) {
                let _ = fig.view.figure.set_text("drawing", app.settings.line_mode.name());
                fig.drawing = Some(app.settings.line_mode);
            }
            if fig.fit != self.extent {
                let [lo, hi] = self.extent.unwrap_or([f64::NAN, f64::NAN]);
                let _ = fig.view.figure.set_number("fitXLow", lo);
                let _ = fig.view.figure.set_number("fitXHigh", hi);
                fig.fit = self.extent;
            }
            let sig = signature(app, &members, shared, &offsets);
            if fig.built.as_ref() != Some(&sig) {
                let cost = build_cost(app, &members);
                if self.makers.running.contains(&row) {
                    // Being made; made again from there if it changed since.
                    self.waiting += 1;
                } else if cost > INLINE_NS {
                    let recipe = recipe(app, &members, shared, &offsets);
                    let tx = self.makers.tx.clone();
                    let ctx = ui.ctx().clone();
                    let look = Look {
                        dark,
                        drawing: app.settings.line_mode,
                        fit: self.extent,
                        x_view: self.x_view,
                        size: self
                            .last
                            .rows()
                            .find(|r| r.id == row)
                            .map(|r| (r.figure.size(), ui.ctx().pixels_per_point())),
                    };
                    let spawned =
                        std::thread::Builder::new().name("plot lines".into()).spawn(move || {
                            let mut figure = base_figure();
                            let lines = make(&mut figure, &recipe);
                            look.apply(&mut figure);
                            let _ = tx.send(Made { row, built: sig, figure, lines, look });
                            ctx.request_repaint();
                        });
                    if spawned.is_ok() {
                        self.makers.running.insert(row);
                    } else {
                        ui.ctx().request_repaint();
                    }
                    self.waiting += 1;
                } else if built_now > 0 && built_now + cost > BUILD_BUDGET_NS {
                    // Next frame: this one has made enough lines.
                    ui.ctx().request_repaint();
                    self.waiting += 1;
                } else {
                    built_now += cost.max(1);
                    let view = fig.view.figure.view();
                    let lines =
                        make(&mut fig.view.figure, &recipe(app, &members, shared, &offsets));
                    let keep = keeps_y(row, &fig.lines, &lines);
                    fig.lines = lines;
                    fig.built = Some(sig);
                    fig.colours.clear();
                    match self.x_view {
                        Some([a, b]) if keep => {
                            let _ = fig.view.figure.set_view(a, b, view[2], view[3]);
                        }
                        Some([a, b]) => {
                            let _ = fig.view.figure.set_x_view(a, b);
                        }
                        None => {
                            let _ = fig.view.figure.reset_view();
                        }
                    }
                }
            }
            // Colours as they are now: the palette or the theme may have changed.
            let colours: Vec<Option<plotcore::Rgba>> =
                fig.lines.iter().map(|(k, _)| app.colour_rgba(*k)).collect();
            if colours != fig.colours {
                for ((_, line), c) in fig.lines.iter().zip(&colours) {
                    let _ = fig.view.figure.set_line_colour(*line, *c);
                }
                fig.colours = colours;
            }
        }

        let overview =
            Rect::from_min_max(Pos2::new(full.left(), full.bottom() - OVERVIEW_H), full.max);
        let stack = Rect::from_min_max(full.min, Pos2::new(full.right(), overview.top() - 2.0));

        // Which items fit.
        let n = self.model.items.len();
        let mins: Vec<f32> = self.model.items.iter().map(item_min).collect();
        let total_min: f32 = mins.iter().sum::<f32>() + SEP * n.saturating_sub(1) as f32;
        let paged = total_min > stack.height() && n > 1;
        let column = if paged {
            Rect::from_min_max(stack.min, Pos2::new(stack.right() - SCROLL_W - 4.0, stack.bottom()))
        } else {
            stack
        };
        if !paged {
            self.first = 0;
        }
        self.first = self.first.min(n.saturating_sub(1));
        if let Some(i) = self.reveal.take().and_then(|id| self.model.index_of(id)) {
            // Start at it if it is above; when it is below, it ends up last once the
            // items above it fill the room back up (the loop after the next).
            if paged && (i < self.first || !fits(&mins, self.first, i, column.height())) {
                self.first = i;
            }
        }
        let mut shown = Vec::new();
        let mut used = 0.0;
        for (i, m) in mins.iter().enumerate().skip(self.first) {
            let need = m + if shown.is_empty() { 0.0 } else { SEP };
            if !shown.is_empty() && used + need > column.height() {
                break;
            }
            used += need;
            shown.push(i);
        }
        // Paged to the end with room to spare: show more from above.
        while paged && self.first > 0 {
            let m = mins[self.first - 1] + SEP;
            if used + m > column.height() {
                break;
            }
            self.first -= 1;
            used += m;
            shown.insert(0, self.first);
        }

        // How tall each figure shown is.
        let mut sizes: Vec<(f32, f32)> = Vec::new();
        let mut fixed = SEP * shown.len().saturating_sub(1) as f32;
        for &i in &shown {
            let item = &self.model.items[i];
            let rows = rows_of(item);
            fixed += item_chrome(item, rows.len());
            for r in rows {
                sizes.push((row_size(item, r).0, self.weight(item, r)));
            }
        }
        let heights = distribute(column.height() - fixed, &sizes);

        // Where everything goes.
        let figure_right = column.right() - HANDLE_W;
        let mut y = column.top();
        let mut items: Vec<ItemRects> = Vec::new();
        let mut k = 0;
        for &i in &shown {
            let item = &self.model.items[i];
            let top = y;
            let edge = if item.is_group() { GROUP_EDGE } else { 0.0 };
            y += edge;
            let header = Rect::from_min_max(
                Pos2::new(column.left(), y),
                Pos2::new(column.right(), y + HEADER_H),
            );
            y += HEADER_H;
            let mut rects = Vec::new();
            for (j, r) in rows_of(item).into_iter().enumerate() {
                if j > 0 {
                    y += ROW_GAP;
                }
                let h = heights[k];
                k += 1;
                // The heights add up to the column, but in floats: what ends a hair past
                // its bottom ends at it.
                let bottom = (y + h).min(column.bottom());
                let col = Rect::from_min_max(
                    Pos2::new(column.left(), y),
                    Pos2::new(figure_right, bottom),
                );
                rects.push(RowRects { id: r, column: col, figure: col, pane: None });
                y = bottom;
            }
            let rows_top = rects.first().map_or(y, |r| r.column.top());
            let handle =
                Rect::from_min_max(Pos2::new(figure_right, rows_top), Pos2::new(column.right(), y));
            y = (y + edge).min(column.bottom());
            items.push(ItemRects {
                id: item.id,
                rect: Rect::from_min_max(
                    Pos2::new(column.left(), top),
                    Pos2::new(column.right(), y),
                ),
                header,
                options: Rect::NOTHING,
                handle,
                chips: Vec::new(),
                rows: rects,
            });
            y += SEP;
        }

        // One pane for all: the widest gutters of the figures shown.
        let gutters: Vec<[f32; 2]> = items
            .iter()
            .flat_map(|it| it.rows.iter())
            .map(|r| self.figs.get(&r.id).and_then(|f| f.gutters).unwrap_or(GUTTERS))
            .collect();
        let all_rows = || items.iter().flat_map(|it| it.rows.iter());
        let pane_left = all_rows()
            .zip(&gutters)
            .map(|(r, g)| r.column.left() + g[0])
            .fold(f32::NEG_INFINITY, f32::max);
        let pane_right = all_rows()
            .zip(&gutters)
            .map(|(r, g)| r.column.right() - g[1])
            .fold(f32::INFINITY, f32::min);
        let any_rows = all_rows().next().is_some();
        let pane_x = (any_rows && pane_left < pane_right).then_some([pane_left, pane_right]);
        if let Some([l, r]) = pane_x {
            let mut g = gutters.iter();
            for row in items.iter_mut().flat_map(|it| it.rows.iter_mut()) {
                let g = g.next().copied().unwrap_or(GUTTERS);
                row.figure = Rect::from_min_max(
                    Pos2::new(l - g[0], row.column.top()),
                    Pos2::new(r + g[1], row.column.bottom()),
                );
            }
        }

        // The overview first: it may move the view the figures are about to show.
        let track_x = pane_x.unwrap_or([
            stack.left() + GUTTERS[0].min(stack.width() / 3.0),
            (stack.right() - HANDLE_W - GUTTERS[1]).max(stack.left() + stack.width() * 2.0 / 3.0),
        ]);
        self.overview(ui, overview, track_x, stack.x_range());

        // The items: their grounds and headers, then their figures.
        let ink = Ink::of(ui);
        let mut moved: Option<[f64; 2]> = None;
        let mut regauged = false;
        for it in &mut items {
            let Some(item) = self.model.item(it.id).cloned() else { continue };
            if item.is_group() {
                ui.painter().rect_filled(it.rect, CornerRadius::ZERO, ink.group);
            }
            self.header(ui, app, &item, it, acts);
            self.handle(ui, app, &item, it);
            for row in &mut it.rows {
                let Some(fig) = self.figs.get_mut(&row.id) else { continue };
                if let Some(x) = self.x_view {
                    let v = fig.view.figure.view();
                    if !same_window([v[0], v[1]], x) {
                        // The one under the pointer is the one being looked at: its y stays.
                        let pointed = pointer.is_some_and(|p| row.figure.contains(p));
                        show_x(&mut fig.view.figure, x, pointed || !auto_fit);
                    }
                }
                // The figure on the ground behind it, which runs across the whole column:
                // aligned figures start at different x, and the stack should not show it.
                let behind = if item.is_group() { ink.group } else { ink.ground };
                let mut child = ui.new_child(UiBuilder::new().max_rect(row.figure).id_salt((
                    "figure",
                    row.id.item,
                    row.id.member,
                )));
                let layer = child.layer_id();
                let first = ui.ctx().graphics_mut(|g| g.entry(layer).next_idx());
                let response = fig.view.show(&mut child);
                if let Some(scene) = fig.view.last_scene() {
                    let ground = plotcore_egui::colour(scene.ground);
                    reground(ui, layer, first, row.figure, ground, behind);
                }
                let members = row_members(&item, row.id);
                plot_menu(&response, app, &members, acts);
                if fig.view.changed() {
                    let v = fig.view.figure.view();
                    if self.x_view.is_none_or(|x| !same_window([v[0], v[1]], x)) {
                        moved = Some([v[0], v[1]]);
                    }
                }
                // A click on a line selects its series.
                if response.clicked() {
                    if let Some(p) = response.interact_pointer_pos() {
                        let local = p - row.figure.min;
                        if let Some(line) =
                            fig.view.figure.line_at(f64::from(local.x), f64::from(local.y), 8.0)
                        {
                            if let Some((key, _)) = fig.lines.iter().find(|(_, l)| *l == line) {
                                acts.push(Action::Select(Selection::Series(*key)));
                            }
                        }
                    }
                }
                if let Some(scene) = fig.view.last_scene() {
                    let a = &scene.area;
                    let g = [a.x as f32, (scene.width - a.x - a.width) as f32];
                    if fig.gutters.is_none_or(|old| {
                        (old[0] - g[0]).abs() > 0.25 || (old[1] - g[1]).abs() > 0.25
                    }) {
                        fig.gutters = Some(g);
                        regauged = true;
                    }
                    row.pane = Some(Rect::from_min_size(
                        row.figure.min + Vec2::new(a.x as f32, a.y as f32),
                        Vec2::new(a.width as f32, a.height as f32),
                    ));
                }
                match row.pane {
                    Some(pane) => paint_marks(ui, app, fig, row.figure.min, pane, &offsets),
                    None => fig.marked.clear(),
                }
                overlay(ui, app, &members, row);
            }
        }
        self.dividers(ui, &items, &ink);
        if regauged {
            ui.ctx().request_repaint();
        }
        if let Some(x) = moved {
            // Every other figure follows next frame; the one moved keeps the y it was given.
            self.x_view = Some(x);
            self.x_follow = self.extent.is_some_and(|e| same_window(e, x));
            ui.ctx().request_repaint();
        }

        if paged {
            self.scrollbar(ui, stack, n, &shown);
        }
        if items.is_empty() {
            let hint = if app.files.is_empty() {
                "Open files with Open… or drop them onto the window"
            } else {
                "Tick a time series on the left to plot it, or drag it here"
            };
            ui.painter().text(
                stack.center(),
                Align2::CENTER_CENTER,
                hint,
                carbon::sans(16.0),
                carbon::of(ui).text_secondary,
            );
        }

        self.last =
            Geometry { stack, items, pane_x, track: self.last.track, hidden: n - shown.len() };
        self.drag_and_drop(ui, acts);

        if ui.input(|i| !i.raw.hovered_files.is_empty()) {
            let t = carbon::of(ui);
            let p =
                ui.ctx().layer_painter(LayerId::new(Order::Foreground, Id::unique("file drop")));
            p.rect(
                full,
                CornerRadius::ZERO,
                t.interactive.gamma_multiply(0.12),
                Stroke::new(2.0, t.interactive),
                StrokeKind::Inside,
            );
            p.text(
                full.center(),
                Align2::CENTER_CENTER,
                "Drop to open",
                carbon::sans(carbon::HEADING),
                t.text_primary,
            );
        }
    }

    /// The lines between rows: drawn, and dragged to give one of the two rows room from the
    /// other. Every other row keeps its height.
    fn dividers(&mut self, ui: &mut Ui, items: &[ItemRects], ink: &Ink) {
        // Each pair of rows one above the other, the band between them, whether a header is
        // below it, and whether a group's line is there already.
        let mut pairs: Vec<(&RowRects, &RowRects, f32, f32, bool, bool)> = Vec::new();
        for (k, it) in items.iter().enumerate() {
            for w in it.rows.windows(2) {
                pairs.push((&w[0], &w[1], w[0].column.bottom(), w[1].column.top(), false, false));
            }
            if let Some(next) = items.get(k + 1) {
                let groups =
                    [it, next].iter().any(|x| self.model.item(x.id).is_some_and(Item::is_group));
                if let (Some(a), Some(b)) = (it.rows.last(), next.rows.first()) {
                    pairs.push((a, b, it.rect.bottom(), next.rect.top(), true, groups));
                }
            }
        }
        let mut resize: Option<(RowId, f32, RowId, f32, f32)> = None;
        for (a, b, top, bottom, header, grouped) in pairs {
            let mid = (top + bottom) / 2.0;
            if !grouped {
                ui.painter().line_segment(
                    [Pos2::new(a.column.left(), mid), Pos2::new(a.column.right() + HANDLE_W, mid)],
                    Stroke::new(1.0, ink.divider),
                );
            }
            let reach = Rect::from_min_max(
                Pos2::new(a.column.left(), top),
                Pos2::new(a.column.right(), bottom + if header { DIVIDER_REACH } else { 0.0 }),
            );
            let id = Id::unique(("divider", a.id.item, a.id.member, b.id.item, b.id.member));
            let response = ui.interact(reach, id, Sense::drag());
            if response.hovered() || response.dragged() {
                ui.painter().line_segment(
                    [Pos2::new(a.column.left(), mid), Pos2::new(a.column.right(), mid)],
                    Stroke::new(2.0, carbon::of(ui).interactive),
                );
            }
            let dy = response.drag_delta().y;
            if response.dragged() && dy != 0.0 {
                resize = Some((a.id, a.column.height(), b.id, b.column.height(), dy));
            }
            response
                .on_hover_cursor(CursorIcon::ResizeVertical)
                .on_hover_text("Drag to give the plot above or below more room");
        }
        if let Some((a, ha, b, hb, dy)) = resize {
            let (Some(ia), Some(ib)) =
                (self.model.item(a.item).cloned(), self.model.item(b.item).cloned())
            else {
                return;
            };
            let (min_a, min_b) = (row_size(&ia, a).0, row_size(&ib, b).0);
            let dy = dy.clamp((min_a - ha).min(0.0), (hb - min_b).max(0.0));
            let (wa, wb) = (self.weight(&ia, a), self.weight(&ib, b));
            let (sum_w, sum_h) = (wa + wb, (ha + hb).max(1.0));
            self.weights.insert(a, sum_w * (ha + dy) / sum_h);
            self.weights.insert(b, sum_w * (hb - dy) / sum_h);
            ui.ctx().request_repaint();
        }
    }

    /// An item's header: a tag for each series, a group's way of drawing them, its Plot
    /// Options and the button that removes it.
    fn header(
        &mut self,
        ui: &mut Ui,
        app: &App,
        item: &Item,
        it: &mut ItemRects,
        acts: &mut Vec<Action>,
    ) {
        let header = it.header;
        let close = Rect::from_min_max(
            Pos2::new(header.right() - HANDLE_W - 6.0, header.top()),
            header.max,
        );
        let hint =
            if item.is_group() { "Remove the group and its plots" } else { "Remove the plot" };
        let x = chrome::close_button(ui, close, Id::unique(("remove item", item.id)), hint);
        if x.clicked() {
            acts.push(if item.is_group() {
                Action::RemoveItem(item.id)
            } else {
                Action::Unplot(item.members[0])
            });
        }
        let options = close.translate(Vec2::new(-close.width(), 0.0));
        options_button(ui, app, item, options, acts);
        it.options = options;
        let mut right = options.left() - 4.0;
        if item.is_group() {
            // The way the group is drawn, at the right of its chips.
            let combo_w = 128.0;
            let combo = Rect::from_min_max(
                Pos2::new((right - combo_w).max(header.left() + 60.0), header.top() + 1.0),
                Pos2::new(right, header.bottom() - 1.0),
            );
            right = combo.left() - 6.0;
            let chips_end = self.chips(ui, app, item, it, right, true, acts);
            let combo = combo.translate(Vec2::new((chips_end + 6.0 - combo.left()).min(0.0), 0.0));
            let mut cui = ui.new_child(
                UiBuilder::new()
                    .max_rect(combo)
                    .layout(egui::Layout::left_to_right(Align::Center))
                    .id_salt(("mode", item.id)),
            );
            // Carbon's inline dropdown: text and a chevron, a ground only under the pointer.
            let t = carbon::of(ui);
            let w = &mut cui.visuals_mut().widgets;
            for (v, fill) in [
                (&mut w.inactive, Color32::TRANSPARENT),
                (&mut w.hovered, t.background_hover),
                (&mut w.active, t.background_active),
                (&mut w.open, t.background_hover),
            ] {
                (v.bg_fill, v.weak_bg_fill) = (fill, fill);
            }
            cui.spacing_mut().button_padding = Vec2::new(8.0, 1.0);
            cui.style_mut()
                .text_styles
                .insert(egui::TextStyle::Button, carbon::sans(carbon::LABEL));
            let mut mode = item.mode;
            carbon::combo(("mode", item.id))
                .selected_text(mode.label())
                .width(combo.width())
                .show_ui(&mut cui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for m in GroupMode::ALL {
                        carbon::option(ui, &mut mode, m, m.label()).on_hover_text(m.hint());
                    }
                })
                .response
                .on_hover_text(mode.hint());
            if mode != item.mode {
                acts.push(Action::SetMode(item.id, mode));
            }
        } else {
            let end = self.chips(ui, app, item, it, right, false, acts);
            // After the chip: where the series comes from.
            let key = item.members[0];
            let mut rest =
                app.file(key.file).map(|f| format!("· {}", f.name())).unwrap_or_default();
            if !app.transform(key).is_identity() {
                rest.push_str("  (transformed)");
            }
            let room = right - end - 8.0;
            if room > 20.0 {
                let font = carbon::sans(carbon::LABEL);
                let shown = ui.ctx().fonts_mut(|f| {
                    text::ellipsize_middle(&rest, room, |s| {
                        f.layout_no_wrap(s.to_owned(), font.clone(), Color32::WHITE).size().x
                    })
                });
                ui.painter().text(
                    Pos2::new(end + 6.0, header.center().y),
                    Align2::LEFT_CENTER,
                    shown,
                    font,
                    carbon::of(ui).text_secondary,
                );
            }
        }
    }

    /// The chips of an item's series from the header's left, up to `right`: Carbon's tags,
    /// the selected one inverted. Drag one to move it (a plot alone, or out of its group),
    /// click it to select its series, its close button to remove a group's. Where the last
    /// one ends.
    #[allow(clippy::too_many_arguments)]
    fn chips(
        &mut self,
        ui: &mut Ui,
        app: &App,
        item: &Item,
        it: &mut ItemRects,
        right: f32,
        with_x: bool,
        acts: &mut Vec<Action>,
    ) -> f32 {
        let t = carbon::of(ui);
        let font = carbon::sans(carbon::LABEL);
        let row = it.header;
        let mut x = row.left() + 4.0;
        let n = item.members.len();
        // Room for "+N" when not all fit.
        let more_w = if n > 1 { 30.0 } else { 0.0 };
        let max_w = ((right - x - more_w) / n as f32).clamp(90.0, 320.0);
        // The grip, the colour, and the end: the close button, or the tag's padding.
        let fixed = 4.0 + 12.0 + 4.0 + 8.0 + 6.0 + if with_x { 4.0 + 16.0 + 1.0 } else { 8.0 };
        for (index, &key) in item.members.iter().enumerate() {
            let Some(info) = app.info(key) else { continue };
            let name = info.label();
            let unclear = app
                .dataset(key.file)
                .and_then(|d| d.time_base(info.time_base))
                .is_some_and(|t| t.confidence.needs_attention());
            let warn_w = if unclear { 4.0 + 12.0 } else { 0.0 };
            let room = (max_w - fixed - warn_w).max(24.0);
            let shown = ui.ctx().fonts_mut(|f| {
                text::ellipsize_middle(&name, room, |s| {
                    f.layout_no_wrap(s.to_owned(), font.clone(), Color32::WHITE).size().x
                })
            });
            let galley = ui.painter().layout_no_wrap(shown, font.clone(), Color32::PLACEHOLDER);
            let w = galley.size().x + fixed + warn_w;
            let last = index + 1 == n;
            if x + w > right - if last { 0.0 } else { more_w } {
                let hidden: Vec<String> = item.members[index..]
                    .iter()
                    .filter_map(|&k| app.info(k).map(|s| s.label()))
                    .collect();
                let r = Rect::from_min_size(
                    Pos2::new(x, row.top() + 2.0),
                    Vec2::new(more_w, row.height() - 4.0),
                );
                ui.painter().text(
                    r.left_center(),
                    Align2::LEFT_CENTER,
                    format!("+{}", hidden.len()),
                    carbon::mono(carbon::LABEL),
                    t.text_secondary,
                );
                ui.interact(r, Id::unique(("more chips", item.id)), Sense::hover())
                    .on_hover_text(hidden.join("\n"));
                return r.right();
            }
            let chip = Rect::from_min_size(
                Pos2::new(x, row.top() + 2.0),
                Vec2::new(w, row.height() - 4.0),
            );
            x += w + 4.0;
            let response =
                ui.interact(chip, Id::unique(("chip", item.id, key)), Sense::click_and_drag());
            let selected = app.selection == Selection::Series(key);
            let hot = response.hovered() || response.dragged();
            let (fill, ink) = if selected {
                (t.layer_selected_inverse, t.text_inverse)
            } else {
                (if hot { t.tag_gray.hover } else { t.tag_gray.background }, t.tag_gray.text)
            };
            carbon::paint_tag(ui.painter(), chip, fill);
            // grip, colour, name, warning, close
            let cy = chip.center().y;
            let grip =
                Rect::from_center_size(Pos2::new(chip.left() + 4.0 + 6.0, cy), Vec2::splat(12.0));
            carbon::paint_icon(ui.painter(), grip, Icon::Draggable, ink.gamma_multiply(0.75));
            if let Some(c) = app.colour_of(key) {
                ui.painter().circle_filled(Pos2::new(grip.right() + 4.0 + 4.0, cy), 4.0, c);
            }
            let text_x = grip.right() + 4.0 + 8.0 + 6.0;
            ui.painter().galley(Pos2::new(text_x, cy - galley.size().y / 2.0), galley.clone(), ink);
            let mut hint = format!(
                "{name}\nClick to transform it or see its details; right click for its Plot \
                 Settings"
            );
            if unclear {
                let at = Pos2::new(text_x + galley.size().x + 4.0 + 6.0, cy);
                carbon::paint_warning(
                    ui.painter(),
                    Rect::from_center_size(at, Vec2::splat(12.0)),
                    t,
                );
                hint.push_str("\nIts time is unclear: select it to check or set it");
            }
            let mut removed = false;
            if with_x {
                let x_rect = Rect::from_center_size(
                    Pos2::new(chip.right() - 1.0 - 8.0, cy),
                    Vec2::splat(16.0),
                );
                let remove =
                    ui.interact(x_rect, Id::unique(("chip x", item.id, key)), Sense::click());
                if remove.hovered() {
                    let ground = if selected { ink.gamma_multiply(0.25) } else { t.tag_gray.hover };
                    ui.painter().circle_filled(x_rect.center(), 8.0, ground);
                }
                let icon = Rect::from_center_size(x_rect.center(), Vec2::splat(12.0));
                carbon::paint_icon(ui.painter(), icon, Icon::Close, ink);
                removed = remove.on_hover_text("Remove this plot").clicked();
                if removed {
                    acts.push(Action::Unplot(key));
                }
            }
            if !removed && response.clicked() {
                acts.push(Action::Select(Selection::Series(key)));
            }
            if response.drag_started() {
                let what = if item.is_group() {
                    Dragged::Member(item.id, key)
                } else {
                    Dragged::Item(item.id)
                };
                self.start_drag(what, name.clone(), app.colour_of(key));
            }
            hint.push_str(if item.is_group() {
                "\nDrag it out of the group to plot it alone, or onto another plot"
            } else {
                "\nDrag it to move the plot, or onto another plot to group them"
            });
            plot_menu(&response, app, &[key], acts);
            response.on_hover_cursor(CursorIcon::Grab).on_hover_text(hint);
            it.chips.push((key, chip));
        }
        x - 4.0
    }

    /// The grip right of an item's figures: drag the plot or the group by it.
    fn handle(&mut self, ui: &mut Ui, app: &App, item: &Item, it: &ItemRects) {
        let t = carbon::of(ui);
        let handle = ui.interact(it.handle, Id::unique(("handle", item.id)), Sense::drag());
        let hot = handle.hovered() || handle.dragged();
        if hot {
            ui.painter().rect_filled(it.handle, CornerRadius::ZERO, t.background_hover);
        }
        let ink = if hot { t.icon_primary } else { t.icon_secondary };
        let grip = Rect::from_center_size(it.handle.center(), Vec2::splat(12.0));
        carbon::paint_icon(ui.painter(), grip, Icon::Draggable, ink);
        if handle.drag_started() {
            let label = if item.is_group() {
                format!("{} plots", item.members.len())
            } else {
                app.info(item.members[0]).map_or_else(String::new, |s| s.label())
            };
            let colour = if item.is_group() { None } else { app.colour_of(item.members[0]) };
            self.start_drag(Dragged::Item(item.id), label, colour);
        }
        handle
            .on_hover_cursor(CursorIcon::Grab)
            .on_hover_text("Drag to move; drop onto another plot to group them");
    }

    fn scrollbar(&mut self, ui: &mut Ui, stack: Rect, n: usize, shown: &[usize]) {
        let track = Rect::from_min_max(Pos2::new(stack.right() - SCROLL_W, stack.top()), stack.max);
        let t = carbon::of(ui);
        ui.painter().rect_filled(track, CornerRadius::ZERO, t.layer_01);
        let (first, count) = (shown.first().copied().unwrap_or(0), shown.len().max(1));
        let top = track.top() + track.height() * first as f32 / n as f32;
        let h = (track.height() * count as f32 / n as f32).max(16.0);
        let thumb = Rect::from_min_size(Pos2::new(track.left(), top), Vec2::new(track.width(), h));
        let response = ui.interact(track, Id::unique("stack scroll"), Sense::click_and_drag());
        let fill = if response.hovered() || response.dragged() {
            t.icon_secondary
        } else {
            t.border_strong_01
        };
        ui.painter().rect_filled(thumb, CornerRadius::ZERO, fill);
        if let Some(p) =
            response.interact_pointer_pos().filter(|_| response.clicked() || response.dragged())
        {
            let at = ((p.y - track.top()) / track.height() * n as f32 - count as f32 / 2.0).round();
            self.first = (at.max(0.0) as usize).min(n.saturating_sub(count));
        }
        response.on_hover_text(format!(
            "Plots {}–{} of {n}: the wheel over a plot's header pages through them",
            first + 1,
            first + count
        ));
        // The wheel pages wherever it does not zoom a figure.
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let over_stack = pointer.is_some_and(|p| stack.contains(p) && !self.over_plot(p));
        if over_stack {
            let dy = wheel_notches(ui);
            if dy.abs() > 0.01 {
                if dy > 0.0 {
                    self.first = self.first.saturating_sub(1);
                } else {
                    self.first = (self.first + 1).min(n.saturating_sub(1));
                }
            }
        }
    }

    /// The overview: the whole time range across exactly the panes' width, the view in it,
    /// the first and last time beside it and the view's times on it.
    fn overview(&mut self, ui: &mut Ui, rect: Rect, [left, right]: [f32; 2], room: egui::Rangef) {
        let t = carbon::of(ui);
        let right = right.max(left + 1.0);
        let track = Rect::from_min_max(
            Pos2::new(left, rect.top() + 3.0),
            Pos2::new(right, rect.bottom() - 3.0),
        );
        self.last.track = track;
        ui.painter().rect_filled(track, CornerRadius::ZERO, t.field_01);
        let weak = t.text_secondary;
        let Some([e0, e1]) = self.extent else {
            let font = carbon::sans(carbon::LABEL);
            ui.painter().text(track.center(), Align2::CENTER_CENTER, "time range", font, weak);
            return;
        };
        let span = e1 - e0;
        let width = track.width();
        let to_px = |x: f64| left + ((x - e0) / span) as f32 * width;
        let from_px = |p: f32| e0 + f64::from((p - left) / width) * span;
        // Within the whole range: what the overview can show and move.
        let inside = |[a, b]: [f64; 2]| -> [f64; 2] {
            if b - a >= span {
                [e0, e1]
            } else if a < e0 {
                [e0, e0 + (b - a)]
            } else if b > e1 {
                [e1 - (b - a), e1]
            } else {
                [a, b]
            }
        };
        let [v0, v1] = self.x_view.unwrap_or([e0, e1]);
        let mut wl = to_px(v0).clamp(left, right);
        let mut wr = to_px(v1).clamp(left, right);
        if wr - wl < 3.0 {
            let c = (wl + wr) / 2.0;
            wl = (c - 1.5).max(left);
            wr = (c + 1.5).min(right);
        }
        let window = Rect::from_min_max(Pos2::new(wl, track.top()), Pos2::new(wr, track.bottom()));

        let response = ui.interact(
            track.expand2(Vec2::new(4.0, 3.0)),
            Id::unique("overview"),
            Sense::click_and_drag(),
        );
        let pointer = response.interact_pointer_pos().or(response.hover_pos());
        // An edge when the pointer is near one -- the nearer, for a narrow window -- else
        // the window when it is in it.
        let near = |p: Pos2| {
            let (dl, dr) = ((p.x - wl).abs(), (p.x - wr).abs());
            if dl.min(dr) <= 5.0 {
                Some(if dl < dr || (dl == dr && p.x < (wl + wr) / 2.0) {
                    Grab::Left
                } else {
                    Grab::Right
                })
            } else if p.x > wl && p.x < wr {
                Some(Grab::Window)
            } else {
                None
            }
        };
        let min = span * 1e-9;
        let mut view = [v0, v1];
        if response.drag_started() {
            // Where the button went down: egui calls it a drag only once the pointer has
            // moved some pixels, by when it may be off the edge that was grabbed.
            let origin = ui.input(|i| i.pointer.press_origin());
            if let Some(p) = origin.or(pointer) {
                // What the window shows of the range, as it is drawn: an edge drawn at the
                // end of the track is moved from there, not from past it.
                let mut start = [from_px(wl).max(e0), from_px(wr).min(e1)];
                if start[1] - start[0] < min {
                    start = inside([v0, v1]);
                }
                let grab = match near(p) {
                    Some(g) => g,
                    None => {
                        // Outside the window: centre it there, then drag it.
                        let half = (start[1] - start[0]) / 2.0;
                        let c = from_px(p.x);
                        start = inside([c - half, c + half]);
                        view = start;
                        Grab::Window
                    }
                };
                self.grab = Some(OverviewGrab { grab, view: start, x: p.x });
            }
        }
        if response.dragged() {
            if let (Some(g), Some(p)) = (self.grab, pointer) {
                let d = f64::from((p.x - g.x) / width) * span;
                let [s0, s1] = g.view;
                view = match g.grab {
                    Grab::Window => {
                        let d = d.clamp(e0 - s0, e1 - s1);
                        [s0 + d, s1 + d]
                    }
                    Grab::Left => [(s0 + d).clamp(e0, s1 - min), s1],
                    Grab::Right => [s0, (s1 + d).clamp(s0 + min, e1)],
                };
            }
        }
        if response.drag_stopped() {
            self.grab = None;
        }
        if response.clicked() {
            if let Some(p) = pointer.filter(|p| near(*p).is_none()) {
                let half = (v1 - v0).min(span) / 2.0;
                let c = from_px(p.x);
                view = inside([c - half, c + half]);
            }
        }
        if response.double_clicked() {
            view = [e0, e1];
        }
        if response.hovered() {
            let notches = wheel_notches(ui);
            if notches.abs() > 0.01 {
                let about = pointer.map_or((v0 + v1) / 2.0, |p| from_px(p.x));
                let factor = 0.85f64.powf(f64::from(notches));
                view = inside([about + (v0 - about) * factor, about + (v1 - about) * factor]);
            }
        }
        if !same_window(view, [v0, v1]) && view[1] > view[0] {
            self.x_view = Some(view);
            self.x_follow = same_window(view, [e0, e1]);
            ui.ctx().request_repaint();
        }
        let cursor = match pointer.and_then(near) {
            Some(Grab::Left | Grab::Right) => CursorIcon::ResizeHorizontal,
            Some(Grab::Window) => CursorIcon::Grab,
            None => CursorIcon::PointingHand,
        };
        let response = response.on_hover_cursor(cursor);
        let _ = response.on_hover_text(
            "The whole time range, and the part the plots show.\n\
             Drag the window to move it, its edges to resize it, the wheel to zoom; double click: everything",
        );

        // The window: Carbon's highlight, its edges the handles in the interactive blue.
        let accent = t.interactive;
        ui.painter().rect_filled(window, CornerRadius::ZERO, t.highlight);
        for x in [window.left() + 1.0, window.right() - 1.0] {
            ui.painter().line_segment(
                [Pos2::new(x, window.top()), Pos2::new(x, window.bottom())],
                Stroke::new(2.0, accent),
            );
        }

        // The first and last time: beside the track where there is room, else at its ends.
        let galley = |s: String, colour: Color32| {
            ui.fonts_mut(|f| f.layout_job(carbon::numbers_in(&s, carbon::LABEL, colour)))
        };
        let start = galley(format!("{} s", text::number(e0)), weak);
        let end = galley(format!("{} s", text::number(e1)), weak);
        let beside =
            start.size().x + 6.0 <= left - room.min && end.size().x + 6.0 <= room.max - right;
        let cy = track.center().y;
        // What of the track the view's times may take.
        let (mut free_l, mut free_r) = (track.left() + 4.0, track.right() - 4.0);
        if beside {
            ui.painter().galley(
                Pos2::new(left - 6.0 - start.size().x, cy - start.size().y / 2.0),
                start,
                weak,
            );
            ui.painter().galley(Pos2::new(right + 6.0, cy - end.size().y / 2.0), end, weak);
        } else if start.size().x + end.size().x + 24.0 < track.width() {
            free_l += start.size().x + 8.0;
            free_r -= end.size().x + 8.0;
            ui.painter().galley(
                Pos2::new(track.left() + 5.0, cy - start.size().y / 2.0),
                start,
                weak,
            );
            ui.painter().galley(
                Pos2::new(track.right() - 5.0 - end.size().x, cy - end.size().y / 2.0),
                end,
                weak,
            );
        }
        // The view's times: in the window when they fit, else beside it where there is room.
        if self.x_view.is_some() && !same_window([v0, v1], [e0, e1]) {
            let ink = t.text_primary;
            let label = galley(format!("{} – {} s", text::number(v0), text::number(v1)), ink);
            let w = label.size().x;
            let x = if window.width() >= w + 10.0 {
                Some(window.center().x - w / 2.0)
            } else if window.right() + 6.0 + w <= free_r {
                Some(window.right() + 6.0)
            } else if window.left() - 6.0 - w >= free_l {
                Some(window.left() - 6.0 - w)
            } else {
                None
            };
            if let Some(x) = x {
                ui.painter().galley(Pos2::new(x, cy - label.size().y / 2.0), label, ink);
            }
        }
    }

    /// Where a drag would land.
    fn target_at(&self, p: Pos2) -> Option<Target> {
        let g = &self.last;
        if !g.stack.contains(p) {
            return None;
        }
        let index = |id: ItemId| self.model.index_of(id);
        let Some(first) = g.items.first() else {
            return Some(Target::Insert(self.model.items.len()));
        };
        let last = g.items.last().expect("not empty");
        if p.y < first.rect.top() {
            return index(first.id).map(Target::Insert);
        }
        for it in &g.items {
            if p.y >= it.rect.top() - SEP / 2.0 && p.y <= it.rect.bottom() + SEP / 2.0 {
                let i = index(it.id)?;
                // Near its top or bottom: between; elsewhere: into it.
                let edge = (it.rect.height() * 0.25).min(40.0);
                return Some(if p.y < it.rect.top() + edge {
                    Target::Insert(i)
                } else if p.y > it.rect.bottom() - edge {
                    Target::Insert(i + 1)
                } else {
                    Target::Join(it.id)
                });
            }
        }
        if p.y > last.rect.bottom() {
            return index(last.id).map(|i| Target::Insert(i + 1));
        }
        None
    }

    fn drag_and_drop(&mut self, ui: &mut Ui, acts: &mut Vec<Action>) {
        let Some(drag) = self.drag.clone() else { return };
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.drag = None;
            self.target = None;
            return;
        }
        let pointer = ui.input(|i| i.pointer.latest_pos());
        let target = pointer.and_then(|p| self.target_at(p));
        self.target = target;
        ui.ctx().set_cursor_icon(if target.is_some() {
            CursorIcon::Grabbing
        } else {
            CursorIcon::NoDrop
        });
        let painter =
            ui.ctx().layer_painter(LayerId::new(Order::Foreground, Id::unique("plot drag")));
        let t = carbon::of(ui);
        let accent = t.interactive;
        match target {
            Some(Target::Insert(i)) => {
                let items = &self.last.items;
                let index = |c: &ItemRects| self.model.index_of(c.id);
                let y = if items.is_empty() {
                    self.last.stack.top() + 4.0
                } else if let Some(c) = items.iter().find(|c| index(c) == Some(i)) {
                    (c.rect.top() - SEP / 2.0).max(self.last.stack.top() + 2.0)
                } else {
                    items.last().map_or(self.last.stack.top(), |c| {
                        (c.rect.bottom() + SEP / 2.0).min(self.last.stack.bottom() - 2.0)
                    })
                };
                let (l, r) = (self.last.stack.left() + 4.0, self.last.stack.right() - 4.0);
                painter.line_segment([Pos2::new(l, y), Pos2::new(r, y)], Stroke::new(3.0, accent));
                painter.circle_filled(Pos2::new(l, y), 4.0, accent);
                painter.circle_filled(Pos2::new(r, y), 4.0, accent);
            }
            Some(Target::Join(id)) => {
                if let Some(c) = self.last.items.iter().find(|c| c.id == id) {
                    painter.rect(
                        c.rect,
                        CornerRadius::ZERO,
                        accent.gamma_multiply(0.12),
                        Stroke::new(2.0, accent),
                        StrokeKind::Inside,
                    );
                    let text = if matches!(drag.what, Dragged::Item(src) if src == id) {
                        ""
                    } else {
                        "Group with this plot"
                    };
                    painter.text(
                        c.rect.center_top() + Vec2::new(0.0, 4.0),
                        Align2::CENTER_TOP,
                        text,
                        carbon::semibold(carbon::BODY),
                        t.text_primary,
                    );
                }
            }
            None => {}
        }
        if let Some(p) = pointer {
            // What is dragged, as a Carbon popover by the pointer.
            let galley = painter.layout_no_wrap(
                drag.label.clone(),
                carbon::sans(carbon::BODY),
                t.text_primary,
            );
            let at = p + Vec2::new(14.0, 10.0);
            let dot = if drag.colour.is_some() { 16.0 } else { 0.0 };
            let r = Rect::from_min_size(at, galley.size() + Vec2::new(24.0 + dot, 12.0));
            painter.add(ui.visuals().popup_shadow.as_shape(r, CornerRadius::ZERO));
            painter.rect_filled(r, CornerRadius::ZERO, t.layer_01);
            if let Some(c) = drag.colour {
                painter.circle_filled(Pos2::new(r.left() + 16.0, r.center().y), 4.0, c);
            }
            painter.galley(Pos2::new(r.left() + 12.0 + dot, r.top() + 6.0), galley, t.text_primary);
        }
        if ui.input(|i| i.pointer.any_released()) {
            if let Some(t) = target {
                acts.push(Action::Drop(drag.what, t));
            }
            self.drag = None;
            self.target = None;
        }
    }
}

/// The settings icon left of an item's close button: its Plot Options. A plot's are its
/// own; a group's list its plots, each with its own.
fn options_button(ui: &mut Ui, app: &App, item: &Item, rect: Rect, acts: &mut Vec<Action>) {
    let response = ui.interact(rect, Id::unique(("plot options", item.id)), Sense::click());
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
    if open {
        ui.painter().rect_filled(rect, CornerRadius::ZERO, carbon::of(ui).layer_selected_01);
    }
    carbon::paint_icon_button(ui, rect, &response, Icon::Settings);
    let hint = if item.is_group() {
        "Plot Options of the plots in this group: marks, and the line"
    } else {
        "Plot Options: marks, and the line"
    };
    let response = response.on_hover_text(hint);
    egui::Popup::menu(&response)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            if let [key] = item.members[..] {
                plot_options(ui, app, key, acts);
            } else {
                group_options(ui, app, &item.members, acts);
            }
        });
}

/// One series' Plot Options.
fn plot_options(ui: &mut Ui, app: &App, key: SeriesKey, acts: &mut Vec<Action>) {
    let dtype = app.info(key).map(|s| s.dtype);
    if let Some(s) = style::options_menu(ui, app.style(key), dtype) {
        acts.push(Action::SetStyle(key, s));
    }
}

/// The Plot Options of several series: a list of them, each opening its own.
fn group_options(ui: &mut Ui, app: &App, members: &[SeriesKey], acts: &mut Vec<Action>) {
    ui.spacing_mut().button_padding = Vec2::new(12.0, 4.0);
    carbon::in_menu(ui, |ui| ui.label(carbon::key(ui, "Plots in this group")));
    for &key in members {
        let name = app.info(key).map_or_else(String::new, |s| s.label());
        let colour = app.colour_of(key).unwrap_or(ui.visuals().text_color());
        ui.menu_button((egui::RichText::new("⏺").color(colour), name), |ui| {
            plot_options(ui, app, key, acts);
        });
    }
}

/// The menu a right click on a plot or its chip opens: its Plot Settings.
fn plot_menu(response: &egui::Response, app: &App, members: &[SeriesKey], acts: &mut Vec<Action>) {
    egui::Popup::context_menu(response)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.menu_button("Plot Settings", |ui| match members {
                [key] => plot_options(ui, app, *key, acts),
                _ => group_options(ui, app, members, acts),
            });
        });
}

/// The marks on a figure's samples, line by line as their Plot Options say, painted over it
/// in its pane. Each line's own window maps its values to pixels, so the marks sit on the
/// lines of a group whose plots have a y axis each. How many of each line were painted is
/// kept: for Auto's memory of the frame before, and for the tests.
fn paint_marks(
    ui: &Ui,
    app: &App,
    fig: &mut Fig,
    origin: Pos2,
    pane: Rect,
    offsets: &HashMap<FileId, f64>,
) {
    let was = std::mem::take(&mut fig.marked);
    let [x0, x1, _, _] = fig.view.figure.view();
    if !x0.is_finite() || !x1.is_finite() || x1 <= x0 {
        return;
    }
    let painter = ui.painter().with_clip_rect(pane.intersect(ui.clip_rect()));
    let lines = fig.lines.clone();
    for (key, line) in lines {
        let style = app.style(key);
        if style.marks == Marks::Off {
            continue;
        }
        let Some(SeriesData::Ready(p)) = app.data.get(&key) else { continue };
        let t = app.transform(key);
        let fac = app.conversion(key).map_or(1.0, |c| c.factor);
        let shift = t.shift + offsets.get(&key.file).copied().unwrap_or(0.0);
        // The samples in the window; when x is out of order, all of them, if few.
        let range = match p.within(x0 - shift, x1 - shift) {
            Some(r) => r,
            None if p.len() <= style::MAX_MARKS => 0..p.len(),
            None => continue,
        };
        if !style::marked(style.marks, range.len(), pane.width(), was.contains_key(&key)) {
            continue;
        }
        let ink = app.colour_of(key).unwrap_or(ui.visuals().text_color());
        let at = mark_points(&mut fig.view.figure, line, p, t, fac, shift, range);
        for &v in &at {
            style::paint_mark(&painter, origin + v, style.shape, style::MARK_RADIUS, ink);
        }
        fig.marked.insert(key, at.len());
    }
}

/// Where the samples `range` of a figure's line are drawn, from the figure's corner: those in
/// its x window with a value. The line's own window maps its values to pixels -- linearly, as
/// no axis here is logarithmic, so two points of it are enough. Those two are taken across the
/// line's own values, and not at y of 0 and 1: a series far from zero puts both probes far off
/// the view, where a pixel is counted in hundreds, and two that close together round to the
/// same f32 -- their difference, the y scale, was nothing but rounding noise, and the marks
/// came out beside the line, tens of points away for values at 1e14. `fac` is the unit
/// conversion the line is drawn with: the marks sit on the line, so they are multiplied the
/// same way.
fn mark_points(
    figure: &mut Figure,
    line: i32,
    p: &Prepared,
    t: Transform,
    fac: f64,
    shift: f64,
    range: std::ops::Range<usize>,
) -> Vec<Vec2> {
    let [x0, x1, _, _] = figure.view();
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for i in range.clone() {
        let v = t.y(p.y_at(i)) * fac;
        if v.is_finite() {
            lo = lo.min(v);
            hi = hi.max(v);
        }
    }
    if !lo.is_finite() || !hi.is_finite() {
        return Vec::new();
    }
    let (Some(a), Some(b)) =
        (figure.pixel_at(x0, lo, Some(line)), figure.pixel_at(x1, hi, Some(line)))
    else {
        return Vec::new();
    };
    let (sx, sy) =
        ((b[0] - a[0]) / (x1 - x0), if hi > lo { (b[1] - a[1]) / (hi - lo) } else { 0.0 });
    if !sx.is_finite() || !sy.is_finite() {
        return Vec::new();
    }
    range
        .filter_map(|i| {
            let x = p.x_at(i) + shift;
            let y = t.y(p.y_at(i)) * fac;
            (x >= x0 && x <= x1 && y.is_finite())
                .then(|| Vec2::new((a[0] + (x - x0) * sx) as f32, (a[1] + (y - lo) * sy) as f32))
        })
        .collect()
}

/// Whether items `first..=last` fit in `height` at their least.
fn fits(mins: &[f32], first: usize, last: usize, height: f32) -> bool {
    let need: f32 = mins[first..=last].iter().sum::<f32>() + SEP * (last - first) as f32;
    need <= height
}

/// Spinners and errors over a figure whose samples are not all there.
fn overlay(ui: &Ui, app: &App, members: &[SeriesKey], row: &RowRects) {
    let loading =
        members.iter().any(|k| matches!(app.data.get(k), Some(SeriesData::Loading) | None));
    let failed: Vec<String> = members
        .iter()
        .filter_map(|k| match app.data.get(k) {
            Some(SeriesData::Failed(e)) => {
                Some(format!("{}: {e}", app.info(*k).map_or("?", |s| s.name.as_str())))
            }
            _ => None,
        })
        .collect();
    if loading {
        let r = Rect::from_center_size(row.figure.center(), Vec2::splat(24.0));
        carbon::spinner(ui, 24.0).paint_at(ui, r);
    }
    if !failed.is_empty() {
        ui.painter().text(
            row.figure.left_top() + Vec2::new(8.0, 6.0),
            Align2::LEFT_TOP,
            failed.join("\n"),
            carbon::sans(carbon::LABEL),
            carbon::of(ui).text_error,
        );
    }
}

/// How many wheel notches turned this frame, up positive.
fn wheel_notches(ui: &Ui) -> f32 {
    ui.input(|i| {
        i.events
            .iter()
            .map(|e| match e {
                egui::Event::MouseWheel { unit, delta, .. } => {
                    let d = if delta.y != 0.0 { delta.y } else { delta.x };
                    match unit {
                        egui::MouseWheelUnit::Point => d / 50.0,
                        egui::MouseWheelUnit::Line => d,
                        egui::MouseWheelUnit::Page => d * 3.0,
                    }
                }
                _ => 0.0,
            })
            .sum()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heights_go_by_weight_and_none_is_under_its_least() {
        let h = distribute(300.0, &[(50.0, 1.0), (50.0, 2.0)]);
        assert!((h[0] - 100.0).abs() < 1e-3 && (h[1] - 200.0).abs() < 1e-3, "{h:?}");
        // The small share would be under its least: it gets that, the rest the others.
        let h = distribute(300.0, &[(120.0, 1.0), (50.0, 4.0)]);
        assert!((h[0] - 120.0).abs() < 1e-3 && (h[1] - 180.0).abs() < 1e-3, "{h:?}");
        // Not even the least fit: everything shrinks alike, and still fits.
        let h = distribute(100.0, &[(100.0, 1.0), (100.0, 1.0)]);
        assert!((h.iter().sum::<f32>() - 100.0).abs() < 1e-3, "{h:?}");
    }

    /// A figure of one line of these samples, made as the pane makes it, laid out and drawn.
    fn drawn(y: Vec<f64>, time: TimeData, stairs: bool) -> (Figure, Arc<Prepared>, i32) {
        drawn_converted(y, time, stairs, 1.0)
    }

    /// …with a unit conversion in force: every value times `factor` after the transform.
    fn drawn_converted(
        y: Vec<f64>,
        time: TimeData,
        stairs: bool,
        factor: f64,
    ) -> (Figure, Arc<Prepared>, i32) {
        let n = y.len();
        let values = Arc::new(tsmodel::Values::from(tsmodel::Data::F64(y)));
        let prepared = Arc::new(Prepared::new(values, time));
        let line = LineRecipe {
            key: SeriesKey { file: 1, series: tsmodel::SeriesId(0) },
            label: "s".into(),
            unit: String::new(),
            prepared: prepared.clone(),
            transform: Transform::default(),
            factor,
            shift: 0.0,
            stairs,
        };
        let mut f = base_figure();
        let lines = make(&mut f, &Recipe { lines: vec![line], shared: None });
        assert_eq!(lines.len(), 1);
        let points = if stairs { 2 * n - 1 } else { n };
        let held = if stairs || matches!(prepared.time, TimeData::Explicit(_)) {
            held_len(points)
        } else {
            points
        };
        assert_eq!(f.line_length(lines[0].1), held as i64);
        f.set_size(400.0, 200.0, 1.0).unwrap();
        f.reset_view().unwrap();
        (f, prepared, lines[0].1)
    }

    /// The points of the line as drawn, from the figure's corner, and in values.
    fn runs(f: &mut Figure) -> (Vec<Vec2>, Vec<[f64; 2]>) {
        let scene = f.scene().unwrap();
        let l = &scene.lines[0];
        let px = l.runs.iter().flatten().map(|p| Vec2::new(p[0] as f32, p[1] as f32)).collect();
        (px, l.values.iter().flatten().copied().collect())
    }

    #[test]
    fn a_staircase_holds_each_value_until_the_next_sample() {
        let x = tsmodel::F64s::from(vec![0.0, 1.0, 3.0, 4.0]);
        let (mut f, _, _) = drawn(vec![0.0, 2.0, 1.0, 3.0], TimeData::Explicit(x), true);
        // The scene's values are its pixels read back: as good as a pixel, not exact.
        let near = |got: &[[f64; 2]], want: &[[f64; 2]]| {
            got.len() == want.len()
                && got
                    .iter()
                    .zip(want)
                    .all(|(g, w)| (g[0] - w[0]).abs() + (g[1] - w[1]).abs() < 1e-9)
        };
        let (_, values) = runs(&mut f);
        let want =
            [[0.0, 0.0], [1.0, 0.0], [1.0, 2.0], [3.0, 2.0], [3.0, 1.0], [4.0, 1.0], [4.0, 3.0]];
        assert!(near(&values, &want), "{values:?}");
        // On an even time base too, an invalid sample a gap until the next.
        let even = TimeData::Uniform { start: 10.0, step: 0.5, len: 4 };
        let (mut f, _, _) = drawn(vec![1.0, f64::NAN, 2.0, 2.5], even, true);
        let (_, values) = runs(&mut f);
        let want = [[10.0, 1.0], [10.5, 1.0], [11.0, 2.0], [11.5, 2.0], [11.5, 2.5]];
        assert!(near(&values, &want), "{values:?}");
    }

    #[test]
    fn zoomed_in_every_sample_is_drawn_at_its_own_x() {
        // Longer than the pane has columns, shorter than twice: what plotcore draws from its
        // summary however far it is zoomed in, unless the line is padded past it.
        let n = 500;
        let x: Vec<f64> = (0..n).map(|i| i as f64 * 0.01).collect();
        let y: Vec<f64> = (0..n).map(|i| ((i / 2) % 2) as f64).collect();
        for stairs in [false, true] {
            let time = TimeData::Explicit(tsmodel::F64s::from(x.clone()));
            let (mut f, _, _) = drawn(y.clone(), time, stairs);
            f.set_x_view(0.033, 0.283).unwrap();
            let (_, values) = runs(&mut f);
            let inside: Vec<[f64; 2]> =
                values.into_iter().filter(|p| p[0] > 0.035 && p[0] < 0.28).collect();
            // Every point of the line, then those in the window.
            let want: Vec<[f64; 2]> = if stairs {
                (0..2 * n - 1).map(|k: usize| [x[k.div_ceil(2)], y[k / 2]]).collect()
            } else {
                (0..n).map(|i| [x[i], y[i]]).collect()
            };
            let want: Vec<[f64; 2]> =
                want.into_iter().filter(|p| p[0] > 0.035 && p[0] < 0.28).collect();
            let ok = inside.len() == want.len()
                && inside
                    .iter()
                    .zip(&want)
                    .all(|(g, w)| (g[0] - w[0]).abs() < 1e-6 && (g[1] - w[1]).abs() < 1e-6);
            assert!(ok, "stairs {stairs}:\n got {inside:?}\nwant {want:?}");
        }
    }

    #[test]
    fn marks_sit_on_the_samples_as_drawn() {
        let y = vec![0.5, 2.0, -1.0, 1.5, 0.0, 3.0];
        for stairs in [false, true] {
            let time = TimeData::Uniform { start: 2.0, step: 0.25, len: y.len() as u64 };
            let (mut f, p, line) = drawn(y.clone(), time, stairs);
            let (drawn, _) = runs(&mut f);
            let marks = mark_points(&mut f, line, &p, Transform::default(), 1.0, 0.0, 0..p.len());
            // A staircase's samples are every other point: the corners between are not.
            let samples: Vec<Vec2> =
                drawn.iter().step_by(1 + usize::from(stairs)).copied().collect();
            assert_eq!(marks.len(), y.len());
            for (m, d) in marks.iter().zip(&samples) {
                assert!((*m - *d).length() < 0.01, "stairs {stairs}: mark {m:?}, line {d:?}");
            }
        }
    }

    /// A unit conversion scales the line; the marks must follow it, or they would sit
    /// beside the line rather than on it.
    #[test]
    fn marks_of_a_converted_line_sit_on_the_converted_line() {
        for stairs in [false, true] {
            let time = TimeData::Uniform { start: 0.0, step: 0.5, len: 4 };
            let (mut f, p, line) = drawn_converted(vec![1.0, 4.0, 2.0, 3.0], time, stairs, 3.6);
            let (drawn, _) = runs(&mut f);
            let marks = mark_points(&mut f, line, &p, Transform::default(), 3.6, 0.0, 0..p.len());
            let samples: Vec<Vec2> =
                drawn.iter().step_by(1 + usize::from(stairs)).copied().collect();
            assert_eq!(marks.len(), 4);
            for (m, d) in marks.iter().zip(&samples) {
                assert!((*m - *d).length() < 0.01, "stairs {stairs}: mark {m:?}, line {d:?}");
            }
        }
    }

    /// The distance from `p` to the segment `a`..`b`, in points.
    fn off_segment(p: Vec2, a: Vec2, b: Vec2) -> f32 {
        let ab = b - a;
        let l2 = ab.length_sq();
        let t = if l2 == 0.0 { 0.0 } else { ((p - a).dot(ab) / l2).clamp(0.0, 1.0) };
        (p - (a + ab * t)).length()
    }

    /// Marks of a series whose values are huge -- float32 samples at 1e14, as an rpc3
    /// lognormal file keeps them -- must lie on the line at every zoom. Probes at y of 0 and
    /// 1 sat far off that view, where a pixel is counted in hundreds: they rounded to the
    /// same f32, their difference was rounding noise, and the marks came out beside the
    /// line, up to tens of points away.
    #[test]
    fn marks_of_huge_values_sit_on_the_line_at_every_zoom() {
        let mut s: u64 = 0x2545F4914F6CDD1D;
        let y: Vec<f64> = (0..7777)
            .map(|_| {
                s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let u = ((s >> 11) as f64) / ((1u64 << 53) as f64);
                (3e14 + 1e14 * u) as f32 as f64 // as the file's float32 storage holds it
            })
            .collect();
        let time = TimeData::Uniform { start: 0.0, step: 0.002, len: y.len() as u64 };
        let (mut f, p, line) = drawn(y.clone(), time, false);
        // A zoom where the fold draws every sample (100 in 400 px) and marks are shown: the
        // marks must land on the line, not beside it. At denser views the fold is a min/max
        // envelope a mark may legitimately fall between -- and `Marks::Auto` hides marks there.
        let (a, b) = (2.0, 2.2);
        f.set_x_view(a, b).unwrap();
        let _ = runs(&mut f); // the y the new x fits to, before anything is mapped.
        let (drawn, _) = runs(&mut f);
        let [x0, x1, _, _] = f.view();
        let range = p.within(x0, x1).unwrap();
        let marks = mark_points(&mut f, line, &p, Transform::default(), 1.0, 0.0, range);
        assert!(!marks.is_empty(), "view [{a}, {b}]: nothing marked");
        for m in &marks {
            let near =
                drawn.windows(2).map(|w| off_segment(*m, w[0], w[1])).fold(f32::MAX, f32::min);
            assert!(near < 0.5, "view [{a}, {b}]: mark {m:?} is {near:.1} px from the line");
        }
    }

    #[test]
    fn a_conversion_multiplies_the_values_as_drawn() {
        // m/s to km/h: every value 3.6 times as big, straight and as a staircase.
        for stairs in [false, true] {
            let even = TimeData::Uniform { start: 0.0, step: 1.0, len: 3 };
            let (mut f, _, _) = drawn_converted(vec![1.0, 2.0, 3.0], even, stairs, 3.6);
            let (_, values) = runs(&mut f);
            let want: Vec<f64> =
                if stairs { vec![3.6, 3.6, 7.2, 7.2, 10.8] } else { vec![3.6, 7.2, 10.8] };
            let got: Vec<f64> = values.iter().map(|p| p[1]).collect();
            assert_eq!(got.len(), want.len());
            for (g, w) in got.iter().zip(&want) {
                assert!((g - w).abs() < 1e-9, "stairs {stairs}: {got:?}");
            }
        }
    }

    #[test]
    fn a_group_drawn_apart_is_a_figure_a_series() {
        let k = |n| SeriesKey { file: 1, series: tsmodel::SeriesId(n) };
        let mut item = Item { id: 7, members: vec![k(1), k(2), k(3)], mode: GroupMode::Separate };
        assert_eq!(rows_of(&item).len(), 3);
        assert!(rows_of(&item).iter().all(|r| row_shared(&item, *r).is_none()));
        item.mode = GroupMode::Shared;
        assert_eq!(rows_of(&item), vec![RowId { item: 7, member: None }]);
        assert_eq!(row_shared(&item, rows_of(&item)[0]), Some(GroupMode::Shared));
        assert!(item_min(&item) < item_min(&Item { mode: GroupMode::Separate, ..item.clone() }));
    }
}
