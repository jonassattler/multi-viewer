//! The plot pane: a vertical stack of plots and groups of plots, each a plotcore figure,
//! all on one time axis, with an overview of the whole time range beneath them.
//!
//! The stack is made of rows, each one figure: a plot of one series, a group drawn in one
//! figure (one y axis, or a y axis for each series), or one plot of a group whose series are
//! drawn apart. A header of chips names what each plot or group shows; a line between two
//! rows can be dragged to give one of them room from the other. Each plot or group has its
//! Plot Options (the settings icon, or a right click on a plot or its chip): marks, and a
//! straight line or a staircase, series by series (see [`crate::style`]). Minimised, it is
//! its header and nothing else; its figures are kept for when it is opened again.
//!
//! Three things hold the stack together:
//!
//! - **One x view.** Whatever moves the time axis of one figure -- a drag, the wheel, a band,
//!   a double click, the overview -- becomes the view of every figure, to the bit: plotcore
//!   is told to take a window as it is stated (`viewAsStated`), where it would else keep
//!   each figure's near its own data, and figures of different files would drift apart. A
//!   figure that is told a new x fits its y to what is in it (plotcore's `set_x_view`) when
//!   Auto Fit Other is on, and keeps its y when it is off. The figure under the pointer never
//!   fits its y: a zoom there changes only what the user asked it to.
//! - **One pane width.** plotcore measures each figure's left gutter from its own y numbers,
//!   so figures laid out in the same rectangle would not share an x pixel for a time. Each
//!   frame, every figure is placed so that its pane starts at the widest left gutter and ends
//!   at the widest right one, measured from the scenes of the frame before. The overview's
//!   track spans exactly that pane, so it lines up with every time axis.
//! - **Whole plots only.** A figure takes egui's pointer events wherever its rectangle is,
//!   even where a scroll area hides it, so the stack never shows part of a plot: when the
//!   plots do not fit, it pages through them, a plot (or a group) at a time.
//!
//! What the mouse does in a figure is what Options ▸ Controls says. The view's gestures are
//! plotcore's, which is handed the frame's events as [`crate::controls`] translates them;
//! moving and scaling a plot by hand sets its series' shift, offset and scale here, and the
//! view holds still under it meanwhile: what moves on the screen is the line.
//!
//! A plot keeps plotcore's colours but for its grounds -- behind its numbers it is what it is
//! on, the panel or the tile of its group, and behind its lines the panel's ground, on which
//! they stand out the most -- and for the band a zoom is drawn with, which is in Carbon's
//! interactive blue. It is set in IBM Plex, its numbers in Plex Mono, as large as those of the
//! overview. What it says of the sample under the pointer is drawn here ([`crate::cursor`]).
//!
//! Over the stack is a bar with what is done to all of it: fit, equalize, a cursor in every
//! plot.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, Id, LayerId, Order, Pos2, Rect, Sense, Stroke,
    StrokeKind, Ui, UiBuilder, Vec2,
};
use plotcore::{Axis, Figure, Layer, Mark, MarkKind, TextRole};
use plotcore_egui::{PlotView, Strokes};
use tsmodel::TimeData;

use crate::app::{Action, App, LineColour, Selection, SeriesData, Transform};
use crate::carbon::{self, Dropdown, Hint, Icon};
use crate::chrome;
use crate::colourmap::{self, Scale, Swatch};
use crate::controls::{self, Axes, Snap};
use crate::cursor::{self, Hairs, Line, Note, Readout};
use crate::export::{LineLook, Plot, Row, Subject};
use crate::files::{FileId, Prepared, SeriesKey};
use crate::geo::{self, Tab};
use crate::layout::{Dragged, GroupMode, Item, ItemId, Pane, Target};
use crate::names::{FilePart, Name};
use crate::pixels::{self, Pixels};
use crate::post;
use crate::same::Same;
use crate::settings::LineMode;
use crate::slider::{Hold, Marked, Slider, STEP_INSET};
use crate::style::{self, Interp, Marks};
use crate::text;
use crate::units;

/// The bar over the stack, and the room under it.
const BAR_H: f32 = carbon::HEAD_H;
/// The panel's margins at the left and the right, which the bar reaches over.
pub const MARGIN: f32 = 8.0;
const BAR_GAP: f32 = 4.0;
/// The chips above a plot or a group: Carbon's medium tags, and 2 px around them.
const HEADER_H: f32 = 28.0;
/// The buttons at its right, and what is between them: the options are apart from the two
/// that take the plot away, and those from one another, so that none is hit for another.
const BUTTON_W: f32 = 24.0;
const BUTTON_GAP: f32 = 8.0;
const BUTTONS_APART: f32 = 20.0;
/// The grip right of a plot.
const HANDLE_W: f32 = 12.0;
/// The button that is the end of a group's chip, its icon in the middle of it.
const DETACH_W: f32 = 26.0;
/// Between two plots or groups: the line that resizes them.
const SEP: f32 = 6.0;
/// Between the plots of a group drawn apart.
const ROW_GAP: f32 = 5.0;
/// A group's lines at its top and its bottom.
const GROUP_EDGE: f32 = 3.0;
/// The overview: the track, and a line of times under it.
const OVERVIEW_H: f32 = 42.0;
pub(crate) const TRACK_H: f32 = 22.0;
const SCROLL_W: f32 = 10.0;
/// plotcore's gutter right of a pane (its `s9`, 24 by default): the handle sits close.
const RIGHT_GUTTER: f32 = 14.0;
/// What a figure's gutters are taken to be before it has drawn.
const GUTTERS: [f32; 2] = [NUMBERS_W + 18.0, RIGHT_GUTTER];
/// The room for the numbers of a y axis, and the gap to the pane.
const NUMBERS_W: f32 = 52.0;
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
    pub label: Name,
    pub colour: Option<Swatch>,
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
    /// The overview's track, and the steps marked on it with what each is written as.
    pub track: Rect,
    pub steps: Vec<(f64, String)>,
    /// What the overview says the window starts and stops at; None when it is everything.
    pub shown: Option<[String; 2]>,
    /// And when the paths were there that are pointed at on the map.
    pub marks: Vec<Marked>,
    /// Items not shown because the stack is paged.
    pub hidden: usize,
    /// The bar's buttons: Fit, Equalize, Export All, Multi Cursor.
    pub bar: [Rect; 4],
    /// The cursors: that of the plot under the pointer, then with Multi Cursor the others'.
    pub cursors: Vec<Said>,
    /// And those that are pinned.
    pub pinned: Vec<Said>,
    /// The items of a plot's context menu while it is open, its submenus' among them.
    pub menu: Vec<(String, Rect)>,
    /// What says on a band that is drawn over a plot what it is of, a line each.
    pub band_marks: Vec<Vec<Pos2>>,
    /// The numbers beside it, those of its two corners last.
    pub band_says: Vec<String>,
}

impl Default for Geometry {
    fn default() -> Self {
        Geometry {
            stack: Rect::NOTHING,
            items: Vec::new(),
            pane_x: None,
            track: Rect::NOTHING,
            steps: Vec::new(),
            shown: None,
            marks: Vec::new(),
            hidden: 0,
            bar: [Rect::NOTHING; 4],
            cursors: Vec::new(),
            pinned: Vec::new(),
            menu: Vec::new(),
            band_marks: Vec::new(),
            band_says: Vec::new(),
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
    /// The button that puts its series on the map, where there is one; that of its Export menu, the
    /// ⚙ that opens its Plot Options, and the buttons that minimise and remove it.
    pub map: Option<Rect>,
    pub export: Rect,
    pub options: Rect,
    pub collapse: Rect,
    pub close: Rect,
    pub handle: Rect,
    /// The chip of each series named in the header, and the sign on it of one that is on the map.
    pub chips: Vec<(SeriesKey, Rect)>,
    pub on_map: Vec<(SeriesKey, Rect)>,
    /// The icon on a group's chip that takes its plot out of the group.
    pub detach: Vec<(SeriesKey, Rect)>,
    pub rows: Vec<RowRects>,
    /// What is outlined of it in the colour of a path on the map.
    pub outlines: Vec<(Rect, Color32)>,
}

/// A plot's cursor as drawn: the sample its crosshair is on, at `at` in the window and `x` in
/// time; what is said beside the samples; and the time, on the x axis.
#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    pub row: RowId,
    /// The series that sample is of.
    pub key: SeriesKey,
    pub at: Pos2,
    pub x: f64,
    pub boxes: Vec<Readout>,
    pub time: Readout,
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
    paint: Option<Paint>,
    /// What each line was dressed in.
    colours: Vec<Dress>,
    /// The series whose samples were marked last frame, and how many marks each had.
    marked: HashMap<SeriesKey, usize>,
    /// The window of a series' own y axis, before any zoom, where it is kept: plotcore fits
    /// such an axis to its line, and one that followed a line moved by hand would leave the
    /// line where it was and move the numbers instead.
    own: HashMap<SeriesKey, [f64; 2]>,
}

/// What a figure's lines were made from; when it differs, the lines are made again. Their
/// colours are not in it: a colour is set on a line as it is.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Built {
    /// Each series, its samples, its transform and unit conversion, and whether it is a
    /// staircase.
    members: Vec<(SeriesKey, MadeOf, [u64; 4], bool)>,
    /// Several series in one figure, and how.
    shared: Option<GroupMode>,
}

/// The samples of a series: which those are, or why there are none.
#[derive(Clone, Debug, PartialEq)]
enum MadeOf {
    Unplaced,
    Loading,
    Nothing,
    Samples(Same<Prepared>),
}

/// A plot being moved by hand, with the transform modifier: what was taken hold of is kept
/// under the pointer. That is a value and not a place on the screen, as the figure may change
/// its size meanwhile: the right panel, shown the series, takes the width it needs.
#[derive(Clone, Copy, Debug)]
struct Hand {
    row: RowId,
    key: SeriesKey,
    /// The time and the value under the pointer then, and the series' transform.
    from: [f64; 2],
    start: Transform,
    /// What its values are multiplied by after the transform.
    factor: f64,
    /// It is a drag by now, and not a click that shook a little.
    moving: bool,
}

impl Hand {
    /// The series' transform that has what was taken hold of under the pointer.
    fn at(&self, under: &Under, axes: Axes) -> Transform {
        let moved = |start: f64, by: f64, pixel: f64| {
            // A scale of 0 has a line no offset moves.
            if by == 0.0 || !by.is_finite() {
                start
            } else {
                to_pixel(start + by, pixel)
            }
        };
        let mut t = self.start;
        if axes.x() {
            t.shift = moved(t.shift, under.value[0] - self.from[0], under.pixel[0]);
        }
        if axes.y() {
            let scale = t.scale * self.factor;
            let by = (under.value[1] - self.from[1]) / scale;
            t.offset = moved(t.offset, by, under.pixel[1] / scale);
        }
        t
    }
}

/// What is under a place on a figure: the time and the value on a line's axes, past the pane's
/// edges too, and what a pixel is worth there.
struct Under {
    value: [f64; 2],
    pixel: [f64; 2],
}

/// `v` without the digits nobody can see, a pixel being worth `pixel`: to a tenth of one or
/// less, so that what stands in the right panel can be read.
fn to_pixel(v: f64, pixel: f64) -> f64 {
    let digits = -(pixel.abs() / 10.0).log10().floor();
    round_to(v, digits)
}

/// `v` to `digits` places after the point, or, below nought, before it.
fn round_to(v: f64, digits: f64) -> f64 {
    if !digits.is_finite() {
        return v;
    }
    let p = 10f64.powi(digits.abs().min(300.0) as i32);
    let r = if digits >= 0.0 { (v * p).round() / p } else { (v / p).round() * p };
    if r.is_finite() {
        r
    } else {
        v
    }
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
    /// The drag on the overview.
    hold: Option<Hold>,
    /// Where a button went down for a drag that plotcore is to have.
    pressed: controls::Pressed,
    /// The x window as that drag began.
    dragged_from: Option<[f64; 2]>,
    /// The plot being moved by hand.
    hand: Option<Hand>,
    /// The series last scaled by the wheel and where the pointer was: it goes on being the
    /// one while the pointer stays, though its line has moved from under it.
    scaled: Option<(SeriesKey, Pos2)>,
    /// Figures whose series were moved or scaled by hand: they keep their y until their
    /// lines are made again, wherever the pointer is by then.
    held: HashSet<RowId>,
    /// A figure of nothing, asked how the time axis is numbered: the overview's steps are
    /// the plots' own.
    ruler: Option<Figure>,
    /// The cursors that stay, in the order they were pinned, and the sample the last right click
    /// on a plot was on, which its menu can pin.
    pub pins: Vec<Pin>,
    pointed: Option<Pin>,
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

/// The figures an item is drawn as: none while it is minimised.
pub fn rows_of(item: &Item) -> Vec<RowId> {
    if item.collapsed {
        Vec::new()
    } else {
        figures_of(item)
    }
}

/// The figures an item has, shown or not.
fn figures_of(item: &Item) -> Vec<RowId> {
    if item.is_group() && item.mode == GroupMode::Separate {
        item.members.iter().map(|&k| RowId { item: item.id, member: Some(k) }).collect()
    } else {
        vec![RowId { item: item.id, member: None }]
    }
}

/// The series a row draws.
pub(crate) fn row_members(item: &Item, row: RowId) -> Vec<SeriesKey> {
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
pub(crate) fn distribute(total: f32, rows: &[(f32, f32)]) -> Vec<f32> {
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
    pub fn start_drag(&mut self, what: Dragged, label: Name, colour: Option<Swatch>) {
        self.drag = Some(Drag { what, label, colour });
        self.target = None;
    }

    /// Whether a point is over a figure: the wheel there is the figure's, and pages nothing.
    pub fn over_plot(&self, p: Pos2) -> bool {
        self.last.rows().any(|r| r.figure.contains(p))
    }

    /// As much height for every figure, whatever the lines between them were dragged to.
    pub fn equalize(&mut self) {
        self.weights = self.model.items.iter().flat_map(figures_of).map(|row| (row, 1.0)).collect();
    }

    /// Every figure back to the whole range.
    pub fn fit_all(&mut self) {
        self.x_view = self.extent;
        self.x_follow = true;
        for fig in self.figs.values_mut() {
            let _ = fig.view.figure.reset_view();
            free_axes(fig);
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

    /// What is seen of the y axis a plotted series is drawn against, for tests.
    pub fn axis_of(&mut self, key: SeriesKey) -> Option<[f64; 2]> {
        let (row, line) = self.line_of(key)?;
        axis_seen(self.figs.get_mut(&row)?, line)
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

    /// How large an item's plots are in the window, or with none all of them.
    pub fn drawn_size(&self, item: Option<ItemId>) -> Vec2 {
        let stack = self.last.stack;
        let whole = Vec2::new((stack.width() - HANDLE_W).max(1.0), stack.height().max(1.0));
        let Some(item) = item else { return whole };
        let drawn = self.last.items.iter().find(|i| i.id == item).and_then(|i| {
            let (first, last) = (i.rows.first()?, i.rows.last()?);
            Some(Vec2::new(first.column.width(), last.column.bottom() - first.column.top()))
        });
        // Minimised, it has no size: one is as good as another.
        drawn.filter(|s| s.min_elem() > 1.0).unwrap_or_else(|| {
            let rows = self.model.item(item).map_or(1, |i| figures_of(i).len());
            Vec2::new(whole.x, 240.0 * rows as f32)
        })
    }

    /// What there is to draw of some items, as they are shown now.
    pub fn subject(&self, app: &App, items: &[ItemId]) -> Subject {
        let offsets = app.file_offsets(self.align_starts);
        let there = items.iter().filter_map(|&id| self.model.item(id));
        let plots: Vec<Plot> = there.map(|item| self.plot(app, item, &offsets)).collect();
        let loading = plots.iter().flat_map(|p| &p.rows).any(|r| r.loading);
        Subject {
            plots,
            map: None,
            x: self.x_view.or(self.extent),
            whole: self.extent,
            clock: !app.settings.only_seconds,
            drawing: app.settings.line_mode,
            units: app.settings.units_in_readout,
            pins: self.pins.clone(),
            loading,
        }
    }

    fn plot(&self, app: &App, item: &Item, offsets: &HashMap<FileId, f64>) -> Plot {
        let rows = figures_of(item).into_iter().map(|id| {
            let (members, shared) = (row_members(item, id), row_shared(item, id));
            let recipe = recipe(app, &members, shared, offsets);
            let fig = self.figs.get(&id).filter(|f| !f.lines.is_empty());
            let looks = recipe.lines.iter().map(|l| LineLook {
                parts: app.parts(l.key, &l.unit),
                colours: [false, true].map(|dark| app.colour_in(l.key, dark)),
                scale: app.plot_scale(l.key),
                style: app.style(l.key),
                marked: fig.is_some_and(|f| f.marked.contains_key(&l.key)),
            });
            // A plot out of sight is not moved along in time: it is fitted to it once it is in
            // sight again, or keeps its y, as it would there.
            let seen = fig.map(|f| (f, f.view.figure.view())).filter(|(_, v)| {
                let shown = self.x_view.is_some_and(|x| same_window([v[0], v[1]], x));
                shown || !app.settings.auto_fit_other
            });
            let loading =
                members.iter().any(|k| matches!(app.data.get(k), Some(SeriesData::Loading) | None));
            Row {
                id,
                built: signature(app, &members, shared, offsets),
                looks: looks.collect(),
                recipe,
                y: seen.map(|(_, v)| [v[2], v[3]]),
                own: seen.map(|(f, _)| f.own.clone()).unwrap_or_default(),
                weight: self.weight(item, id),
                loading,
            }
        });
        Plot { item: item.id, rows: rows.collect() }
    }

    fn weight(&self, item: &Item, row: RowId) -> f32 {
        self.weights.get(&row).copied().unwrap_or_else(|| row_size(item, row).1)
    }
}

/// The whole x range of what is plotted, shifts included; with nothing plotted, of what is on the
/// map.
fn extent(app: &App, model: &Pane, offsets: &HashMap<FileId, f64>) -> Option<[f64; 2]> {
    let mut out: Option<[f64; 2]> = None;
    let on_map = app.geo.on_map().iter().copied().filter(|_| model.is_empty());
    for key in model.plotted().chain(on_map) {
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
                _ if app.unplaced(key).is_some() => MadeOf::Unplaced,
                Some(SeriesData::Ready(p)) => MadeOf::Samples(Same::of(p)),
                Some(SeriesData::Loading) => MadeOf::Loading,
                _ => MadeOf::Nothing,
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
/// release build); a transformed or shifted copy costs a little more.
fn build_cost(app: &App, members: &[SeriesKey]) -> u64 {
    members
        .iter()
        .map(|k| match app.data.get(k) {
            Some(SeriesData::Ready(p)) if app.unplaced(*k).is_none() => {
                let n = p.len() as u64;
                // Samples that are not f64 are made so first.
                let convert = if p.is_f64() { 0 } else { n };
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
pub(crate) fn base_figure() -> Figure {
    let mut figure = Figure::new();
    // The header names the series; the right panel moves and scales them.
    let _ = figure.set_bool("legend", false);
    let _ = figure.set_bool("lineGestures", false);
    // Shift is y, Control x and neither both: what Controls::translate says it in.
    let _ = figure.set_text("zoomModifiers", "keycaps");
    // Every figure shows the window it is given, however far past its own data that is.
    let _ = figure.set_bool("viewAsStated", true);
    let _ = figure.set_style("s9", f64::from(RIGHT_GUTTER));
    // What is read off it is said by `cursors`.
    let _ = figure.set_bool("readout", false);
    // Its numbers as large as the overview's, and its names; an exponent a little smaller.
    for role in TextRole::ALL {
        let size = if role == TextRole::TickMinor { EXPONENT } else { carbon::LABEL };
        let _ = figure.set_style(role.style_name(), f64::from(size));
    }
    // Room for numbers of six characters, so that the pane stays where it is while they change.
    let _ = figure.set_style("labelMargin", f64::from(NUMBERS_W));
    // Carbon's corners are square.
    let _ = figure.set_style("radius", 0.0);
    figure
}

/// The edge around a line that has a colour for each of its values, which is seen where the line
/// itself hardly is: how wide it is, and how much there is of it.
const EDGE_W: f64 = 0.75;
const EDGE: f64 = 0.4;

/// What a line is drawn in.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Dress {
    pub colour: Option<plotcore::Rgba>,
    /// The colours of its values as they are drawn, if it has one for each.
    pub scale: Option<Scale>,
    pub width: f32,
    pub dark: bool,
}

impl Dress {
    pub fn put_on(&self, f: &mut Figure, line: i32) {
        let mapped = self.scale.is_some();
        // An axis of its own is written in the line's one colour, which a line in a colour map has
        // nowhere else: the bar says whose axis it is.
        let ink = carbon::tokens(self.dark).text_primary;
        let colour = if mapped { Some(rgba(ink, 1.0)) } else { self.colour };
        let _ = f.set_line_colour(line, colour);
        let stops = self.scale.as_ref().map(Scale::stops).unwrap_or_default();
        let _ = f.set_line_value_colours(line, &stops);
        let _ = f.set_line_bool(line, "valueBar", mapped);
        let _ = f.set_line_number(line, "width", f64::from(self.width));
        let edge = || (rgba(ink, EDGE), EDGE_W);
        let _ = f.set_line_casing(line, mapped.then(edge));
    }
}

/// The exponent of a number written as a power, beside its base of [`carbon::LABEL`].
const EXPONENT: f32 = 10.0;

/// A figure as it is shown: numbers in Plex Mono, names in Plex Sans.
pub(crate) fn view_of(figure: Figure) -> PlotView {
    let mut view = PlotView::new(figure);
    for role in TextRole::ALL {
        view.set_family(role, font_of(role).family);
    }
    view
}

/// What a figure's texts are set in.
pub(crate) fn font_of(role: TextRole) -> egui::FontId {
    match role {
        TextRole::Tick => carbon::mono(carbon::LABEL),
        TextRole::TickMinor => carbon::mono(EXPONENT),
        _ => carbon::sans(carbon::LABEL),
    }
}

fn new_fig(label: &str) -> Fig {
    Fig {
        view: view_of(base_figure()).with_label(label),
        built: None,
        lines: Vec::new(),
        gutters: None,
        fit: None,
        paint: None,
        colours: Vec::new(),
        marked: HashMap::new(),
        own: HashMap::new(),
    }
}

/// The window plotcore gives the own axis of a line from `lo` to `hi`: a little air around it.
fn padded((lo, hi): (f64, f64)) -> [f64; 2] {
    let air = if hi > lo { (hi - lo) * 0.05 } else { 1.0 };
    [lo - air, hi + air]
}

/// Keep a series' own y axis as it is, from before the series is moved. Only a line of a group
/// with an axis each has one: on a common axis the view is what holds still.
fn keep_axis(fig: &mut Fig, key: SeriesKey) {
    if fig.built.as_ref().and_then(|b| b.shared) != Some(GroupMode::Shared) {
        return;
    }
    let Some(&(_, line)) = fig.lines.iter().find(|(k, _)| *k == key) else { return };
    if let Ok(extent) = fig.view.figure.line_extent(line) {
        fig.own.entry(key).or_insert(padded(extent));
    }
}

/// The own axes that are kept, put back on lines that were made again: plotcore has an axis
/// as what it fits to the line, that moved and scaled.
fn put_axes(fig: &mut Fig) {
    own_axes(&mut fig.view.figure, &fig.lines, &fig.own);
}

/// Give the lines of a figure these windows as their own axes.
pub(crate) fn own_axes(
    f: &mut Figure,
    lines: &[(SeriesKey, i32)],
    own: &HashMap<SeriesKey, [f64; 2]>,
) {
    for (key, line) in lines {
        let Some(&[lo, hi]) = own.get(key) else { continue };
        let Ok(extent) = f.line_extent(*line) else { continue };
        let [a, b] = padded(extent);
        let (scale, shift) = ((b - a) / (hi - lo), (lo + hi) / 2.0 - (a + b) / 2.0);
        if scale > 0.0 && scale.is_finite() && shift.is_finite() {
            let _ = f.set_line_number(*line, "scale", scale);
            let _ = f.set_line_number(*line, "shift", shift);
        }
    }
}

/// Every own axis fitted to its line again.
fn free_axes(fig: &mut Fig) {
    for key in std::mem::take(&mut fig.own).into_keys() {
        if let Some((_, line)) = fig.lines.iter().find(|(k, _)| *k == key) {
            let _ = fig.view.figure.set_line_number(*line, "scale", 1.0);
            let _ = fig.view.figure.set_line_number(*line, "shift", 0.0);
        }
    }
}

/// The series whose line is drawn at `local`, from the figure's corner.
fn series_at(fig: &mut Fig, local: Vec2) -> Option<SeriesKey> {
    let line = fig
        .view
        .figure
        .line_at(f64::from(local.x), f64::from(local.y), 8.0)
        .or_else(|| line_under(fig.view.last_scene()?, local, 6.0))?;
    fig.lines.iter().find(|(_, l)| *l == line).map(|(k, _)| *k)
}

/// The series a gesture on a plot at `local` is for: a figure's only one, else the one whose
/// line is there, else the selected one if it is in this figure.
fn series_meant(fig: &mut Fig, local: Vec2, selection: Selection) -> Option<SeriesKey> {
    if let [(key, _)] = fig.lines[..] {
        return Some(key);
    }
    series_at(fig, local).or_else(|| match selection {
        Selection::Series(k) => fig.lines.iter().any(|(l, _)| *l == k).then_some(k),
        _ => None,
    })
}

/// What is at `local`, from the figure's corner, on the axes of a series' line.
fn under(fig: &mut Fig, key: SeriesKey, local: Vec2) -> Option<Under> {
    let (_, line) = *fig.lines.iter().find(|(k, _)| *k == key)?;
    let (x, y, w, h) = {
        let a = &fig.view.last_scene()?.area;
        (a.x, a.y, a.width, a.height)
    };
    // plotcore clamps a place to the pane: two corners of it say what is beyond as well.
    let f = &mut fig.view.figure;
    let (a, b) = (f.data_at(x, y, Some(line))?, f.data_at(x + w, y + h, Some(line))?);
    let pixel = [(b[0] - a[0]) / w, (b[1] - a[1]) / h];
    let value =
        [a[0] + (f64::from(local.x) - x) * pixel[0], a[1] + (f64::from(local.y) - y) * pixel[1]];
    pixel.iter().chain(&value).all(|v| v.is_finite()).then_some(Under { value, pixel })
}

/// Show all of a figure along one axis, and leave the other as it is.
fn reset_along(figure: &mut Figure, axes: Axes) {
    let was = figure.view();
    let _ = figure.reset_view();
    let all = figure.view();
    let x = if axes.x() { &all } else { &was };
    let y = if axes.y() { &all } else { &was };
    let _ = figure.set_view(x[0], x[1], y[2], y[3]);
}

/// What is seen of the y axis of a figure's line, its own or that of all of them: from the foot
/// of the pane to its top.
fn axis_seen(fig: &mut Fig, line: i32) -> Option<[f64; 2]> {
    let (x, y, h) = fig.view.last_scene().map(|s| (s.area.x, s.area.y, s.area.height))?;
    let f = &mut fig.view.figure;
    let mut at = |y: f64| f.data_at(x, y, Some(line)).map(|v| v[1]);
    Some([at(y + h)?, at(y)?])
}

/// Fit a figure along one axis to the samples it shows now, as it would be fitted were they all
/// there is of its series; the other axis stays. With fewer of them than make a range, so does
/// this one.
fn fit_shown(app: &App, fig: &mut Fig, axes: Axes, offsets: &HashMap<FileId, f64>) {
    let [x0, x1, y0, y1] = fig.view.figure.view();
    let own = fig.built.as_ref().and_then(|b| b.shared) == Some(GroupMode::Shared);
    // Those at an edge are in it, whatever the last digit of the window.
    let air = |a: f64, b: f64| (b - a).abs() * 1e-9;
    let mut x = (f64::INFINITY, f64::NEG_INFINITY);
    let mut y = x;
    let mut axis = Vec::new();
    for (key, line) in fig.lines.clone() {
        let Some(samples) = Samples::plotted(app, key, offsets) else { continue };
        // What the line's own axis shows, where it has one.
        let window = if own { axis_seen(fig, line) } else { Some([y0, y1]) };
        let Some(window) = window else { continue };
        let shown = shown_of(samples, [x0, x1], window, air(x0, x1));
        if let Some([a, b, lo, hi]) = shown {
            x = (x.0.min(a), x.1.max(b));
            y = (y.0.min(lo), y.1.max(hi));
        }
        axis.push((key, shown.map_or(window, |[.., lo, hi]| padded((lo, hi)))));
    }
    if axes.x() && x.1 > x.0 {
        let _ = fig.view.figure.set_view(x.0, x.1, y0, y1);
    }
    if !axes.y() || y.1 < y.0 {
        return;
    }
    if own {
        // Each on its own, and the view all of them: a line that shows nothing keeps its axis
        // as it is seen.
        reset_along(&mut fig.view.figure, Axes::Y);
        fig.own.extend(axis);
        put_axes(fig);
    } else {
        let [lo, hi] = padded(y);
        let _ = fig.view.figure.set_view(x0, x1, lo, hi);
    }
}

/// The samples of a plotted series, and what is done to them before they are drawn.
#[derive(Clone, Copy)]
pub(crate) struct Samples<'a> {
    of: &'a Prepared,
    transform: Transform,
    /// What to multiply values by, last, after the transform: a unit conversion.
    factor: f64,
    /// Its shift and its file's place on the time axis.
    shift: f64,
}

impl<'a> Samples<'a> {
    /// Those of a series that is plotted, once they are there.
    fn plotted(app: &'a App, key: SeriesKey, offsets: &HashMap<FileId, f64>) -> Option<Self> {
        let Some(SeriesData::Ready(of)) = app.data.get(&key) else { return None };
        let transform = app.transform(key);
        let factor = app.conversion(key).map_or(1.0, |c| c.factor);
        let shift = transform.shift + offsets.get(&key.file).copied().unwrap_or(0.0);
        Some(Samples { of, transform, factor, shift })
    }

    /// The one nearest to a time, of those from `x0` to `x1`.
    fn shown_near(&self, time: f64, [x0, x1]: [f64; 2]) -> Option<usize> {
        let i = self.of.nearest(time - self.shift)?;
        // The nearest of all can be just past the end.
        match self.of.within(x0 - self.shift, x1 - self.shift) {
            Some(shown) if shown.is_empty() => None,
            Some(shown) => Some(i.clamp(shown.start, shown.end - 1)),
            None => Some(i),
        }
    }

    /// The time and the value of one as they are drawn.
    fn x(&self, i: usize) -> f64 {
        self.of.x_at(i) + self.shift
    }

    fn y(&self, i: usize) -> f64 {
        self.transform.y(self.of.y_at(i)) * self.factor
    }
}

/// The range in time and in value, `[x0, x1, y0, y1]`, of the samples of a series that are in a
/// window. None if none is. Within `air` of the window's ends in time is in it.
fn shown_of(
    samples: Samples<'_>,
    [x0, x1]: [f64; 2],
    [lo, hi]: [f64; 2],
    air: f64,
) -> Option<[f64; 4]> {
    let (p, shift) = (samples.of, samples.shift);
    let range = p.within(x0 - shift - air, x1 - shift + air).unwrap_or(0..p.len());
    let mut out: Option<[f64; 4]> = None;
    for i in range {
        let (x, y) = (samples.x(i), samples.y(i));
        // Out of order, or without a value, it can be anywhere.
        if !(x >= x0 - air && x <= x1 + air && y >= lo && y <= hi) {
            continue;
        }
        let [a, b, c, d] = out.unwrap_or([x, x, y, y]);
        out = Some([a.min(x), b.max(x), c.min(y), d.max(y)]);
    }
    out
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
pub(crate) struct Recipe {
    pub lines: Vec<LineRecipe>,
    pub shared: Option<GroupMode>,
}

pub(crate) struct LineRecipe {
    pub key: SeriesKey,
    label: String,
    pub unit: String,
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

impl Recipe {
    /// The unit the one y axis is named after: that of its series, if it is the same for all.
    pub fn common_unit(&self) -> Option<&str> {
        if !matches!(self.shared, None | Some(GroupMode::Same)) {
            return None;
        }
        let mut units = self.lines.iter().map(|l| l.unit.as_str());
        let first = units.next()?;
        units.all(|u| u == first).then_some(first)
    }
}

impl LineRecipe {
    pub fn samples(&self) -> Samples<'_> {
        let LineRecipe { prepared, transform, factor, shift, .. } = self;
        Samples { of: prepared, transform: *transform, factor: *factor, shift: *shift }
    }
}

/// The unit a series' values are drawn in: a conversion replaces the file's with what the
/// values become.
pub(crate) fn unit_shown(app: &App, key: SeriesKey) -> String {
    let converted = app.conversion(key).map(|c| c.label);
    units::shown(&converted.unwrap_or_else(|| app.unit_of(key).label().to_owned()))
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
            app.info(key)?;
            if app.unplaced(key).is_some() {
                return None;
            }
            let transform = app.transform(key);
            Some(LineRecipe {
                key,
                label: app.label(key).to_string(),
                unit: unit_shown(app, key),
                prepared: p.clone(),
                transform,
                factor: app.conversion(key).map_or(1.0, |c| c.factor),
                shift: transform.shift + offsets.get(&key.file).copied().unwrap_or(0.0),
                stairs: app.style(key).line == Interp::Staircase,
            })
        })
        .collect();
    Recipe { lines, shared }
}

/// Make a figure's lines again from its series' samples; the lines made, by series.
pub(crate) fn make(f: &mut Figure, recipe: &Recipe) -> Vec<(SeriesKey, i32)> {
    let _ = f.clear();
    let mut lines = Vec::new();
    for r in &recipe.lines {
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
        let Ok(line) = line else { continue };
        set_time(f, line, &r.prepared.time, r.shift);
        // Each value held until the next sample, the step drawn by plotcore: its points are
        // the samples and nothing else, so what is read off it and marked on it is data.
        let _ = f.set_line_bool(line, "steps", r.stairs);
        if recipe.shared.is_some() {
            let _ = f.set_line_text(line, "axisLabel", &r.unit);
            let _ = f.set_line_bool(line, "ownAxis", recipe.shared == Some(GroupMode::Shared));
        }
        lines.push((r.key, line));
    }
    let _ = f.set_text("yLabel", recipe.common_unit().unwrap_or_default());
    lines
}

/// A figure made on another thread: its lines, and what they were made from.
struct Made {
    row: RowId,
    built: Built,
    figure: Figure,
    lines: Vec<(SeriesKey, i32)>,
    look: Look,
}

/// How a figure is painted: the theme, how its lines are drawn, how its time axis is
/// written, and its grounds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Paint {
    pub dark: bool,
    pub drawing: LineMode,
    /// The time as a clock, rather than in seconds.
    pub clock: bool,
    /// Behind the numbers: what the figure is on.
    pub ground: Color32,
    /// Behind the lines.
    pub pane: Color32,
    /// Whether plotcore has its crosshair on the sample nearest to the pointer.
    pub crosshair: bool,
}

impl Paint {
    pub fn apply(&self, f: &mut Figure) {
        let _ = f.set_bool("dark", self.dark);
        let _ = f.set_bool("cursor", self.crosshair);
        let _ = f.set_text("drawing", self.drawing.name());
        let _ = f.set_bool("xClock", self.clock);
        let _ = f.set_colour("groundColour", rgba(self.ground, 1.0));
        let _ = f.set_colour("paneColour", rgba(self.pane, 1.0));
        // The band of a zoom, along one axis or both, as whatever a drag selects here is
        // drawn, and its numbers in the box the readouts are in.
        let t = carbon::tokens(self.dark);
        let (ground, ink) = cursor::inverse(t);
        let _ = f.set_colour("bandFillColour", rgba(t.interactive, f64::from(SELECTS)));
        let _ = f.set_colour("bandEdgeColour", rgba(t.interactive, 1.0));
        let _ = f.set_colour("readoutGroundColour", rgba(ground, 1.0));
        let _ = f.set_colour("readoutInkColour", rgba(ink, 1.0));
    }
}

/// An opaque colour as plotcore has them, at `alpha`.
pub(crate) fn rgba(c: Color32, alpha: f64) -> plotcore::Rgba {
    let part = |v: u8| f64::from(v) / 255.0;
    plotcore::Rgba::new(part(c.r()), part(c.g()), part(c.b()), alpha)
}

/// How much of the interactive blue is over what a drag would select or drop into.
pub(crate) const SELECTS: f32 = 0.12;

/// What says what a band over a plot is of, in `pane`: in the blue of its edge, and off what is
/// drawn there by a line of the ground.
fn paint_band_marks(ui: &Ui, pane: Rect, marks: &[Vec<Pos2>]) {
    /// How wide they are, and how much of that is outside of the band, whose own edge is the rest.
    const WIDE: f32 = 3.0;
    const OUT: f32 = 1.0;
    let (t, px) = (carbon::of(ui), Pixels::of(ui));
    // They are beyond the edge of the pane, if the band goes to that.
    let p = ui.painter().with_clip_rect(pane.expand(WIDE).intersect(ui.clip_rect()));
    let pieces = px.along_sides(marks, WIDE, OUT);
    let off = px.wide(1.0);
    pixels::fill(&p, pieces.iter().map(|piece| piece.expand(off)), t.background);
    pixels::fill(&p, pieces, t.interactive);
}

/// `rect` as where a drag would drop what it holds.
fn paint_target(p: &egui::Painter, t: &carbon::Tokens, rect: Rect) {
    let fill = t.interactive.gamma_multiply(SELECTS);
    let edge = Stroke::new(2.0, t.interactive);
    p.rect(rect, CornerRadius::ZERO, fill, edge, StrokeKind::Inside);
}

/// What files can be dropped on, `rect`, while some are held over the window: wherever in it
/// they are dropped, they are opened. `rect`, if it is shown.
pub fn file_drop(ui: &Ui, rect: Rect) -> Option<Rect> {
    if ui.input(|i| i.raw.hovered_files.is_empty()) {
        return None;
    }
    let t = carbon::of(ui);
    let p = ui.ctx().layer_painter(LayerId::new(Order::Foreground, Id::unique("file drop")));
    paint_target(&p, t, rect);
    // On a ground of its own: there can be anything under it.
    let font = carbon::sans(carbon::BODY);
    let says = p.layout_no_wrap("Drop to open".to_owned(), font, t.text_on_color);
    let ground = Rect::from_center_size(rect.center(), says.size() + Vec2::new(32.0, 14.0));
    p.rect_filled(ground, CornerRadius::ZERO, t.button_primary);
    p.galley(ground.center() - says.size() / 2.0, says, t.text_on_color);
    Some(rect)
}

/// How a figure is to look, given to one made on another thread so that it is ready to be
/// shown: a figure's first view of lines of millions of samples costs milliseconds too.
#[derive(Clone, Copy, PartialEq)]
struct Look {
    paint: Paint,
    fit: Option<[f64; 2]>,
    x_view: Option<[f64; 2]>,
    /// The size it was last shown at, and the pixels per point.
    size: Option<(Vec2, f32)>,
}

impl Look {
    fn apply(&self, f: &mut Figure) {
        self.paint.apply(f);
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

/// The plots; and in Geospatial the map over them, of where they were recorded. The plots are
/// drawn first: what they say is under the pointer is marked on the map in the same frame.
pub fn show(ui: &mut Ui, app: &mut App) {
    let full = ui.available_rect_before_wrap();
    let mapped = app.geo.tab == Tab::Geospatial;
    let room = if mapped { geo::map::split(full, app.settings.map_share)[2] } else { full };
    let mut acts = Vec::new();
    // From edge to edge of the panel.
    let bar = Rect::from_min_size(room.min, Vec2::new(room.width(), BAR_H));
    let bar = bar.expand2(Vec2::new(MARGIN, 0.0));
    let empty = app.pane.model.is_empty();
    let buttons = top_bar(ui, app, bar, empty, &mut acts);
    let stack = room.with_min_y(bar.bottom() + BAR_GAP);
    if mapped {
        geo::map::point(ui, app);
    } else {
        app.map.pointed.clear();
    }
    let mut below = ui.new_child(UiBuilder::new().max_rect(stack).id_salt("stack"));
    let mut pane = std::mem::take(&mut app.pane);
    pane.last.bar = buttons;
    pane.frame(&mut below, app, &mut acts);
    app.pane = pane;
    app.geo.last.map = None;
    if mapped {
        geo::map::show(ui, app, full);
    } else {
        app.map.last = geo::map::Geometry::default();
    }
    ui.advance_cursor_after_rect(full);
    for a in acts {
        app.act(a);
    }
}

/// What is done to every plot at once, over them all: the buttons Fit, Equalize and Export All,
/// and at the right the tick of Multi Cursor, which stays on. The buttons are icons alone, and
/// the tick is without its name, where there is no room for them.
fn top_bar(ui: &mut Ui, app: &App, bar: Rect, empty: bool, acts: &mut Vec<Action>) -> [Rect; 4] {
    const MULTI: &str = "Multi Cursor";
    carbon::head_line(ui, bar);
    let buttons = [
        (Icon::FitToScreen, "Fit", "Show everything in every plot, as a double click does"),
        (Icon::HorizontalView, "Equalize", "Give every plot the same height"),
        (Icon::Export, "Export All", "Copy or save every plot, as one picture or a file each"),
    ];
    let widths = buttons.map(|(_, name, _)| carbon::tool_width(ui, name));
    let tick = carbon::checkbox_width(ui, MULTI);
    let room = bar.width() - 2.0 * MARGIN;
    let named = widths.iter().sum::<f32>() + tick <= room;
    let says = named || 3.0 * BAR_H + tick <= room;
    let mut x = bar.left();
    let mut rects = [Rect::NOTHING; 4];
    let mut clicked = [false; 3];
    for (i, (icon, name, hint)) in buttons.into_iter().enumerate() {
        let width = if named { widths[i] } else { BAR_H };
        let rect = Rect::from_min_size(Pos2::new(x, bar.top()), Vec2::new(width, BAR_H));
        x += width;
        let hint = if named { hint.to_owned() } else { format!("{name}: {hint}") };
        let id = Id::unique(("plot tool", i));
        let response = carbon::tool_button(ui, rect, id, icon, named.then_some(name), !empty);
        rects[i] = rect;
        clicked[i] = !empty && response.clicked();
        response.hint(hint);
    }
    if clicked[0] {
        acts.push(Action::FitAll);
    }
    if clicked[1] {
        acts.push(Action::Equalize);
    }
    if clicked[2] {
        acts.push(Action::ExportAll);
    }
    // It can be set before there is a plot.
    let mut multi = app.settings.multi_cursor;
    let width = if says { tick } else { 16.0 };
    let at = bar.with_min_x(bar.right() - MARGIN - width).with_max_x(bar.right() - MARGIN);
    let middle = egui::Layout::left_to_right(egui::Align::Center);
    let mut at = ui.new_child(UiBuilder::new().max_rect(at).layout(middle).id_salt("multi"));
    let tick = carbon::checkbox(&mut at, &mut multi, if says { MULTI } else { "" });
    rects[3] = tick.rect;
    if tick.changed() {
        acts.push(Action::MultiCursor(multi));
    }
    let hint = "A cursor in every plot, on the sample nearest in time to the one under the pointer";
    tick.hint(if says { hint.to_owned() } else { format!("{MULTI}: {hint}") });
    rects
}

/// The colours of the stack, Carbon's: a plot alone on the panel's ground, a group a tile
/// on `layer-01` with its plots on it, each pane on the panel's ground again, a subtle line
/// between them.
struct Ink {
    ground: Color32,
    group: Color32,
    pane: Color32,
    divider: Color32,
}

impl Ink {
    fn of(ui: &Ui) -> Ink {
        let t = carbon::of(ui);
        Ink {
            ground: t.background,
            group: t.layer_01,
            pane: t.background,
            divider: t.border_subtle_00,
        }
    }
}

/// The window every figure shows after one of them was moved to `to` from `from`, `whole`
/// being the range of everything plotted. Zoomed out over all of it, it is all of it, and not
/// a window that hangs over one end; zoomed out near an end, what the window gained is taken
/// where there is data. A window that only moved stays where it was put, past an end too.
fn settled(to: [f64; 2], from: Option<[f64; 2]>, whole: Option<[f64; 2]>) -> [f64; 2] {
    let Some([e0, e1]) = whole else { return to };
    let (width, span) = (to[1] - to[0], e1 - e0);
    let grew = from.is_some_and(|f| width > (f[1] - f[0]) * (1.0 + 1e-6));
    if !grew {
        return to;
    }
    if width >= span * (1.0 - 1e-9) {
        [e0, e1]
    } else if to[0] < e0 {
        [e0, e0 + width]
    } else if to[1] > e1 {
        [e1 - width, e1]
    } else {
        to
    }
}

/// The line of a scene drawn within `reach` of `at`, the nearest: plotcore's `line_at` finds
/// samples, and between two that are far apart -- along the tread of a staircase -- there is
/// a line and no sample.
fn line_under(scene: &plotcore::Scene, at: Vec2, reach: f32) -> Option<i32> {
    let mut best: Option<(f32, i32)> = None;
    for line in scene.lines.iter().filter(|l| !l.casing) {
        for run in &line.runs {
            let point = |p: &[f64; 2]| Vec2::new(p[0] as f32, p[1] as f32);
            for w in run.windows(2) {
                let d = off_segment(at, point(&w[0]), point(&w[1]));
                if d <= reach && best.is_none_or(|(b, _)| d < b) {
                    best = Some((d, line.line));
                }
            }
        }
    }
    best.map(|(_, line)| line)
}

/// The distance from `p` to the segment `a`..`b`, in points.
pub(crate) fn off_segment(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let l2 = ab.length_sq();
    let t = if l2 == 0.0 { 0.0 } else { ((p - a).dot(ab) / l2).clamp(0.0, 1.0) };
    (p - (a + ab * t)).length()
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
        let ink = Ink::of(ui);
        let paint = |item: &Item| Paint {
            dark: ui.visuals().dark_mode,
            drawing: app.settings.line_mode,
            clock: !app.settings.only_seconds,
            ground: if item.is_group() { ink.group } else { ink.ground },
            pane: ink.pane,
            crosshair: app.settings.controls.snap == Snap::Nearest,
        };
        let strokes = if app.settings.antialias { Strokes::Feathered } else { Strokes::Triangles };
        let rows: Vec<(usize, RowId)> = self
            .model
            .items
            .iter()
            .enumerate()
            .flat_map(|(i, item)| figures_of(item).into_iter().map(move |r| (i, r)))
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
        self.pins.retain(|p| match p.everywhere {
            true => !rows.is_empty(),
            false => self.model.contains(p.key),
        });
        // The figure under the pointer, as laid out last frame: it never fits its y.
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let under = pointer.and_then(|p| self.last.rows().find(|r| r.figure.contains(p)));
        let under = under.map(|r| r.id);
        let auto_fit = app.settings.auto_fit_other;
        // A figure made again of the series it drew keeps its y where it would not fit it to
        // a new x; one that draws other series now, or these on other axes, is fitted to them.
        let held = &self.held;
        let keeps_y = |row: RowId, fig: &Fig, now: &[(SeriesKey, i32)], built: &Built| {
            (under == Some(row) || !auto_fit || held.contains(&row))
                && same_series(&fig.lines, now)
                && fig.built.as_ref().is_some_and(|b| b.shared == built.shared)
        };
        // Figures made on other threads take the place of those shown. One whose series
        // changed meanwhile is shown all the same, and made again from there.
        while let Ok(made) = self.makers.rx.try_recv() {
            self.makers.running.remove(&made.row);
            let Some(fig) = self.figs.get_mut(&made.row) else { continue };
            let kept =
                keeps_y(made.row, fig, &made.lines, &made.built).then(|| fig.view.figure.view());
            // A view of its own: the old one's memory of what it painted is of the old figure.
            let old = std::mem::replace(&mut fig.view, view_of(made.figure));
            crate::app::let_go(old);
            fig.lines = made.lines;
            fig.built = Some(made.built);
            fig.colours.clear();
            if kept.is_some() {
                put_axes(fig);
            } else {
                fig.own.clear();
            }
            // As it was made to look; the rows below set what changed since.
            fig.paint = Some(made.look.paint);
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
        let mut as_built = Vec::new();
        self.waiting = 0;
        for &(i, row) in &rows {
            let item = &self.model.items[i];
            if item.collapsed {
                // Out of sight: made, or made again, once it is opened.
                continue;
            }
            let members = row_members(item, row);
            let shared = row_shared(item, row);
            let paint = paint(item);
            let label = members.iter().map(|&k| app.label(k)).collect::<Vec<_>>();
            let label = Name::joined(&label, ", ").to_string();
            let fig = self.figs.entry(row).or_insert_with(|| new_fig(&label));
            fig.view.set_label(Some(label));
            fig.view.strokes = strokes;
            if fig.paint != Some(paint) {
                paint.apply(&mut fig.view.figure);
                fig.paint = Some(paint);
            }
            if fig.fit != self.extent {
                // plotcore has a window as a part of its whole: another whole is another
                // window, until it is put back.
                let view = fig.fit.is_some().then(|| fig.view.figure.view());
                let [lo, hi] = self.extent.unwrap_or([f64::NAN, f64::NAN]);
                let _ = fig.view.figure.set_number("fitXLow", lo);
                let _ = fig.view.figure.set_number("fitXHigh", hi);
                if let Some([x0, x1, y0, y1]) = view {
                    let _ = fig.view.figure.set_view(x0, x1, y0, y1);
                }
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
                        paint,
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
                    let keep = keeps_y(row, fig, &lines, &sig);
                    fig.lines = lines;
                    fig.built = Some(sig);
                    fig.colours.clear();
                    if keep {
                        put_axes(fig);
                    } else {
                        fig.own.clear();
                    }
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
            } else {
                as_built.push(row);
            }
            // Colours as they are now: the palette or the theme may have changed.
            let dress = |&(k, _): &(SeriesKey, i32)| {
                let scale = app.plot_scale(k);
                let width = app.settings.lines.of(scale.is_some());
                Dress { colour: app.colour_rgba(k), scale, width, dark: app.dark }
            };
            let colours: Vec<Dress> = fig.lines.iter().map(dress).collect();
            if colours != fig.colours {
                for ((_, line), dress) in fig.lines.iter().zip(&colours) {
                    dress.put_on(&mut fig.view.figure, *line);
                }
                fig.colours = colours;
            }
        }
        // What was moved by hand is drawn where it was moved to: its y is as any other's again.
        self.held.retain(|id| {
            let holding = self.hand.is_some_and(|h| h.row == *id);
            rows.iter().any(|(_, r)| r == id) && (holding || !as_built.contains(id))
        });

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
                map: None,
                export: Rect::NOTHING,
                options: Rect::NOTHING,
                collapse: Rect::NOTHING,
                close: Rect::NOTHING,
                handle,
                chips: Vec::new(),
                on_map: Vec::new(),
                detach: Vec::new(),
                rows: rects,
                outlines: Vec::new(),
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
        self.overview(ui, app, overview, track_x, stack.x_range());

        // The figures' events: what is held means to plotcore what Controls says it does.
        let controls = app.settings.controls;
        let x_key = controls::x_held(ui.ctx());
        let was_pressed = self.pressed.view.is_some();
        let (mut events, mut keys) =
            ui.input(|i| controls.translate(&i.events, i.modifiers, x_key, &mut self.pressed));
        // A drag up and down leaves x as it was, though the plot itself can move sideways under
        // the pointer, its numbers on the left becoming longer or shorter.
        let dragging = was_pressed || self.pressed.view.is_some();
        self.dragged_from = self.dragged_from.filter(|_| was_pressed).or(self.x_view);
        let upright = dragging && ui.input(|i| controls.axes(i.modifiers)) == Axes::Y;
        let keep_x = self.dragged_from.filter(|_| upright);
        let scaling = ui.input(|i| controls.scaling(&i.events, x_key));
        // A double click ends with the button let go of: what was held then.
        let double = ui.input(|i| {
            let released = i.events.iter().rev().find_map(|e| match e {
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers,
                    ..
                } => Some(*modifiers),
                _ => None,
            });
            released.filter(|_| i.pointer.button_double_clicked(egui::PointerButton::Primary))
        });

        // The items: their grounds and headers, then their figures.
        let mut moved: Option<[f64; 2]> = None;
        let mut regauged = false;
        self.last.menu.clear();
        self.last.band_marks.clear();
        self.last.band_says.clear();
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
                        let pointed = pointer.is_some_and(|p| row.figure.contains(p))
                            || self.held.contains(&row.id);
                        show_x(&mut fig.view.figure, x, pointed || !auto_fit);
                    }
                }
                // The pointer, where it is on this figure and on nothing over it.
                let on = ui.input(|i| i.pointer.latest_pos()).filter(|&p| {
                    row.figure.contains(p)
                        && ui.is_enabled()
                        && ui.ctx().layer_id_at(p).is_none_or(|l| l == ui.layer_id())
                });
                if let Some(p) = on {
                    self.hand = self.hand.or_else(|| take_hold(ui, app, fig, row, x_key));
                    if scaling != 1.0 && self.hand.is_none() {
                        let last = self.scaled.filter(|(k, at)| {
                            *at == p && fig.lines.iter().any(|(line, _)| line == k)
                        });
                        let key = last
                            .map(|(k, _)| k)
                            .or_else(|| series_meant(fig, p - row.figure.min, app.selection));
                        if let Some(key) = key {
                            let t = app.transform(key);
                            // Six digits: a notch up and one down is where it was.
                            let scale = t.scale * scaling;
                            let scale = round_to(scale, 5.0 - scale.abs().log10().floor());
                            keep_axis(fig, key);
                            self.held.insert(row.id);
                            self.scaled = Some((key, p));
                            acts.push(Action::SetTransform(key, Transform { scale, ..t }));
                            if app.selection != Selection::Series(key) {
                                acts.push(Action::Select(Selection::Series(key)));
                            }
                        }
                    }
                    let keys = ui.input(|i| i.modifiers);
                    if self.hand.is_none() && pointer.is_some() && controls.transforms(keys, x_key)
                    {
                        ui.ctx().set_cursor_icon(CursorIcon::Move);
                    }
                }
                // A double click that fits one axis, or that is the plot's, is not the one
                // plotcore has, which resets both.
                let ours = double
                    .filter(|&m| controls.transforms(m, x_key) || controls.axes(m) != Axes::Both)
                    .filter(|_| on.is_some());
                if ours.is_some() {
                    let _ = fig.view.figure.set_bool("viewGestures", false);
                }
                let mut child = ui.new_child(UiBuilder::new().max_rect(row.figure).id_salt((
                    "figure",
                    row.id.item,
                    row.id.member,
                )));
                let mut translate = || {
                    ui.ctx().input_mut(|i| {
                        std::mem::swap(&mut i.events, &mut events);
                        std::mem::swap(&mut i.modifiers, &mut keys);
                    });
                };
                translate();
                let response = fig.view.show(&mut child);
                translate();
                if let Some([a, b]) = keep_x.filter(|_| fig.view.changed()) {
                    let v = fig.view.figure.view();
                    let _ = fig.view.figure.set_view(a, b, v[2], v[3]);
                }
                if ours.is_some() {
                    let _ = fig.view.figure.set_bool("viewGestures", true);
                }
                let reset = double
                    .filter(|&m| !controls.transforms(m, x_key))
                    .filter(|_| response.double_clicked_by(egui::PointerButton::Primary))
                    .map(|m| controls.axes(m));
                if let Some(axes) = reset {
                    if axes == Axes::Both {
                        free_axes(fig);
                    } else {
                        fit_shown(app, fig, axes, &offsets);
                    }
                    ui.ctx().request_repaint();
                }
                let members = row_members(&item, row.id);
                if response.secondary_clicked() {
                    // What the crosshair was on: the menu is in its way now.
                    let everywhere = app.settings.multi_cursor;
                    let said = self.last.cursors.first().filter(|c| c.row == row.id);
                    self.pointed = said.map(|c| Pin { time: c.x, key: c.key, everywhere });
                }
                let here = |p: &Pin| p.everywhere || members.contains(&p.key);
                let pins = Pins { pointed: self.pointed, any: self.pins.iter().any(here) };
                plot_menu(&response, app, &members, Some(pins), acts, &mut self.last.menu);
                if fig.view.changed() || reset.is_some() {
                    let v = fig.view.figure.view();
                    if self.x_view.is_none_or(|x| !same_window([v[0], v[1]], x)) {
                        moved = Some([v[0], v[1]]);
                    }
                }
                // A click on a line selects its series.
                if response.clicked() {
                    if let Some(p) = response.interact_pointer_pos() {
                        if let Some(key) = series_at(fig, p - row.figure.min) {
                            acts.push(Action::Select(Selection::Series(key)));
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
                let region = fig.view.last_scene().and_then(|scene| scene.band);
                if let Some((region, band)) = region.zip(self.pressed.band) {
                    let ends = [
                        Vec2::new(region.x as f32, region.y as f32),
                        Vec2::new(
                            (region.x + region.width) as f32,
                            (region.y + region.height) as f32,
                        ),
                    ];
                    let [min, max] = ends.map(|end| row.figure.min + end);
                    let keys = ui.input(|i| i.modifiers);
                    let marks = controls.band_marks(keys, band, Rect::from_min_max(min, max));
                    paint_band_marks(ui, row.pane.unwrap_or(row.figure), &marks);
                    self.last.band_marks = marks;
                    let over = fig.view.last_scene().map_or(&[][..], |scene| &scene.over);
                    let says =
                        |mark: &&Mark| mark.kind == MarkKind::Text && mark.layer == Layer::Overlay;
                    self.last.band_says =
                        over.iter().filter(says).map(|mark| mark.text.clone()).collect();
                }
            }
            it.outlines = outlines(app, &item, it);
            for &(rect, colour) in &it.outlines {
                // A chip is as round as it is tall.
                let chip = it.chips.iter().any(|(_, r)| *r == rect);
                let round = if chip { (rect.height() / 2.0).round() as u8 } else { 0 };
                let line = Stroke::new(1.0, colour);
                let round = CornerRadius::same(round);
                ui.painter().rect_stroke(rect, round, line, StrokeKind::Inside);
            }
        }
        let pinned = self.pinned(ui, app, &items, &offsets);
        let cursors = self.cursors(ui, app, &items, &pinned, &offsets);
        self.copied(ui, &items, acts);
        self.move_by_hand(ui, app, &items, acts);
        self.dividers(ui, &items, &ink);
        if regauged {
            ui.ctx().request_repaint();
        }
        if let Some(x) = moved {
            // Every other figure follows next frame; the one moved keeps the y it was given.
            let x = settled(x, self.x_view, self.extent);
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
            carbon::say_in(ui, stack, hint);
        }

        self.last = Geometry {
            stack,
            items,
            pane_x,
            hidden: n - shown.len(),
            cursors,
            pinned,
            // The overview set its own, and the bar and the menus theirs.
            ..std::mem::take(&mut self.last)
        };
        self.drag_and_drop(ui, app, acts);
    }

    /// What the plots say of the samples under the pointer: the one it is on what the sample
    /// nearest to it is at; with Multi Cursor every plot what all its series are at, at the time
    /// of that one. The plot under the pointer is the first.
    ///
    /// They stay while a plot is dragged with the pointer. Where plotcore says nothing meanwhile --
    /// a band is drawn, or the pointer is off the plots -- they are at the time the pointer is at,
    /// in the plot that is dragged first.
    fn cursors(
        &mut self,
        ui: &Ui,
        app: &App,
        items: &[ItemRects],
        pinned: &[Said],
        offsets: &HashMap<FileId, f64>,
    ) -> Vec<Said> {
        if !app.map.pointed.is_empty() {
            return self.on_map(ui, app, items, pinned, offsets);
        }
        let rows = || items.iter().flat_map(|i| &i.rows).filter_map(|r| Some((r, r.pane?)));
        let free =
            |p: Pos2| ui.is_enabled() && ui.ctx().layer_id_at(p).is_none_or(|l| l == ui.layer_id());
        let (pointer, pressed, held, banding) = ui.input(|i| {
            let upright = app.settings.controls.axes(i.modifiers) == Axes::Y;
            let held = i.pointer.any_down().then_some(upright && i.pointer.primary_down());
            let banding = i.pointer.secondary_down();
            (i.pointer.latest_pos(), i.pointer.press_origin(), held, banding)
        });
        let Some(pointer) = pointer else { return Vec::new() };
        // The plot a drag began on: of it, or of a band in it. One that began anywhere else, of a
        // series to a plot, is about something else than what the plots are at.
        let dragged = pressed
            .filter(|&p| held.is_some() && free(p))
            .and_then(|p| rows().find(|(row, _)| row.figure.contains(p)).map(|(row, _)| (row, p)));
        let multi = app.settings.multi_cursor && (held.is_none() || dragged.is_some());
        // The plot the pointer is on, with nothing over it, and the sample plotcore has its
        // crosshair on there; or in the one that is dragged, from which it may have gone. Where the
        // cursor snaps to the time, the crosshair is the viewer's own.
        let by_time = app.settings.controls.snap == Snap::Time;
        let over = rows().find(|(_, r)| free(pointer) && r.contains(pointer)).map(|(row, _)| row);
        let from = dragged.filter(|_| multi).map(|(row, _)| row);
        // Dragged up and down it stays where the drag began.
        let upright = dragged.filter(|_| held == Some(true)).map(|(_, p)| p);
        let mut read = |row: &RowRects| {
            if by_time {
                let at = Pos2::new(upright.map_or(pointer.x, |p| p.x), pointer.y);
                return (!banding).then(|| self.in_time(app, row, at, offsets)).flatten();
            }
            let scene = self.figs.get(&row.id).and_then(|f| f.view.last_scene());
            let r = scene.and_then(|s| s.reading.as_ref())?;
            let at = Vec2::new(r.px as f32, r.py as f32);
            Some(Taken { line: r.line, x: r.x, y: r.y, at })
        };
        let taken = [over, from].into_iter().flatten().find_map(|row| Some((row, read(row)?)));
        let (on, taken) = match (taken, from) {
            (Some((row, taken)), _) => (row, Some(taken)),
            (None, Some(row)) => (row, None),
            (None, None) => return Vec::new(),
        };
        // The others are asked for its time, not the pointer's: a sample at the very time of it is
        // found that way.
        let time = match &taken {
            Some(taken) => Some(taken.x),
            None => self.sample_at(app, on, upright.unwrap_or(pointer).x, offsets),
        };
        let Some(time) = time else { return Vec::new() };
        let says = self.says(app);
        let mut said = Vec::new();
        let others = rows().filter(|(r, _)| multi && r.id != on.id);
        for (row, pane) in rows().filter(|(r, _)| r.id == on.id).chain(others) {
            let Some(fig) = self.figs.get_mut(&row.id) else { continue };
            let here = row.id == on.id;
            let lines = fig.lines.clone();
            // The line plotcore has its crosshair on, if that is in this plot.
            let taken = taken.as_ref().filter(|_| here);
            let is_taken = |line: i32| taken.is_some_and(|t| t.line == line);
            let sampled = lines
                .iter()
                .filter(|(_, line)| !is_taken(*line) && (!here || multi))
                .filter_map(|&(k, line)| Some((k, line, Samples::plotted(app, k, offsets)?)));
            let mut told =
                told_at(&mut fig.view.figure, sampled, time, None, row.figure.min, &says);
            let mut cross = None;
            if let Some((taken, (key, _))) =
                taken.zip(lines.iter().find(|(_, line)| is_taken(*line)))
            {
                // Where it is among the others as it is among the lines.
                let before = lines.iter().position(|(k, _)| k == key).unwrap_or(0);
                let place = |k: &SeriesKey| lines.iter().position(|(l, _)| l == k);
                let i = told.iter().take_while(|(k, ..)| place(k) < Some(before)).count();
                let at = row.figure.min + taken.at;
                told.insert(i, (*key, taken.x, Note { at, line: says(*key, taken.y) }));
                cross = Some(i);
            }
            let cross = cross.or_else(|| {
                let [x0, x1, ..] = fig.view.figure.view();
                let per_px = (x1 - x0) / f64::from(pane.width().max(1.0));
                let chosen = match app.selection {
                    Selection::Series(key) => Some(key),
                    _ => None,
                };
                crossed(&told, time, per_px, chosen)
            });
            let Some(cross) = cross else { continue };
            let pointer = here.then_some(pointer);
            if taken.is_none() || by_time {
                hairs(ui, fig, pane, told[cross].2.at);
            }
            let boxes = boxes_in(pinned, row.id);
            said.extend(say(ui, app, fig, row, pane, &[(told, cross)], pointer, &boxes));
        }
        said
    }

    /// Of the samples of a plot's lines that are nearest in time to the pointer, one of each, the
    /// one that is nearest to it in height.
    fn in_time(
        &mut self,
        app: &App,
        row: &RowRects,
        pointer: Pos2,
        offsets: &HashMap<FileId, f64>,
    ) -> Option<Taken> {
        let pane = row.pane.filter(|pane| pane.contains(pointer))?;
        let fig = self.figs.get_mut(&row.id)?;
        let [x0, x1, ..] = fig.view.figure.view();
        let part = f64::from((pointer.x - pane.left()) / pane.width().max(1.0));
        let time = x0 + (x1 - x0) * part;
        let high = pointer.y - row.figure.top();
        let mut best: Option<Taken> = None;
        for &(key, line) in &fig.lines {
            let Some(s) = Samples::plotted(app, key, offsets) else { continue };
            let Some(i) = s.shown_near(time, [x0, x1]) else { continue };
            let at = mark_points(&mut fig.view.figure, line, s, i..i + 1);
            let Some(&at) = at.first() else { continue };
            let nearer = |b: &Taken| (at.y - high).abs() < (b.at.y - high).abs();
            if best.as_ref().is_none_or(nearer) {
                best = Some(Taken { line, x: s.x(i), y: s.y(i), at });
            }
        }
        best
    }

    /// The time of the sample in view of a plot that is nearest in time to `x` in the window, or to
    /// the end of the plot that `x` is past; where there is none, the time there.
    fn sample_at(
        &self,
        app: &App,
        row: &RowRects,
        x: f32,
        offsets: &HashMap<FileId, f64>,
    ) -> Option<f64> {
        let (fig, pane) = (self.figs.get(&row.id)?, row.pane?);
        let [x0, x1, ..] = fig.view.figure.view();
        let part = ((x - pane.left()) / pane.width().max(1.0)).clamp(0.0, 1.0);
        let time = x0 + (x1 - x0) * f64::from(part);
        let times = fig.lines.iter().filter_map(|&(k, _)| {
            let s = Samples::plotted(app, k, offsets)?;
            let i = s.shown_near(time, [x0, x1])?;
            Some(s.x(i)).filter(|t| (x0..=x1).contains(t))
        });
        Some(times.min_by(|a, b| (a - time).abs().total_cmp(&(b - time).abs())).unwrap_or(time))
    }

    /// What a value of a series is said as, the window's way.
    fn says<'a>(&self, app: &'a App) -> impl Fn(SeriesKey, f64) -> Line + 'a {
        let units = app.settings.units_in_readout;
        move |key, y| {
            let unit = if units { unit_shown(app, key) } else { String::new() };
            line_of(app.colour_at(key, y), y, &unit)
        }
    }

    /// The cursors that stay, in the plots that are shown.
    fn pinned(
        &mut self,
        ui: &Ui,
        app: &App,
        items: &[ItemRects],
        offsets: &HashMap<FileId, f64>,
    ) -> Vec<Said> {
        let pins = self.pins.clone();
        let stand = |pin: Pin| Standing {
            time: pin.time,
            within: None,
            chosen: Some(pin.key),
            of: Box::new(move |key| pin.everywhere || key == pin.key),
        };
        let all: Vec<Standing<'_>> = pins.into_iter().map(stand).collect();
        self.standing(ui, app, items, offsets, &all, &[])
    }

    /// The cursors of what is pointed at on the map: in the plots of what was recorded on that
    /// path, when it was there, if they show that.
    fn on_map(
        &mut self,
        ui: &Ui,
        app: &App,
        items: &[ItemRects],
        pinned: &[Said],
        offsets: &HashMap<FileId, f64>,
    ) -> Vec<Said> {
        let Some(window) = self.x_view.or(self.extent) else { return Vec::new() };
        let stand = |p: &'_ geo::map::Pointed| {
            let (time, path) = (p.came(window)?, p.path.clone());
            let of = Box::new(move |key| app.path_of(key).as_ref() == Some(&path));
            Some(Standing { time, within: Some(window), chosen: None, of })
        };
        let all: Vec<Standing<'_>> = app.map.pointed.iter().filter_map(stand).collect();
        self.standing(ui, app, items, offsets, &all, pinned)
    }

    /// Cursors in the plots that are shown, off what `others` say there.
    fn standing(
        &mut self,
        ui: &Ui,
        app: &App,
        items: &[ItemRects],
        offsets: &HashMap<FileId, f64>,
        all: &[Standing<'_>],
        others: &[Said],
    ) -> Vec<Said> {
        let says = self.says(app);
        let mut said: Vec<Said> = Vec::new();
        for row in items.iter().flat_map(|i| &i.rows) {
            let (Some(pane), Some(fig)) = (row.pane, self.figs.get_mut(&row.id)) else { continue };
            // All their lines first, or those of one would be over what another says.
            let mut crossing: Vec<(Vec<Told>, usize)> = Vec::new();
            for one in all {
                let lines = fig.lines.clone().into_iter().filter(|(k, _)| (one.of)(*k));
                let sampled = lines
                    .filter_map(|(k, line)| Some((k, line, Samples::plotted(app, k, offsets)?)));
                let (figure, corner) = (&mut fig.view.figure, row.figure.min);
                let told = told_at(figure, sampled, one.time, one.within, corner, &says);
                let Some(cross) = crossed(&told, one.time, 0.0, one.chosen) else { continue };
                hairs(ui, fig, pane, told[cross].2.at);
                crossing.push((told, cross));
            }
            let boxes = boxes_in(others, row.id);
            said.extend(say(ui, app, fig, row, pane, &crossing, None, &boxes));
        }
        said
    }

    /// Ctrl+C with the pointer over a plot copies it, or the group it is in: unless a text is
    /// written or selected somewhere, which is what is meant then.
    fn copied(&self, ui: &Ui, items: &[ItemRects], acts: &mut Vec<Action>) {
        if !ui.is_enabled() || !ui.input(|i| i.events.contains(&egui::Event::Copy)) {
            return;
        }
        let selected = || {
            let state = ui.ctx().plugin_opt::<egui::text_selection::LabelSelectionState>();
            state.is_some_and(|s| s.lock().has_selection())
        };
        if ui.ctx().text_edit_focused() || selected() {
            return;
        }
        let over = ui
            .input(|i| i.pointer.latest_pos())
            .filter(|&p| ui.ctx().layer_id_at(p).is_none_or(|l| l == ui.layer_id()));
        if let Some(item) = over.and_then(|p| items.iter().find(|i| i.rect.contains(p))) {
            acts.push(Action::CopyPlot(item.id));
        }
    }

    /// The plot being moved by hand, where the pointer has it now: its series' shift and
    /// offset, set every frame until the button is let go of.
    fn move_by_hand(&mut self, ui: &Ui, app: &App, items: &[ItemRects], acts: &mut Vec<Action>) {
        let Some(hand) = &mut self.hand else { return };
        let Hand { row, key, .. } = *hand;
        let Some(fig) = self.figs.get_mut(&row).filter(|f| f.lines.iter().any(|(k, _)| *k == key))
        else {
            // It was closed, or taken out of its group, meanwhile.
            self.hand = None;
            return;
        };
        let (at, keys, down) = ui.input(|i| {
            hand.moving |= i.pointer.is_decidedly_dragging();
            (i.pointer.latest_pos(), i.modifiers, i.pointer.primary_down())
        });
        let corner = items.iter().flat_map(|i| &i.rows).find(|r| r.id == row).map(|r| r.figure.min);
        if let (true, Some(p), Some(corner)) = (hand.moving, at, corner) {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            let was = app.transform(key);
            let axes = app.settings.controls.axes(keys);
            let t = under(fig, key, p - corner).map_or(was, |u| hand.at(&u, axes));
            if t != was {
                // The view stays: one that went on showing everything would go with the plot.
                if t.shift != was.shift {
                    self.x_follow = false;
                }
                keep_axis(fig, key);
                self.held.insert(row);
                acts.push(Action::SetTransform(key, t));
            }
            if app.selection != Selection::Series(key) {
                acts.push(Action::Select(Selection::Series(key)));
            }
        }
        if !down {
            self.hand = None;
        }
    }

    /// The lines between rows: drawn, and dragged to give one of the two rows room from the
    /// other. Every other row keeps its height.
    fn dividers(&mut self, ui: &mut Ui, items: &[ItemRects], ink: &Ink) {
        // Each pair of rows one above the other, the band between them, and whether a header
        // is below it.
        let mut pairs: Vec<(&RowRects, &RowRects, f32, f32, bool)> = Vec::new();
        for (k, it) in items.iter().enumerate() {
            // Between two plots alone a line; a group's tile ends by itself.
            if let Some(next) = items.get(k + 1) {
                let group = |x: &ItemRects| self.model.item(x.id).is_some_and(Item::is_group);
                if !group(it) && !group(next) {
                    let y = (it.rect.bottom() + next.rect.top()) / 2.0;
                    let stroke = Stroke::new(1.0, ink.divider);
                    ui.painter().hline(it.rect.x_range(), y, stroke);
                }
            }
            for w in it.rows.windows(2) {
                pairs.push((&w[0], &w[1], w[0].column.bottom(), w[1].column.top(), false));
            }
            if let Some(next) = items.get(k + 1) {
                if let (Some(a), Some(b)) = (it.rows.last(), next.rows.first()) {
                    pairs.push((a, b, it.rect.bottom(), next.rect.top(), true));
                }
            }
        }
        let mut resize: Option<(RowId, f32, RowId, f32, f32)> = None;
        for (a, b, top, bottom, header) in pairs {
            let mid = (top + bottom) / 2.0;
            if !header {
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
                .hint("Drag to give the plot above or below more room");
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
        if item.collapsed {
            // Its figures are gone, and the grip beside them with them: the header is it.
            let rest = ui.interact(header, Id::unique(("header", item.id)), Sense::drag());
            if rest.drag_started() {
                self.drag_item(app, item);
            }
            rest.on_hover_cursor(CursorIcon::Grab);
        }
        // From the right: remove, minimise, and, apart from them, the options and the export.
        let button = |right: f32| {
            Rect::from_center_size(
                Pos2::new(right - BUTTON_W / 2.0, header.center().y),
                Vec2::splat(BUTTON_W),
            )
        };
        let close = button(header.right());
        let collapse = button(close.left() - BUTTON_GAP);
        let options = button(collapse.left() - BUTTONS_APART);
        let group = item.is_group();
        let hint = if group { "Remove the group and its plots" } else { "Remove the plot" };
        let x = chrome::close_button(ui, close, Id::unique(("remove item", item.id)), hint);
        if x.clicked() {
            acts.push(if group {
                Action::RemoveItem(item.id)
            } else {
                Action::Unplot(item.members[0])
            });
        }
        let (icon, hint) = match (item.collapsed, group) {
            (false, false) => (Icon::Subtract, "Minimize: only this line of the plot stays"),
            (false, true) => (Icon::Subtract, "Minimize: only this line of the group stays"),
            (true, false) => (Icon::Maximize, "Show the plot again"),
            (true, true) => (Icon::Maximize, "Show the group's plots again"),
        };
        let id = Id::unique(("collapse item", item.id));
        if carbon::icon_button_at(ui, collapse, id, icon).hint(hint).clicked() {
            acts.push(Action::SetCollapsed(item.id, !item.collapsed));
        }
        options_button(ui, app, item, options, acts, &mut self.last.menu);
        let export = button(options.left() - BUTTON_GAP);
        export_button(ui, item, export, acts, &mut self.last.menu);
        (it.export, it.options, it.collapse, it.close) = (export, options, collapse, close);
        let map = button(export.left() - BUTTON_GAP);
        it.map = map_button(ui, app, item, map, acts).then_some(map);
        let right = it.map.unwrap_or(export).left() - 8.0;
        if group {
            // The way the group is drawn, at the right of its chips: Carbon's inline
            // dropdown, as wide as the longest of them.
            const PAD: f32 = 8.0;
            let width = GroupMode::ALL
                .iter()
                .map(|m| Dropdown::inline_width(ui, m.label(), PAD, carbon::LABEL))
                .fold(0.0, f32::max);
            let least = header.left() + 60.0;
            let end = self.chips(ui, app, item, it, (right - width - 8.0).max(least), acts);
            let combo = Rect::from_center_size(
                Pos2::new(end + 8.0 + width / 2.0, header.center().y),
                Vec2::new(width, BUTTON_W),
            );
            let mut cui = ui.new_child(UiBuilder::new().max_rect(combo).id_salt(("mode", item.id)));
            let mut mode = item.mode;
            Dropdown::new(("mode", item.id), mode.label())
                .inline()
                .width(width)
                .height(BUTTON_W)
                .pad(PAD)
                .font(carbon::LABEL)
                .show(&mut cui, |ui| {
                    for m in GroupMode::ALL {
                        carbon::option(ui, &mut mode, m, m.label()).hint(m.hint());
                    }
                })
                .hint(item.mode.hint());
            if mode != item.mode {
                acts.push(Action::SetMode(item.id, mode));
            }
        } else {
            let end = self.chips(ui, app, item, it, right, acts);
            // After the chip: where the series comes from, if the chip does not say it.
            let key = item.members[0];
            let mut rest = match app.settings.legend.file {
                FilePart::None => Name::plain("· ").and(&app.file_name(app.root(key.file))),
                FilePart::Name | FilePart::Alias => Name::default(),
            };
            if !app.transform(key).is_identity() {
                rest = rest.with("  (transformed)");
            }
            let room = right - end - 8.0;
            if room > 20.0 {
                let font = carbon::sans(carbon::LABEL);
                let ink = carbon::of(ui).text_secondary;
                let shown = rest.fitted(ui.ctx(), &font, room).job(&font, ink);
                let galley = ui.fonts_mut(|f| f.layout_job(shown));
                let cy = header.center().y;
                carbon::paint_centred(ui.painter(), end + 8.0, cy, galley, carbon::LABEL, ink);
            }
        }
    }

    /// The chips of an item's series from the header's left, up to `right`: Carbon's tags,
    /// the selected one inverted. Drag one to move it (a plot alone, or out of its group),
    /// click it to select its series. A group's end in an icon that takes the plot out of the
    /// group: a button of its own, with a pointer and a colour of its own. Where the last one
    /// ends.
    fn chips(
        &mut self,
        ui: &mut Ui,
        app: &App,
        item: &Item,
        it: &mut ItemRects,
        right: f32,
        acts: &mut Vec<Action>,
    ) -> f32 {
        let t = carbon::of(ui);
        let font = carbon::sans(carbon::LABEL);
        let row = it.header;
        let mut x = row.left() + 4.0;
        let n = item.members.len();
        let group = item.is_group();
        // Room for "+N" when not all fit.
        let more_w = if n > 1 { 30.0 } else { 0.0 };
        let max_w = ((right - x - more_w) / n as f32).clamp(90.0, 320.0);
        for (index, &key) in item.members.iter().enumerate() {
            let Some(info) = app.info(key) else { continue };
            // What it is on the map by, while there is one to be seen.
            let on_map = app.mapped_path(key);
            let sign_w = if on_map.is_some() { 12.0 + 4.0 } else { 0.0 };
            // The grip, that, the colour, and the end: the button, or the tag's padding.
            let end_w = if group { 4.0 + DETACH_W } else { 10.0 };
            let fixed = 6.0 + 12.0 + 4.0 + sign_w + 8.0 + 6.0 + end_w;
            let (name, whole) = (app.legend(key), app.label(key));
            let unclear = app
                .dataset(key.file)
                .and_then(|d| d.time_base(info.time_base))
                .is_some_and(|t| t.confidence.needs_attention());
            let warn_w = if unclear { 4.0 + 12.0 } else { 0.0 };
            let room = (max_w - fixed - warn_w).max(24.0);
            let shown = name.fitted(ui.ctx(), &font, room).job(&font, Color32::PLACEHOLDER);
            let galley = ui.fonts_mut(|f| f.layout_job(shown));
            let w = galley.size().x + fixed + warn_w;
            let last = index + 1 == n;
            if x + w > right - if last { 0.0 } else { more_w } {
                let hidden: Vec<Name> =
                    item.members[index..].iter().map(|&k| app.label(k)).collect();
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
                    .hint(Name::joined(&hidden, "\n"));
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
            // The button at its end, over the chip: it takes presses, drags too, for itself,
            // so that a hand that moves a little while it clicks does not drag the chip.
            let detach = group.then(|| {
                let r = chip.with_min_x(chip.right() - DETACH_W);
                ui.interact(r, Id::unique(("detach", item.id, key)), Sense::click_and_drag())
            });
            let on_button = detach.as_ref().is_some_and(|d| d.hovered() || d.dragged());
            let hot = (response.hovered() || response.dragged()) && !on_button;
            let (fill, ink) = if selected {
                (t.layer_selected_inverse, t.text_inverse)
            } else {
                (if hot { t.tag_gray.hover } else { t.tag_gray.background }, t.tag_gray.text)
            };
            carbon::paint_tag(ui.painter(), chip, fill);
            // grip, colour, name, warning, close
            let cy = chip.center().y;
            let grip =
                Rect::from_center_size(Pos2::new(chip.left() + 6.0 + 6.0, cy), Vec2::splat(12.0));
            carbon::paint_icon(ui.painter(), grip, Icon::Draggable, ink.gamma_multiply(0.75));
            if let Some(path) = on_map {
                let at = Pos2::new(grip.right() + 4.0 + 6.0, cy);
                let at = Rect::from_center_size(at, Vec2::splat(12.0));
                let colour = app.geo.colour(&path, app.dark);
                carbon::paint_icon(ui.painter(), at, Icon::Map, seen_on(colour, fill, ink));
                it.on_map.push((key, at));
            }
            let dot = grip.right() + 4.0 + sign_w;
            if let Some(swatch) = app.swatch(key) {
                swatch.dot(ui.painter(), Pos2::new(dot + 4.0, cy), 4.0);
            }
            let text_x = dot + 8.0 + 6.0;
            let name_w = galley.size().x;
            carbon::paint_centred(ui.painter(), text_x, cy, galley, carbon::LABEL, ink);
            let mut hint = whole.clone().with(
                "\nClick to transform it or see its details; right click for its Plot \
                 Settings and Post Processing",
            );
            if unclear {
                let at = Pos2::new(text_x + name_w + 4.0 + 6.0, cy);
                carbon::paint_warning(
                    ui.painter(),
                    Rect::from_center_size(at, Vec2::splat(12.0)),
                    t,
                );
                hint = hint.with("\nIts time is unclear: select it to check or set it");
            }
            if response.clicked() && !on_button {
                acts.push(Action::Select(Selection::Series(key)));
            }
            if response.drag_started() {
                let what = if item.is_group() {
                    Dragged::Member(item.id, key)
                } else {
                    Dragged::Item(item.id)
                };
                self.start_drag(what, name, app.swatch(key));
            }
            hint = hint.with(if group {
                "\nDrag it out of the group to plot it alone, or onto another plot"
            } else {
                "\nDrag it to move the plot, or onto another plot to group them"
            });
            plot_menu(&response, app, &[key], None, acts, &mut self.last.menu);
            it.chips.push((key, chip));
            if let Some(detach) = detach {
                let t = carbon::of(ui);
                let r = detach.rect;
                let held = detach.is_pointer_button_down_on();
                let (ground, icon) = match (held, on_button) {
                    (true, _) => (t.button_primary_active, t.text_on_color),
                    (false, true) => (t.button_primary, t.text_on_color),
                    (false, false) => (Color32::TRANSPARENT, ink),
                };
                // The chip's own end: as round as it at the right, and straight at the left.
                let round = (r.height() / 2.0).round() as u8;
                let end = CornerRadius { nw: 0, sw: 0, ne: round, se: round };
                ui.painter().rect_filled(r, end, ground);
                // A hair left of its middle, which the round end makes look right of it.
                let middle = r.center() - Vec2::new(1.0, 0.0);
                let at = Rect::from_center_size(middle, Vec2::splat(14.0));
                carbon::paint_icon(ui.painter(), at, Icon::Launch, icon);
                it.detach.push((key, r));
                if detach.clicked() {
                    acts.push(Action::Detach(item.id, key));
                }
                detach.on_hover_cursor(CursorIcon::PointingHand).hint(
                    Name::plain("Detach ").and(&whole).with(": a plot of its own, below the group"),
                );
            }
            if !on_button {
                response.on_hover_cursor(CursorIcon::Grab).hint(hint);
            }
        }
        x - 4.0
    }

    fn drag_item(&mut self, app: &App, item: &Item) {
        let (label, colour) = if item.is_group() {
            (Name::plain(format!("{} plots", item.members.len())), None)
        } else {
            let key = item.members[0];
            (app.legend(key), app.swatch(key))
        };
        self.start_drag(Dragged::Item(item.id), label, colour);
    }

    /// The grip right of an item's figures: drag the plot or the group by it.
    fn handle(&mut self, ui: &mut Ui, app: &App, item: &Item, it: &ItemRects) {
        if item.collapsed {
            return;
        }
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
            self.drag_item(app, item);
        }
        handle
            .on_hover_cursor(CursorIcon::Grab)
            .hint("Drag to move; drop onto another plot to group them");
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
        response.hint(format!(
            "Plots {}–{} of {n}: the wheel over a plot's header pages through them",
            first + 1,
            first + count
        ));
        // The wheel pages wherever it does not zoom a figure.
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let over_stack =
            ui.rect_contains_pointer(stack) && pointer.is_some_and(|p| !self.over_plot(p));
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

    /// The overview: the whole time range across exactly the panes' width, its ends in
    /// brackets, marked at the steps the plots' own time axes have when they show all of it;
    /// on it the window the plots show, its times beside it; under it the steps' times and
    /// the first and the last.
    ///
    /// ```text
    ///   [|           |       1:20 [   |     ] 2:05          |              |]
    ///   0 s        30 s                                   3:00            3:42
    /// ```
    fn overview(
        &mut self,
        ui: &mut Ui,
        app: &App,
        rect: Rect,
        [left, right]: [f32; 2],
        room: egui::Rangef,
    ) {
        let t = carbon::of(ui);
        let right = right.max(left + 1.0);
        let track = Rect::from_min_max(
            Pos2::new(left, rect.top() + 2.0),
            Pos2::new(right, rect.top() + 2.0 + TRACK_H),
        );
        let [e0, e1] = self.extent.unwrap_or([0.0, 1.0]);
        let slider = Slider::new(Pixels::of(ui), track, false, [e0, e1]);
        let track = slider.track;
        self.last.track = track;
        self.last.steps.clear();
        self.last.shown = None;
        self.last.marks.clear();
        slider.paint_ground(ui);
        let weak = t.text_secondary;
        if self.extent.is_none() {
            let font = carbon::sans(carbon::LABEL);
            ui.painter().text(track.center(), Align2::CENTER_CENTER, "time range", font, weak);
            return;
        }
        let span = e1 - e0;
        let width = track.width();
        let [v0, v1] = self.x_view.unwrap_or([e0, e1]);
        let controls = &app.settings.controls;
        let (response, moved) =
            slider.interact(ui, Id::unique("overview"), [v0, v1], &mut self.hold, controls);
        if let Some((_, view)) = moved {
            self.show_window(ui, view);
        }
        let _ = response.hint(
            "The whole time range, and the part the plots show.\n\
             Drag the window to move it, its edges to resize it, the wheel to zoom; double click: everything",
        );

        // The steps of the whole range, from a figure that numbers its time axis as the plots
        // number theirs.
        let only_seconds = app.settings.only_seconds;
        let ruler = self.ruler.get_or_insert_with(base_figure);
        let _ = ruler.set_bool("xClock", !only_seconds);
        let steps = ruler.ticks_between(Axis::X, e0, e1, f64::from(width)).unwrap_or_default();

        // The window: Carbon's highlight, its edges the handles in the interactive blue.
        let p = ui.painter();
        let marks = steps.iter().map(|(value, _)| *value);
        slider.paint(ui, [v0, v1], marks, t.highlight, t.interactive);

        let galley = |s: &str, ink: Color32| {
            ui.fonts_mut(|f| f.layout_job(carbon::numbers_in(s, carbon::LABEL, ink)))
        };
        // Under the track: the first and the last time under its ends, and the time of every
        // step between that has the room.
        let y = track.bottom() + 1.0;
        let under = |text: &str, x: f32| {
            let g = galley(text, weak);
            let w = g.size().x;
            let at = (x - w / 2.0).clamp(room.min, (room.max - w).max(room.min));
            (Rect::from_min_size(Pos2::new(at, y), g.size()), g)
        };
        let end_time = |x: f64| text::time_about(x, only_seconds, span / 500.0, true);
        let ends = [under(&end_time(e0), left), under(&end_time(e1), right)];
        let mut free = ends[0].0.right() + 8.0;
        for (value, text) in &steps {
            let (r, g) = under(text, slider.at(*value));
            if r.left() >= free && r.right() + 8.0 <= ends[1].0.left() {
                free = r.right() + 8.0;
                p.galley(r.min, g, weak);
            }
        }
        for (r, g) in ends {
            p.galley(r.min, g, weak);
        }
        self.last.steps = steps;

        // When the paths that are pointed at on the map were there.
        let when = |x: f64| text::time_about(x, only_seconds, (v1 - v0) / 500.0, false);
        let mut tags: Vec<(Rect, String)> = Vec::new();
        let marks: Vec<(Marked, Color32)> = app
            .map
            .pointed
            .iter()
            .map(|of| {
                let rect = slider.marked(of.times, of.lasts());
                (Marked { rect, says: Marked::says(of.times.map(when)) }, of.colour)
            })
            .collect();
        for (i, (Marked { rect, says }, _)) in marks.iter().enumerate() {
            let wide: Vec<Vec2> = says.iter().map(|text| cursor::tag_size(p, text)).collect();
            let (x, widths) = (rect.x_range(), wide.iter().map(|s| s.x).collect::<Vec<_>>());
            let y = (track.center().y - wide[0].y / 2.0).round();
            let there = |lefts: &Vec<f32>| -> Vec<Rect> {
                let each = lefts.iter().zip(&wide);
                each.map(|(x, size)| Rect::from_min_size(Pos2::new(*x, y), *size)).collect()
            };
            let free = |rects: &Vec<Rect>| {
                let off = |r: &Rect| !tags.iter().any(|(other, _)| other.intersects(*r));
                rects.iter().all(|r| r.left() >= left && r.right() <= right && off(r))
            };
            // Off what else is marked too, if that can be.
            let clear = |rects: &&Vec<Rect>| {
                let others = marks.iter().enumerate().filter(|(other, _)| *other != i);
                let mut others = others.map(|(_, (mark, _))| mark.rect);
                !others.any(|mark| rects.iter().any(|r| r.intersects(mark)))
            };
            let places: Vec<Vec<Rect>> =
                beside(x, &widths).iter().map(there).filter(free).collect();
            if let Some(rects) = places.iter().find(clear).or(places.first()) {
                tags.extend(rects.iter().copied().zip(says.iter().cloned()));
            }
        }
        self.mark_window(ui, &slider, [v0, v1], track, &tags, when);
        for (mark, colour) in marks {
            slider.paint_mark(ui, mark.rect, colour);
            self.last.marks.push(mark);
        }
        for (rect, text) in tags {
            cursor::tag(ui.painter(), t, rect, &text);
        }
    }

    /// Say from when to when the window is, on the timeline, and nothing where there is one of
    /// `tags` already.
    fn mark_window(
        &mut self,
        ui: &Ui,
        slider: &Slider,
        [v0, v1]: [f64; 2],
        track: Rect,
        tags: &[(Rect, String)],
        say: impl Fn(f64) -> String,
    ) {
        let (t, p) = (carbon::of(ui), ui.painter());
        let window = slider.window([v0, v1]);
        let galley = |s: &str, ink: Color32| {
            ui.fonts_mut(|f| f.layout_job(carbon::numbers_in(s, carbon::LABEL, ink)))
        };
        // The window's times, to a pixel of the plots or so: outside its edges, inside
        // where the track ends there, and both at one side where it is too narrow for that.
        // Everything in view, they are the first and the last time, which stand below.
        if same_window([v0, v1], slider.whole) {
            return;
        }
        let shown = [say(v0), say(v1)];
        let ink = t.text_primary;
        let [a, b] = [galley(&shown[0], ink), galley(&shown[1], ink)];
        let (wa, wb) = (a.size().x, b.size().x);
        const GAP: f32 = 6.0;
        let left_of = window.left() - GAP - wa;
        let right_of = window.right() + GAP;
        let (fits_l, fits_r) =
            (left_of >= track.left() + GAP, right_of + wb <= track.right() - GAP);
        let inside = window.width() - 2.0 * GAP;
        let place = |g: Arc<egui::Galley>, x: f32| {
            // No step marked through the digits.
            let on =
                Rect::from_min_size(Pos2::new(x, track.center().y - g.size().y / 2.0), g.size());
            if tags.iter().any(|(r, _)| r.intersects(on)) {
                return;
            }
            let ground = if window.contains_rect(on) { t.highlight } else { t.field_01 };
            let between = track.y_range().shrink(STEP_INSET);
            let clear = Rect::from_x_y_ranges(on.x_range().expand(2.0), between);
            p.rect_filled(clear, CornerRadius::ZERO, ground);
            p.galley(on.min, g, ink);
        };
        match (fits_l, fits_r) {
            (true, true) => {
                place(a, left_of);
                place(b, right_of);
            }
            (false, true) if wa <= inside => {
                place(a, window.left() + GAP);
                place(b, right_of);
            }
            (true, false) if wb <= inside => {
                place(a, left_of);
                place(b, window.right() - GAP - wb);
            }
            (false, false) if wa + wb + 2.0 * GAP <= inside => {
                place(a, window.left() + GAP);
                place(b, window.right() - GAP - wb);
            }
            _ => {
                let both = galley(&format!("{} – {}", shown[0], shown[1]), ink);
                let w = both.size().x;
                if right_of + w <= track.right() - GAP {
                    place(both, right_of);
                } else if window.left() - GAP - w >= track.left() + GAP {
                    place(both, window.left() - GAP - w);
                }
            }
        }
        self.last.shown = Some(shown);
    }

    /// Show another time window, if it is one.
    pub(crate) fn show_window(&mut self, ui: &Ui, view: [f64; 2]) {
        let is = self.x_view.or(self.extent);
        if is.is_some_and(|is| !same_window(view, is)) && view[1] > view[0] {
            self.x_view = Some(view);
            self.x_follow = self.extent.is_some_and(|whole| same_window(view, whole));
            ui.ctx().request_repaint();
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

    /// The series that are dragged.
    fn dragged(&self, what: Dragged) -> Vec<SeriesKey> {
        match what {
            Dragged::Item(id) => self.model.item(id).map_or(Vec::new(), |i| i.members.clone()),
            Dragged::Member(_, key) | Dragged::Series(key) => vec![key],
        }
    }

    fn drag_and_drop(&mut self, ui: &mut Ui, app: &App, acts: &mut Vec<Action>) {
        let Some(drag) = self.drag.clone() else { return };
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.drag = None;
            self.target = None;
            return;
        }
        let pointer = ui.input(|i| i.pointer.latest_pos());
        let target = pointer.and_then(|p| self.target_at(p));
        self.target = target;
        // On the map they go beside the paths they were recorded on, those that are not there.
        let over = app.map.last.room.filter(|room| pointer.is_some_and(|p| room.contains(p)));
        let mut to_map = self.dragged(drag.what);
        to_map.retain(|&key| app.time_of(key).is_some() && !app.geo.on_map().contains(&key));
        let over = over.filter(|_| !to_map.is_empty());
        ui.ctx().set_cursor_icon(if target.is_some() || over.is_some() {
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
                    paint_target(&painter, t, c.rect);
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
        if let Some(room) = over {
            paint_target(&painter, t, room);
            painter.text(
                room.center_top() + Vec2::new(0.0, carbon::HEAD_H + 8.0),
                Align2::CENTER_TOP,
                "Show on the map",
                carbon::semibold(carbon::BODY),
                t.text_primary,
            );
        }
        if let Some(p) = pointer {
            // What is dragged, as a Carbon popover by the pointer.
            let label = drag.label.job(&carbon::sans(carbon::BODY), t.text_primary);
            let galley = ui.fonts_mut(|f| f.layout_job(label));
            let at = p + Vec2::new(14.0, 10.0);
            let dot = if drag.colour.is_some() { 16.0 } else { 0.0 };
            let r = Rect::from_min_size(at, galley.size() + Vec2::new(24.0 + dot, 12.0));
            painter.add(ui.visuals().popup_shadow.as_shape(r, CornerRadius::ZERO));
            painter.rect_filled(r, CornerRadius::ZERO, t.layer_01);
            if let Some(swatch) = drag.colour {
                swatch.dot(&painter, Pos2::new(r.left() + 16.0, r.center().y), 4.0);
            }
            painter.galley(Pos2::new(r.left() + 12.0 + dot, r.top() + 6.0), galley, t.text_primary);
        }
        if ui.input(|i| i.pointer.any_released()) {
            if let Some(t) = target {
                acts.push(Action::Drop(drag.what, t));
            } else if over.is_some() {
                acts.push(Action::AddToMap(to_map));
            }
            self.drag = None;
            self.target = None;
        }
    }
}

/// A button of an item's header that opens a menu, on a ground of its own while that is open.
fn menu_button(ui: &Ui, rect: Rect, id: Id, icon: Icon, hint: &str) -> egui::Response {
    let response = ui.interact(rect, id, Sense::click());
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
    if open {
        ui.painter().rect_filled(rect, CornerRadius::ZERO, carbon::of(ui).layer_selected_01);
    }
    carbon::paint_icon_button(ui, rect, &response, icon);
    response.hint(hint)
}

/// The export icon left of an item's options: what makes a picture of it.
fn export_button(
    ui: &Ui,
    item: &Item,
    rect: Rect,
    acts: &mut Vec<Action>,
    seen: &mut Vec<(String, Rect)>,
) {
    let hint = if item.is_group() {
        "Export the group: copy it, or save it as a picture"
    } else {
        "Export the plot: copy it, or save it as a picture"
    };
    let id = Id::unique(("plot export", item.id));
    let response = menu_button(ui, rect, id, Icon::Export, hint);
    let copy = format!("Copy it as it is shown. {} does too, over a plot", copy_keys(ui));
    carbon::menu(&response).show(|ui| {
        let items = [
            ("Copy Plot", copy.as_str(), Action::CopyPlot(item.id)),
            (
                "Save Plot",
                "Save it as it is shown: PNG, JPG, SVG or PDF",
                Action::SavePlot(item.id),
            ),
            ("Export Plot", "Set its size, title, legend and theme first", Action::Export(item.id)),
        ];
        for (name, hint, action) in items {
            let item = carbon::menu_item(ui, name);
            seen.push((name.to_owned(), item.rect));
            if item.hint(hint).clicked() {
                acts.push(action);
                ui.close();
            }
        }
    });
}

/// The button left of that for the export, in the colour of the path its series were recorded on:
/// it puts them on the map, those that are not there yet, or else takes them off it again. Nothing
/// where there is no map to see. Whether there is one.
fn map_button(ui: &mut Ui, app: &App, item: &Item, rect: Rect, acts: &mut Vec<Action>) -> bool {
    if app.geo.tab != geo::Tab::Geospatial {
        return false;
    }
    let t = carbon::of(ui);
    let paths = app.paths_of(&item.members);
    let off: Vec<SeriesKey> =
        item.members.iter().copied().filter(|&key| !app.geo.on_map().contains(&key)).collect();
    let is = off.is_empty();
    let id = Id::unique(("plot on map", item.id));
    let response = ui.interact(rect, id, Sense::click());
    let p = ui.painter();
    let fill = match (is, response.hovered()) {
        (true, true) => t.layer_selected_hover_01,
        (true, false) => t.layer_selected_01,
        (false, true) => t.background_hover,
        (false, false) => Color32::TRANSPARENT,
    };
    p.rect_filled(rect, CornerRadius::ZERO, fill);
    // A group can have some of each: it is that of the first then, as its outline begins with.
    let colour = paths.first().map(|path| app.geo.colour(path, app.dark));
    let icon = Rect::from_center_size(rect.center(), Vec2::splat(16.0));
    carbon::paint_icon(p, icon, Icon::Map, colour.unwrap_or(t.icon_secondary));
    if response.has_focus() {
        let line = Stroke::new(2.0, t.focus);
        p.rect_stroke(rect, CornerRadius::ZERO, line, StrokeKind::Inside);
    }
    if response.clicked() {
        match is {
            true => acts.extend(item.members.iter().map(|&key| Action::TakeOffMap(key))),
            false => acts.push(Action::AddToMap(off)),
        }
    }
    let hint = match (is, item.is_group(), paths.is_empty()) {
        (true, false, _) => "It is on the map beside its path. Take it off the map",
        (true, true, _) => "They are on the map beside their paths. Take them off the map",
        (false, _, true) => "Add it to the map, which asks for its position",
        (false, false, _) => "Add it to the map, beside its path",
        (false, true, _) => "Add all of them to the map, beside their paths",
    };
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, is, "On the map"));
    response.hint(hint);
    true
}

/// A colour if it can be told from what is under it, and the other one if not.
fn seen_on(colour: Color32, ground: Color32, or: Color32) -> Color32 {
    const LEAST: f32 = 2.0;
    if colourmap::contrast(colour, ground) >= LEAST {
        colour
    } else {
        or
    }
}

/// The keys that copy, as the system writes them.
fn copy_keys(ui: &Ui) -> String {
    let copy = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::C);
    ui.ctx().format_shortcut(&copy)
}

/// The settings icon left of an item's close button: its Plot Options. A plot's are its
/// own; a group's list its plots, each with its own.
fn options_button(
    ui: &mut Ui,
    app: &App,
    item: &Item,
    rect: Rect,
    acts: &mut Vec<Action>,
    seen: &mut Vec<(String, Rect)>,
) {
    let hint = if item.is_group() {
        "Plot Options of the plots in this group: their colors, marks, and the line"
    } else {
        "Plot Options: the color, marks, and the line"
    };
    let id = Id::unique(("plot options", item.id));
    let response = menu_button(ui, rect, id, Icon::Settings, hint);
    carbon::menu(&response).show(|ui| {
        if let [key] = item.members[..] {
            plot_options(ui, app, key, acts, seen);
        } else {
            group_options(ui, app, &item.members, acts, seen);
        }
    });
}

/// One series' Plot Options: its colour, then how its line and its samples are drawn. Where the
/// items of the colour are goes into `seen`.
pub fn plot_options(
    ui: &mut Ui,
    app: &App,
    key: SeriesKey,
    acts: &mut Vec<Action>,
    seen: &mut Vec<(String, Rect)>,
) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut note = |text: &str, rect: Rect| seen.push((text.to_owned(), rect));
    let other = carbon::menu_item(ui, "Different Color");
    note("Different Color", other.rect);
    if other.hint("The next of the palette's colors that no other plot has").clicked() {
        acts.push(Action::OtherColour(key));
    }
    let now = app.colour_of(key);
    let choose = carbon::submenu(ui, "Choose Color", None, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let choices = app.colour_choices();
        let custom = now.filter(|c| choices.iter().all(|(.., of)| of != c));
        let mut picker = None;
        let own = carbon::submenu(ui, "Custom", custom.map(Swatch::One), |ui| {
            carbon::in_menu(ui, |ui| {
                let mut colour = now.unwrap_or(ui.visuals().text_color());
                let opaque = egui::color_picker::Alpha::Opaque;
                // As wide as the numbers over it.
                ui.spacing_mut().slider_width = 200.0;
                if egui::color_picker::color_picker_color32(ui, &mut colour, opaque) {
                    acts.push(Action::SetColour(key, LineColour::Custom(colour)));
                }
                picker = Some(ui.min_rect());
            });
        });
        note("Custom", own.rect);
        if let Some(r) = picker {
            note("Custom color", r);
        }
        carbon::menu_divider(ui);
        for (name, choice, colour) in choices {
            let item = carbon::menu_colour(ui, &name, colour, now == Some(colour));
            note(&name, item.rect);
            if item.clicked() {
                acts.push(Action::SetColour(key, choice));
            }
        }
    });
    note("Choose Color", choose.rect);
    let mapped = carbon::submenu(ui, "Color Map", None, |ui| {
        colourmap::menu(ui, app, key, true, acts, seen);
    });
    seen.push(("Color Map".to_owned(), mapped.rect));
    carbon::menu_divider(ui);
    if let Some(s) = style::options_menu(ui, app.style(key), app.default_style(key)) {
        acts.push(Action::SetStyle(key, s));
    }
}

/// The Plot Options of several series: a list of them, each opening its own.
fn group_options(
    ui: &mut Ui,
    app: &App,
    members: &[SeriesKey],
    acts: &mut Vec<Action>,
    seen: &mut Vec<(String, Rect)>,
) {
    ui.spacing_mut().item_spacing.y = 0.0;
    carbon::in_menu(ui, |ui| ui.label(carbon::key(ui, "Plots in This Group")));
    for &key in members {
        let name = in_menu(ui, &app.label(key));
        carbon::submenu(ui, name, app.swatch(key), |ui| plot_options(ui, app, key, acts, seen));
    }
}

/// A name as an item of a menu is set.
fn in_menu(ui: &Ui, name: &Name) -> egui::text::LayoutJob {
    name.job(&egui::TextStyle::Button.resolve(ui.style()), Color32::PLACEHOLDER)
}

/// What a plot's menu can do with the cursors that stay: the sample that was clicked on, if one
/// was, and whether there are any in the plot.
#[derive(Clone, Copy)]
struct Pins {
    pointed: Option<Pin>,
    any: bool,
}

/// The menu a right click on a plot or its chip opens: its Plot Settings, and the scripts that
/// make another series of one of its; on a plot, the cursors that stay, `pins`. Where its items
/// are goes into `seen`.
fn plot_menu(
    response: &egui::Response,
    app: &App,
    members: &[SeriesKey],
    pins: Option<Pins>,
    acts: &mut Vec<Action>,
    seen: &mut Vec<(String, Rect)>,
) {
    carbon::context_menu(response).show(|ui| {
        let settings = carbon::submenu(ui, "Plot Settings", None, |ui| match members {
            [key] => plot_options(ui, app, *key, acts, seen),
            _ => group_options(ui, app, members, acts, seen),
        });
        seen.push(("Plot Settings".to_owned(), settings.rect));
        let scripts = carbon::submenu(ui, "Post Processing", None, |ui| {
            // Python is started, or the folder looked at, once the menu is opened.
            let id = Id::unique("scripts of a plot asked for");
            let now = ui.ctx().cumulative_frame_nr();
            let before = ui.data_mut(|d| std::mem::replace(d.get_temp_mut_or_default(id), now));
            if before + 1 < now {
                acts.push(Action::WantScripts);
            }
            if let [key] = *members {
                seen.extend(post::ui::script_menu(ui, app, key, acts).items);
                return;
            }
            ui.spacing_mut().item_spacing.y = 0.0;
            carbon::in_menu(ui, |ui| ui.label(carbon::key(ui, "Plots in This Group")));
            for &key in members {
                let name = app.label(key);
                let item = in_menu(ui, &name);
                let of = carbon::submenu(ui, item, app.swatch(key), |ui| {
                    seen.extend(post::ui::script_menu(ui, app, key, acts).items);
                });
                seen.push((name.to_string(), of.rect));
            }
        });
        seen.push(("Post Processing".to_owned(), scripts.rect));
        if let Some(Pins { pointed, any }) = pins {
            let there = pointed.is_some();
            let pin = ui.add_enabled_ui(there, |ui| carbon::menu_item(ui, "Pin Cursor")).inner;
            seen.push(("Pin Cursor".to_owned(), pin.rect));
            let hint = "Keep the cursor on this sample, with its time and its value. With Multi \
                        Cursor on, in every plot";
            let pin = pin.hint(hint).hint_disabled("There is no sample where you clicked");
            if let Some(pointed) = pointed.filter(|_| pin.clicked()) {
                acts.push(Action::Pin(pointed));
                ui.close();
            }
            let remove =
                ui.add_enabled_ui(any, |ui| carbon::menu_item(ui, "Remove Pinned Cursors")).inner;
            seen.push(("Remove Pinned Cursors".to_owned(), remove.rect));
            if remove.hint_disabled("None is pinned in this plot").clicked() {
                acts.push(Action::Unpin(members.to_vec()));
                ui.close();
            }
        }
        // One plot: what its group's chip has no button for.
        if let [key] = *members {
            let remove = carbon::menu_item(ui, "Remove Plot");
            seen.push(("Remove Plot".to_owned(), remove.rect));
            if remove.clicked() {
                acts.push(Action::Unplot(key));
                ui.close();
            }
        }
    });
}

/// A cursor that stays: at a time, in the plot it was made in, or in every plot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pin {
    pub time: f64,
    /// The series its crosshair was on when it was made.
    pub key: SeriesKey,
    /// Made with Multi Cursor on, it is in every plot, and says what all their series are at.
    /// Else it is in the plot of that series, and says only that.
    pub everywhere: bool,
}

/// The sample a crosshair is on: the line of its figure it is of, the sample as it is drawn, and
/// where that is from the figure's corner.
struct Taken {
    line: i32,
    x: f64,
    y: f64,
    at: Vec2,
}

/// Where what is said of a part of the timeline can be, each so wide, the best place first: after
/// it, or before it; the start of it before it and the end after it, or both on one side; and in
/// it.
fn beside(part: egui::Rangef, wide: &[f32]) -> Vec<Vec<f32>> {
    const GAP: f32 = 4.0;
    let (before, after) = (part.min - GAP, part.max + GAP);
    match *wide {
        [w] => vec![vec![after], vec![before - w]],
        [a, b] => vec![
            vec![before - a, after],
            vec![after, after + a + 1.0],
            vec![before - b - 1.0 - a, before - b],
            vec![part.min + GAP, part.max - GAP - b],
        ],
        _ => Vec::new(),
    }
}

/// A cursor that is not the pointer's: at a time, in every plot with a series it is of, and on
/// the one that is `chosen`, if that is as near.
struct Standing<'a> {
    time: f64,
    /// Of the samples in this time alone, if the nearest of all may not be in it.
    within: Option<[f64; 2]>,
    chosen: Option<SeriesKey>,
    of: Box<dyn Fn(SeriesKey) -> bool + 'a>,
}

/// A sample that is said: of which series it is, when it is, and what is said of it, where.
pub(crate) type Told = (SeriesKey, f64, Note);

/// The samples nearest to `time` of some lines of a figure whose corner is at `corner`, those that
/// are in the time it shows: the nearest of all, or of those `within` a time. `line_of` is what is
/// said of a value.
pub(crate) fn told_at<'a>(
    figure: &mut Figure,
    lines: impl IntoIterator<Item = (SeriesKey, i32, Samples<'a>)>,
    time: f64,
    within: Option<[f64; 2]>,
    corner: Pos2,
    line_of: &dyn Fn(SeriesKey, f64) -> Line,
) -> Vec<Told> {
    let lines = lines.into_iter();
    lines
        .filter_map(|(key, line, samples)| {
            let i = match within {
                Some(shown) => samples.shown_near(time, shown)?,
                None => samples.of.nearest(time - samples.shift)?,
            };
            // Off the plot there is nothing to stand beside.
            let at = *mark_points(figure, line, samples, i..i + 1).first()?;
            Some((key, samples.x(i), Note { at: corner + at, line: line_of(key, samples.y(i)) }))
        })
        .collect()
}

/// The one of these samples a crosshair at `time` is on: the nearest in time; of some that are as
/// near to the eye, within half a pixel of `per_px`, that of the series that is `chosen`.
pub(crate) fn crossed(
    told: &[Told],
    time: f64,
    per_px: f64,
    chosen: Option<SeriesKey>,
) -> Option<usize> {
    let off = |i: usize| (told[i].1 - time).abs();
    let least = (0..told.len()).map(off).fold(f64::INFINITY, f64::min);
    let mut nearest = (0..told.len()).filter(|&i| off(i) <= least + 0.5 * per_px);
    nearest.clone().find(|&i| Some(told[i].0) == chosen).or_else(|| nearest.next())
}

/// The value of a sample beside the colour of its series.
pub(crate) fn line_of(colour: Option<Color32>, y: f64, unit: &str) -> Line {
    Line { colour, text: format!("{} {unit}", text::reading(y)).trim_end().to_owned() }
}

/// Paint a crosshair on `at` in a figure of the window, as plotcore does in the one the pointer is
/// on.
fn hairs(ui: &Ui, fig: &Fig, pane: Rect, at: Pos2) {
    let Some(scene) = fig.view.last_scene() else { return };
    let p = ui.painter().with_clip_rect(pane.intersect(ui.clip_rect()));
    cursor::crosshair(&p, pane, at, hairs_of(&scene.chrome));
}

/// Paint what cursors say in a figure of the window, each given by its samples there and which of
/// them its crosshair is on: what the samples are at, off the boxes of each other and these of
/// `others`, and the times on the x axis.
#[allow(clippy::too_many_arguments)]
fn say(
    ui: &Ui,
    app: &App,
    fig: &Fig,
    row: &RowRects,
    pane: Rect,
    cursors: &[(Vec<Told>, usize)],
    pointer: Option<Pos2>,
    others: &[Rect],
) -> Vec<Said> {
    let [x0, x1, ..] = fig.view.figure.view();
    // As the numbers of that axis are written.
    let time = |x: f64| {
        let text = fig.view.figure.axis_text(Axis::X, x, x0, x1);
        text.unwrap_or_else(|_| text::time(x, app.settings.only_seconds))
    };
    let at = cursors.iter().map(|(told, cross)| &told[*cross]);
    let times: Vec<_> = at.map(|(_, x, note)| (note.at.x, time(*x))).collect();
    let (p, t) = (ui.painter(), carbon::of(ui));
    // On the axis, and so outside of the pane.
    let outside = p.with_clip_rect(row.figure.intersect(p.clip_rect()));
    let times = cursor::times(&outside, t, pane, row.figure, &times);
    let inside = p.with_clip_rect(pane.intersect(p.clip_rect()));
    let mut taken = others.to_vec();
    let mut said = Vec::with_capacity(cursors.len());
    for ((told, cross), time) in cursors.iter().zip(times) {
        let (key, x, Note { at, .. }) = told[*cross];
        let notes: Vec<Note> = told.iter().map(|(.., n)| n.clone()).collect();
        let boxes = cursor::beside_samples(&inside, t, pane, *cross, pointer, &taken, &notes);
        taken.extend(boxes.iter().map(|b| b.rect));
        said.push(Said { row: row.id, key, at, x, boxes, time });
    }
    said
}

/// The boxes these cursors have in a figure.
fn boxes_in(said: &[Said], row: RowId) -> Vec<Rect> {
    let there = said.iter().filter(|s| s.row == row);
    there.flat_map(|s| s.boxes.iter().map(|b| b.rect)).collect()
}

/// The colours of a crosshair in a figure that was drawn.
pub(crate) fn hairs_of(chrome: &plotcore::Chrome) -> Hairs {
    Hairs {
        lines: plotcore_egui::colour(chrome.axis_rule),
        ring: plotcore_egui::colour(chrome.cursor_ink),
    }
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
    let painter = ui.painter().with_clip_rect(pane.intersect(ui.clip_rect()));
    for (key, line) in fig.lines.clone() {
        let style = app.style(key);
        let Some(samples) = Samples::plotted(app, key, offsets) else { continue };
        let was = was.contains_key(&key);
        let figure = &mut fig.view.figure;
        let Some(at) = marked(figure, line, samples, style.marks, pane.width(), was) else {
            continue;
        };
        let ink = app.colour_of(key).unwrap_or(ui.visuals().text_color());
        // Each in the colour the line has there, if that has one for each value.
        let drawn = fig.view.last_scene().and_then(|s| line_in(s, line));
        let drawn = drawn.filter(|l| !l.shades.is_empty());
        let radius = style::mark_radius(app.settings.lines.of(drawn.is_some()));
        for &v in &at {
            let ink = drawn.map_or(ink, |l| colour_on(l, v));
            style::paint_mark(&painter, origin + v, style.shape, radius, ink);
        }
        fig.marked.insert(key, at.len());
    }
}

/// A line of a scene, and not the edge around it.
pub(crate) fn line_in(scene: &plotcore::Scene, line: i32) -> Option<&plotcore::DrawnLine> {
    scene.lines.iter().find(|l| l.line == line && !l.casing)
}

/// The colour a line is drawn in at a place, from the figure's corner.
pub(crate) fn colour_on(line: &plotcore::DrawnLine, at: Vec2) -> Color32 {
    plotcore_egui::colour(line.colour_at([f64::from(at.x), f64::from(at.y)]))
}

/// Where the samples of a figure's line are marked, from the figure's corner, its pane `width`
/// wide; None if they are not. `was` is whether they were.
pub(crate) fn marked(
    figure: &mut Figure,
    line: i32,
    samples: Samples<'_>,
    marks: Marks,
    width: f32,
    was: bool,
) -> Option<Vec<Vec2>> {
    let [x0, x1, _, _] = figure.view();
    if marks == Marks::Off || !x0.is_finite() || !x1.is_finite() || x1 <= x0 {
        return None;
    }
    let (p, shift) = (samples.of, samples.shift);
    // The samples in the window; when x is out of order, all of them, if few.
    let range = match p.within(x0 - shift, x1 - shift) {
        Some(r) => r,
        None if p.len() <= style::MAX_MARKS => 0..p.len(),
        None => return None,
    };
    // How far apart they are goes by the width they cover, not the pane's: past the end of the
    // data there is none of them.
    let covered = match p.x_range {
        Some([a, b]) => ((b + shift).min(x1) - (a + shift).max(x0)) / (x1 - x0),
        None => 1.0,
    };
    let width = width * covered.clamp(0.0, 1.0) as f32;
    let some = style::marked(marks, range.len(), width, was);
    some.then(|| mark_points(figure, line, samples, range))
}

/// Where the samples `range` of a figure's line are drawn, from the figure's corner: those in
/// its x window with a value. The line's own window maps its values to pixels -- linearly, as
/// no axis here is logarithmic, so two points of it are enough. Those two are taken across the
/// line's own values, and not at y of 0 and 1: a series far from zero puts both probes far off
/// the view, where a pixel is counted in hundreds, and two that close together round to the
/// same f32 -- their difference, the y scale, was nothing but rounding noise, and the marks
/// came out beside the line, tens of points away for values at 1e14.
fn mark_points(
    figure: &mut Figure,
    line: i32,
    samples: Samples<'_>,
    range: std::ops::Range<usize>,
) -> Vec<Vec2> {
    let [x0, x1, _, _] = figure.view();
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for i in range.clone() {
        let v = samples.y(i);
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
            let (x, y) = (samples.x(i), samples.y(i));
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

/// Spinners and errors over a figure whose samples are not all there, or which nobody said the
/// place of, beside a map.
fn overlay(ui: &Ui, app: &App, members: &[SeriesKey], row: &RowRects) {
    let loading =
        members.iter().any(|k| matches!(app.data.get(k), Some(SeriesData::Loading) | None));
    let failed: Vec<String> = members
        .iter()
        .filter_map(|k| {
            let why = match app.data.get(k) {
                Some(SeriesData::Failed(e)) => e.clone(),
                _ => app.unplaced(*k)?,
            };
            Some(format!("{}: {why}", app.info(*k).map_or("?", |s| s.name.as_str())))
        })
        .collect();
    if loading {
        let r = Rect::from_center_size(row.figure.center(), Vec2::splat(24.0));
        carbon::spinner(ui, 24.0).paint_at(ui, r);
    }
    if !failed.is_empty() {
        // In the pane, where no number of an axis is under it.
        let room = row.pane.unwrap_or(row.figure).shrink2(Vec2::new(8.0, 6.0));
        let (font, ink) = (carbon::sans(carbon::LABEL), carbon::of(ui).text_error);
        let says = ui.painter().layout(failed.join("\n"), font, ink, room.width().max(40.0));
        ui.painter().with_clip_rect(row.figure).galley(room.min, says, ink);
    }
}

/// What of a plot or a group is outlined to say which path on the map it belongs to, where there
/// are several: all of it, if it is of one path, else what of it is of one.
fn outlines(app: &App, item: &Item, it: &ItemRects) -> Vec<(Rect, Color32)> {
    if app.geo.tab != Tab::Geospatial || app.geo.shown().len() < 2 {
        return Vec::new();
    }
    let dark = app.dark;
    let colour = |key: SeriesKey| app.path_of(key).map(|p| app.geo.colour(&p, dark));
    match app.paths_of(&item.members)[..] {
        [] => Vec::new(),
        [ref path] => vec![(it.rect, app.geo.colour(path, dark))],
        _ => {
            let chips = it.chips.iter().filter_map(|&(key, r)| Some((r, colour(key)?)));
            let apart = it.rows.iter().filter_map(|r| Some((r.column, colour(r.id.member?)?)));
            chips.chain(apart).collect()
        }
    }
}

/// How many wheel notches turned this frame, up positive.
pub(crate) fn wheel_notches(ui: &Ui) -> f32 {
    ui.input(|i| i.events.iter().map(controls::notches).sum())
}

/// A plot taken hold of in this frame, with the transform modifier and the left button; `x` is
/// whether the X is held.
fn take_hold(ui: &Ui, app: &App, fig: &mut Fig, row: &RowRects, x: bool) -> Option<Hand> {
    let controls = app.settings.controls;
    let from = ui.input(|i| {
        i.events.iter().find_map(|e| match e {
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers,
            } if controls.transforms(*modifiers, x) && row.figure.contains(*pos) => Some(*pos),
            _ => None,
        })
    })?;
    let key = series_meant(fig, from - row.figure.min, app.selection)?;
    let (start, from) = (app.transform(key), under(fig, key, from - row.figure.min)?.value);
    let factor = app.conversion(key).map_or(1.0, |c| c.factor);
    Some(Hand { row: row.id, key, from, start, factor, moving: false })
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
        // A staircase's line is its samples and nothing more.
        assert_eq!(f.line_length(lines[0].1), n as i64);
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
        // Longer than the pane has columns, shorter than twice: what plotcore once drew from
        // its summary however far it was zoomed in.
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
                // A corner at each step, and none where the value stays.
                (0..2 * n - 1)
                    .filter(|k| k % 2 == 0 || y[k / 2] != y[k / 2 + 1])
                    .map(|k: usize| [x[k.div_ceil(2)], y[k / 2]])
                    .collect()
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

    fn samples(of: &Prepared, factor: f64) -> Samples<'_> {
        Samples { of, transform: Transform::default(), factor, shift: 0.0 }
    }

    #[test]
    fn what_a_window_shows_is_the_range_of_its_samples() {
        let p = |time: TimeData, y: &[f64]| {
            let y = tsmodel::Data::F64(y.to_vec());
            Prepared::new(Arc::new(tsmodel::Values::from(y)), time)
        };
        let time = TimeData::Uniform { start: 0.0, step: 1.0, len: 6 };
        let y = [0.0, 10.0, 2.0, f64::NAN, 3.0, 50.0];
        let even = p(time, &y);
        let all = [-1e9, 1e9];
        let same = samples(&even, 1.0);
        assert_eq!(shown_of(same, [1.0, 4.0], all, 1e-9), Some([1.0, 4.0, 2.0, 10.0]));
        // Not those over or under it, which are nearer in time.
        let low = [0.0, 5.0];
        assert_eq!(shown_of(same, [1.0, 4.5], low, 1e-9), Some([2.0, 4.0, 2.0, 3.0]));
        // Where it is drawn: moved by 10 and made twice as high.
        let twice = Samples { shift: 10.0, ..samples(&even, 2.0) };
        let moved = shown_of(twice, [11.5, 14.0], all, 1e-9);
        assert_eq!(moved, Some([12.0, 14.0, 4.0, 6.0]));
        assert_eq!(shown_of(same, [2.2, 3.4], all, 1e-9), None);
        // Out of order.
        let x = TimeData::Explicit(tsmodel::F64s::from(vec![0.0, 3.0, 1.0, 2.0, 9.0, 1.5]));
        let mixed = shown_of(samples(&p(x, &y), 1.0), [0.9, 3.0], all, 1e-9);
        assert_eq!(mixed, Some([1.0, 3.0, 2.0, 50.0]));
    }

    #[test]
    fn marks_sit_on_the_samples_as_drawn() {
        let y = vec![0.5, 2.0, -1.0, 1.5, 0.0, 3.0];
        for stairs in [false, true] {
            let time = TimeData::Uniform { start: 2.0, step: 0.25, len: y.len() as u64 };
            let (mut f, p, line) = drawn(y.clone(), time, stairs);
            let (drawn, _) = runs(&mut f);
            let marks = mark_points(&mut f, line, samples(&p, 1.0), 0..p.len());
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
            let marks = mark_points(&mut f, line, samples(&p, 3.6), 0..p.len());
            let samples: Vec<Vec2> =
                drawn.iter().step_by(1 + usize::from(stairs)).copied().collect();
            assert_eq!(marks.len(), 4);
            for (m, d) in marks.iter().zip(&samples) {
                assert!((*m - *d).length() < 0.01, "stairs {stairs}: mark {m:?}, line {d:?}");
            }
        }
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
        let marks = mark_points(&mut f, line, samples(&p, 1.0), range);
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
    fn an_axis_of_its_own_is_kept_while_its_line_is_moved() {
        let key = |n| SeriesKey { file: 1, series: tsmodel::SeriesId(n) };
        let line = |n: u32, offset: f64, scale: f64| LineRecipe {
            key: key(n),
            label: "s".into(),
            unit: String::new(),
            prepared: Arc::new(Prepared::new(
                Arc::new(tsmodel::Values::from(tsmodel::Data::F64(vec![1.0, 5.0, 3.0]))),
                TimeData::Uniform { start: 0.0, step: 1.0, len: 3 },
            )),
            transform: Transform { shift: 0.0, offset, scale },
            factor: 1.0,
            shift: 0.0,
            stairs: false,
        };
        let shared = Some(GroupMode::Shared);
        let mut fig = new_fig("two");
        let make_with = |fig: &mut Fig, offset, scale| {
            let lines = vec![line(1, 0.0, 1.0), line(2, offset, scale)];
            fig.lines = make(&mut fig.view.figure, &Recipe { lines, shared });
            fig.built = Some(Built { members: Vec::new(), shared });
            let _ = fig.view.figure.set_size(400.0, 200.0, 1.0);
        };
        let height = |fig: &mut Fig, y: f64| {
            let (_, line) = fig.lines[1];
            fig.view.figure.pixel_at(0.0, y, Some(line)).unwrap()[1]
        };
        make_with(&mut fig, 0.0, 1.0);
        let at = height(&mut fig, 3.0);
        // Moved up by 2 and made again, plotcore has the axis where the line now is...
        make_with(&mut fig, 2.0, 1.0);
        assert!((height(&mut fig, 5.0) - at).abs() < 1e-6);
        // ...and kept, the axis is where it was: a 3 is drawn where a 3 was.
        make_with(&mut fig, 0.0, 1.0);
        keep_axis(&mut fig, key(2));
        for (offset, scale) in [(2.0, 1.0), (-7.5, 3.0), (0.0, -1.0)] {
            make_with(&mut fig, offset, scale);
            put_axes(&mut fig);
            assert!((height(&mut fig, 3.0) - at).abs() < 1e-6, "offset {offset}, scale {scale}");
        }
        make_with(&mut fig, 2.0, 1.0);
        put_axes(&mut fig);
        free_axes(&mut fig);
        assert!((height(&mut fig, 5.0) - at).abs() < 1e-6, "a reset fits it to the line again");
        // A line on the common axis has none to keep.
        fig.built = Some(Built { members: Vec::new(), shared: Some(GroupMode::Same) });
        keep_axis(&mut fig, key(2));
        assert!(fig.own.is_empty());
    }

    #[test]
    fn a_move_by_hand_is_written_to_a_tenth_of_a_pixel() {
        for (v, pixel, want) in [
            (2.216_943_1, 0.0512, 2.217),
            (-0.545_871_3, -0.0317, -0.546),
            (512_345.6, 31.0, 512_346.0),
            (1_234_567.0, 4_000.0, 1_234_600.0),
            (0.123_456_789, 0.0, 0.123_456_789),
        ] {
            let got = to_pixel(v, pixel);
            assert_eq!(got, want, "{v} at {pixel} a pixel");
        }
    }

    #[test]
    fn a_group_drawn_apart_is_a_figure_a_series() {
        let k = |n| SeriesKey { file: 1, series: tsmodel::SeriesId(n) };
        let mut item = Item {
            id: 7,
            members: vec![k(1), k(2), k(3)],
            mode: GroupMode::Separate,
            collapsed: false,
        };
        assert_eq!(rows_of(&item).len(), 3);
        assert!(rows_of(&item).iter().all(|r| row_shared(&item, *r).is_none()));
        item.mode = GroupMode::Shared;
        assert_eq!(rows_of(&item), vec![RowId { item: 7, member: None }]);
        assert_eq!(row_shared(&item, rows_of(&item)[0]), Some(GroupMode::Shared));
        assert!(item_min(&item) < item_min(&Item { mode: GroupMode::Separate, ..item.clone() }));
    }
}
