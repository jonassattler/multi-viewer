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

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, Id, LayerId, Order, Pos2, Rect, Sense, Stroke,
    StrokeKind, Ui, UiBuilder, Vec2,
};
use plotcore::{Axis, Figure, Layer, Mark, MarkKind};
use plotcore_egui::Strokes;

use crate::app::{Action, App, Selection, SeriesData, Transform};
use crate::carbon::{self, Hint, Icon};
use crate::colourmap::Swatch;
use crate::controls::{self, Axes, Snap};
use crate::cursor::{self, Line, Note};
use crate::export::{LineLook, Plot, Row, Subject};
use crate::figure::{
    amend, amendable, apply_axis_order, axis_seen, base_figure, boxes_in, build_cost, crossed,
    fit_own_to_drawn, fit_shown, free_axes, hairs, in_time, keep_axis, line_of, make, new_fig,
    numbered, overlay, paint_band_marks, paint_marks, put_axes, recipe_ordered, same_series,
    same_window, say, say_why, series_at, series_meant, show_x, shown_told, signature_ordered,
    time_in, told_at, under, unit_shown, view_of, Built, Dress, Fig, Look, Makers, Paint, Pin,
    Room, RowId, RowRects, Said, Samples, Taken, Told, Under, BUILD_BUDGET_NS, GUTTERS, INLINE_NS,
};
use crate::files::{FileId, SeriesKey};
use crate::geo;
use crate::highlights;
use crate::i18n;
use crate::layout::{Dragged, GroupMode, Item, ItemId, Pane, Target};
use crate::names::Name;
use crate::pixels::{self, Pixels};
use crate::plot_header::{
    self, outlines, paint_dragged, paint_target, plot_menu, Drag, Held, ItemRects, Pins,
};
use crate::slider::{Hold, Marked, Slider, STEP_INSET};
use crate::tab::Tab;
use crate::text;
use crate::tr;

/// The bar over the stack, and the room under it.
pub(crate) const BAR_H: f32 = carbon::HEAD_H;

/// The panel's margins at the left and the right, which the bar reaches over.
pub const MARGIN: f32 = 8.0;

pub(crate) const BAR_GAP: f32 = 4.0;

/// The chips above a plot or a group: Carbon's medium tags, and 2 px around them.
pub(crate) const HEADER_H: f32 = 28.0;

/// The grip right of a plot.
const HANDLE_W: f32 = 12.0;

/// Between two plots or groups: the line that resizes them.
pub(crate) const SEP: f32 = 6.0;

/// Between the plots of a group drawn apart.
pub(crate) const ROW_GAP: f32 = 5.0;

/// A group's lines at its top and its bottom.
pub(crate) const GROUP_EDGE: f32 = 3.0;

/// The overview: the track, and a line of times under it.
const OVERVIEW_H: f32 = 42.0;

pub(crate) const TRACK_H: f32 = 22.0;

const SCROLL_W: f32 = 10.0;

/// The least a figure is given: room for some data and its x numbers.
const ROW_MIN: f32 = 72.0;

const SHARED_ROW_MIN: f32 = 104.0;

/// A grab on a line between rows reaches this far into a header below it; it stays off the
/// figures, which take a press for themselves wherever their rectangle is.
const DIVIDER_REACH: f32 = 4.0;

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
    /// Where on the track that is written: the two times, or both in one.
    pub shown_at: Vec<Rect>,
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
    /// The highlight under the pointer, by its result and its number in that; and where those
    /// attached to time are on the timeline.
    pub highlight: Option<(FileId, usize)>,
    pub highlights: Vec<Rect>,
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
            shown_at: Vec::new(),
            marks: Vec::new(),
            hidden: 0,
            bar: [Rect::NOTHING; 4],
            cursors: Vec::new(),
            pinned: Vec::new(),
            menu: Vec::new(),
            band_marks: Vec::new(),
            band_says: Vec::new(),
            highlight: None,
            highlights: Vec::new(),
        }
    }
}

impl Geometry {
    /// Every figure shown, top to bottom.
    pub fn rows(&self) -> impl Iterator<Item = &RowRects> {
        self.items.iter().flat_map(|i| i.rows.iter())
    }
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
    /// A drag that began on a y axis, and where the button went down.
    y_gesture: crate::figure::YGesture,
    /// A figure of nothing, asked how the time axis is numbered: the overview's steps are
    /// the plots' own.
    ruler: Option<Figure>,
    /// The room for the times under the plots.
    room: Room,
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
        item.bands_of()
            .into_iter()
            .filter_map(|b| b.first().copied())
            .map(|k| RowId { item: item.id, member: Some(k) })
            .collect()
    } else {
        vec![RowId { item: item.id, member: None }]
    }
}

/// The series a row draws.
pub(crate) fn row_members(item: &Item, row: RowId) -> Vec<SeriesKey> {
    match row.member {
        Some(k) => item.bands_of().into_iter().find(|b| b.contains(&k)).unwrap_or_else(|| vec![k]),
        None => item.members.clone(),
    }
}

/// Several series in one figure: how they share it.
fn row_shared(item: &Item, row: RowId) -> Option<GroupMode> {
    match row.member {
        None if item.is_group() => Some(item.mode),
        Some(_) if row_members(item, row).len() > 1 => {
            Some(if item.band_own_axes(&row_members(item, row)) {
                GroupMode::Shared
            } else {
                GroupMode::Same
            })
        }
        _ => None,
    }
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

    /// The times the plots show, where those are not all there are.
    pub fn window(&self) -> Option<[f64; 2]> {
        self.x_view.filter(|_| !self.x_follow)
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

    /// Gestures on a y axis: left drag and the wheel shift it, right drag and Ctrl+wheel scale it.
    /// With Alt held, a left drag takes the axis to drop it on another.
    fn y_axis_gesture(
        &mut self,
        ui: &Ui,
        id: RowId,
        row: &RowRects,
        events: &mut Vec<egui::Event>,
    ) {
        if ui.input(|i| i.modifiers.alt) {
            self.drag_axis(ui, id, row, events);
            return;
        }
        let Some(fig) = self.figs.get_mut(&id) else { return };
        if crate::figure::y_axis_gesture(ui, id, row.figure, fig, events, &mut self.y_gesture) {
            self.held.insert(id);
            ui.ctx().request_repaint();
        }
    }

    fn drag_axis(&mut self, ui: &Ui, id: RowId, row: &RowRects, events: &mut Vec<egui::Event>) {
        let Some(fig) = self.figs.get(&id) else { return };
        let held = self.drag.is_some();
        if let Some(key) = crate::figure::drag_axis(ui, row.figure, fig, events, held) {
            self.start_drag(Dragged::Axis(id.item, key), Name::default(), None);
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
            tables: Vec::new(),
            map: None,
            page: None,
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
            let recipe =
                recipe_ordered(app, &members, shared, offsets, &item.axes, &item.axis_order);
            let fig = self.figs.get(&id).filter(|f| !f.lines.is_empty());
            let looks = recipe.lines.iter().map(|l| {
                let marked = fig.is_some_and(|f| f.marked.contains_key(&l.key));
                LineLook::of(app, l.key, &l.unit, marked)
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
                built: signature_ordered(
                    app,
                    &members,
                    shared,
                    offsets,
                    &item.axes,
                    &item.axis_order,
                ),
                looks: looks.collect(),
                recipe,
                y: seen.map(|(_, v)| [v[2], v[3]]),
                own: seen.map(|(f, _)| f.own.clone()).unwrap_or_default(),
                weight: self.weight(item, id),
                groups: app.highlights_on(&members, true, offsets),
                across: None,
                loading,
            }
        });
        Plot { item: item.id, rows: rows.collect(), beside: false }
    }

    fn weight(&self, item: &Item, row: RowId) -> f32 {
        self.weights.get(&row).copied().unwrap_or_else(|| row_size(item, row).1)
    }
}

/// Figures in these rooms, those of rooms as wide as one another and at the same place with their
/// panes in line: with the widest of what is left and right of a pane there, by the number of its
/// room.
/// Where the times of `window` can be written on the timeline's `track`, the best way first: how
/// large the first, the last and both in one are, and of each way which of them is where.
fn window_times(window: Rect, track: Rect, [a, b, both]: [Vec2; 3]) -> Vec<Vec<(usize, Rect)>> {
    const GAP: f32 = 6.0;
    let at = |of: usize, size: Vec2, x: f32| {
        (of, Rect::from_min_size(Pos2::new(x, track.center().y - size.y / 2.0), size))
    };
    let (first_out, first_in) = (window.left() - GAP - a.x, window.left() + GAP);
    let (last_out, last_in) = (window.right() + GAP, window.right() - GAP - b.x);
    let ways = [
        // Outside of its edges, inside where the track ends there.
        vec![at(0, a, first_out), at(1, b, last_out)],
        vec![at(0, a, first_in), at(1, b, last_out)],
        vec![at(0, a, first_out), at(1, b, last_in)],
        vec![at(0, a, first_in), at(1, b, last_in)],
        // Both at one side of it where it is too narrow for that.
        vec![at(2, both, window.right() + GAP)],
        vec![at(2, both, window.left() - GAP - both.x)],
    ];
    let room = track.x_range().shrink(GAP);
    let fits = |way: &Vec<(usize, Rect)>| {
        let there = way.iter().all(|(_, r)| room.contains(r.left()) && room.contains(r.right()));
        // Neither through an edge of the window nor on one another.
        let through = |r: &Rect| {
            [window.left(), window.right()].iter().any(|x| r.x_range().expand(2.0).contains(*x))
        };
        let apart = way.len() < 2 || way[0].1.right() + 2.0 * GAP <= way[1].1.left();
        there && apart && !way.iter().any(|(_, r)| through(r))
    };
    let mut ways: Vec<_> = ways.into_iter().filter(fits).collect();
    // Where there is room for none of it, over an edge of the window: that is seen beside it.
    let x = match both.x <= room.span() {
        true => carbon::between(window.center().x - both.x / 2.0, room.min, room.max - both.x),
        false => track.center().x - both.x / 2.0,
    };
    ways.push(vec![at(2, both, x)]);
    ways
}

pub(crate) fn in_line(rooms: &[Rect], gutters: impl Fn(usize) -> [f32; 2]) -> Vec<Rect> {
    let column = |room: &Rect| [room.left().round(), room.right().round()];
    let mut widest: Vec<([f32; 2], [f32; 2])> = Vec::new();
    for (i, room) in rooms.iter().enumerate() {
        let (at, own) = (column(room), gutters(i));
        match widest.iter_mut().find(|(other, _)| *other == at) {
            Some((_, all)) => *all = [all[0].max(own[0]), all[1].max(own[1])],
            None => widest.push((at, own)),
        }
    }
    let place = |(i, room): (usize, &Rect)| {
        let (own, at) = (gutters(i), column(room));
        let all = widest.iter().find(|(of, _)| *of == at).map_or(own, |(_, all)| *all);
        // With a pane that has no width left each has its own.
        if room.width() - all[0] - all[1] <= 60.0 {
            return *room;
        }
        let across = room.left() + all[0] - own[0]..=room.right() - all[1] + own[1];
        Rect::from_x_y_ranges(across, room.y_range())
    };
    rooms.iter().enumerate().map(place).collect()
}

/// So many equal parts of a room, one below the other or side by side.
pub(crate) fn shares(room: Rect, n: usize, gap: f32, beside: bool) -> Vec<Rect> {
    let n = n.max(1);
    let gaps = gap * (n - 1) as f32;
    let one = match beside {
        true => Vec2::new((room.width() - gaps).max(0.0) / n as f32, room.height()),
        false => Vec2::new(room.width(), (room.height() - gaps).max(0.0) / n as f32),
    };
    let step = if beside { Vec2::new(one.x + gap, 0.0) } else { Vec2::new(0.0, one.y + gap) };
    (0..n).map(|i| Rect::from_min_size(room.min + step * i as f32, one)).collect()
}

/// Figures side by side in these rooms with their panes as high as one another, and at one height.
pub(crate) fn at_one_height(rooms: &[Rect], feet: impl Fn(usize) -> [f32; 2]) -> Vec<Rect> {
    let turned =
        |r: &Rect| Rect::from_min_max(Pos2::new(r.min.y, r.min.x), Pos2::new(r.max.y, r.max.x));
    let rooms: Vec<Rect> = rooms.iter().map(turned).collect();
    in_line(&rooms, feet).iter().map(turned).collect()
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
    let says = p.layout_no_wrap(tr!("plots-drop").to_owned(), font, t.text_on_color);
    let ground = Rect::from_center_size(rect.center(), says.size() + Vec2::new(32.0, 14.0));
    p.rect_filled(ground, CornerRadius::ZERO, t.button_primary);
    p.galley(ground.center() - says.size() / 2.0, says, t.text_on_color);
    Some(rect)
}

/// The plots; and in Geospatial the map over them, of where they were recorded. The plots are
/// drawn first: what they say is under the pointer is marked on the map in the same frame.
pub fn show(ui: &mut Ui, app: &mut App) {
    let full = ui.available_rect_before_wrap();
    let mapped = app.tab == Tab::Geospatial;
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
    let multi_cursor = tr!("plots-multi-cursor");
    carbon::head_line(ui, bar);
    let buttons = [
        (Icon::FitToScreen, tr!("plots-fit"), tr!("plots-fit.hint")),
        (Icon::HorizontalView, tr!("plots-equalize"), tr!("plots-equalize.hint")),
        (Icon::Export, tr!("plots-export-all"), tr!("plots-export-all.hint")),
    ];
    let widths = buttons.map(|(_, name, _)| carbon::tool_width(ui, name));
    let tick = carbon::checkbox_width(ui, multi_cursor);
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
    let tick = carbon::checkbox(&mut at, &mut multi, if says { multi_cursor } else { "" });
    rects[3] = tick.rect;
    if tick.changed() {
        acts.push(Action::MultiCursor(multi));
    }
    let hint = tr!("plots-multi-cursor.hint");
    tick.hint(if says { hint.to_owned() } else { format!("{multi_cursor}: {hint}") });
    rects
}

/// The colours of the stack, Carbon's: a plot alone on the panel's ground, a group a tile
/// on `layer-01` with its plots on it, each pane on the panel's ground again, a subtle line
/// between them.
pub(crate) struct Ink {
    pub ground: Color32,
    pub group: Color32,
    pub pane: Color32,
    pub divider: Color32,
}

impl Ink {
    pub fn of(ui: &Ui) -> Ink {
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
pub(crate) fn settled(to: [f64; 2], from: Option<[f64; 2]>, whole: Option<[f64; 2]>) -> [f64; 2] {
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
            decimal: i18n::current().decimal,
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
            fig.groups = None;
            if kept.is_some() {
                put_axes(fig);
            } else {
                fig.own.clear();
                fit_own_to_drawn(fig);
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
            let sig =
                signature_ordered(app, &members, shared, &offsets, &item.axes, &item.axis_order);
            if fig.built.as_ref() != Some(&sig) {
                let running = self.makers.running.contains(&row);
                let amended = amendable(app, fig, &sig).filter(|_| !running);
                if let Some((before, cost)) = amended {
                    if built_now > 0 && built_now + cost > BUILD_BUDGET_NS {
                        ui.ctx().request_repaint();
                        self.waiting += 1;
                    } else {
                        built_now += cost.max(1);
                        let view = fig.view.figure.view();
                        let recipe = recipe_ordered(
                            app,
                            &members,
                            shared,
                            &offsets,
                            &item.axes,
                            &item.axis_order,
                        );
                        let lines = amend(&mut fig.view.figure, &recipe, &fig.lines, &before, &sig);
                        let keep = keeps_y(row, fig, &lines, &sig);
                        fig.lines = lines;
                        fig.built = Some(sig);
                        fig.colours.clear();
                        fig.groups = None;
                        if keep {
                            put_axes(fig);
                        } else {
                            fig.own.clear();
                            fit_own_to_drawn(fig);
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
                    let cost = build_cost(app, &members);
                    if self.makers.running.contains(&row) {
                        // Being made; made again from there if it changed since.
                        self.waiting += 1;
                    } else if cost > INLINE_NS {
                        let recipe = recipe_ordered(
                            app,
                            &members,
                            shared,
                            &offsets,
                            &item.axes,
                            &item.axis_order,
                        );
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
                        self.makers.start(ui.ctx(), row, sig, look, move |f| make(f, &recipe));
                        self.waiting += 1;
                    } else if built_now > 0 && built_now + cost > BUILD_BUDGET_NS {
                        // Next frame: this one has made enough lines.
                        ui.ctx().request_repaint();
                        self.waiting += 1;
                    } else {
                        built_now += cost.max(1);
                        let view = fig.view.figure.view();
                        let lines = make(
                            &mut fig.view.figure,
                            &recipe_ordered(
                                app,
                                &members,
                                shared,
                                &offsets,
                                &item.axes,
                                &item.axis_order,
                            ),
                        );
                        let keep = keeps_y(row, fig, &lines, &sig);
                        fig.lines = lines;
                        fig.built = Some(sig);
                        fig.colours.clear();
                        fig.groups = None;
                        if keep {
                            put_axes(fig);
                        } else {
                            fig.own.clear();
                            fit_own_to_drawn(fig);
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
                }
            } else {
                as_built.push(row);
            }
            // Colours as they are now: the palette or the theme may have changed.
            let colours: Vec<Dress> =
                fig.lines.iter().map(|&(key, _)| Dress::of(app, key)).collect();
            apply_axis_order(fig, &item.axes, &item.axis_order, shared);
            if colours != fig.colours {
                for ((_, line), dress) in fig.lines.iter().zip(&colours) {
                    dress.put_on(&mut fig.view.figure, *line);
                }
                fig.colours = colours;
            }
            fig.highlight(app.highlights_on(&members, true, &offsets), app.dark);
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
            let rect =
                Rect::from_min_max(Pos2::new(column.left(), top), Pos2::new(column.right(), y));
            items.push(ItemRects::new(item.id, rect, header, handle, rects));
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
        self.overview(ui, app, overview, track_x, stack.x_range(), &offsets);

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
        self.last.highlight = None;
        for it in &mut items {
            let Some(item) = self.model.item(it.id).cloned() else { continue };
            if item.is_group() {
                ui.painter().rect_filled(it.rect, CornerRadius::ZERO, ink.group);
            }
            let mut held = Held { drag: &mut self.drag, menu: &mut self.last.menu };
            plot_header::header(&mut held, ui, app, &item, it, acts);
            self.handle(ui, app, &item, it);
            for row in &mut it.rows {
                self.y_axis_gesture(ui, row.id, row, &mut events);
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
                            if app.selection != Selection::Series(key)
                                || !app.tree.chosen.contains(&key)
                            {
                                acts.push(Action::Pick(key));
                            }
                        }
                    }
                    let keys = ui.input(|i| i.modifiers);
                    if self.hand.is_none()
                        && pointer.is_some()
                        && controls.transforms(keys, x_key)
                        && !crate::figure::on_y_axis(fig, row.figure, p)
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
                let v = fig.view.figure.view();
                let times = [([v[0], v[1]], !app.settings.only_seconds)];
                self.room.make(ui.ctx(), &mut fig.view.figure, &times, false);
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
                // What the pointer is on of the highlights, unless it is at something else.
                let marked = on.filter(|_| self.hand.is_none() && !response.dragged());
                let marked = marked.and_then(|p| {
                    let local = p - row.figure.min;
                    highlights::at(&mut fig.view.figure, &fig.refs, local)
                });
                if let Some((which, _)) = marked.filter(|_| !response.context_menu_opened()) {
                    highlights::say(ui, app, which);
                    self.last.highlight = Some(which);
                }
                // A click on a line selects its series, and one on a label what found it.
                if response.clicked() {
                    if let Some(((of, _), true)) = marked {
                        if let Some(d) = app.result(of) {
                            acts.push(Action::Pick(d.key()));
                        }
                    } else if let Some(p) = response.interact_pointer_pos() {
                        if let Some(key) = series_at(fig, p - row.figure.min) {
                            acts.push(Action::Pick(key));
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
                if let Some(scene) = fig.view.last_scene() {
                    say_why(
                        ui.painter(),
                        scene,
                        row.figure.min.to_vec2(),
                        carbon::of(ui).text_primary,
                    );
                }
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
        plot_header::copied(ui, &items, acts);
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
            let hint =
                if app.files.is_empty() { tr!("plots-empty-files") } else { tr!("plots-empty") };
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
                return (!banding)
                    .then(|| in_time(app, self.figs.get_mut(&row.id)?, row, at, offsets))
                    .flatten();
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
            if let Some(scene) = fig.view.last_scene() {
                let held = cross.and_then(|i| told.get(i).map(|t| t.0));
                told = shown_told(scene, row.figure.min, &lines, told);
                cross = held.and_then(|key| told.iter().position(|t| t.0 == key));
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
            let time = |_, x| time_in(fig, x, app.settings.only_seconds);
            said.extend(say(ui, &time, row, pane, &[(told, cross)], pointer, &boxes));
        }
        said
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
                let told = match fig.view.last_scene() {
                    Some(scene) => shown_told(scene, corner, &fig.lines, told),
                    None => told,
                };
                let Some(cross) = crossed(&told, one.time, 0.0, one.chosen) else { continue };
                hairs(ui, fig, pane, told[cross].2.at);
                crossing.push((told, cross));
            }
            let boxes = boxes_in(others, row.id);
            let time = |_, x| time_in(fig, x, app.settings.only_seconds);
            said.extend(say(ui, &time, row, pane, &crossing, None, &boxes));
        }
        said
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
            if app.selection != Selection::Series(key) || !app.tree.chosen.contains(&key) {
                acts.push(Action::Pick(key));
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
            response.on_hover_cursor(CursorIcon::ResizeVertical).hint(tr!("plots-divider.hint"));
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
            let mut held = Held { drag: &mut self.drag, menu: &mut self.last.menu };
            held.drag_item(app, item);
        }
        handle.on_hover_cursor(CursorIcon::Grab).hint(tr!("plots-handle.hint"));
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
        response.hint(tr!("plots-pages", first = first + 1, last = first + count, n = n));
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
        offsets: &HashMap<FileId, f64>,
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
        self.last.shown_at.clear();
        self.last.marks.clear();
        slider.paint_ground(ui);
        let weak = t.text_secondary;
        if self.extent.is_none() {
            let font = carbon::sans(carbon::LABEL);
            let says = tr!("plots-no-timeline");
            ui.painter().text(track.center(), Align2::CENTER_CENTER, says, font, weak);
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
        let _ = response.hint(tr!("plots-timeline.hint"));

        // The steps of the whole range, from a figure that numbers its time axis as the plots
        // number theirs.
        let only_seconds = app.settings.only_seconds;
        let ruler = self.ruler.get_or_insert_with(base_figure);
        let _ = ruler.set_bool("xClock", !only_seconds);
        numbered(ruler, i18n::current().decimal);
        let steps = crate::figure::steps(ruler, Axis::X, e0, e1, f64::from(width));

        // The window: Carbon's highlight, its edges the handles in the interactive blue.
        let p = ui.painter();
        let marks = steps.iter().map(|(value, _)| *value);
        pixels::fill(p, [slider.window([v0, v1])], t.highlight);
        let highlights = app.highlights_of_time(offsets);
        self.last.highlights = highlights::paint_times(ui, &slider, &highlights);
        slider.paint(ui, [v0, v1], marks, Color32::TRANSPARENT, t.interactive);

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

    /// Say from when to when the window is, on the timeline: always, off `tags` if that can be.
    fn mark_window(
        &mut self,
        ui: &Ui,
        slider: &Slider,
        [v0, v1]: [f64; 2],
        track: Rect,
        tags: &[(Rect, String)],
        say: impl Fn(f64) -> String,
    ) {
        // Everything in view, they are the first and the last time, which stand below.
        if same_window([v0, v1], slider.whole) {
            return;
        }
        let (t, p) = (carbon::of(ui), ui.painter());
        let window = slider.window([v0, v1]);
        let ink = t.text_primary;
        // The window's times, to a pixel of the plots or so.
        let shown = [say(v0), say(v1)];
        let texts = [&shown[0], &shown[1], &format!("{} – {}", shown[0], shown[1])];
        let galleys = texts
            .map(|s| ui.fonts_mut(|f| f.layout_job(carbon::numbers_in(s, carbon::LABEL, ink))));
        let sizes = galleys.each_ref().map(|g| g.size());
        let places = window_times(window, track, sizes);
        // Off what else is said there, else over the least of it.
        let hidden = |place: &Vec<(usize, Rect)>| -> f32 {
            let on = |r: Rect| tags.iter().map(move |(tag, _)| r.intersect(*tag));
            let over = place.iter().flat_map(|(_, r)| on(*r)).filter(|r| r.is_positive());
            over.map(|r| r.area()).sum()
        };
        let best = places.into_iter().min_by(|a, b| hidden(a).total_cmp(&hidden(b)));
        for (of, on) in best.unwrap_or_default() {
            // No step marked through the digits.
            let ground = if window.contains_rect(on) { t.highlight } else { t.field_01 };
            let between = track.y_range().shrink(STEP_INSET);
            let clear = Rect::from_x_y_ranges(on.x_range().expand(2.0), between);
            p.rect_filled(clear, CornerRadius::ZERO, ground);
            p.galley(on.min, galleys[of].clone(), ink);
            self.last.shown_at.push(on);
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
    fn target_at(&self, p: Pos2, what: Dragged) -> Option<Target> {
        let g = &self.last;
        if !g.stack.contains(p) {
            return None;
        }
        if let Dragged::Axis(id, _) = what {
            return self.axis_target(p, id);
        }
        for it in &g.items {
            for row in &it.rows {
                if self.figs.get(&row.id).is_none() {
                    continue;
                }
                if !row.figure.contains(p) {
                    continue;
                }
                if let Some(target) = self.axis_target(p, it.id) {
                    return Some(target);
                }
                if row.pane.is_some_and(|pane| pane.contains(p)) {
                    return Some(Target::JoinPlot(it.id));
                }
            }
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

    fn axis_rect(&self, item: ItemId, onto: Option<SeriesKey>) -> Option<Rect> {
        let it = self.last.items.iter().find(|it| it.id == item)?;
        for row in &it.rows {
            let Some(fig) = self.figs.get(&row.id) else { continue };
            let Some(scene) = fig.view.last_scene() else { continue };
            let hit = match onto {
                None => scene.y_axes.iter().find(|a| a.line < 0),
                Some(key) => {
                    let Some(line) = fig.lines.iter().find(|(k, _)| *k == key).map(|(_, l)| *l)
                    else {
                        continue;
                    };
                    scene
                        .y_axes
                        .iter()
                        .find(|a| {
                            a.line == line
                                || (a.group > 0
                                    && fig.lines.iter().any(|(k, l)| *k == key && *l == a.line))
                        })
                        .or_else(|| scene.y_axes.iter().find(|a| a.line < 0))
                }
            };
            let Some(hit) = hit else { continue };
            let r = hit.rect;
            return Some(Rect::from_min_size(
                row.figure.min + Vec2::new(r.x as f32, r.y as f32),
                Vec2::new(r.width as f32, r.height as f32),
            ));
        }
        None
    }

    fn plot_rect(&self, item: ItemId) -> Option<Rect> {
        let it = self.last.items.iter().find(|it| it.id == item)?;
        let mut rect = Rect::NOTHING;
        for row in &it.rows {
            if let Some(pane) = row.pane {
                rect = rect.union(pane);
            }
        }
        (rect.is_positive()).then_some(rect)
    }

    /// The series that are dragged.
    fn dragged(&self, what: Dragged) -> Vec<SeriesKey> {
        match what {
            Dragged::Item(id) => self.model.item(id).map_or(Vec::new(), |i| i.members.clone()),
            Dragged::Member(_, key) | Dragged::Series(key) => vec![key],
            Dragged::Axis(id, key) => {
                self.model.item(id).map(|i| i.keys_on_axis(key)).unwrap_or_default()
            }
        }
    }

    /// The y axis under `p` of `item`, with the fifth it is in.
    fn axis_target(&self, p: Pos2, item: ItemId) -> Option<Target> {
        let it = self.last.items.iter().find(|it| it.id == item)?;
        for row in &it.rows {
            let fig = self.figs.get(&row.id)?;
            if !row.figure.contains(p) {
                continue;
            }
            let scene = fig.view.last_scene()?;
            let (axis, rect) = crate::figure::y_axis_hit(scene, p - row.figure.min)?;
            let onto = crate::figure::axis_key(fig, axis);
            let side = crate::figure::axis_side(rect, (p - row.figure.min).x);
            return Some(Target::JoinAxis { item, onto, side });
        }
        None
    }

    fn drag_and_drop(&mut self, ui: &mut Ui, app: &App, acts: &mut Vec<Action>) {
        let Some(drag) = self.drag.clone() else { return };
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.drag = None;
            self.target = None;
            return;
        }
        let pointer = ui.input(|i| i.pointer.latest_pos());
        let target = pointer.and_then(|p| self.target_at(p, drag.what));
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
            Some(Target::JoinPlot(id)) => {
                if let Some(rect) = self.plot_rect(id) {
                    paint_target(&painter, t, rect);
                    painter.text(
                        rect.center_top() + Vec2::new(0.0, 4.0),
                        Align2::CENTER_TOP,
                        tr!("plots-drop-group"),
                        carbon::semibold(carbon::BODY),
                        t.text_primary,
                    );
                }
            }
            Some(Target::JoinAxis { item, onto, side }) => {
                if let Some(rect) = self.axis_rect(item, onto) {
                    let rect = crate::figure::axis_side_rect(rect, side);
                    paint_target(&painter, t, rect);
                    let text = match side {
                        crate::layout::AxisSide::Middle => tr!("plots-drop-axis"),
                        crate::layout::AxisSide::Left | crate::layout::AxisSide::Right => {
                            tr!("plots-drop-axis-new")
                        }
                    };
                    painter.text(
                        rect.center_top() + Vec2::new(0.0, 4.0),
                        Align2::CENTER_TOP,
                        text,
                        carbon::semibold(carbon::BODY),
                        t.text_primary,
                    );
                }
            }
            Some(Target::Join(id)) => {
                if let Some(c) = self.last.items.iter().find(|c| c.id == id) {
                    paint_target(&painter, t, c.rect);
                    let text = if matches!(drag.what, Dragged::Item(src) if src == id) {
                        ""
                    } else {
                        tr!("plots-drop-group")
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
                tr!("plots-drop-map"),
                carbon::semibold(carbon::BODY),
                t.text_primary,
            );
        }
        if let Some(p) = pointer {
            paint_dragged(ui, &painter, &drag, p);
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

/// Whether items `first..=last` fit in `height` at their least.
fn fits(mins: &[f32], first: usize, last: usize, height: f32) -> bool {
    let need: f32 = mins[first..=last].iter().sum::<f32>() + SEP * (last - first) as f32;
    need <= height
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
    // A y axis has gestures of its own: from there it is the axis that is taken.
    if crate::figure::on_y_axis(fig, row.figure, from) {
        return None;
    }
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
        let mut item = Item::new(7, vec![k(1), k(2), k(3)]);
        assert_eq!(rows_of(&item).len(), 3);
        assert!(rows_of(&item).iter().all(|r| row_shared(&item, *r).is_none()));
        item.mode = GroupMode::Shared;
        assert_eq!(rows_of(&item), vec![RowId { item: 7, member: None }]);
        assert_eq!(row_shared(&item, rows_of(&item)[0]), Some(GroupMode::Shared));
        assert!(item_min(&item) < item_min(&Item { mode: GroupMode::Separate, ..item.clone() }));
    }
}
