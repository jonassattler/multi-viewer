//! One figure of plots: what its lines are made of, how it is painted, what is read off it and
//! marked on it. The panes put figures where they belong and say what they show: the stack of the
//! time series ([`crate::pane`]), all on one time, and the pages of the Analysis tab.
//!
//! A figure's lines are made from a [`Recipe`], which is taken from the app and can be made on
//! another thread ([`Makers`]); [`signature`] is what it was made from, and when that differs, it
//! is made again. Its colours are not in it: they are set on the lines as they are ([`Dress`]).

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use egui::{Color32, Context, Event, Pos2, Rect, Ui, Vec2};
use plotcore::{Axis, Figure, Scene, TextRole};
use plotcore_egui::PlotView;
use tsmodel::TimeData;

use crate::analysis::axes::Over;
use crate::app::{App, Selection, SeriesData, Transform};
use crate::carbon;
use crate::colourmap::Scale;
use crate::controls::Axes;
use crate::cursor::{self, Hairs, Line, Note, Readout};
use crate::files::{FileId, Prepared, SeriesKey};
use crate::highlights::{self, Group, Refs};
use crate::i18n::Decimal;
use crate::layout::{GroupMode, ItemId};
use crate::pixels::{self, Pixels};
use crate::post::{Analysis, Shape};
use crate::same::Same;
use crate::settings::LineMode;
use crate::style::{self, Interp, Marks};
use crate::text;
use crate::tr;
use crate::units;

/// plotcore's gutter right of a pane (its `s9`, 24 by default). The number of a step is under the
/// middle of it, and the last step can be at the very edge: half of `1234.56` has room here, and
/// half of `23:59:59.999` where x is written as a clock. So the pane stays as wide as it is while it
/// is zoomed, and is only made narrower for longer ones, by [`Room`].
pub(crate) const RIGHT_GUTTER: f32 = 26.0;
pub(crate) const CLOCK_GUTTER: f32 = 44.0;

/// What a figure's gutters are taken to be before it has drawn.
pub(crate) const GUTTERS: [f32; 2] = [NUMBERS_W + 18.0, CLOCK_GUTTER];
/// The same above and below it.
pub(crate) const FEET: [f32; 2] = [8.0, 40.0];

/// The room for the numbers of a y axis, and the gap to the pane.
pub(crate) const NUMBERS_W: f32 = 52.0;

/// One figure of the stack: an item's only one (`member` none), or one plot of a group
/// drawn apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RowId {
    pub item: ItemId,
    pub member: Option<SeriesKey>,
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

pub(crate) struct Fig {
    pub view: PlotView,
    pub built: Option<Built>,
    pub lines: Vec<(SeriesKey, i32)>,
    /// What is left and right of its pane, and what above and below it.
    pub gutters: Option<[f32; 2]>,
    pub feet: Option<[f32; 2]>,
    pub fit: Option<[f64; 2]>,
    pub paint: Option<Paint>,
    /// What each line was dressed in.
    pub colours: Vec<Dress>,
    /// The series whose samples were marked last frame, and how many marks each had.
    pub marked: HashMap<SeriesKey, usize>,
    /// The window of a series' own y axis, before any zoom, where it is kept: plotcore fits
    /// such an axis to its line, and one that followed a line moved by hand would leave the
    /// line where it was and move the numbers instead.
    pub own: HashMap<SeriesKey, [f64; 2]>,
    /// The highlights on it, and whether they are in the dark theme's colours; none after its
    /// lines were made again, which takes them away. And which of its references each is.
    pub groups: Option<(Vec<Group>, bool)>,
    pub refs: Refs,
    /// How its axes are, in the Analysis tab, and all of x that its own lines are over: none, and
    /// that has to be found again. There a figure can also be told to go on with the window it has,
    /// whatever it moved with.
    pub axes: Option<Named>,
    pub whole: Option<[f64; 2]>,
    pub keeps: bool,
    /// All of y that its own lines are at, and all of it that it is to have room for while it is
    /// beside others on the same y.
    pub whole_y: Option<[f64; 2]>,
    pub level: Option<[f64; 2]>,
}

/// What a figure's x axis is called, and how its axes are.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Named {
    pub x: String,
    /// Which are logarithmic, x and y.
    pub log: [bool; 2],
    /// x is written as a clock.
    pub clock: bool,
    /// x is the time of the recording.
    pub time: bool,
    /// The x axis of each line, where they have one each.
    pub own: Vec<OwnX>,
}

/// The x axis of one line of several that have one each: what it is called, and as [`Named`] says
/// it of the one for all.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OwnX {
    pub key: SeriesKey,
    pub x: String,
    pub clock: bool,
    pub time: bool,
}

impl Named {
    pub fn apply(&self, f: &mut Figure, lines: &[(SeriesKey, i32)]) {
        let _ = f.set_bool("xLog", self.log[0]);
        let _ = f.set_bool("yLog", self.log[1]);
        let _ = f.set_text("xLabel", &self.x);
        for (key, line) in lines {
            let own = self.own(*key);
            let _ = f.set_line_bool(*line, "ownXAxis", own.is_some());
            let _ = f.set_line_bool(*line, "xAxisClock", own.is_some_and(|x| x.clock));
            let _ = f.set_line_text(*line, "xAxisLabel", own.map_or("", |x| &x.x));
        }
    }

    pub fn own(&self, key: SeriesKey) -> Option<&OwnX> {
        self.own.iter().find(|x| x.key == key)
    }

    /// The line that what is at some time is marked on, where not all of them are over that.
    pub fn timed(&self) -> Option<SeriesKey> {
        self.own.iter().find(|x| x.time).map(|x| x.key)
    }
}

impl Fig {
    /// Its lines are others now: what was set on them is gone with them.
    pub fn made_again(&mut self) {
        self.colours.clear();
        self.own.clear();
        self.groups = None;
        self.axes = None;
        self.whole = None;
    }

    /// Have these highlights on it.
    pub fn highlight(&mut self, groups: Vec<Group>, dark: bool) {
        let now = Some((groups, dark));
        if self.groups != now {
            let (groups, dark) = now.as_ref().expect("there above");
            // Most plots have none, before as now.
            if !groups.is_empty() || !self.refs.is_empty() {
                let timed = self.axes.as_ref().and_then(Named::timed);
                let (f, lines) = (&mut self.view.figure, &self.lines[..]);
                self.refs = highlights::put_on(f, lines, groups, timed, *dark);
            }
            self.groups = now;
        }
    }
}

/// What a figure's lines were made from; when it differs, the lines are made again. Their
/// colours are not in it: a colour is set on a line as it is.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Built {
    pub members: Vec<Member>,
    /// Several series in one figure, and how.
    pub shared: Option<GroupMode>,
    /// Curves that share an own axis.
    pub axes: Vec<Vec<SeriesKey>>,
    /// One series of each y axis, left to right.
    pub axis_order: Vec<SeriesKey>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Member {
    key: SeriesKey,
    of: MadeOf,
    /// Its transform and its unit conversion.
    by: [u64; 4],
    stairs: bool,
    /// What an analysis is besides its samples, and the conversion of its axes.
    over: Option<(Same<Analysis>, [u64; 2])>,
}

/// The samples of a series: which those are, or why there are none.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MadeOf {
    Unplaced,
    Loading,
    Nothing,
    Samples(Same<Prepared>),
}

/// What is under a place on a figure: the time and the value on a line's axes, past the pane's
/// edges too, and what a pixel is worth there.
pub(crate) struct Under {
    pub value: [f64; 2],
    pub pixel: [f64; 2],
}

/// Show the time window `x` in a figure: its y fitted to what the window holds, or, with
/// `keep_y`, left as it is.
pub(crate) fn show_x(figure: &mut Figure, [a, b]: [f64; 2], keep_y: bool) {
    if keep_y {
        let v = figure.view();
        let _ = figure.set_view(a, b, v[2], v[3]);
    } else {
        let _ = figure.set_x_view(a, b);
    }
}

/// Whether a figure made again draws the series it drew before: then it can keep its y.
/// The order of the lines may change.
pub(crate) fn same_series(before: &[(SeriesKey, i32)], now: &[(SeriesKey, i32)]) -> bool {
    !before.is_empty()
        && before.len() == now.len()
        && before.iter().map(|(k, _)| *k).collect::<HashSet<_>>()
            == now.iter().map(|(k, _)| *k).collect::<HashSet<_>>()
}

pub(crate) fn close(a: f64, b: f64, span: f64) -> bool {
    (a - b).abs() <= 1e-9 * span.abs().max(f64::MIN_POSITIVE) + f64::EPSILON * a.abs().max(b.abs())
}

pub(crate) fn same_window(a: [f64; 2], b: [f64; 2]) -> bool {
    let span = (a[1] - a[0]).abs().max((b[1] - b[0]).abs());
    close(a[0], b[0], span) && close(a[1], b[1], span)
}

pub(crate) fn signature(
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
            let shift = app.time_shift(key, offsets);
            let stairs = app.style(key).line == Interp::Staircase;
            let factor = app.conversion(key).map_or(1.0, |c| c.factor);
            let over = app.over(key);
            Member {
                key,
                of: data,
                by: [shift, t.offset, t.scale, factor].map(f64::to_bits),
                stairs,
                over: over.map(|o| (Same::of(&o.analysis), [o.x, o.y].map(f64::to_bits))),
            }
        })
        .collect();
    Built { members, shared, axes: Vec::new(), axis_order: Vec::new() }
}

pub(crate) fn signature_ordered(
    app: &App,
    members: &[SeriesKey],
    shared: Option<GroupMode>,
    offsets: &HashMap<FileId, f64>,
    axes: &[Vec<SeriesKey>],
    axis_order: &[SeriesKey],
) -> Built {
    let mut built = signature(app, members, shared, offsets);
    built.axes = axes.to_vec();
    built.axis_order = axis_order.to_vec();
    built
}

/// About what making a figure's lines takes, in nanoseconds: plotcore folds a line into its
/// pyramid at some 7 ns a sample and takes an explicit x at some 1.5 ns a sample (measured,
/// release build); a transformed or shifted copy costs a little more.
pub(crate) fn build_cost(app: &App, members: &[SeriesKey]) -> u64 {
    members
        .iter()
        .map(|k| match app.data.get(k) {
            Some(SeriesData::Ready(p)) if app.unplaced(*k).is_none() => {
                let n = p.len() as u64;
                // Samples that are not f64 are made so first.
                let convert = if p.is_f64() { 0 } else { n };
                let x = if matches!(p.time, TimeData::Explicit(_)) { 2 * n } else { 0 };
                let copied = app.analysis_of(*k).is_some()
                    || !app.transform(*k).is_identity()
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
pub(crate) const BUILD_BUDGET_NS: u64 = 12_000_000;

/// The steps of an axis between two values, each with what it is called, where it is so long. There
/// are none where the values are so far apart that no number says how far: plotcore looks for them
/// for a fifth of a second, and this is asked for in every frame.
pub(crate) fn steps(ruler: &Figure, axis: Axis, a: f64, b: f64, long: f64) -> Vec<(f64, String)> {
    if !(b - a).is_finite() {
        return Vec::new();
    }
    ruler.ticks_between(axis, a, b, long).unwrap_or_default()
}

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
    // What is wrong with it is said by `say_why`.
    let _ = figure.set_bool("paneMessage", false);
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

/// Makes the room right of a figure's pane that the numbers under it need, for none of them to be
/// cut off.
#[derive(Default)]
pub(crate) struct Room {
    ruler: Option<Figure>,
    /// What was found: many figures show the same window of the same time.
    had: HashMap<Foot, f32>,
}

/// What the numbers under a pane depend on: from where to where, as a clock, logarithmic.
type Foot = ([u64; 2], bool, bool, Decimal);

impl Room {
    /// Numbers are as close to one another here as they ever are, and so as long: how wide the
    /// figure is must not matter, or it would have other numbers for being made narrower for them.
    const EXTENT: f64 = 4000.0;

    /// Give `f` the room for what is under it: from where to where each of its x axes is, and
    /// whether that is written as a clock.
    pub fn make(&mut self, ctx: &Context, f: &mut Figure, axes: &[([f64; 2], bool)], log: bool) {
        let need = axes.iter().map(|&(window, clock)| self.beside(ctx, window, clock, log));
        let need = f64::from(need.fold(RIGHT_GUTTER, f32::max));
        if f.style("s9").map_or(true, |has| (has - need).abs() > 0.01) {
            let _ = f.set_style("s9", need);
        }
    }

    fn beside(&mut self, ctx: &Context, [a, b]: [f64; 2], clock: bool, log: bool) -> f32 {
        let decimal = crate::i18n::current().decimal;
        let foot = ([a.to_bits(), b.to_bits()], clock, log, decimal);
        if let Some(had) = self.had.get(&foot) {
            return *had;
        }
        let ruler = self.ruler.get_or_insert_with(base_figure);
        let _ = ruler.set_bool("xClock", clock);
        let _ = ruler.set_bool("xLog", log);
        numbered(ruler, decimal);
        let steps = steps(ruler, Axis::X, a, b, Self::EXTENT);
        let wide = |text: String| {
            let font = font_of(TextRole::Tick);
            ctx.fonts_mut(|f| f.layout_no_wrap(text, font, Color32::WHITE)).size().x
        };
        let widest = steps.into_iter().map(|(_, text)| wide(text)).fold(0.0, f32::max);
        let least = if clock { CLOCK_GUTTER } else { RIGHT_GUTTER };
        let need = (widest / 2.0).ceil().max(least);
        // A window for every step of a zoom, for as long as it goes on.
        if self.had.len() > 256 {
            self.had.clear();
        }
        self.had.insert(foot, need);
        need
    }
}

/// From where to where the x axes of a figure are, and which of them are written as a clock.
pub(crate) fn feet_of(f: &mut Figure, lines: &[(SeriesKey, i32)], axes: &Named) -> Feet {
    let own = |x: &OwnX| {
        let (_, line) = *lines.iter().find(|(key, _)| *key == x.key)?;
        Some((x_seen(f, line)?, x.clock))
    };
    let own: Feet = axes.own.iter().filter_map(own).collect();
    if own.is_empty() {
        let v = f.view();
        return vec![([v[0], v[1]], axes.clock)];
    }
    own
}

pub(crate) type Feet = Vec<([f64; 2], bool)>;

/// The edge around a line that has a colour for each of its values, which is seen where the line
/// itself hardly is: how wide it is, and how much there is of it.
pub(crate) const EDGE_W: f64 = 0.75;

pub(crate) const EDGE: f64 = 0.4;

/// How far the casing of a chosen line reaches past its stroke, in points.
/// Thin enough that a folded envelope keeps its columns.
pub(crate) const HALO_W: f64 = 0.75;

/// The line's colour, lifted towards white so the casing stays of that line.
fn light_of(colour: plotcore::Rgba) -> plotcore::Rgba {
    let lift = |c: f64| c + (1.0 - c) * 0.78;
    plotcore::Rgba::new(lift(colour.red), lift(colour.green), lift(colour.blue), 1.0)
}

/// What a line is drawn in.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Dress {
    pub colour: Option<plotcore::Rgba>,
    /// The colours of its values as they are drawn, if it has one for each.
    pub scale: Option<Scale>,
    pub width: f32,
    pub dark: bool,
    /// The series is chosen in the channel browser: drawn in front, with a thin
    /// casing in a light tone of the line under it. The width stays as it is: a
    /// wider stroke makes plotcore fold neighbouring columns together, and a
    /// folded line then looks like thicker pixel bars.
    pub lit: bool,
    /// What the colours of a heat map say, which has them beside its plot.
    pub map: Option<String>,
}

impl Dress {
    pub fn of(app: &App, key: SeriesKey) -> Dress {
        let map = app.is_grid(key).then(|| app.value_axis(key).name());
        let scale = app.plot_scale(key);
        let width = app.settings.lines.of(scale.is_some());
        let lit = app.settings.outline_selected && app.tree.chosen.contains(&key);
        Dress { colour: app.colour_rgba(key), scale, width, dark: app.dark, map, lit }
    }

    pub fn put_on(&self, f: &mut Figure, line: i32) {
        if let Some(name) = &self.map {
            let _ = f.set_text("colourLabel", name);
            if let Some(scale) = &self.scale {
                let ramp: Vec<_> = scale.colours.iter().map(|c| rgba(*c, 1.0)).collect();
                let _ = f.set_colour_stops(&ramp);
                let [lo, hi] = scale.range;
                let _ = f.set_number("colourLow", lo);
                let _ = f.set_number("colourHigh", hi);
            }
            return;
        }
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
        let halo = || {
            let base = self
                .colour
                .or_else(|| f.line_colour(line).ok().flatten())
                .unwrap_or_else(|| rgba(ink, 1.0));
            (light_of(base), HALO_W)
        };
        let casing = if mapped {
            Some(edge())
        } else if self.lit {
            Some(halo())
        } else {
            None
        };
        let _ = f.set_line_casing(line, casing);
        let _ = f.set_line_bool(line, "front", self.lit);
    }
}

/// The exponent of a number written as a power, beside its base of [`carbon::LABEL`].
pub(crate) const EXPONENT: f32 = 10.0;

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

pub(crate) fn new_fig(label: &str) -> Fig {
    Fig {
        view: view_of(base_figure()).with_label(label),
        built: None,
        lines: Vec::new(),
        gutters: None,
        feet: None,
        fit: None,
        paint: None,
        colours: Vec::new(),
        marked: HashMap::new(),
        own: HashMap::new(),
        groups: None,
        refs: Vec::new(),
        axes: None,
        whole: None,
        keeps: false,
        whole_y: None,
        level: None,
    }
}

/// The window plotcore gives the own axis of a line from `lo` to `hi`: a little air around it.
pub(crate) fn padded((lo, hi): (f64, f64)) -> [f64; 2] {
    let air = if hi > lo { (hi - lo) * 0.05 } else { 1.0 };
    [lo - air, hi + air]
}

/// The y span of a line as it is drawn: its samples after `set_line_transform`.
pub(crate) fn drawn_extent(f: &Figure, line: i32) -> plotcore::Result<(f64, f64)> {
    let (lo, hi) = f.line_extent(line)?;
    let factor = f.line_number(line, "yFactor").unwrap_or(1.0);
    let offset = f.line_number(line, "yOffset").unwrap_or(0.0);
    let a = lo * factor + offset;
    let b = hi * factor + offset;
    Ok(if a <= b { (a, b) } else { (b, a) })
}

/// Keep a series' own y axis as it is, from before the series is moved. Only a line of a group
/// with an axis each has one: on a common axis the view is what holds still.
pub(crate) fn keep_axis(fig: &mut Fig, key: SeriesKey) {
    if fig.built.as_ref().and_then(|b| b.shared) != Some(GroupMode::Shared) {
        return;
    }
    let Some(&(_, line)) = fig.lines.iter().find(|(k, _)| *k == key) else { return };
    if let Some(seen) = axis_seen(fig, line) {
        for mate in axis_mates(fig, line) {
            fig.own.entry(mate).or_insert(seen);
        }
    }
}

/// The own axes that are kept, put back on lines that were made again: plotcore has an axis
/// as what it fits to the line, that moved and scaled.
pub(crate) fn put_axes(fig: &mut Fig) {
    own_axes(&mut fig.view.figure, &fig.lines, &fig.own);
}

/// Where the camera's y window sits in the common axis, from 0 at its foot to 1 at its top.
fn camera_y_share(f: &Figure) -> (f64, f64) {
    let [_, _, y0, y1] = f.view();
    let zoom = f.zoom()[1];
    let pan = f
        .state_without_lines()
        .ok()
        .and_then(|state| serde_json::from_str::<serde_json::Value>(&state).ok())
        .and_then(|state| state.get("view")?.get("panY")?.as_f64())
        .unwrap_or(0.0);
    let log = f.get_bool("yLog").unwrap_or(false);
    let base = f.get_number("yLogBase").unwrap_or(10.0);
    let pos = |v: f64| if log { v.max(f64::MIN_POSITIVE).log(base) } else { v };
    let (low, high) = (pos(y0), pos(y1));
    let span = high - low;
    if !(span > 0.0) || !(zoom > 0.0) {
        return (0.0, 1.0);
    }
    let full = span * zoom;
    let mid = (low + high) / 2.0 - pan;
    let from = mid - full / 2.0;
    let to = mid + full / 2.0;
    if !(to > from) {
        return (0.0, 1.0);
    }
    ((low - from) / (to - from), (high - from) / (to - from))
}

/// Give the lines of a figure these windows as their own axes.
///
/// The windows are what is seen. After a pan in the plot the camera is no longer on the
/// whole y range, so scale and shift take that share into account, as plotcore does.
pub(crate) fn own_axes(
    f: &mut Figure,
    lines: &[(SeriesKey, i32)],
    own: &HashMap<SeriesKey, [f64; 2]>,
) {
    let (bottom, top) = camera_y_share(f);
    let share = top - bottom;
    let mut done = Vec::new();
    for (key, line) in lines {
        if done.contains(line) {
            continue;
        }
        let mates = mates_of(f, lines, *line);
        let window =
            mates.iter().find_map(|(k, _)| own.get(k).copied()).or_else(|| own.get(key).copied());
        let Some([lo, hi]) = window else { continue };
        let mut extent: Option<(f64, f64)> = None;
        for (_, mate) in &mates {
            let Ok((a, b)) = f.line_extent(*mate) else { continue };
            extent = Some(match extent {
                Some((lo, hi)) => (lo.min(a), hi.max(b)),
                None => (a, b),
            });
        }
        let Some(extent) = extent else { continue };
        let [a, b] = padded(extent);
        if !(hi > lo) || !(share > 0.0) {
            continue;
        }
        let home_span = (hi - lo) / share;
        let home_low = lo - bottom * home_span;
        let scale = (b - a) / home_span;
        let shift = home_low + home_span / 2.0 - (a + b) / 2.0;
        if scale > 0.0 && scale.is_finite() && shift.is_finite() {
            for (_, mate) in &mates {
                let _ = f.set_line_number(*mate, "scale", scale);
                let _ = f.set_line_number(*mate, "shift", shift);
                done.push(*mate);
            }
        }
    }
}

fn axis_group_of(f: &Figure, line: i32) -> i32 {
    f.line_number(line, "axisGroup").unwrap_or(0.0).round() as i32
}

fn mates_of(f: &Figure, lines: &[(SeriesKey, i32)], line: i32) -> Vec<(SeriesKey, i32)> {
    let group = axis_group_of(f, line);
    if group <= 0 {
        return lines.iter().copied().filter(|(_, l)| *l == line).collect();
    }
    lines.iter().copied().filter(|(_, l)| axis_group_of(f, *l) == group).collect()
}

fn axis_mates(fig: &Fig, line: i32) -> Vec<SeriesKey> {
    mates_of(&fig.view.figure, &fig.lines, line).into_iter().map(|(k, _)| k).collect()
}

/// Every own axis fitted to its line again, as it is drawn.
pub(crate) fn free_axes(fig: &mut Fig) {
    fig.own.clear();
    fit_own_to_drawn(fig);
}

/// plotcore fits an own axis to the samples as stored. Shift, offset and scale
/// move what is drawn, so the axis is put on the drawn range.
pub(crate) fn fit_own_to_drawn(fig: &mut Fig) {
    if fig.built.as_ref().and_then(|b| b.shared) != Some(GroupMode::Shared) {
        for (_, line) in &fig.lines {
            let _ = fig.view.figure.set_line_number(*line, "scale", 1.0);
            let _ = fig.view.figure.set_line_number(*line, "shift", 0.0);
        }
        return;
    }
    let mut drawn = HashMap::new();
    let mut seen = Vec::new();
    for (_, line) in &fig.lines {
        if seen.contains(line) {
            continue;
        }
        let mates = mates_of(&fig.view.figure, &fig.lines, *line);
        let mut extent: Option<(f64, f64)> = None;
        for (_, mate) in &mates {
            let Ok((a, b)) = drawn_extent(&fig.view.figure, *mate) else { continue };
            extent = Some(match extent {
                Some((lo, hi)) => (lo.min(a), hi.max(b)),
                None => (a, b),
            });
            seen.push(*mate);
        }
        let Some(extent) = extent else { continue };
        let window = padded(extent);
        for (mate, _) in &mates {
            drawn.insert(*mate, window);
        }
    }
    own_axes(&mut fig.view.figure, &fig.lines, &drawn);
}

/// The series whose line is drawn at `local`, from the figure's corner.
pub(crate) fn series_at(fig: &mut Fig, local: Vec2) -> Option<SeriesKey> {
    let line = fig
        .view
        .figure
        .line_at(f64::from(local.x), f64::from(local.y), 8.0)
        .or_else(|| line_under(fig.view.last_scene()?, local, 6.0))?;
    fig.lines.iter().find(|(_, l)| *l == line).map(|(k, _)| *k)
}

/// The series a gesture on a plot at `local` is for: a figure's only one, else the one whose
/// line is there, else the selected one if it is in this figure.
pub(crate) fn series_meant(fig: &mut Fig, local: Vec2, selection: Selection) -> Option<SeriesKey> {
    if let [(key, _)] = fig.lines[..] {
        return Some(key);
    }
    series_at(fig, local).or_else(|| match selection {
        Selection::Series(k) => fig.lines.iter().any(|(l, _)| *l == k).then_some(k),
        _ => None,
    })
}

/// What is at `local`, from the figure's corner, on the axes of a series' line.
pub(crate) fn under(fig: &mut Fig, key: SeriesKey, local: Vec2) -> Option<Under> {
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
pub(crate) fn reset_along(figure: &mut Figure, axes: Axes) {
    let was = figure.view();
    let _ = figure.reset_view();
    let all = figure.view();
    let x = if axes.x() { &all } else { &was };
    let y = if axes.y() { &all } else { &was };
    let _ = figure.set_view(x[0], x[1], y[2], y[3]);
}

/// What is seen of the y axis of a figure's line, its own or that of all of them: from the foot
/// of the pane to its top.
pub(crate) fn axis_seen(fig: &mut Fig, line: i32) -> Option<[f64; 2]> {
    fig.view.figure.line_view(line).map(|[_, _, lo, hi]| [lo, hi])
}

/// Which y axis a gesture is of: the common one, or a line's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum YAxisHit {
    Common,
    Line(i32),
}

/// A drag that began on a y axis.
#[derive(Clone, Copy, Debug)]
pub(crate) struct YHold {
    pub row: RowId,
    pub axis: YAxisHit,
    pub scale: bool,
    pub last_y: f32,
}

/// What the y-axis gestures of a pane remember from frame to frame.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct YGesture {
    pub hold: Option<YHold>,
    /// Where a button went down, and whether that was the secondary one.
    pub press: Option<(Pos2, bool)>,
}

/// The y axis under `local`, from the figure's corner.
pub(crate) fn y_axis_at(scene: &Scene, local: Vec2) -> Option<YAxisHit> {
    y_axis_hit(scene, local).map(|(hit, _)| hit)
}

/// The series of the y axis `hit`, if the figure has it.
pub(crate) fn axis_key(fig: &Fig, hit: YAxisHit) -> Option<SeriesKey> {
    match hit {
        YAxisHit::Common => fig.lines.first().map(|(k, _)| *k),
        YAxisHit::Line(line) => fig.lines.iter().find(|(_, l)| *l == line).map(|(k, _)| *k),
    }
}

/// Whether the figure draws more than one y axis.
pub(crate) fn several_y_axes(fig: &Fig) -> bool {
    fig.view.last_scene().is_some_and(|scene| scene.y_axes.len() > 1)
}

/// The y axis under `local`, and where it is drawn.
pub(crate) fn y_axis_hit(scene: &Scene, local: Vec2) -> Option<(YAxisHit, plotcore::Rect)> {
    let (x, y) = (f64::from(local.x), f64::from(local.y));
    scene.y_axes.iter().find_map(|axis| {
        let r = axis.rect;
        (x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height).then_some({
            let hit = if axis.line < 0 { YAxisHit::Common } else { YAxisHit::Line(axis.line) };
            (hit, r)
        })
    })
}

/// Which fifth of a y axis `x` is in, in the same pixels as `rect`.
pub(crate) fn axis_side(rect: plotcore::Rect, x: f32) -> crate::layout::AxisSide {
    let w = rect.width as f32;
    if w <= 0.0 {
        return crate::layout::AxisSide::Middle;
    }
    let left = rect.x as f32;
    if x < left + w * 0.2 {
        crate::layout::AxisSide::Left
    } else if x >= left + w * 0.8 {
        crate::layout::AxisSide::Right
    } else {
        crate::layout::AxisSide::Middle
    }
}

/// The part of a y axis that a drop on `side` highlights.
pub(crate) fn axis_side_rect(rect: Rect, side: crate::layout::AxisSide) -> Rect {
    let fifth = rect.width() * 0.2;
    match side {
        crate::layout::AxisSide::Middle => rect,
        crate::layout::AxisSide::Left => rect.with_max_x(rect.left() + fifth),
        crate::layout::AxisSide::Right => rect.with_min_x(rect.right() - fifth),
    }
}

fn axis_window(fig: &mut Fig, axis: YAxisHit) -> Option<[f64; 2]> {
    match axis {
        YAxisHit::Common => {
            let v = fig.view.figure.view();
            Some([v[2], v[3]])
        }
        YAxisHit::Line(line) => axis_seen(fig, line),
    }
}

fn set_axis_window(fig: &mut Fig, axis: YAxisHit, lo: f64, hi: f64) {
    if !(hi > lo) || !lo.is_finite() || !hi.is_finite() {
        return;
    }
    match axis {
        YAxisHit::Common => {
            let v = fig.view.figure.view();
            let _ = fig.view.figure.set_view(v[0], v[1], lo, hi);
        }
        YAxisHit::Line(line) => {
            if !fig.lines.iter().any(|(_, of)| *of == line) {
                return;
            }
            for key in axis_mates(fig, line) {
                fig.own.insert(key, [lo, hi]);
            }
            own_axes(&mut fig.view.figure, &fig.lines, &fig.own);
        }
    }
}

/// Move one y axis by `pixels` of the pane, x held.
pub(crate) fn pan_y_axis(fig: &mut Fig, axis: YAxisHit, pixels: f64) {
    let Some(scene) = fig.view.last_scene() else { return };
    let h = scene.area.height;
    if !(h > 0.0) {
        return;
    }
    let Some([lo, hi]) = axis_window(fig, axis) else { return };
    let dy = pixels / h * (hi - lo);
    set_axis_window(fig, axis, lo + dy, hi + dy);
}

/// Scale one y axis by `factor`, keeping the value under `p`.
pub(crate) fn scale_y_axis(fig: &mut Fig, figure: Rect, axis: YAxisHit, p: Pos2, factor: f64) {
    if !(factor > 0.0) || !factor.is_finite() {
        return;
    }
    let local = p - figure.min;
    let line = match axis {
        YAxisHit::Common => None,
        YAxisHit::Line(line) => Some(line),
    };
    let Some([_, y]) = fig.view.figure.data_at(f64::from(local.x), f64::from(local.y), line) else {
        return;
    };
    let Some([lo, hi]) = axis_window(fig, axis) else { return };
    let y0 = y - (y - lo) / factor;
    let y1 = y + (hi - y) / factor;
    set_axis_window(fig, axis, y0, y1);
}

/// A left drag with Alt held takes a y axis, to drop it on another. While one is pressed its
/// pointer events go nowhere else, wherever the pointer goes from there, and whether or not
/// there is another axis to drop it on; the axis a drag that is decided takes up is returned
/// once, unless something is `held` already.
pub(crate) fn drag_axis(
    ui: &Ui,
    figure: egui::Rect,
    fig: &Fig,
    events: &mut Vec<egui::Event>,
    held: bool,
) -> Option<SeriesKey> {
    let several = several_y_axes(fig);
    let (down, origin, dragging, hover) = ui.input(|i| {
        (
            i.pointer.primary_down(),
            i.pointer.press_origin(),
            i.pointer.is_decidedly_dragging(),
            i.pointer.latest_pos(),
        )
    });
    if let Some(p) = hover.filter(|&p| several && figure.contains(p)) {
        if fig.view.last_scene().and_then(|s| y_axis_at(s, p - figure.min)).is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
    }
    let press = origin.filter(|&p| figure.contains(p) && down)?;
    let hit = y_axis_at(fig.view.last_scene()?, press - figure.min)?;
    if !held && !reaches(ui, press) {
        return None;
    }
    events.retain(|e| {
        !matches!(
            e,
            egui::Event::PointerMoved(_)
                | egui::Event::PointerButton { .. }
                | egui::Event::MouseWheel { .. }
        )
    });
    if several {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    (several && dragging && !held).then(|| axis_key(fig, hit)).flatten()
}

/// Whether `p` is on a y axis of the figure drawn at `figure`.
pub(crate) fn on_y_axis(fig: &Fig, figure: egui::Rect, p: Pos2) -> bool {
    fig.view.last_scene().is_some_and(|scene| y_axis_at(scene, p - figure.min).is_some())
}

/// Whether the pointer at `p` gets to what is drawn here: no menu or dialog is over it.
pub(crate) fn reaches(ui: &Ui, p: Pos2) -> bool {
    ui.is_enabled() && ui.ctx().layer_id_at(p).is_none_or(|layer| layer == ui.layer_id())
}

/// Gestures on a y axis: left drag and the wheel shift it, right drag and Ctrl+wheel scale it.
/// Returns whether the axis moved, so the pane can keep its y.
pub(crate) fn y_axis_gesture(
    ui: &Ui,
    row: RowId,
    figure: Rect,
    fig: &mut Fig,
    events: &mut Vec<Event>,
    gesture: &mut YGesture,
) -> bool {
    let pointer = ui.input(|i| i.pointer.latest_pos());
    let (primary, secondary) = ui.input(|i| (i.pointer.primary_down(), i.pointer.secondary_down()));
    if ui.input(|i| i.pointer.primary_pressed() || i.pointer.secondary_pressed()) {
        let scale = ui.input(|i| i.pointer.secondary_pressed());
        gesture.press = pointer.filter(|&p| reaches(ui, p)).map(|p| (p, scale));
    }
    if !primary && !secondary {
        *gesture = YGesture::default();
    }
    let axis_at = |fig: &Fig, p: Pos2| {
        figure.contains(p).then(|| y_axis_at(fig.view.last_scene()?, p - figure.min)).flatten()
    };
    let alt = ui.input(|i| i.modifiers.alt);
    if gesture.hold.is_none() && (primary || secondary) {
        if let Some((press, scale)) = gesture.press {
            if !alt || scale {
                // Where it began, not where it is: a drag of the plot can go over an axis.
                if let Some(axis) = axis_at(fig, press) {
                    gesture.hold = Some(YHold { row, axis, scale, last_y: press.y });
                }
            }
        }
    }
    let mut moved = false;
    if let Some(hold) = gesture.hold.filter(|hold| hold.row == row) {
        if let Some(p) = pointer {
            let dy = p.y - hold.last_y;
            if dy != 0.0 {
                if hold.scale {
                    scale_y_axis(fig, figure, hold.axis, p, (1.0 - f64::from(dy) * 0.01).max(0.05));
                } else {
                    pan_y_axis(fig, hold.axis, f64::from(dy));
                }
                moved = true;
            }
            gesture.hold = Some(YHold { last_y: p.y, ..hold });
        }
        events.retain(|e| {
            !matches!(
                e,
                Event::PointerMoved(_) | Event::PointerButton { .. } | Event::MouseWheel { .. }
            )
        });
    }
    let Some(p) = pointer.filter(|&p| reaches(ui, p)) else { return moved };
    let Some(axis) = axis_at(fig, p) else { return moved };
    let (notches, scale) = ui.input(|i| {
        let notches: f32 = i.events.iter().map(crate::controls::notches).sum();
        (f64::from(notches), i.modifiers.ctrl || i.modifiers.command)
    });
    if notches == 0.0 {
        return moved;
    }
    if scale {
        scale_y_axis(fig, figure, axis, p, 1.1f64.powf(notches));
    } else {
        pan_y_axis(fig, axis, -notches * 20.0);
    }
    events.retain(|e| !matches!(e, Event::MouseWheel { .. }));
    true
}

/// What is seen of its x axis, from the left to the right.
pub(crate) fn x_seen(figure: &mut Figure, line: i32) -> Option<[f64; 2]> {
    figure.line_view(line).map(|[a, b, ..]| [a, b])
}

/// The place on the x axis of the line `to` that is where `x` is on that of the line `from`.
pub(crate) fn x_between(figure: &mut Figure, from: i32, to: i32, x: f64) -> Option<f64> {
    let (a, b) = (x_seen(figure, from)?, x_seen(figure, to)?);
    if a == b {
        return Some(x);
    }
    // They are on one scale, linear or not.
    match figure.get_bool("xLog").unwrap_or(false) {
        true => {
            let ln = |[p, q]: [f64; 2]| [p.ln(), q.ln()];
            Some(carried(ln(a), ln(b), x.ln()).exp())
        }
        false => Some(carried(a, b, x)),
    }
}

/// What is as far along `b` as `x` is along `a`.
fn carried(a: [f64; 2], b: [f64; 2], x: f64) -> f64 {
    b[0] + (x - a[0]) / (a[1] - a[0]) * (b[1] - b[0])
}

/// Fit a figure along one axis to the samples it shows now, as it would be fitted were they all
/// there is of its series; the other axis stays. With fewer of them than make a range, so does
/// this one.
pub(crate) fn fit_shown(app: &App, fig: &mut Fig, axes: Axes, offsets: &HashMap<FileId, f64>) {
    let [x0, x1, y0, y1] = fig.view.figure.view();
    if logarithmic(&fig.view.figure) || !fig.lines.iter().all(|(key, _)| app.is_line(*key)) {
        // As plotcore fits it to a window along the other axis, or else to all there is.
        reset_along(&mut fig.view.figure, axes);
        if axes == Axes::Y {
            let _ = fig.view.figure.set_x_view(x0, x1);
        }
        return;
    }
    let own = fig.built.as_ref().and_then(|b| b.shared) == Some(GroupMode::Shared);
    // Those at an edge are in it, whatever the last digit of the window.
    let air = |a: f64, b: f64| (b - a).abs() * 1e-9;
    let mut x = (f64::INFINITY, f64::NEG_INFINITY);
    let mut y = x;
    let mut axis = Vec::new();
    for (key, line) in fig.lines.clone() {
        let Some(samples) = Samples::plotted(app, key, offsets) else { continue };
        // What the line's own axes show, where it has such.
        let window = if own { axis_seen(fig, line) } else { Some([y0, y1]) };
        let Some((window, along)) = window.zip(x_seen(&mut fig.view.figure, line)) else {
            continue;
        };
        let shown = shown_of(samples, along, window, air(along[0], along[1]));
        if let Some([a, b, lo, hi]) = shown {
            let [a, b] = [a, b].map(|v| match along == [x0, x1] {
                true => v,
                false => carried(along, [x0, x1], v),
            });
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
    pub of: &'a Prepared,
    pub transform: Transform,
    /// What to multiply values by, last, after the transform: a unit conversion.
    pub factor: f64,
    /// Its shift and its file's place on the time axis.
    pub shift: f64,
    /// What to multiply its x by, before that: another conversion.
    pub by: f64,
}

impl<'a> Samples<'a> {
    /// Those of a series that is plotted as a line, once they are there.
    pub fn plotted(app: &'a App, key: SeriesKey, offsets: &HashMap<FileId, f64>) -> Option<Self> {
        let Some(SeriesData::Ready(of)) = app.data.get(&key) else { return None };
        let by = match app.over(key) {
            Some(over) if !matches!(over.analysis.shape, Shape::Line | Shape::Points) => {
                return None
            }
            over => over.map_or(1.0, |o| o.x),
        };
        let transform = app.transform(key);
        let factor = app.conversion(key).map_or(1.0, |c| c.factor);
        Some(Samples { of, transform, factor, shift: app.time_shift(key, offsets), by })
    }

    /// The one nearest to a time.
    pub fn nearest(&self, time: f64) -> Option<usize> {
        self.of.nearest((time - self.shift) / self.by)
    }

    /// Those from `x0` to `x1`; None where their times are not in order.
    pub fn within(&self, x0: f64, x1: f64) -> Option<std::ops::Range<usize>> {
        let own = |x: f64| (x - self.shift) / self.by;
        self.of.within(own(x0), own(x1))
    }

    /// The one nearest to a time, of those from `x0` to `x1`.
    pub fn shown_near(&self, time: f64, [x0, x1]: [f64; 2]) -> Option<usize> {
        let i = self.nearest(time)?;
        // The nearest of all can be just past the end.
        match self.within(x0, x1) {
            Some(shown) if shown.is_empty() => None,
            Some(shown) => Some(i.clamp(shown.start, shown.end - 1)),
            None => Some(i),
        }
    }

    /// The time and the value of one as they are drawn.
    pub fn x(&self, i: usize) -> f64 {
        self.of.x_at(i) * self.by + self.shift
    }

    pub fn y(&self, i: usize) -> f64 {
        self.transform.y(self.of.y_at(i)) * self.factor
    }
}

/// The range in time and in value, `[x0, x1, y0, y1]`, of the samples of a series that are in a
/// window. None if none is. Within `air` of the window's ends in time is in it.
pub(crate) fn shown_of(
    samples: Samples<'_>,
    [x0, x1]: [f64; 2],
    [lo, hi]: [f64; 2],
    air: f64,
) -> Option<[f64; 4]> {
    let range = samples.within(x0 - air, x1 + air).unwrap_or(0..samples.of.len());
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

/// Say when the samples of a line are: at their times, multiplied by the first and moved by the
/// second.
pub(crate) fn set_time(f: &mut Figure, line: i32, time: &TimeData, by: f64, shift: f64) {
    match time {
        TimeData::Uniform { start, step, len } => {
            let (start, step) = (start * by, step * by);
            // An index axis costs nothing; plotcore refuses a step of 0.
            if f.set_line_index_axis(line, start + shift, step).is_err() {
                let v: Vec<f64> = (0..*len).map(|i| start + shift + step * i as f64).collect();
                let _ = f.set_line_time(line, Some(&v));
            }
        }
        TimeData::Explicit(v) if shift == 0.0 && by == 1.0 => {
            let _ = f.set_line_time(line, Some(v));
        }
        TimeData::Explicit(v) => {
            let shifted: Vec<f64> = v.iter().map(|x| x * by + shift).collect();
            let _ = f.set_line_time(line, Some(&shifted));
        }
    }
}

/// What a figure's lines are made of, taken from the app so that they can be made on
/// another thread.
pub(crate) struct Recipe {
    pub lines: Vec<LineRecipe>,
    pub shared: Option<GroupMode>,
    /// Curves that share an own axis; empty: each its own, when `shared` is Shared.
    pub axes: Vec<Vec<SeriesKey>>,
    /// One series of each y axis, left to right.
    pub axis_order: Vec<SeriesKey>,
}

pub(crate) struct LineRecipe {
    pub key: SeriesKey,
    pub label: String,
    pub unit: String,
    pub prepared: Arc<Prepared>,
    pub transform: Transform,
    /// What to multiply values by, last, after the transform: a unit conversion. 1.0 when
    /// the series is shown in its own units.
    pub factor: f64,
    /// Its shift and its file's place on the time axis.
    pub shift: f64,
    /// Drawn as a staircase rather than straight.
    pub stairs: bool,
    /// What an analysis is drawn as.
    pub over: Option<Over>,
    /// What its y axis is called: in the Analysis tab by more than the unit.
    pub axis: String,
}

impl Recipe {
    /// What the one y axis is called: what that of its series is, if it is the same for all, or
    /// else the unit, if at least that is.
    pub fn common_name(&self) -> Option<&str> {
        if !matches!(self.shared, None | Some(GroupMode::Same)) {
            return None;
        }
        let all_the_same = |of: fn(&LineRecipe) -> &str| {
            let mut names = self.lines.iter().map(of);
            let first = names.next()?;
            names.all(|name| name == first).then_some(first)
        };
        all_the_same(|l| &l.axis).or_else(|| all_the_same(|l| &l.unit))
    }
}

impl LineRecipe {
    /// Its samples as they are drawn, if it is a line.
    pub fn samples(&self) -> Option<Samples<'_>> {
        let LineRecipe { prepared, transform, factor, shift, over, .. } = self;
        let by = match over {
            Some(over) if !matches!(over.analysis.shape, Shape::Line | Shape::Points) => {
                return None
            }
            over => over.as_ref().map_or(1.0, |o| o.x),
        };
        Some(Samples { of: prepared, transform: *transform, factor: *factor, shift: *shift, by })
    }

    /// Make its line in a figure. Shift, offset and scale are plotcore's line transform;
    /// the samples stay as they were read.
    fn add(&self, f: &mut Figure) -> plotcore::Result<i32> {
        let y = self.prepared.y();
        let over = self.over.as_ref();
        let line = match over.map(|o| &o.analysis.shape) {
            Some(Shape::Bins { edges }) => f.add_bins(edges, &y, &self.label)?,
            Some(Shape::Grid { x, y: rows, .. }) => f.add_grid(x, rows, &y, &self.label)?,
            Some(Shape::Points) => {
                let x: Vec<f64> = (0..y.len()).map(|i| self.prepared.x_at(i)).collect();
                f.add_points(&x, &y, &self.label)?
            }
            // One whose x turns back is a path: no line over an axis can.
            Some(Shape::Line) if !self.prepared.in_order() => {
                let x: Vec<f64> = (0..y.len()).map(|i| self.prepared.x_at(i)).collect();
                f.add_path(&x, &y, &self.label)?
            }
            Some(Shape::Line) | None => {
                let line = f.add_line(&y, &self.label)?;
                set_time(f, line, &self.prepared.time, 1.0, 0.0);
                line
            }
        };
        self.place(f, line);
        Ok(line)
    }

    /// Put its line where its shift, offset and scale have it. The samples and what plotcore
    /// folded of them stay: this is all a move by hand takes, frame after frame.
    fn place(&self, f: &mut Figure, line: i32) {
        let by = self.over.as_ref().map_or(1.0, |o| o.x);
        let t = self.transform;
        let y_factor = t.scale * self.factor;
        let y_offset = t.offset * y_factor;
        let _ = f.set_line_transform(line, by, self.shift, y_factor, y_offset);
    }
}

/// The unit a series' values are drawn in: a conversion replaces the file's with what the
/// values become.
pub(crate) fn unit_shown(app: &App, key: SeriesKey) -> String {
    let converted = app.conversion(key).map(|c| c.label);
    units::shown(&converted.unwrap_or_else(|| app.unit_of(key).label().to_owned()))
}

#[cfg(test)]
pub(crate) fn recipe(
    app: &App,
    members: &[SeriesKey],
    shared: Option<GroupMode>,
    offsets: &HashMap<FileId, f64>,
) -> Recipe {
    recipe_on(app, members, shared, offsets, &[])
}

#[cfg(test)]
pub(crate) fn recipe_on(
    app: &App,
    members: &[SeriesKey],
    shared: Option<GroupMode>,
    offsets: &HashMap<FileId, f64>,
    axes: &[Vec<SeriesKey>],
) -> Recipe {
    recipe_ordered(app, members, shared, offsets, axes, &[])
}

pub(crate) fn recipe_ordered(
    app: &App,
    members: &[SeriesKey],
    shared: Option<GroupMode>,
    offsets: &HashMap<FileId, f64>,
    axes: &[Vec<SeriesKey>],
    axis_order: &[SeriesKey],
) -> Recipe {
    let lines = members
        .iter()
        .filter_map(|&key| {
            let Some(SeriesData::Ready(p)) = app.data.get(&key) else { return None };
            app.info(key)?;
            if app.unplaced(key).is_some() {
                return None;
            }
            let unit = unit_shown(app, key);
            let over = app.over(key);
            Some(LineRecipe {
                key,
                label: app.label(key).to_string(),
                axis: over.as_ref().map_or_else(|| unit.clone(), |_| app.y_axis(key).name()),
                unit,
                prepared: p.clone(),
                transform: app.transform(key),
                factor: app.conversion(key).map_or(1.0, |c| c.factor),
                shift: app.time_shift(key, offsets),
                stairs: app.style(key).line == Interp::Staircase,
                over,
            })
        })
        .collect::<Vec<_>>();
    Recipe { lines, shared, axes: axes.to_vec(), axis_order: axis_order.to_vec() }
}

fn axis_group(axes: &[Vec<SeriesKey>], key: SeriesKey) -> i32 {
    axes.iter()
        .enumerate()
        .find(|(_, g)| g.len() > 1 && g.contains(&key))
        .map(|(i, _)| (i + 1) as i32)
        .unwrap_or(0)
}

pub(crate) fn apply_axis_order(
    fig: &mut Fig,
    axes: &[Vec<SeriesKey>],
    axis_order: &[SeriesKey],
    shared: Option<GroupMode>,
) {
    let recipe =
        Recipe { lines: Vec::new(), shared, axes: axes.to_vec(), axis_order: axis_order.to_vec() };
    put_axes_on(&mut fig.view.figure, &recipe, &fig.lines);
}

fn axis_order_of(recipe: &Recipe, key: SeriesKey) -> i32 {
    let rep = recipe
        .axes
        .iter()
        .find(|g| g.contains(&key))
        .and_then(|g| g.first().copied())
        .unwrap_or(key);
    recipe
        .axis_order
        .iter()
        .position(|&k| {
            let other = recipe
                .axes
                .iter()
                .find(|g| g.contains(&k))
                .and_then(|g| g.first().copied())
                .unwrap_or(k);
            other == rep
        })
        .map(|i| (i + 1) as i32)
        .unwrap_or(0)
}

fn put_axes_on(f: &mut Figure, recipe: &Recipe, lines: &[(SeriesKey, i32)]) {
    let own = recipe.shared == Some(GroupMode::Shared);
    for &(key, line) in lines {
        let group = if own { axis_group(&recipe.axes, key) } else { 0 };
        let order = if own { axis_order_of(recipe, key) } else { 0 };
        let _ = f.set_line_number(line, "axisGroup", f64::from(group));
        let _ = f.set_line_number(line, "axisOrder", f64::from(order));
        let _ = f.set_line_bool(line, "ownAxis", own);
    }
}

/// Make a figure's lines again from its series' samples; the lines made, by series.
pub(crate) fn make(f: &mut Figure, recipe: &Recipe) -> Vec<(SeriesKey, i32)> {
    let _ = f.clear();
    let mut lines = Vec::new();
    for r in &recipe.lines {
        if let Some(line) = put_line(f, r, recipe.shared) {
            lines.push((r.key, line));
        }
    }
    put_axes_on(f, recipe, &lines);
    let _ = f.set_text("yLabel", recipe.common_name().unwrap_or_default());
    lines
}

fn put_line(f: &mut Figure, r: &LineRecipe, shared: Option<GroupMode>) -> Option<i32> {
    let line = r.add(f).ok()?;
    // Each value held until the next sample, the step drawn by plotcore: its points are
    // the samples and nothing else, so what is read off it and marked on it is data.
    let _ = f.set_line_bool(line, "steps", r.stairs);
    if shared.is_some() {
        let _ = f.set_line_text(line, "axisLabel", &r.axis);
        let _ = f.set_line_bool(line, "ownAxis", shared == Some(GroupMode::Shared));
        let _ = f.set_line_number(line, "axisGroup", f64::from(axis_group(&[], r.key)));
    }
    Some(line)
}

/// Whether a line is of the same samples, drawn the same way: then it is the same line, moved
/// at the most.
fn same_line(before: &Member, now: &Member) -> bool {
    before.of == now.of && before.stairs == now.stairs && before.over == now.over
}

/// Whether the figure already drawn can take `now` by adding, dropping or replacing lines,
/// rather than folding every series again.
fn can_amend(before: &Built, now: &Built) -> bool {
    before.shared == now.shared && !before.members.is_empty()
}

/// What it costs to bring a drawn figure to `now`: only the lines that are new or changed. One
/// that is only moved costs nothing.
fn amend_cost(app: &App, before: &Built, now: &Built) -> u64 {
    let old: HashMap<_, _> = before.members.iter().map(|m| (m.key, m)).collect();
    let keys: Vec<_> = now
        .members
        .iter()
        .filter(|m| old.get(&m.key).is_none_or(|b| !same_line(b, m)))
        .map(|m| m.key)
        .collect();
    build_cost(app, &keys)
}

/// What a figure was made of and what it costs to bring it to `now` in this frame, where only some
/// of its lines are others and these are short. Longer ones are made on another thread.
pub(crate) fn amendable(app: &App, fig: &Fig, now: &Built) -> Option<(Built, u64)> {
    let before = fig.built.as_ref().filter(|b| can_amend(b, now) && !fig.lines.is_empty())?;
    let cost = amend_cost(app, before, now);
    (cost <= INLINE_NS).then(|| (before.clone(), cost))
}

/// Keep the lines whose samples are as they were, drop the others, and add what is missing.
/// A line that is shifted, offset or scaled otherwise is kept and moved.
/// The existing figure stays: folding every series again is what made a highlight or one
/// more channel wait on the whole plot.
pub(crate) fn amend(
    f: &mut Figure,
    recipe: &Recipe,
    had: &[(SeriesKey, i32)],
    before: &Built,
    now: &Built,
) -> Vec<(SeriesKey, i32)> {
    let old: HashMap<_, _> = before.members.iter().map(|m| (m.key, m)).collect();
    let next: HashMap<_, _> = now.members.iter().map(|m| (m.key, m)).collect();
    let want: HashSet<_> = recipe.lines.iter().map(|r| r.key).collect();
    let mut lines: Vec<(SeriesKey, i32)> = had.to_vec();
    let mut drop: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, (key, _))| {
            let keep = want.contains(key)
                && old.get(key).zip(next.get(key)).is_some_and(|(b, n)| same_line(b, n));
            !keep
        })
        .map(|(i, _)| i)
        .collect();
    drop.sort_unstable_by(|a, b| b.cmp(a));
    for i in drop {
        let (_, line) = lines.remove(i);
        let _ = f.remove_line(line);
        for (_, held) in &mut lines {
            if *held > line {
                *held -= 1;
            }
        }
    }
    let have: HashSet<_> = lines.iter().map(|(key, _)| *key).collect();
    for r in &recipe.lines {
        if have.contains(&r.key) {
            let moved = old.get(&r.key).zip(next.get(&r.key)).is_some_and(|(b, n)| b.by != n.by);
            if let Some(&(_, line)) = lines.iter().find(|(key, _)| moved && *key == r.key) {
                r.place(f, line);
            }
            continue;
        }
        if let Some(line) = put_line(f, r, recipe.shared) {
            lines.push((r.key, line));
        }
    }
    put_axes_on(f, recipe, &lines);
    let _ = f.set_text("yLabel", recipe.common_name().unwrap_or_default());
    lines
}

/// A figure made on another thread: its lines, and what they were made from.
pub(crate) struct Made {
    pub row: RowId,
    pub built: Built,
    pub figure: Figure,
    pub lines: Vec<(SeriesKey, i32)>,
    pub look: Look,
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
    /// Its numbers as the user has them.
    pub decimal: Decimal,
}

impl Paint {
    pub fn apply(&self, f: &mut Figure) {
        let _ = f.set_bool("dark", self.dark);
        let _ = f.set_bool("cursor", self.crosshair);
        let _ = f.set_text("drawing", self.drawing.name());
        let _ = f.set_bool("xClock", self.clock);
        numbered(f, self.decimal);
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

/// Have a figure write its numbers so.
pub(crate) fn numbered(f: &mut Figure, decimal: Decimal) {
    let _ = f.set_bool("decimalComma", decimal == Decimal::Comma);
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
pub(crate) fn paint_band_marks(ui: &Ui, pane: Rect, marks: &[Vec<Pos2>]) {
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

/// How a figure is to look, given to one made on another thread so that it is ready to be
/// shown: a figure's first view of lines of millions of samples costs milliseconds too.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Look {
    pub paint: Paint,
    pub fit: Option<[f64; 2]>,
    pub x_view: Option<[f64; 2]>,
    /// The size it was last shown at, and the pixels per point.
    pub size: Option<(Vec2, f32)>,
}

impl Look {
    pub fn apply(&self, f: &mut Figure) {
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
pub(crate) struct Makers {
    pub tx: Sender<Made>,
    pub rx: Receiver<Made>,
    /// Rows a figure is being made for; one at a time each.
    pub running: HashSet<RowId>,
}

impl Default for Makers {
    fn default() -> Makers {
        let (tx, rx) = channel();
        Makers { tx, rx, running: HashSet::new() }
    }
}

impl Makers {
    /// Have a figure made on another thread: `make` puts its lines in. Where there can be no thread
    /// it is asked for again in the next frame.
    pub fn start(
        &mut self,
        ctx: &Context,
        row: RowId,
        built: Built,
        look: Look,
        make: impl FnOnce(&mut Figure) -> Vec<(SeriesKey, i32)> + Send + 'static,
    ) {
        let (tx, again) = (self.tx.clone(), ctx.clone());
        let work = move || {
            let made = std::panic::AssertUnwindSafe(|| {
                let mut figure = base_figure();
                let lines = make(&mut figure);
                look.apply(&mut figure);
                (figure, lines)
            });
            // A panic is a bug: the plot is empty then, and not being made for ever.
            let made = std::panic::catch_unwind(made);
            let (figure, lines) = made.unwrap_or_else(|_| (base_figure(), Vec::new()));
            let _ = tx.send(Made { row, built, figure, lines, look });
            again.request_repaint();
        };
        match std::thread::Builder::new().name("plot lines".into()).spawn(work) {
            Ok(_) => _ = self.running.insert(row),
            Err(_) => ctx.request_repaint(),
        }
    }
}

/// Lines that take longer than this to make are made on another thread, the figure shown
/// as it was until they are there; shorter ones in the frame, under [`BUILD_BUDGET_NS`].
pub(crate) const INLINE_NS: u64 = 6_000_000;

/// Whether `at`, from the figure's corner, lies in a bar of `line`.
fn in_bar(line: &plotcore::DrawnLine, at: Vec2) -> bool {
    let (x, y) = (f64::from(at.x), f64::from(at.y));
    line.bars.chunks_exact(2).any(|c| {
        let (x0, x1) = (c[0][0].min(c[1][0]), c[0][0].max(c[1][0]));
        let (y0, y1) = (c[0][1].min(c[1][1]), c[0][1].max(c[1][1]));
        x >= x0 && x <= x1 && y >= y0 && y <= y1
    })
}

/// The front line whose bar covers `at`, from the figure's corner.
pub(crate) fn bar_under(scene: &plotcore::Scene, at: Vec2) -> Option<i32> {
    let mut hit = None;
    for line in scene.lines.iter().filter(|l| !l.casing) {
        if in_bar(line, at) {
            hit = Some(line.line);
        }
    }
    hit
}

/// Whether a later line's bar covers `at`, so a sample of `line` there is hidden.
pub(crate) fn covered_by_front(scene: &plotcore::Scene, line: i32, at: Vec2) -> bool {
    let mut seen = false;
    for drawn in scene.lines.iter().filter(|l| !l.casing) {
        if drawn.line == line {
            seen = true;
            continue;
        }
        if seen && in_bar(drawn, at) {
            return true;
        }
    }
    false
}

/// What `told` still shows: a sample under a front fill is left out.
pub(crate) fn shown_told(
    scene: &plotcore::Scene,
    corner: Pos2,
    lines: &[(SeriesKey, i32)],
    told: Vec<Told>,
) -> Vec<Told> {
    told.into_iter()
        .filter(|(key, _, note)| {
            let Some(&(_, line)) = lines.iter().find(|(k, _)| k == key) else { return true };
            !covered_by_front(scene, line, note.at - corner)
        })
        .collect()
}

/// The line of a scene drawn within `reach` of `at`, the nearest: plotcore's `line_at` finds
/// samples, and between two that are far apart -- along the tread of a staircase -- there is
/// a line and no sample.
pub(crate) fn line_under(scene: &plotcore::Scene, at: Vec2, reach: f32) -> Option<i32> {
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
pub(crate) struct Taken {
    pub line: i32,
    pub x: f64,
    pub y: f64,
    pub at: Vec2,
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
                None => samples.nearest(time)?,
            };
            // Off the plot there is nothing to stand beside.
            let at = *mark_points(figure, line, samples, i..i + 1).first()?;
            Some((key, samples.x(i), Note { at: corner + at, line: line_of(key, samples.y(i)) }))
        })
        .collect()
}

/// Of the samples of a plot's lines that are nearest in time to the pointer, one of each, the
/// one that is nearest to it in height.
pub(crate) fn in_time(
    app: &App,
    fig: &mut Fig,
    row: &RowRects,
    pointer: Pos2,
    offsets: &HashMap<FileId, f64>,
) -> Option<Taken> {
    row.pane.filter(|pane| pane.contains(pointer))?;
    let local = pointer - row.figure.min;
    let (px, py) = (f64::from(local.x), f64::from(local.y));
    if let Some(scene) = fig.view.last_scene() {
        if let Some(line) = bar_under(scene, local) {
            if let Some(picked) = fig.view.figure.point_at(px, py, 1e6, false) {
                if picked.line == line {
                    let at = fig
                        .view
                        .figure
                        .pixel_at(picked.x, picked.y, Some(line))
                        .map(|[x, y]| Vec2::new(x as f32, y as f32))
                        .unwrap_or(local);
                    return Some(Taken { line, x: picked.x, y: picked.y, at });
                }
            }
        }
    }
    let mut best: Option<Taken> = None;
    for &(key, line) in &fig.lines {
        let Some(s) = Samples::plotted(app, key, offsets) else { continue };
        let f = &mut fig.view.figure;
        let Some([time, _]) = f.data_at(px, py, Some(line)) else { continue };
        let Some(i) = x_seen(f, line).and_then(|shown| s.shown_near(time, shown)) else {
            continue;
        };
        let at = mark_points(&mut fig.view.figure, line, s, i..i + 1);
        let Some(&at) = at.first() else { continue };
        let nearer = |b: &Taken| (at.y - local.y).abs() < (b.at.y - local.y).abs();
        if best.as_ref().is_none_or(nearer) {
            best = Some(Taken { line, x: s.x(i), y: s.y(i), at });
        }
    }
    best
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
pub(crate) fn hairs(ui: &Ui, fig: &Fig, pane: Rect, at: Pos2) {
    let Some(scene) = fig.view.last_scene() else { return };
    let p = ui.painter().with_clip_rect(pane.intersect(ui.clip_rect()));
    cursor::crosshair(&p, pane, at, hairs_of(&scene.chrome));
}

/// Paint what cursors say in a figure of the window, each given by its samples there and which of
/// them its crosshair is on: what the samples are at, off the boxes of each other and these of
/// `others`, and where that is on the x axis, as `written` for a series and an x.
#[allow(clippy::too_many_arguments)]
pub(crate) fn say(
    ui: &Ui,
    written: &dyn Fn(SeriesKey, f64) -> String,
    row: &RowRects,
    pane: Rect,
    cursors: &[(Vec<Told>, usize)],
    pointer: Option<Pos2>,
    others: &[Rect],
) -> Vec<Said> {
    let at = cursors.iter().map(|(told, cross)| &told[*cross]);
    let times: Vec<_> = at.map(|(key, x, note)| (note.at.x, written(*key, *x))).collect();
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

/// A time as the numbers of a figure's time axis are written.
pub(crate) fn time_in(fig: &Fig, x: f64, only_seconds: bool) -> String {
    let [x0, x1, ..] = fig.view.figure.view();
    let text = fig.view.figure.axis_text(Axis::X, x, x0, x1);
    text.unwrap_or_else(|_| text::time(x, only_seconds))
}

/// The boxes these cursors have in a figure.
pub(crate) fn boxes_in(said: &[Said], row: RowId) -> Vec<Rect> {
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
pub(crate) fn paint_marks(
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
        if is_scatter(app.analysis_of(key).map(|a| &**a)) {
            continue;
        }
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

/// Whether something is drawn as points, each of which plotcore marks by itself.
pub(crate) fn is_scatter(analysis: Option<&Analysis>) -> bool {
    analysis.is_some_and(|a| a.shape == Shape::Points)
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
    let [x0, x1] = x_seen(figure, line)?;
    if marks == Marks::Off || !x0.is_finite() || !x1.is_finite() || x1 <= x0 {
        return None;
    }
    let p = samples.of;
    // The samples in the window; when x is out of order, all of them, if few.
    let range = match samples.within(x0, x1) {
        Some(r) => r,
        None if p.len() <= style::MAX_MARKS => 0..p.len(),
        None => return None,
    };
    // How far apart they are goes by the width they cover, not the pane's: past the end of the
    // data there is none of them.
    let covered = match p.x_range {
        Some(ends) => {
            let [a, b] = ends.map(|x| x * samples.by + samples.shift);
            (b.min(x1) - a.max(x0)) / (x1 - x0)
        }
        None => 1.0,
    };
    let width = width * covered.clamp(0.0, 1.0) as f32;
    let some = style::marked(marks, range.len(), width, was);
    some.then(|| mark_points(figure, line, samples, range))
}

/// Where the samples `range` of a figure's line are drawn, from the figure's corner: those in
/// its x window with a value. The line's own window maps its values to pixels -- linearly, where
/// no axis is logarithmic, so that two points of it are enough. Those two are taken across the
/// line's own values, and not at y of 0 and 1: a series far from zero puts both probes far off
/// the view, where a pixel is counted in hundreds, and two that close together round to the
/// same f32 -- their difference, the y scale, was nothing but rounding noise, and the marks
/// came out beside the line, tens of points away for values at 1e14.
pub(crate) fn mark_points(
    figure: &mut Figure,
    line: i32,
    samples: Samples<'_>,
    range: std::ops::Range<usize>,
) -> Vec<Vec2> {
    let Some([x0, x1]) = x_seen(figure, line) else { return Vec::new() };
    if logarithmic(figure) {
        let mut at = |i: usize| {
            let (x, y) = (samples.x(i), samples.y(i));
            let there = x >= x0 && x <= x1 && y.is_finite();
            let at = figure.pixel_at(x, y, Some(line)).filter(|_| there)?;
            Some(Vec2::new(at[0] as f32, at[1] as f32))
        };
        return range.filter_map(&mut at).collect();
    }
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

/// Whether an axis of a figure is logarithmic, on which nothing is where two points of it say.
pub(crate) fn logarithmic(figure: &Figure) -> bool {
    ["xLog", "yLog"].iter().any(|axis| figure.get_bool(axis).unwrap_or(false))
}

/// Say in the pane of a figure at `offset` why it shows nothing, where plotcore knows: on a
/// logarithmic axis there is no place for what is not above zero.
pub(crate) fn say_why(p: &egui::Painter, scene: &plotcore::Scene, offset: Vec2, ink: Color32) {
    let says = match scene.message.as_str() {
        "" => return,
        x if x.starts_with("No x") => tr!("plots-log-nothing-x"),
        _ => tr!("plots-log-nothing-y"),
    };
    let [x, y, w, h] =
        [scene.area.x, scene.area.y, scene.area.width, scene.area.height].map(|v| v as f32);
    let pane = Rect::from_min_size(Pos2::ZERO + offset + Vec2::new(x, y), Vec2::new(w, h));
    let font = carbon::sans(carbon::LABEL);
    let mut job = egui::text::LayoutJob::simple(says.to_owned(), font, ink, (w - 32.0).max(40.0));
    job.halign = egui::Align::Center;
    let galley = p.layout_job(job);
    let at = pane.center() - Vec2::new(0.0, galley.size().y / 2.0);
    p.galley(at, galley, ink);
}

/// Spinners and errors over a figure whose samples are not all there, or which nobody said the
/// place of, beside a map.
pub(crate) fn overlay(ui: &Ui, app: &App, members: &[SeriesKey], row: &RowRects) {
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

#[cfg(test)]
mod tests {
    use super::*;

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
            over: None,
            axis: String::new(),
        };
        let mut f = base_figure();
        let lines = make(
            &mut f,
            &Recipe { lines: vec![line], shared: None, axes: Vec::new(), axis_order: Vec::new() },
        );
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
    fn a_plot_that_fails_on_its_thread_is_empty_and_not_made_for_ever() {
        let mut makers = Makers::default();
        let row = RowId { item: 7, member: None };
        let built =
            Built { members: Vec::new(), shared: None, axes: Vec::new(), axis_order: Vec::new() };
        let paint = Paint {
            dark: false,
            drawing: LineMode::default(),
            clock: false,
            ground: Color32::WHITE,
            pane: Color32::WHITE,
            crosshair: false,
            decimal: Decimal::Point,
        };
        let look = Look { paint, fit: None, x_view: None, size: None };
        makers.start(&Context::default(), row, built.clone(), look, |_| panic!("a bug"));
        assert!(makers.running.contains(&row));
        let made = makers.rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert!(made.row == row && made.built == built && made.lines.is_empty());
    }

    #[test]
    fn values_that_no_number_tells_apart_have_no_steps() {
        let ruler = base_figure();
        assert!(steps(&ruler, Axis::Y, -1.0, 1.0, 300.0).len() > 2);
        assert!(steps(&ruler, Axis::Y, -1e307, 1e307, 300.0).len() > 2);
        let start = std::time::Instant::now();
        assert!(steps(&ruler, Axis::X, -1.7e308, 1.7e308, 300.0).is_empty());
        assert!(steps(&ruler, Axis::X, f64::NAN, 1.0, 300.0).is_empty());
        assert!(start.elapsed() < std::time::Duration::from_millis(50));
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
        Samples { of, transform: Transform::default(), factor, shift: 0.0, by: 1.0 }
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
            over: None,
            axis: String::new(),
        };
        let shared = Some(GroupMode::Shared);
        let mut fig = new_fig("two");
        let make_with = |fig: &mut Fig, offset, scale| {
            let lines = vec![line(1, 0.0, 1.0), line(2, offset, scale)];
            fig.lines = make(
                &mut fig.view.figure,
                &Recipe { lines, shared, axes: Vec::new(), axis_order: Vec::new() },
            );
            fig.built = Some(Built {
                members: Vec::new(),
                shared,
                axes: Vec::new(),
                axis_order: Vec::new(),
            });
            let _ = fig.view.figure.set_size(400.0, 200.0, 1.0);
            fit_own_to_drawn(fig);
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
        fig.built = Some(Built {
            members: Vec::new(),
            shared: Some(GroupMode::Same),
            axes: Vec::new(),
            axis_order: Vec::new(),
        });
        keep_axis(&mut fig, key(2));
        assert!(fig.own.is_empty());
    }

    #[test]
    fn an_own_axis_keeps_its_window_after_the_camera_has_moved() {
        let key = |n| SeriesKey { file: 1, series: tsmodel::SeriesId(n) };
        let line = |n: u32, y: Vec<f64>| LineRecipe {
            key: key(n),
            label: "s".into(),
            unit: String::new(),
            prepared: Arc::new(Prepared::new(
                Arc::new(tsmodel::Values::from(tsmodel::Data::F64(y))),
                TimeData::Uniform { start: 0.0, step: 1.0, len: 3 },
            )),
            transform: Transform::default(),
            factor: 1.0,
            shift: 0.0,
            stairs: false,
            over: None,
            axis: String::new(),
        };
        let mut fig = new_fig("own");
        let lines = vec![line(1, vec![1.0, 2.0, 3.0]), line(2, vec![10.0, 20.0, 30.0])];
        fig.lines = make(
            &mut fig.view.figure,
            &Recipe {
                lines,
                shared: Some(GroupMode::Shared),
                axes: Vec::new(),
                axis_order: Vec::new(),
            },
        );
        fig.built = Some(Built {
            members: Vec::new(),
            shared: Some(GroupMode::Shared),
            axes: Vec::new(),
            axis_order: Vec::new(),
        });
        let _ = fig.view.figure.set_size(400.0, 200.0, 1.0);
        fit_own_to_drawn(&mut fig);
        let first = fig.lines[0];
        let want = axis_seen(&mut fig, first.1).expect("an axis");
        let v = fig.view.figure.view();
        let _ = fig.view.figure.set_view(v[0], v[1], 0.2, 0.7);
        fig.own.insert(first.0, want);
        put_axes(&mut fig);
        let seen = axis_seen(&mut fig, first.1).expect("an axis");
        assert!(
            (seen[0] - want[0]).abs() < 1e-6 && (seen[1] - want[1]).abs() < 1e-6,
            "the own axis stays on {want:?} after the camera moved, not {seen:?}"
        );
    }

    #[test]
    fn a_scene_names_the_axis_under_a_place() {
        let (mut f, _, _) =
            drawn(vec![1.0, 2.0, 3.0], TimeData::Uniform { start: 0.0, step: 1.0, len: 3 }, false);
        let scene = f.scene().unwrap();
        assert_eq!(scene.y_axes.len(), 1);
        let r = scene.y_axes[0].rect;
        let at = Vec2::new((r.x + r.width * 0.5) as f32, (r.y + r.height * 0.5) as f32);
        assert_eq!(y_axis_at(&scene, at), Some(YAxisHit::Common));
        let pane = Vec2::new(
            (scene.area.x + scene.area.width * 0.5) as f32,
            (scene.area.y + scene.area.height * 0.5) as f32,
        );
        assert_eq!(y_axis_at(&scene, pane), None);
    }

    #[test]
    fn shift_offset_and_scale_are_the_line_transform() {
        let even = TimeData::Uniform { start: 0.0, step: 1.0, len: 3 };
        let (mut f, _, line) = drawn(vec![1.0, 2.0, 3.0], even, false);
        assert_eq!(f.line_extent(line).unwrap(), (1.0, 3.0));
        // y' = (y + 10) * 2
        f.set_line_transform(line, 1.0, 0.0, 2.0, 20.0).unwrap();
        assert_eq!(f.line_extent(line).unwrap(), (1.0, 3.0), "the samples stay as they were");
        assert_eq!(drawn_extent(&f, line).unwrap(), (22.0, 26.0));
        f.reset_view().unwrap();
        let (_, values) = runs(&mut f);
        let got: Vec<f64> = values.iter().map(|p| p[1]).collect();
        let want = [22.0, 24.0, 26.0];
        assert_eq!(got.len(), want.len());
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() < 1e-9, "{got:?}");
        }
    }

    #[test]
    fn a_chosen_line_keeps_its_width_and_wears_a_thin_casing() {
        let (mut f, _, line) =
            drawn(vec![1.0, 2.0, 3.0], TimeData::Uniform { start: 0.0, step: 1.0, len: 3 }, false);
        let line_colour = plotcore::Rgba::new(0.8, 0.1, 0.1, 1.0);
        let dress = Dress {
            colour: Some(line_colour),
            scale: None,
            width: 1.5,
            dark: false,
            lit: true,
            map: None,
        };
        dress.put_on(&mut f, line);
        assert_eq!(f.line_number(line, "width").unwrap(), 1.5);
        assert_eq!(f.line_number(line, "casingWidth").unwrap(), HALO_W);
        assert!(f.line_bool(line, "front").unwrap());
        let scene = f.scene().unwrap();
        let casing = scene.lines.iter().find(|drawn| drawn.casing).expect("casing");
        let drawn = scene.lines.iter().find(|drawn| !drawn.casing).expect("line");
        assert!(
            casing.colour.red > drawn.colour.red
                && casing.colour.green > drawn.colour.green
                && casing.colour.blue > drawn.colour.blue,
            "the casing is lighter than the line: {:?} vs {:?}",
            casing.colour,
            drawn.colour
        );
        assert!(
            casing.colour.red < 0.999 || casing.colour.green < 0.999 || casing.colour.blue < 0.999,
            "the casing keeps the line's tone: {:?}",
            casing.colour
        );
        let plain = Dress { lit: false, ..dress };
        plain.put_on(&mut f, line);
        assert_eq!(f.line_number(line, "width").unwrap(), 1.5);
        assert_eq!(f.line_number(line, "casingWidth").unwrap(), 0.0);
        assert!(!f.line_bool(line, "front").unwrap());
    }

    #[test]
    fn a_folded_casing_reaches_past_the_sides_of_the_bars() {
        let y: Vec<f64> = (0..8000).map(|i| (i as f64 * 0.07).sin()).collect();
        let (mut f, _, line) =
            drawn(y, TimeData::Uniform { start: 0.0, step: 1.0, len: 8000 }, false);
        f.set_text("drawing", "bars").unwrap();
        let dress = Dress {
            colour: Some(plotcore::Rgba::new(0.2, 0.4, 0.8, 1.0)),
            scale: None,
            width: 1.5,
            dark: false,
            lit: true,
            map: None,
        };
        dress.put_on(&mut f, line);
        let scene = f.scene().unwrap();
        let casing = scene.lines.iter().find(|drawn| drawn.casing).expect("casing");
        let drawn = scene.lines.iter().find(|drawn| !drawn.casing).expect("line");
        assert!(!drawn.bars.is_empty(), "the dense line is folded into bars");
        assert_eq!(casing.bars.len(), drawn.bars.len());
        assert!(
            casing.bars[0][0] < drawn.bars[0][0],
            "the casing reaches past the left of the first bar"
        );
        assert!(
            casing.bars[1][0] > drawn.bars[1][0],
            "the casing reaches past the right of the first bar"
        );
        assert!(casing.bars[0][1] < drawn.bars[0][1], "and above its top");
        assert!(casing.bars[1][1] > drawn.bars[1][1], "and below its foot");
    }

    #[test]
    fn a_chosen_line_with_markers_wears_larger_casing_markers() {
        let (mut f, _, line) =
            drawn(vec![1.0, 2.0, 3.0], TimeData::Uniform { start: 0.0, step: 1.0, len: 3 }, false);
        f.set_bool("markers", true).unwrap();
        let dress = Dress {
            colour: Some(plotcore::Rgba::new(0.8, 0.1, 0.1, 1.0)),
            scale: None,
            width: 1.5,
            dark: false,
            lit: true,
            map: None,
        };
        dress.put_on(&mut f, line);
        let scene = f.scene().unwrap();
        let casing = scene.lines.iter().find(|drawn| drawn.casing).expect("casing");
        let drawn = scene.lines.iter().find(|drawn| !drawn.casing).expect("line");
        assert!(!drawn.markers.is_empty(), "the chosen line shows its markers");
        assert_eq!(casing.markers, drawn.markers);
        assert!(
            (casing.marker_radius - (drawn.marker_radius + HALO_W)).abs() < 1e-9,
            "casing markers {} vs line markers {} + {HALO_W}",
            casing.marker_radius,
            drawn.marker_radius
        );
    }

    #[test]
    fn a_pointer_in_a_filled_bar_reads_the_front_line_on_its_envelope() {
        let noisy: Vec<f64> = (0..8000).map(|i| 40.0 * ((i as f64 * 0.37).sin())).collect();
        let quiet = vec![0.0; 8000];
        let mut f = base_figure();
        f.set_size(400.0, 200.0, 1.0).unwrap();
        f.set_text("drawing", "adaptive").unwrap();
        f.set_bool("cursor", true).unwrap();
        let a = f.add_line(&noisy, "noisy").unwrap();
        let b = f.add_line(&quiet, "quiet").unwrap();
        f.reset_view().unwrap();
        let scene = f.scene().unwrap();
        let filled = scene.lines.iter().find(|l| l.line == a && !l.casing).expect("bars");
        assert!(filled.bars.len() >= 4, "the dense line is folded");
        let mid = filled.bars.len() / 2;
        let top = filled.bars[mid];
        let foot = filled.bars[mid + 1];
        let at = Vec2::new(((top[0] + foot[0]) / 2.0) as f32, ((top[1] + foot[1]) / 2.0) as f32);
        assert!(bar_under(&scene, at) == Some(a) || bar_under(&scene, at) == Some(b));
        f.hover(f64::from(at.x), f64::from(at.y)).unwrap();
        let read = f.scene().unwrap();
        let reading = read.reading.as_ref().expect("reading");
        assert_eq!(reading.line, bar_under(&read, at).unwrap());
        let edge =
            (reading.py - top[1].min(foot[1])).abs().min((reading.py - top[1].max(foot[1])).abs());
        assert!(edge < 3.0, "the cursor sits on the envelope, not {edge} px off");
        let picked = f.line_at(f64::from(at.x), f64::from(at.y), 8.0);
        assert_eq!(picked, Some(reading.line));
        let _ = b;
    }

    fn recipe_of(n: u32, y: Vec<f64>) -> LineRecipe {
        let len = y.len() as u64;
        LineRecipe {
            key: SeriesKey { file: 1, series: tsmodel::SeriesId(n) },
            label: format!("s{n}"),
            unit: String::new(),
            prepared: Arc::new(Prepared::new(
                Arc::new(tsmodel::Values::from(tsmodel::Data::F64(y))),
                TimeData::Uniform { start: 0.0, step: 1.0, len },
            )),
            transform: Transform::default(),
            factor: 1.0,
            shift: 0.0,
            stairs: false,
            over: None,
            axis: String::new(),
        }
    }

    fn built_of(lines: &[LineRecipe]) -> Built {
        Built {
            members: lines
                .iter()
                .map(|line| Member {
                    key: line.key,
                    of: MadeOf::Samples(Same::of(&line.prepared)),
                    by: [0.0, 0.0, 1.0, 1.0].map(f64::to_bits),
                    stairs: line.stairs,
                    over: None,
                })
                .collect(),
            shared: None,
            axes: Vec::new(),
            axis_order: Vec::new(),
        }
    }

    #[test]
    fn adding_a_line_keeps_the_one_already_drawn() {
        let mut figure = base_figure();
        let before = built_of(&[recipe_of(0, vec![1.0, 2.0, 3.0])]);
        let had = make(
            &mut figure,
            &Recipe {
                lines: vec![recipe_of(0, vec![1.0, 2.0, 3.0])],
                shared: None,
                axes: Vec::new(),
                axis_order: Vec::new(),
            },
        );
        assert_eq!(had.len(), 1);
        let kept = had[0].1;
        let now = built_of(&[recipe_of(0, vec![1.0, 2.0, 3.0]), recipe_of(1, vec![3.0, 2.0, 1.0])]);
        let lines = amend(
            &mut figure,
            &Recipe {
                lines: vec![recipe_of(0, vec![1.0, 2.0, 3.0]), recipe_of(1, vec![3.0, 2.0, 1.0])],
                shared: None,
                axes: Vec::new(),
                axis_order: Vec::new(),
            },
            &had,
            &before,
            &now,
        );
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0], (had[0].0, kept), "the first line is the one already folded");
        assert_ne!(lines[1].1, kept);
        assert_eq!(figure.line_length(kept), 3);
    }
}
