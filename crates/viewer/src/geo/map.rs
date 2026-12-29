//! The map over the plots: every path of what is plotted, as long as it was on the ground both
//! ways, what is in the plots' time window in the path's colour and the rest of it faint. Beside
//! it a slider for each path, the timeline in metres: how far along the path that window is.
//!
//! The window is the plots' own ([`PaneState::x_view`](crate::pane::PaneState)), and there is no
//! other: a slider here moves that, and is wherever that is. What it cannot say is when, where
//! something stood still: its lower edge is at the time that began, and its upper one at the
//! time that ended.
//!
//! A time of the plots is one of a file less what its series are moved by to line files up on
//! their recording start. A series that was shifted by hand is at other places than it was: that
//! is what it is shifted for.
//!
//! A path can have time series beside it ([`super::bands`]), in the colours of their values. Each
//! has a slider of its own left of that of its path, in those colours from the start of the path
//! to its end, and beside that the name its plot has.
//!
//! There are two of them. What is given in degrees is on the Earth ([`super::earth`]). What is
//! given by an x and a y is drawn by plotcore, as the plots are; that an x is as long as a y is
//! kept here: a map is moved and zoomed both ways at once, and not by the figure.

use std::sync::Arc;

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, Id, PointerButton, Pos2, Rect, Sense, Stroke,
    StrokeKind, Ui, UiBuilder, Vec2,
};
use plotcore::{Axis, Figure};
use plotcore_egui::{PlotView, Strokes};
use tsmodel::{Pass, Stay, Track};

use super::aside::{PART, ROAD};
use super::bands::{self, Band, Bands, Ground, Manner, Part};
use super::earth::Earth;
use super::highlights::{self, Labels};
use super::line::{Line, OnMap};
use super::{dialog, length_unit, path_menu, Kind, PathKey, PathState};
use crate::app::{Action, App, Selection};
use crate::carbon::{self, Hint, Icon};
use crate::colourmap;
use crate::controls;
use crate::cursor;
use crate::export::{self, ui::Has};
use crate::figure::{self, Paint, FEET, GUTTERS, RIGHT_GUTTER};
use crate::files::{FileId, SeriesKey};
use crate::highlights::Group;
use crate::i18n;
use crate::layout::Dragged;
use crate::names::Name;
use crate::pane;
use crate::pixels::Pixels;
use crate::same::Same;
use crate::slider::{Hold, Marked, Moved, Slider};
use crate::text;
use crate::tr;

/// How much of the height the map has, until it is dragged.
pub const SHARE: f32 = 0.55;
/// Neither the map nor the plots are lower than this, if there is room for both.
const LEAST: f32 = 200.0;
/// The band between them.
const DIVIDER: f32 = 9.0;
/// Between what is beside one another.
const GAP: f32 = 4.0;
/// What is left around the map at its left, over it and under it: from the edge of the panel,
/// from the line under the head and from the one between it and the plots.
const AROUND: f32 = pane::MARGIN;
/// The tabs of the two maps, which stand: how wide they are, and what is before and after the name
/// of each.
const TABS_W: f32 = 32.0;
const TAB_PAD: f32 = 16.0;
/// The dialog beside the map, and where there is no map.
const DIALOG_W: f32 = 300.0;
const DIALOG_ALONE_W: f32 = 380.0;
/// What is written beside a slider, and what is between two of them.
const SAYS_W: f32 = 48.0;
const SLIDERS_APART: f32 = 8.0;
/// The name of a series beside its slider, which stands, and what is between the two.
const CHIP_W: f32 = 22.0;
const CHIP_GAP: f32 = 4.0;
/// Under a slider its unit, and under that the button with the settings of the path, or what shows
/// the series on the map.
const UNIT_H: f32 = 21.0;
/// What a distance that is pointed at is said in beside the last slider, where nothing else is
/// written there.
const TAG_W: f32 = 40.0;
const BUTTON: f32 = 24.0;
/// The button of a path over the map, what is in it before its name, between the parts of it and
/// at its ends, and how much there can be of the names of the channels.
const PATH_H: f32 = 24.0;
const SWATCH: f32 = 16.0;
const PATH_PAD: f32 = 8.0;
const CHANNELS_W: f32 = 200.0;
/// How large the mark is where what the plots show of a path begins or ends.
const END: f32 = 8.5;
/// The line of a path where the plots do not show it, and where they do.
pub(super) const FAINT_W: f32 = 2.0;
pub(super) const BRIGHT_W: f32 = 3.5;
/// How much of its colour a path keeps where the plots do not show it.
const FAINT: f32 = 0.45;
/// The mark at the time that is pointed at, and the ring around that of the plot it is in.
const MARK: f32 = 5.0;
const RING: f32 = 9.0;
/// What one notch of the wheel zooms a map by, as plotcore does a plot.
const NOTCH: f64 = 1.25;
/// How many degrees a notch of it turns the map of the Earth by, with the key for that.
const TURN_NOTCH: f64 = 5.0;
/// How near the pointer has to be to a path to point at it, in points; how much farther off than
/// the nearest another time it came by there may be, to be meant too; and what is so close
/// together that nobody can tell it apart.
const NEAR: f64 = 10.0;
const AS_NEAR: f64 = 3.0;
const SAME: f64 = 1.5;
/// How many points of a slider it has to have been there for, for that to be more than a moment.
const LASTS: f64 = 4.0;

/// The room of the map, of what is dragged to give it more, and of the plots.
pub fn split(full: Rect, share: f32) -> [Rect; 3] {
    let room = (full.height() - DIVIDER).max(0.0);
    let share = if share.is_finite() { share } else { SHARE };
    let least = LEAST.min(room / 2.0);
    let height = (room * share).clamp(least, room - least).round();
    let (a, b) = (full.top() + height, full.top() + height + DIVIDER);
    [full.with_max_y(a), full.with_min_y(a).with_max_y(b), full.with_min_y(b)]
}

#[derive(Default)]
pub struct MapState {
    /// The map that was picked, where there are both.
    kind: Option<Kind>,
    earth: Earth,
    plane: Map,
    /// The drag on a slider.
    hold: Option<(Id, Hold)>,
    /// The series beside the paths, and what is typed to find another.
    pub bands: Bands,
    find: path_menu::Find,
    /// The paths the pointer is at.
    pub pointed: Vec<Pointed>,
    /// Where the labels of highlights were.
    pub(super) labels: Labels,
    /// What numbers the distances.
    ruler: Option<Figure>,
    /// Where it drew everything last frame, for the tests.
    pub last: Geometry,
}

impl MapState {
    /// Show all of every path again.
    pub fn fit(&mut self) {
        self.earth.show_all();
        self.plane.place = None;
    }

    /// How the Earth is looked at, if it is.
    pub(super) fn camera(&self) -> Option<basemap::Camera> {
        Some(self.earth.view()?.camera())
    }

    /// The range of x and of y a map shows, `[x0, x1, y0, y1]`.
    pub fn view(&self, kind: Kind) -> Option<[f64; 4]> {
        match kind {
            Kind::LatLon => Some(self.earth.view()?.bounds()),
            Kind::Plane => Some(self.plane.view.as_ref()?.figure.view()),
        }
    }

    /// Where on the screen an x and a y are, on the map that is shown.
    pub fn on_screen(&self, place: [f64; 2]) -> Option<Pos2> {
        self.at(self.last.kind?, self.last.pane?, place)
    }

    /// By how much a path is drawn somewhere else at a time of it, for a road to be one line: see
    /// [`super::aside`].
    pub fn moved(&self, path: &PathKey, time: f64) -> Vec2 {
        self.bands.moved(path, time)
    }

    /// Where on the screen an x and a y are, on a map that is in `pane`.
    fn at(&self, kind: Kind, pane: Rect, [x, y]: [f64; 2]) -> Option<Pos2> {
        if kind == Kind::LatLon {
            return Some(self.earth.view()?.place([x, y]));
        }
        let [x0, x1, y0, y1] = self.view(kind)?;
        let across = ((x - x0) / (x1 - x0)) as f32 * pane.width();
        let up = ((y - y0) / (y1 - y0)) as f32 * pane.height();
        Some(Pos2::new(pane.left() + across, pane.bottom() - up))
    }
}

/// A path that is pointed at on the map: where, and when it was there.
#[derive(Clone, Debug, PartialEq)]
pub struct Pointed {
    pub path: PathKey,
    pub colour: Color32,
    pub place: [f64; 2],
    /// From when to when, on the plots' axis. Twice the same, unless it was there, or so close by
    /// that nobody can tell, for more than a moment.
    pub times: [f64; 2],
}

impl Pointed {
    /// Whether that is more than a moment.
    pub fn lasts(&self) -> bool {
        self.times[0] < self.times[1]
    }

    /// When it came there, of the time in `window`. None if it was not there then.
    pub fn came(&self, window: [f64; 2]) -> Option<f64> {
        let [a, b] = self.times;
        (a <= window[1] && b >= window[0]).then(|| a.max(window[0]))
    }
}

/// Where the map drew what there is on it.
#[derive(Clone, Debug, Default)]
pub struct Geometry {
    /// All of its part of the window: what a series is dropped on to be on it.
    pub room: Option<Rect>,
    pub kind: Option<Kind>,
    /// The tabs, if there are both maps.
    pub tabs: Vec<(Kind, Rect)>,
    pub fit: Option<Rect>,
    /// What turns the map of the Earth for that, how far it is turned, clockwise in degrees, and
    /// the wind rose on it.
    pub rotate_fit: Option<Rect>,
    /// What opens the menu for pictures of it.
    pub export: Option<Rect>,
    pub turn: f64,
    pub rose: Option<super::rose::Geom>,
    /// The menu of a path that is open, or that of its settings or of a series.
    pub menu: Vec<(String, Rect)>,
    /// The button of each path over the map.
    pub legend: Vec<(PathKey, Rect)>,
    /// The figure, and the pane in it that the paths are in.
    pub figure: Option<Rect>,
    pub pane: Option<Rect>,
    pub sliders: Vec<SliderRects>,
    /// Those of the series beside the paths, and the button of each path below its own.
    pub bands: Vec<BandRects>,
    pub settings: Vec<(PathKey, Rect)>,
    /// The mark of each path at the time that is pointed at, and whether it has a ring.
    pub marks: Vec<(PathKey, Pos2, bool)>,
    /// What marks where the part of a path begins that the plots show, and where it ends.
    pub ends: Vec<End>,
    /// What is highlighted, and the one of these the pointer is on.
    pub highlights: Vec<highlights::Drawn>,
    pub highlight: Option<(FileId, usize)>,
    /// On the map of the Earth what says how long something is, and on both the place under the
    /// pointer, as it is written.
    pub scale: Option<(Rect, basemap::ScaleBar)>,
    pub says: Option<String>,
    /// The places in the corner, as they are written: of the paths' marks, and last that under
    /// the pointer, which is of none; and where that is.
    pub told: Vec<(Option<PathKey>, String)>,
    pub readout: Option<Rect>,
    /// There too: the lists of what can be under the paths; what there is of the map that is, and
    /// in what colours if it has none of its own; whether there is more to come; whom it names,
    /// and why there is nothing of it; and what is written on it, and where.
    pub lists: super::maps::Lists,
    pub sight: Option<basemap::Sight>,
    pub theme: Option<egui::Theme>,
    pub loading: bool,
    pub credit: Option<String>,
    pub credited: Option<Rect>,
    pub note: Option<String>,
    pub names: Vec<(String, Rect)>,
    pub divider: Option<Rect>,
    /// What asks for a position.
    pub dialog: Option<Rect>,
}

/// A slider as drawn: its track, and the window on it.
#[derive(Clone, Debug)]
pub struct SliderRects {
    pub path: PathKey,
    pub track: Rect,
    pub window: Rect,
    /// What it says the window starts and ends at, if that is not everything.
    pub says: Option<[String; 2]>,
    /// How far along the path the place is that is pointed at.
    pub mark: Option<Marked>,
}

/// The slider of a series: the colours on it from the start of the path to the end of it, as they
/// are in the window, and the name beside it, if there is room for that.
#[derive(Clone, Debug)]
pub struct BandRects {
    pub path: PathKey,
    pub key: SeriesKey,
    pub track: Rect,
    pub window: Rect,
    pub chip: Option<Rect>,
    pub colours: Vec<Color32>,
    /// What takes it off the map.
    pub off: Rect,
}

/// One end of the part of a path that the plots show.
#[derive(Clone, Debug, PartialEq)]
pub struct End {
    pub path: PathKey,
    /// It is where that begins.
    pub start: bool,
    /// Where it is on the screen, the mark beside it, and which way it went there.
    pub at: Pos2,
    pub mark: Pos2,
    pub way: Vec2,
}

/// What the map of x and y shows: what is in the middle of it, and how many points a metre is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Place {
    middle: [f64; 2],
    per: f64,
}

impl Place {
    /// What shows this range of x and of y in a pane this large.
    pub fn seen([x0, x1, y0, y1]: [f64; 4], pane: Vec2) -> Place {
        let per = f64::from(pane.x.max(1.0)) / (x1 - x0);
        Place { middle: [(x0 + x1) / 2.0, (y0 + y1) / 2.0], per }
    }

    pub fn per(&self) -> f64 {
        self.per
    }

    /// With the same in the middle of it, everything on it so many times as large.
    pub fn nearer(&self, factor: f64) -> Place {
        Place { per: self.per * factor, ..*self }
    }

    /// All of `bounds`, and a little around it, in a pane this large.
    pub fn of([x0, x1, y0, y1]: [f64; 4], pane: Vec2) -> Place {
        let room = |points: f32, length: f64| f64::from(points.max(1.0)) * 0.9 / length;
        let per = room(pane.x, x1 - x0).min(room(pane.y, y1 - y0));
        // Where it only ever stood, some metres around that.
        let per = if per.is_finite() { per } else { f64::from(pane.min_elem().max(1.0)) / 20.0 };
        Place { middle: [(x0 + x1) / 2.0, (y0 + y1) / 2.0], per }
    }

    /// The range of x and of y it is in a pane this large.
    pub fn view(&self, pane: Vec2) -> [f64; 4] {
        let [x, y] = self.middle;
        let half = |points: f32| f64::from(points.max(1.0)) / 2.0 / self.per;
        let (w, h) = (half(pane.x), half(pane.y));
        [x - w, x + w, y - h, y + h]
    }

    /// Zoomed by `factor` about a point `from` the middle of the pane.
    fn zoomed(&self, factor: f64, from: Vec2, per: [f64; 2]) -> Place {
        let to = (self.per * factor).clamp(per[0], per[1]);
        let moved = 1.0 / self.per - 1.0 / to;
        let [x, y] = self.middle;
        let middle = [x + f64::from(from.x) * moved, y - f64::from(from.y) * moved];
        Place { middle, per: to }
    }

    fn panned(&self, by: Vec2) -> Place {
        let [x, y] = self.middle;
        let middle = [x - f64::from(by.x) / self.per, y + f64::from(by.y) / self.per];
        Place { middle, ..*self }
    }
}

/// What the pointer did to a map.
pub(super) enum Move {
    /// What is on it is so many points further.
    By(Vec2),
    /// It is nearer by a factor, and what is so many points from its middle stays there.
    Nearer(f64, Vec2),
    /// It is turned clockwise by so many degrees, and what is so many points from its middle
    /// stays there.
    Turned(f64, Vec2),
    /// Everything is to be seen again.
    All,
}

/// A path as it goes on a map.
#[derive(Clone)]
pub(super) struct Shown {
    pub key: PathKey,
    pub track: Arc<Track>,
    pub colour: Color32,
    /// What a time of its file is moved by on the plots' axis.
    pub offset: f64,
    /// The time the plots show, as the path has it.
    pub window: [f64; 2],
    /// The series that are drawn beside it.
    pub bands: Vec<Band>,
    /// What is highlighted of it, at its own times.
    pub groups: Vec<Group>,
}

impl Shown {
    /// Whether there are series beside it: what of it is on the map is painted with those then.
    pub fn is_banded(&self) -> bool {
        !self.bands.is_empty()
    }
}

/// What goes on a map.
pub(super) struct On<'a> {
    pub shown: &'a [Shown],
    pub spots: &'a [Spot],
    pub bands: &'a mut Bands,
    /// The pointer is at a path: what is said is said of that.
    pub snapped: bool,
}

/// What the wheel does to a map, beside zooming it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Wheel {
    Zooms,
    /// With the key for that it turns it about the pointer.
    TurnsWithKey,
    /// It turns it about its middle, and does not zoom it.
    Turns,
}

/// A place on a path that is pointed at: at the time that is pointed at in the plots.
pub(super) struct Spot {
    pub key: PathKey,
    pub colour: Color32,
    /// It is that of the plot under the pointer.
    pub ring: bool,
    pub place: [f64; 2],
    /// When it was there, as the path has it.
    pub time: f64,
    /// What the series beside the path were at then.
    pub values: Vec<Value>,
}

impl Spot {
    fn new(s: &Shown, place: [f64; 2], time: f64, ring: bool) -> Spot {
        Spot { key: s.key.clone(), colour: s.colour, ring, place, time, values: Vec::new() }
    }

    fn inks(&self) -> Vec<Color32> {
        self.values.iter().map(|v| v.ink).collect()
    }
}

/// What a series on the map is at: in which colour, what it is called, and the value.
pub(super) struct Value {
    ink: Color32,
    name: Name,
    says: String,
}

impl Value {
    fn of(app: &App, band: &Band, time: f64) -> Option<Value> {
        let value = band.at(time)?;
        let says = app.shows(band.key).value(value);
        let says = figure::line_of(None, says, &figure::unit_shown(app, band.key)).text;
        Some(Value { ink: band.colour(value)?, name: app.series_name(band.key), says })
    }
}

/// The places in the corner of a map, as they are written there: those of `spots`, each with what
/// the series beside its path were at, and last that under the pointer.
#[derive(Clone, Debug, Default)]
pub(super) struct Told {
    pub lines: Vec<(Option<PathKey>, String)>,
    pub rect: Option<Rect>,
}

impl Told {
    const INSET: f32 = 8.0;
    const PAD: Vec2 = Vec2::new(6.0, 3.0);
    const LINE: f32 = 16.0;

    /// How much of the corner so many lines as `wide` take.
    pub fn size(wide: f32, lines: usize) -> Vec2 {
        let size = Vec2::new(wide, Told::LINE * lines as f32) + 2.0 * Told::PAD;
        size + Vec2::splat(Told::INSET)
    }

    /// Write them into the lower right corner of `pane`. Each has before it what shows on the map
    /// where it is, and a value its colour. `says` is how a place is written.
    pub fn paint(
        p: &egui::Painter,
        t: &carbon::Tokens,
        pane: Rect,
        spots: &[Spot],
        pointer: Option<[f64; 2]>,
        says: impl Fn([f64; 2]) -> String,
    ) -> Told {
        const INSET: f32 = Told::INSET;
        const PAD: Vec2 = Told::PAD;
        const LINE: f32 = Told::LINE;
        const SIGN: f32 = 14.0;
        /// A name is cut to so much.
        const NAME_W: f32 = 180.0;
        enum Sign<'a> {
            Mark(&'a Spot),
            Value(Color32),
            Pointer,
        }
        let font = carbon::mono(carbon::LABEL);
        let ink = t.text_secondary;
        let mut lines = Vec::new();
        let mut signs = Vec::new();
        let mut galleys = Vec::new();
        for s in spots {
            lines.push((Some(s.key.clone()), says(s.place)));
            signs.push(Sign::Mark(s));
            galleys.push(p.layout_no_wrap(says(s.place), font.clone(), ink));
            for v in &s.values {
                let sans = carbon::sans(carbon::LABEL);
                let name = v.name.fitted(p.ctx(), &sans, NAME_W);
                lines.push((Some(s.key.clone()), format!("{} {}", name.text(), v.says)));
                signs.push(Sign::Value(v.ink));
                let mut job = name.job_on(&sans, ink, t.layer_01);
                let mono = egui::TextFormat::simple(font.clone(), t.text_primary);
                job.append(&v.says, 8.0, mono);
                galleys.push(p.layout_job(job));
            }
        }
        if let Some(at) = pointer {
            lines.push((None, says(at)));
            signs.push(Sign::Pointer);
            galleys.push(p.layout_no_wrap(says(at), font.clone(), ink));
        }
        if lines.is_empty() {
            return Told::default();
        }
        let wide = galleys.iter().map(|g| g.size().x).fold(0.0, f32::max);
        let size = Vec2::new(SIGN + 6.0 + wide, LINE * lines.len() as f32) + 2.0 * PAD;
        let rect = Rect::from_min_size(pane.shrink(INSET).max - size, size);
        let rect = Rect::from_min_size(rect.min.round(), size);
        p.rect_filled(rect, CornerRadius::ZERO, t.background.gamma_multiply(0.8));
        for (i, (galley, sign)) in galleys.into_iter().zip(signs).enumerate() {
            let y = rect.top() + PAD.y + LINE * (i as f32 + 0.5);
            let at = Pos2::new(rect.left() + PAD.x + SIGN / 2.0, y);
            match sign {
                Sign::Mark(spot) => paint_mark(p, t, at, spot, 0.65),
                Sign::Value(ink) => {
                    p.circle_filled(at, 4.0, ink);
                }
                Sign::Pointer => {
                    let icon = Rect::from_center_size(at, Vec2::splat(SIGN));
                    carbon::paint_icon(p, icon, Icon::Pointer, t.text_secondary);
                }
            }
            let at = Pos2::new(rect.left() + PAD.x + SIGN + 6.0, y - galley.size().y / 2.0);
            p.galley(at, galley, t.text_secondary);
        }
        Told { lines, rect: Some(rect) }
    }
}

/// What shows where a path is at the time that is pointed at, so many times as large as on the
/// map: a dot in its colour, or with series beside it in those these have there, and that of the
/// path around them.
fn paint_mark(p: &egui::Painter, t: &carbon::Tokens, at: Pos2, spot: &Spot, size: f32) {
    if spot.ring {
        p.circle(at, RING * size, t.background, Stroke::new(2.0 * size, t.text_primary));
    }
    let inks = spot.inks();
    if inks.is_empty() {
        p.circle(at, (MARK + 1.5) * size, t.background, Stroke::NONE);
        p.circle_filled(at, MARK * size, spot.colour);
        return;
    }
    p.circle(at, (MARK + 2.5) * size, t.background, Stroke::NONE);
    p.circle_filled(at, (MARK + 1.5) * size, spot.colour);
    p.circle_filled(at, (MARK - 0.25) * size, t.background);
    paint_pie(p, at, (MARK - 1.0) * size, &inks);
}

/// A dot of several colours, each as much of it as the others, clockwise from the top.
fn paint_pie(p: &egui::Painter, at: Pos2, r: f32, inks: &[Color32]) {
    const STEPS: usize = 12;
    if let [ink] = inks {
        p.circle_filled(at, r, *ink);
        return;
    }
    let each = std::f32::consts::TAU / inks.len() as f32;
    for (i, &ink) in inks.iter().enumerate() {
        let on = |k: usize| {
            let angle = each * (i as f32 + k as f32 / STEPS as f32);
            at + r * Vec2::new(angle.sin(), -angle.cos())
        };
        let around = (0..=STEPS).map(on).chain((inks.len() > 2).then_some(at));
        p.add(egui::Shape::convex_polygon(around.collect(), ink, Stroke::NONE));
    }
}

/// The lines of the paths, and what they were made of: they are made again once that differs, or
/// they are too coarse for what is shown, or not there where that is.
struct Lines {
    lines: Vec<Arc<Line>>,
    of: Vec<Same<Track>>,
    area: [f64; 4],
    per: f64,
}

/// What the figure has of them: of each its colour, the window of its times, and whether there are
/// series beside it, and what is highlighted of it; what is under them, and whether what the plots
/// show is on top.
type Drawn = (Vec<(Color32, [f64; 2], bool, Vec<Group>)>, Color32, bool);

/// The map of x and y.
#[derive(Default)]
struct Map {
    view: Option<PlotView>,
    paint: Option<Paint>,
    /// None shows everything, whatever there is.
    place: Option<Place>,
    /// The path that is to be shown as large as it can be.
    only: Option<PathKey>,
    /// What the figure has around its pane, as it drew it last: left, top, right and bottom.
    around: Option<[f32; 4]>,
    /// The room for the numbers under it.
    room: figure::Room,
    lines: Option<Lines>,
    drawn: Option<Drawn>,
    labels: Option<[String; 2]>,
    /// The places in its corner.
    told: Told,
    /// Where a drag with the right button began.
    band: Option<Pos2>,
    /// The paths that were on it.
    had: Vec<PathKey>,
}

/// Find what the pointer is at on the map, as that was drawn last. The plots, which say what they
/// were at there, are drawn before it.
pub fn point(ui: &Ui, app: &mut App) {
    app.map.pointed = app.map.under_pointer(ui, app).unwrap_or_default();
}

/// The map in its part of `full`, and between it and the plots what gives it more, or less.
pub fn show(ui: &mut Ui, app: &mut App, full: Rect) {
    let [room, divider, _] = split(full, app.settings.map_share);
    let mut map = std::mem::take(&mut app.map);
    map.last = Geometry::default();
    map.frame(ui, app, room);
    app.map = map;
    drag_divider(ui, app, full, divider);
}

fn drag_divider(ui: &Ui, app: &mut App, full: Rect, band: Rect) {
    let t = carbon::of(ui);
    let response = ui.interact(band, Id::unique("map divider"), Sense::click_and_drag());
    let (y, x) = (band.center().y.round() - 0.5, band.x_range().expand(pane::MARGIN));
    ui.painter().hline(x, y, Stroke::new(1.0, t.border_subtle_00));
    if response.hovered() || response.dragged() {
        ui.painter().hline(band.x_range(), y, Stroke::new(2.0, t.interactive));
    }
    if response.dragged() {
        if let Some(p) = response.interact_pointer_pos() {
            let room = (full.height() - DIVIDER).max(1.0);
            let share = (p.y - DIVIDER / 2.0 - full.top()) / room;
            app.settings.map_share = share.clamp(0.05, 0.95);
            ui.ctx().request_repaint();
        }
    }
    if response.double_clicked() {
        app.settings.map_share = SHARE;
    }
    app.map.last.divider = Some(band);
    response.on_hover_cursor(CursorIcon::ResizeVertical).hint(tr!("map-divider.hint"));
}

impl MapState {
    fn under_pointer(&self, ui: &Ui, app: &App) -> Option<Vec<Pointed>> {
        let (kind, pane) = (self.last.kind?, self.last.pane?);
        // While something is dragged, that is what it is about.
        let at = ui.input(|i| i.pointer.latest_pos().filter(|_| !i.pointer.any_down()))?;
        let on = ui.is_enabled() && ui.ctx().layer_id_at(at).is_none_or(|l| l == ui.layer_id());
        let rose = self.last.rose.is_some_and(|rose| rose.rect.contains(at));
        if !on || !pane.contains(at) || rose {
            return None;
        }
        let whole = app.pane.extent?;
        let window = app.pane.x_view.unwrap_or(whole);
        let per_second = f64::from(app.pane.last.track.width()) / (whole[1] - whole[0]);
        let (place, scale) = self.under(kind, pane, at)?;
        let pointed = |s: &Shown| {
            let mut place = place;
            if kind == Kind::LatLon {
                // On the world that the path is on.
                let [west, east, ..] = s.track.bounds();
                place[0] += 360.0 * (((west + east) / 2.0 - place[0]) / 360.0).round();
            }
            let passes = s.track.passes(place, scale, NEAR, SAME);
            let least = passes.iter().map(|p| p.off).fold(f64::INFINITY, f64::min);
            // Where it came by more than once, when the plots show it, if they do.
            let near = passes.iter().filter(|p| p.off <= least + AS_NEAR);
            let shown = near
                .clone()
                .filter(|p| p.stay[0] + s.offset <= window[1] && p.stay[1] + s.offset >= window[0]);
            let by = |a: &&Pass, b: &&Pass| a.off.total_cmp(&b.off);
            let pass = shown.min_by(by).or_else(|| near.min_by(by))?;
            let [a, b] = pass.stay;
            let way = s.track.distance_at(b) - s.track.distance_at(a);
            let way = way / s.track.length().max(f64::MIN_POSITIVE) * f64::from(pane.height());
            let lasts = (b - a) * per_second >= LASTS || way >= LASTS;
            let times = if lasts { pass.stay } else { [pass.time; 2] };
            Some(Pointed {
                path: s.key.clone(),
                colour: s.colour,
                place: s.track.at(pass.time)?,
                times: times.map(|t| t + s.offset),
            })
        };
        Some(shown(app, kind).iter().filter_map(pointed).collect())
    }

    /// The place under a point of the screen, on a map that is in `pane`, and how many points an x
    /// and a y are there.
    fn under(&self, kind: Kind, pane: Rect, at: Pos2) -> Option<([f64; 2], [f64; 2])> {
        if kind == Kind::LatLon {
            let view = self.earth.view()?;
            let [lon, lat] = view.under(at);
            let per = view.world_width() / 360.0;
            return Some(([lon, lat], [per, per / lat.to_radians().cos().max(1e-6)]));
        }
        let [x0, x1, y0, y1] = self.view(kind)?;
        let per = [f64::from(pane.width()) / (x1 - x0), f64::from(pane.height()) / (y1 - y0)];
        let from = at - pane.left_bottom();
        Some(([x0 + f64::from(from.x) / per[0], y0 - f64::from(from.y) / per[1]], per))
    }

    fn frame(&mut self, ui: &mut Ui, app: &mut App, room: Rect) {
        let t = carbon::of(ui);
        let head = room.with_max_y(room.top() + carbon::HEAD_H);
        let head = head.expand2(Vec2::new(pane::MARGIN, 0.0));
        carbon::head_line(ui, head);
        // What is beside one another begins at the top of the map, and ends with it: the line under
        // it is in the middle of what is dragged there.
        let foot = room.bottom() + (DIVIDER / 2.0).round() - AROUND;
        let body = room.with_min_y(head.bottom() + AROUND).with_max_y(foot);
        self.last.room = Some(room);
        let nothing = app.shown_series().is_empty();
        let missing = if nothing { Vec::new() } else { dialog::missing(app) };
        let there = |kind: Kind| {
            let mut paths = app.geo.shown().iter().filter(|p| p.channels.kind == kind);
            paths.any(|p| !matches!(app.geo.state(p), Some(PathState::Failed(_)) | None))
        };
        let kinds: Vec<Kind> = Kind::ALL.into_iter().filter(|&k| there(k)).collect();
        let kind = self.kind.filter(|k| kinds.contains(k)).or(kinds.first().copied());
        self.last.kind = kind;
        self.head(ui, app, head, kind);
        let Some(kind) = kind else {
            if nothing {
                let says = tr!("map-empty");
                carbon::say_in(ui, body, says);
            } else if !missing.is_empty() {
                let size = Vec2::new(DIALOG_ALONE_W.min(body.width()), body.height());
                let top = Pos2::new(body.center().x - size.x / 2.0, body.top());
                self.ask(ui, app, &missing, Rect::from_min_size(top, size));
            }
            return;
        };
        let mut rest = body;
        if kinds.len() > 1 {
            let tabs = rest.with_max_x(rest.left() + TABS_W);
            rest.min.x = tabs.right() + GAP;
            self.tabs(ui, tabs, &kinds, kind);
        }
        if !missing.is_empty() {
            let width = DIALOG_W.min(rest.width() * 0.45);
            let at = rest.with_max_x(rest.left() + width);
            rest.min.x = at.right() + GAP;
            self.ask(ui, app, &missing, at);
        }
        let mut shown = shown(app, kind);
        self.bands.put_on(app, &mut shown);
        let with: Vec<usize> = shown.iter().map(|s| s.bands.len()).collect();
        let columns = Columns::of(&with, rest.width());
        let mut figure = rest.with_max_x((rest.right() - columns.width).max(rest.left()));
        if kind == Kind::Plane {
            // The figure has something around the map itself, under it the numbers of x.
            figure.min.y -= self.plane.around()[1];
            figure.max.y = room.bottom();
        }
        if figure.width() < 40.0 || figure.height() < 40.0 {
            return;
        }
        let metres = shown.iter().all(|s| app.geo.in_metres(&s.key));
        let mut spots = match self.pointed.is_empty() {
            true => spots(app, &shown),
            false => self.spots(&shown),
        };
        for spot in &mut spots {
            let of = shown.iter().find(|s| s.key == spot.key);
            let bands = of.into_iter().flat_map(|s| &s.bands);
            spot.values = bands.filter_map(|band| Value::of(app, band, spot.time)).collect();
        }
        let saw = self.view(kind);
        let snapped = !self.pointed.is_empty();
        let on = On { shown: &shown, spots: &spots, bands: &mut self.bands, snapped };
        let pane = match kind {
            Kind::LatLon => {
                app.maps.show(ui.ctx(), app.settings.map);
                let mut open = app.maps.open.take();
                let theme = app.settings.map_colours.theme(app.dark);
                let layer = open.as_mut().map(|(_, layer)| (layer, theme));
                let pane = self.earth.draw(ui, app, layer, figure, on);
                let of = app.shown_map().map(|map| map.about.format);
                let vector = of == Some(basemap::Format::Vector);
                self.last.theme = open.as_ref().filter(|_| vector).map(|_| theme);
                self.last.loading = open.as_ref().is_some_and(|(_, layer)| layer.loading());
                app.maps.open = open;
                pane
            }
            Kind::Plane => self.plane.draw(ui, app, figure, metres, on),
        };
        let told = match kind {
            Kind::LatLon => &self.earth.told,
            Kind::Plane => &self.plane.told,
        };
        let of_none = |(of, says): &(Option<PathKey>, String)| of.is_none().then(|| says.clone());
        self.last.says = told.lines.last().and_then(of_none);
        (self.last.told, self.last.readout) = (told.lines.clone(), told.rect);
        if kind == Kind::LatLon {
            self.last.scale = self.earth.scale;
            self.last.rose = self.earth.rose;
            self.last.turn = self.earth.view().map_or(0.0, |v| v.camera().turn().in_degrees());
            self.last.sight = self.earth.sight;
            self.last.credit = self.earth.credit.clone();
            self.last.credited = self.earth.credited;
            self.last.note = self.earth.note.clone();
            self.last.names = self.earth.names.clone();
        }
        if !self.pointed.is_empty() && saw != self.view(kind) {
            // It was moved from under the pointer.
            ui.ctx().request_repaint();
        }
        self.last.figure = Some(figure);
        self.last.pane = Some(pane);
        let loading = app.geo.shown().iter().any(|p| {
            p.channels.kind == kind && matches!(app.geo.state(p), Some(PathState::Loading))
        });
        if loading {
            carbon::spinner(ui, 24.0)
                .paint_at(ui, Rect::from_center_size(pane.center(), Vec2::splat(24.0)));
        }
        self.ends(ui, pane, kind, &shown);
        self.highlights(ui, app, pane, kind, &shown);
        self.marks(ui, pane, kind, &spots);
        let mut tags = Vec::new();
        let mut x = figure.right();
        // Below them there is the unit, and the button, which ends where the map does.
        let bottom = pane.bottom().min(rest.bottom() - UNIT_H - BUTTON).max(pane.top() + 1.0);
        let below = |track: Rect| {
            let min = Pos2::new(track.center().x - BUTTON / 2.0, bottom + UNIT_H);
            Rect::from_min_size(min.round(), Vec2::splat(BUTTON))
        };
        for (path, &with) in shown.iter().zip(&columns.of) {
            let track = |x: &mut f32| {
                let min = Pos2::new(*x, pane.top());
                *x += pane::TRACK_H + SLIDERS_APART;
                Rect::from_min_max(min, Pos2::new(min.x + pane::TRACK_H, bottom))
            };
            // How far along it what is pointed at is, on the map or in the plots.
            let at = spots.iter().any(|s| s.key == path.key).then(|| {
                let of = self.pointed.iter().find(|p| p.path == path.key);
                let said = app.pane.last.cursors.first().map_or(0.0, |said| said.x);
                let times = of.map_or([said; 2], |p| p.times);
                (times.map(|t| path.track.distance_at(t - path.offset)), times[0] < times[1])
            });
            // The series the nearest to the path on the map is so here.
            for band in path.bands[..with].iter().rev() {
                let chip = columns.chips.then(|| {
                    let min = Pos2::new(x, pane.top());
                    x += CHIP_W + CHIP_GAP;
                    Rect::from_min_max(min, Pos2::new(min.x + CHIP_W, bottom))
                });
                let track = track(&mut x);
                self.band(ui, app, (path, band), (track, chip, below(track)), at);
            }
            let track = track(&mut x);
            tags.extend(self.slider(ui, app, path, track, columns.says, at));
            x += if columns.says { SAYS_W } else { 0.0 };
            self.settings(ui, app, path, below(track));
        }
        // Over the sliders beside them, where there is no room between those; and above one
        // another, where there is none for them side by side.
        let mut said: Vec<Rect> = Vec::new();
        for (mut rect, text) in tags {
            while let Some(other) = said.iter().find(|r| r.expand(-0.5).intersects(rect)) {
                rect = rect.translate(Vec2::new(0.0, other.top() - 1.0 - rect.bottom()));
            }
            cursor::tag(ui.painter(), t, rect, &text);
            said.push(rect);
        }
        let paths = shown.iter().skip(columns.of.len());
        let mut more: Vec<Name> = paths.map(|s| app.path_name(&s.key)).collect();
        for (i, path) in shown.iter().enumerate() {
            let there = columns.of.get(i).copied().unwrap_or(0);
            more.extend(path.bands[there..].iter().map(|band| app.label(band.key)));
        }
        if !more.is_empty() {
            let at = Pos2::new(rest.right(), rest.top());
            let font = carbon::sans(carbon::LABEL);
            let says = format!("+{}", more.len());
            let r = ui.painter().text(at, Align2::RIGHT_TOP, says, font, t.text_secondary);
            let names = Name::list(&more, 20);
            ui.interact(r, Id::unique("more sliders"), Sense::hover())
                .hint(tr!("map-no-room", names = names.text()));
        }
    }

    /// The line over the map: what shows all of it, what its colours are, and what is under it.
    fn head(&mut self, ui: &mut Ui, app: &mut App, bar: Rect, kind: Option<Kind>) {
        let says = tr!("plots-fit");
        let size = Vec2::new(carbon::tool_width(ui, says), bar.height());
        let rect = Rect::from_min_size(bar.min, size);
        let id = Id::unique("fit map");
        let any = kind.is_some();
        let fit = carbon::tool_button(ui, rect, id, Icon::FitToScreen, Some(says), any);
        self.last.fit = Some(rect);
        if any && fit.clicked() {
            self.fit();
        }
        fit.hint(tr!("map-fit.hint"));
        let mut left = rect.right();
        // Where there is little room the icons say it.
        let named = bar.width() >= 560.0;
        if kind == Some(Kind::LatLon) {
            let named = named.then_some(tr!("map-rotate-fit"));
            let wide = named.map_or(40.0, |name| carbon::tool_width(ui, name));
            let size = Vec2::new(wide, bar.height());
            let rect = Rect::from_min_size(Pos2::new(left, bar.top()), size);
            let id = Id::unique("rotate and fit map");
            let best = carbon::tool_button(ui, rect, id, Icon::RotateFit, named, true);
            (self.last.rotate_fit, left) = (Some(rect), rect.right());
            if best.clicked() {
                self.earth.best = Some(None);
                ui.ctx().request_repaint();
            }
            best.hint(tr!("map-rotate-fit.hint"));
        }
        let named = named.then_some(tr!("kpi-export"));
        let wide = named.map_or(40.0, |name| carbon::tool_width(ui, name));
        let rect = Rect::from_min_size(Pos2::new(left, bar.top()), Vec2::new(wide, bar.height()));
        self.export(ui, app, rect, kind, named);
        left = rect.right();
        let mut end = bar.right() - pane::MARGIN;
        if kind == Some(Kind::LatLon) {
            let lists = super::maps::switcher(ui, app, bar);
            end = lists.map.map_or(end, |list| list.left() - 8.0);
            self.last.lists = lists;
        }
        let of_kind = |p: &&PathKey| Some(p.channels.kind) == kind;
        let paths: Vec<&PathKey> = app.geo.shown().iter().filter(of_kind).collect();
        if paths.is_empty() {
            return;
        }
        // All as they are, or without their channels, or each as much as there is for one.
        const APART: f32 = 8.0;
        let room = Rect::from_min_max(
            Pos2::new(left + APART, bar.center().y - PATH_H / 2.0),
            Pos2::new(end, bar.center().y + PATH_H / 2.0),
        );
        let font = carbon::sans(carbon::LABEL);
        let said: Vec<_> = paths
            .iter()
            .map(|path| {
                let channels = app.position_name(path).fitted(ui.ctx(), &font, CHANNELS_W);
                (app.path_name(path), channels)
            })
            .collect();
        let wide = |channels: bool| -> Vec<f32> {
            let of = said.iter().map(|(name, of)| {
                let of = if channels { PATH_PAD + of.width(ui.ctx(), &font) } else { 0.0 };
                path_width(name.width(ui.ctx(), &font)) + of
            });
            of.map(f32::ceil).collect()
        };
        let apart = APART * (paths.len() - 1) as f32;
        let fits = |wide: &[f32]| wide.iter().sum::<f32>() + apart <= room.width();
        let (channels, mut widths) = match wide(true) {
            all if fits(&all) => (true, all),
            _ => (false, wide(false)),
        };
        if !fits(&widths) {
            let even = ((room.width() - apart) / paths.len() as f32).floor();
            widths = widths.into_iter().map(|w| w.min(even.max(path_width(0.0)))).collect();
        }
        let mut x = room.left();
        let paths: Vec<PathKey> = paths.into_iter().cloned().collect();
        for ((path, (name, of)), width) in paths.iter().zip(&said).zip(widths) {
            let rect = room.with_min_x(x.round()).with_max_x(x.round() + width);
            x += width + APART;
            self.path(ui, app, path, rect, (name, channels.then_some(of)));
        }
    }

    /// The button that makes a picture of the map, and the menu it opens: what is to be on it, and
    /// what is to become of it.
    fn export(
        &mut self,
        ui: &mut Ui,
        app: &mut App,
        rect: Rect,
        kind: Option<Kind>,
        named: Option<&str>,
    ) {
        let any = kind.is_some();
        let id = Id::unique("export map");
        let button = carbon::tool_button(ui, rect, id, Icon::Export, named, any);
        self.last.export = Some(rect);
        if any {
            carbon::menu(&button).show(|ui| {
                let has = Has {
                    plots: app.pane.model.items.iter().any(|item| !item.collapsed),
                    tiles: kind == Some(Kind::LatLon) && app.shown_map().is_some_and(|m| m.there),
                    earth: kind == Some(Kind::LatLon),
                };
                ui.set_min_width(220.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                carbon::menu_heading(ui, tr!("map-on-picture"));
                let choices = &mut app.settings.export;
                let (boxes, legend) = carbon::in_menu(ui, |ui| {
                    let boxes = export::ui::boxes_of(ui, &mut choices.map, has);
                    let legend = carbon::checkbox(ui, &mut choices.legend, tr!("map-legend"));
                    let says = tr!("map-legend.hint");
                    (boxes, legend.hint(says).rect)
                });
                let boxes = [
                    (tr!("map-plots"), boxes.plots),
                    (tr!("map-background"), boxes.tiles),
                    (tr!("map-scale-rose"), boxes.scale),
                    (tr!("map-legend"), legend),
                ];
                self.last.menu.extend(boxes.map(|(name, rect)| (name.to_owned(), rect)));
                carbon::menu_divider(ui);
                let items = [
                    (tr!("map-copy"), tr!("map-copy.hint"), Action::CopyMap),
                    (tr!("map-save"), tr!("plots-save.hint"), Action::SaveMap),
                    (tr!("map-export"), tr!("plots-export.hint"), Action::ExportMap),
                ];
                for (name, hint, action) in items {
                    let item = carbon::menu_item(ui, name);
                    self.last.menu.push((name.to_owned(), item.rect));
                    if item.hint(hint).clicked() {
                        app.act(action);
                        ui.close();
                    }
                }
            });
        }
        button.hint(tr!("map-export-button.hint"));
    }

    /// The button of a path over the map: its colour, what it is called, which channels of its file
    /// it is made of, if there is room for that, and the menu it opens.
    fn path(
        &mut self,
        ui: &mut Ui,
        app: &mut App,
        path: &PathKey,
        rect: Rect,
        (name, channels): (&Name, Option<&Name>),
    ) {
        let t = carbon::of(ui);
        let id = Id::unique(("path", path.file, path.channels.clone()));
        let response = ui.interact(rect, id, Sense::click());
        let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
        let held = response.is_pointer_button_down_on();
        let fill = match (open || held, response.hovered()) {
            (true, _) => t.layer_selected_01,
            (false, true) => t.layer_hover_01,
            (false, false) => t.layer_01,
        };
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::ZERO, fill);
        let y = rect.center().y;
        let mut x = rect.left() + PATH_PAD;
        let colour = app.geo.colour(path, app.dark);
        let line = [Pos2::new(x, y), Pos2::new(x + SWATCH, y)];
        p.line_segment(line, Stroke::new(BRIGHT_W, colour));
        x += SWATCH + PATH_PAD;
        let font = carbon::sans(carbon::LABEL);
        let room = (rect.right() - PATH_PAD - SWATCH - PATH_PAD - x).max(0.0);
        for (text, ink) in [(Some(name), t.text_primary), (channels, t.text_secondary)] {
            let Some(text) = text.filter(|_| room >= 16.0) else { continue };
            // All of it is there, but for a name that is cut.
            let most = if channels.is_some() { f32::INFINITY } else { room };
            let job = text.fitted(ui.ctx(), &font, most).job(&font, ink);
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            let wide = galley.size().x;
            carbon::paint_centred(p, x, y, galley, carbon::LABEL, ink);
            x += wide + PATH_PAD;
        }
        let chevron = Pos2::new(rect.right() - PATH_PAD - SWATCH / 2.0, y);
        let turn = if open { std::f32::consts::PI } else { 0.0 };
        carbon::paint_chevron(p, chevron, turn, t.icon_primary);
        if response.has_focus() {
            let line = Stroke::new(2.0, t.focus);
            p.rect_stroke(rect, CornerRadius::ZERO, line, StrokeKind::Inside);
        }
        let label = name.text().to_owned();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));

        let earth = path.channels.kind == Kind::LatLon;
        carbon::menu(&response).show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut item = |ui: &mut Ui, name: &str, says: &str| {
                let item = carbon::menu_item(ui, name).hint(says);
                self.last.menu.push((name.to_owned(), item.rect));
                if item.clicked() {
                    ui.ctx().request_repaint();
                    ui.close();
                }
                item.clicked()
            };
            // It may be a dot among paths that are far from one another.
            let says = match earth {
                true => tr!("map-path-fit-turned"),
                false => tr!("map-path-fit"),
            };
            if item(ui, tr!("plots-fit"), says) {
                let only = if earth { &mut self.earth.only } else { &mut self.plane.only };
                *only = Some(path.clone());
            }
            if earth {
                let says = tr!("map-path-rotate-fit");
                if item(ui, tr!("map-rotate-fit"), says) {
                    self.earth.best = Some(Some(path.clone()));
                }
            }
            let of = app.shown_series().into_iter();
            let mut of = of.filter(|&key| app.path_of(key).as_ref() == Some(path));
            if let Some(key) = of.next() {
                carbon::menu_divider(ui);
                let says = tr!("map-path-position.hint");
                if item(ui, tr!("map-path-position"), says) {
                    app.act(Action::Select(Selection::Series(key)));
                    app.act(Action::CollapseInfo(false));
                }
            }
        });

        let [cx, cy] = path.channels.kind.axes();
        let says = |ids| app.channel_names(path.file, ids).text().to_owned();
        let (x_of, y_of) = (says(&path.channels.x), says(&path.channels.y));
        let mut hint = format!("{}\n{cy}: {y_of}\n{cx}: {x_of}", name.text());
        if let Some(track) = app.geo.track(path) {
            let long = super::distance(track.length(), app.geo.in_metres(path));
            hint.push('\n');
            hint.push_str(&tr!("map-path-long", long = long, n = track.len()));
            // What is between them was not measured, and it may not have gone that way.
            if track.usual() > 0.0 {
                let apart = text::reading(track.usual());
                hint.push_str(", ");
                hint.push_str(&tr!("map-path-apart", apart = apart));
            }
        }
        response.hint(hint);
        self.last.legend.push((path.clone(), rect));
    }

    /// The tabs of the maps, one over the other, their names written upwards: where something was
    /// on the Earth and how far it was from somewhere are not on one.
    fn tabs(&mut self, ui: &mut Ui, room: Rect, kinds: &[Kind], open: Kind) {
        let t = carbon::of(ui);
        let mut top = room.top();
        for &kind in kinds {
            // As wide as it is when it is open, so that none moves when another is opened.
            let strong = carbon::semibold(carbon::LABEL);
            let name = ui.painter().layout_no_wrap(kind.label().into(), strong, t.text_primary);
            let size = Vec2::new(room.width(), name.size().x.ceil() + 2.0 * TAB_PAD);
            let rect = Rect::from_min_size(Pos2::new(room.left(), top), size);
            top = rect.bottom();
            let response = ui.interact(rect, Id::unique(("map tab", kind)), Sense::click());
            let is = kind == open;
            let p = ui.painter();
            let (fill, ink) = match (is, response.hovered()) {
                (true, _) => (t.layer_selected_01, t.text_primary),
                (false, true) => (t.layer_hover_01, t.text_primary),
                (false, false) => (t.layer_01, t.text_secondary),
            };
            p.rect_filled(rect, CornerRadius::ZERO, fill);
            let line = if is { (3.0, t.interactive) } else { (1.0, t.border_subtle_01) };
            let edge = rect.with_max_x(rect.left() + line.0);
            p.rect_filled(edge, CornerRadius::ZERO, line.1);
            let font =
                if is { carbon::semibold(carbon::LABEL) } else { carbon::sans(carbon::LABEL) };
            let name = p.layout_no_wrap(kind.label().to_owned(), font, ink);
            let half = name.size() / 2.0;
            let middle = rect.center() + Vec2::new(1.0, 0.0);
            let at = middle + Vec2::new(-half.y, half.x);
            let name = egui::epaint::TextShape::new(at.round(), name, ink);
            p.add(name.with_angle(-std::f32::consts::FRAC_PI_2));
            if response.has_focus() {
                let line = Stroke::new(2.0, t.focus);
                p.rect_stroke(rect, CornerRadius::ZERO, line, StrokeKind::Inside);
            }
            if response.clicked() {
                self.kind = Some(kind);
                ui.ctx().request_repaint();
            }
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::Tab, true, is, kind.label())
            });
            response.hint(match kind {
                Kind::LatLon => tr!("map-tab-geo.hint"),
                Kind::Plane => tr!("map-tab-plane.hint"),
            });
            self.last.tabs.push((kind, rect));
        }
    }

    /// Ask for the positions there are none of, on a tile in `room`.
    fn ask(&mut self, ui: &mut Ui, app: &mut App, missing: &[dialog::Missing], room: Rect) {
        let t = carbon::of(ui);
        let pad = 12.0;
        let ground = ui.painter().add(egui::Shape::Noop);
        let inner = UiBuilder::new().max_rect(room.shrink(pad)).id_salt("ask");
        let mut child = ui.new_child(inner);
        child.set_clip_rect(room.intersect(ui.clip_rect()));
        carbon::on_layer(&mut child);
        let out = egui::ScrollArea::vertical()
            .id_salt("ask scroll")
            .auto_shrink([false, true])
            .show(&mut child, |ui| dialog::on_map(ui, app, missing));
        let height = (out.content_size.y + 2.0 * pad).min(room.height());
        let tile = room.with_max_y(room.top() + height);
        ui.painter().set(ground, egui::Shape::rect_filled(tile, CornerRadius::ZERO, t.layer_01));
        self.last.dialog = Some(tile);
    }

    /// The places on the map the pointer is at.
    fn spots(&self, shown: &[Shown]) -> Vec<Spot> {
        let spot = |s: &Shown| {
            let of = self.pointed.iter().find(|p| p.path == s.key)?;
            Some(Spot::new(s, of.place, of.times[0] - s.offset, true))
        };
        shown.iter().filter_map(spot).collect()
    }

    /// Mark where the part of each path begins that the plots show, and where it ends.
    fn ends(&mut self, ui: &Ui, pane: Rect, kind: Kind, shown: &[Shown]) {
        let p = ui.painter().with_clip_rect(pane.intersect(ui.clip_rect()));
        let ground = carbon::of(ui).background;
        self.last.ends = paint_ends(&p, shown, ground, |path, place, time| {
            Some(self.at(kind, pane, place)? + self.bands.moved(path, time))
        });
    }

    /// Mark what is highlighted, and say what the pointer is on of that.
    fn highlights(&mut self, ui: &Ui, app: &App, pane: Rect, kind: Kind, shown: &[Shown]) {
        let p = ui.painter().with_clip_rect(pane.intersect(ui.clip_rect()));
        let Some([x0, x1, y0, y1]) = self.view(kind) else { return };
        let turn = self.earth.view().map_or(0.0, |v| v.camera().turn().in_degrees());
        let look = highlights::Look {
            dark: app.dark,
            wider: 1.0,
            left: self.bands.left(),
            moves: self.bands.moves(),
            view: [x0, x1, y0, y1, turn],
        };
        let mut labels = std::mem::take(&mut self.labels);
        // Off what is written in the corners.
        let avoid = [
            self.last.rose.as_ref().map(|rose| rose.rect),
            self.last.scale.as_ref().map(|(at, _)| *at),
        ];
        let avoid: Vec<Rect> = avoid.into_iter().chain([self.last.readout]).flatten().collect();
        let at = |path: &PathKey, place, time| {
            Some(self.at(kind, pane, place)? + self.bands.moved(path, time))
        };
        let lines: Vec<&Arc<Line>> = match kind {
            Kind::LatLon => self.earth.lines_drawn().collect(),
            Kind::Plane => self.plane.lines.iter().flat_map(|lines| &lines.lines).collect(),
        };
        // A place that is on neither map is nowhere.
        let on_screen = |[x, y]: [f64; 2]| match self.earth.view() {
            Some(view) if kind == Kind::LatLon => view.on_screen([x, y]),
            _ => self.at(kind, pane, [x, y]).unwrap_or(Pos2::new(f32::NAN, f32::NAN)),
        };
        let paths = (shown, &lines[..]);
        let drawn = highlights::paint(&p, pane, paths, look, on_screen, at, &mut labels, &avoid);
        self.last.highlights = drawn;
        self.labels = labels;
        let at = ui.input(|i| i.pointer.latest_pos().filter(|_| !i.pointer.any_down()));
        let on = |at: &Pos2| ui.ctx().layer_id_at(*at).is_none_or(|l| l == ui.layer_id());
        let at = at.filter(|at| ui.is_enabled() && pane.contains(*at) && on(at));
        self.last.highlight = at.and_then(|at| highlights::under(&self.last.highlights, at));
        if let Some(which) = self.last.highlight {
            crate::highlights::say(ui, app, which);
        }
    }

    /// Mark the places that are pointed at.
    fn marks(&mut self, ui: &Ui, pane: Rect, kind: Kind, spots: &[Spot]) {
        let t = carbon::of(ui);
        let p = ui.painter().with_clip_rect(pane.intersect(ui.clip_rect()));
        for s in spots {
            let Some(at) = self.at(kind, pane, s.place) else { continue };
            let at = at + self.bands.moved(&s.key, s.time);
            paint_mark(&p, t, at, s, 1.0);
            self.last.marks.push((s.key.clone(), at, s.ring));
        }
    }

    /// How far along a path the plots' window is, on `track`, moved by the pointer first; `says`
    /// is what it says it shows. Itself, and the window on it. None where there is no time.
    fn slide(
        &mut self,
        ui: &Ui,
        app: &mut App,
        path: &Shown,
        track: Rect,
        id: Id,
        says: impl FnOnce(&App) -> String,
    ) -> Option<(Slider, [f64; 2])> {
        let whole = app.pane.extent?;
        let view = app.pane.x_view.unwrap_or(whole);
        let far = path.track.length();
        // Where it never moved there is nothing to slide along.
        let stood = far <= 0.0;
        let whole_way = [0.0, if stood { 1.0 } else { far }];
        let slider = Slider::new(Pixels::of(ui), track, true, whole_way);
        let along = |t: f64| path.track.distance_at(t - path.offset);
        let window = if stood { slider.whole } else { view.map(along) };
        let mut window = window;
        if stood {
            ui.interact(track, id, Sense::hover()).hint(tr!("map-never-moved", path = says(app)));
            return Some((slider, window));
        }
        let mut hold = self.hold.filter(|(of, _)| *of == id).map(|(_, hold)| hold);
        let held = hold.is_some();
        let controls = app.settings.controls;
        let (response, moved) = slider.interact(ui, id, window, &mut hold, &controls);
        if hold.is_some() {
            self.hold = hold.map(|hold| (id, hold));
        } else if held {
            self.hold = None;
        }
        if let Some((moved, to)) = moved {
            let turned = if response.hovered() { pane::wheel_notches(ui) } else { 0.0 };
            let to = match turned {
                // It stands all the while: the wheel zooms that.
                n if n != 0.0 && window[1] - window[0] <= far * 1e-9 => {
                    let factor = 0.85f64.powf(f64::from(controls.turned(n)));
                    let (c, half) = ((view[0] + view[1]) / 2.0, (view[1] - view[0]) / 2.0);
                    [(c - half * factor).max(whole[0]), (c + half * factor).min(whole[1])]
                }
                _ => times_of(&path.track, path.offset, moved, to, view, whole),
            };
            app.pane.show_window(ui, to);
            // Where it is now, and not where it was before it was moved.
            window = app.pane.x_view.unwrap_or(whole).map(along);
        }
        response.hint(tr!("map-slider.hint", path = says(app)));
        Some((slider, window))
    }

    /// The slider of a path: how far along it the plots' window is, and what moves that; and how
    /// far along it what is pointed at is, from where to where, and whether it was there for more
    /// than a moment. What is to be said of that, and where.
    fn slider(
        &mut self,
        ui: &mut Ui,
        app: &mut App,
        path: &Shown,
        track: Rect,
        says: bool,
        at: Option<([f64; 2], bool)>,
    ) -> Vec<(Rect, String)> {
        let t = carbon::of(ui);
        let id = Id::unique(("path slider", path.key.file, path.key.channels.clone()));
        let metres = app.geo.in_metres(&path.key);
        let what = |app: &App| {
            let name = app.path_name(&path.key);
            tr!("map-slider-path", path = name.text())
        };
        let Some((slider, window)) = self.slide(ui, app, path, track, id, what) else {
            return Vec::new();
        };
        let track = slider.track;
        let far = path.track.length();
        let stood = far <= 0.0;
        slider.paint_ground(ui);
        let (unit, per) = if metres { length_unit(far) } else { ("", 1.0) };
        let ruler = self.ruler.get_or_insert_with(figure::base_figure);
        figure::numbered(ruler, i18n::current().decimal);
        let height = f64::from(track.height());
        let steps = if stood {
            vec![(0.0, "0".to_owned())]
        } else {
            figure::steps(ruler, Axis::Y, 0.0, far * per, height)
        };
        let marks = steps.iter().map(|(v, _)| v / per);
        let fill = t.field_01.lerp_to_gamma(path.colour, 0.25);
        slider.paint(ui, window, marks, fill, path.colour);
        // Everything, by its ends: a path may begin after the first of the samples, or end
        // before the last.
        let all = window[0] <= 0.0 && window[1] >= slider.whole[1];
        let said = (!all).then(|| window.map(|d| about(d * per, far * per / 500.0)));
        let p = ui.painter();
        let font = carbon::mono(carbon::LABEL);
        let (weak, strong) = (t.text_secondary, t.text_primary);
        let mark = at.filter(|_| !stood).map(|(of, lasts)| Marked {
            rect: slider.marked(of, lasts),
            says: Marked::says(of.map(|d| about(d * per, far * per / 500.0))),
        });
        let mut tags: Vec<(Rect, String)> = Vec::new();
        if let Some(mark) = &mark {
            slider.paint_mark(ui, mark.rect, strong);
            // The start of it at its foot and the end at its head, apart as far as they have to be.
            let sizes: Vec<Vec2> = mark.says.iter().map(|s| cursor::tag_size(p, s)).collect();
            let high = sizes[0].y;
            let ends = [mark.rect.bottom(), mark.rect.top()];
            let middle = mark.rect.center().y;
            let apart = ((ends[0] - ends[1]) / 2.0).max((high + 1.0) / 2.0);
            let ys = match mark.says.len() {
                1 => vec![middle],
                _ => {
                    let room =
                        (track.top() + apart + high / 2.0).min(track.bottom() - apart - high / 2.0);
                    let last = (track.bottom() - apart - high / 2.0).max(room);
                    let middle = middle.clamp(room, last);
                    vec![middle + apart, middle - apart]
                }
            };
            for ((text, size), y) in mark.says.iter().zip(sizes).zip(ys) {
                let half = high / 2.0;
                let y = carbon::between(y, track.top() + half, track.bottom() - half);
                let right = track.right() + 3.0;
                let x = match right + size.x <= ui.clip_rect().right() {
                    true => right,
                    false => track.left() - 3.0 - size.x,
                };
                let at = Pos2::new(x, y - size.y / 2.0).round();
                tags.push((Rect::from_min_size(at, size), text.clone()));
            }
        }
        let tagged = |y: f32, h: f32| {
            let on = egui::Rangef::new(y, y + h);
            tags.iter().any(|(r, _)| r.y_range().intersects(on))
        };
        if says {
            let x = track.right() + 4.0;
            let galley = |s: &str, ink| p.layout_no_wrap(s.to_owned(), font.clone(), ink);
            let h = galley("0", weak).size().y;
            let place = |at: f32| carbon::between(at - h / 2.0, track.top(), track.bottom() - h);
            let mut taken: Vec<f32> = Vec::new();
            if let Some([a, b]) = &said {
                // The two of a narrow window move apart, the same way both.
                let (mut ya, mut yb) = (place(slider.at(window[0])), place(slider.at(window[1])));
                if ya - yb < h {
                    let (least, most) = (track.top() + h / 2.0, track.bottom() - 1.5 * h);
                    let middle = carbon::between((ya + yb) / 2.0, least, most);
                    (ya, yb) = (middle + h / 2.0, middle - h / 2.0);
                }
                for (y, text) in [(ya, a), (yb, b)] {
                    if !tagged(y, h) {
                        p.galley(Pos2::new(x, y), galley(text, strong), strong);
                    }
                    taken.push(y);
                }
            }
            for (value, text) in &steps {
                let y = place(slider.at(value / per));
                if taken.iter().all(|other| (other - y).abs() >= h) && !tagged(y, h) {
                    p.galley(Pos2::new(x, y), galley(text, weak), weak);
                    taken.push(y);
                }
            }
        }
        if !unit.is_empty() {
            let at = Pos2::new(track.center().x, track.bottom() + 5.0);
            p.text(at, Align2::CENTER_TOP, unit, carbon::sans(carbon::LABEL), weak);
        }
        self.last.sliders.push(SliderRects {
            path: path.key.clone(),
            track,
            window: slider.window(window),
            says: said,
            mark,
        });
        tags
    }
}

impl MapState {
    /// The slider of a series beside its path: that of the path again, in the colours of what the
    /// series was at along it, beside it the name its plot has, if there is room for it, and
    /// below it what takes the series off the map.
    fn band(
        &mut self,
        ui: &mut Ui,
        app: &mut App,
        (path, band): (&Shown, &Band),
        (track, chip, below): (Rect, Option<Rect>, Rect),
        at: Option<([f64; 2], bool)>,
    ) {
        let t = carbon::of(ui);
        let key = band.key;
        let id = Id::unique(("series slider", key));
        let what = |app: &App| {
            let (name, of) = (app.label(key), app.path_name(&path.key));
            let (name, of) = (name.text(), of.text());
            tr!("map-slider-series", name = name, of = of)
        };
        let Some((slider, window)) = self.slide(ui, app, path, track, id, what) else { return };
        slider.paint_ground(ui);
        // A colour for each pixel of it.
        let track = slider.track;
        let values = band.along(&path.track, Pixels::of(ui).count(track.height()));
        let colours: Vec<Option<Color32>> = values.iter().map(|&v| band.colour(v)).collect();
        let shows = slider.window(window);
        let p = ui.painter();
        let faint = |c: Color32| t.field_01.lerp_to_gamma(c, colourmap::FAINT);
        p.add(egui::Shape::mesh(rows(track, &colours, faint)));
        p.with_clip_rect(shows.intersect(p.clip_rect())).add(egui::Shape::mesh(rows(
            track,
            &colours,
            |c| c,
        )));
        slider.paint_on_colours(ui, window);
        if let Some((of, lasts)) = at.filter(|_| path.track.length() > 0.0) {
            slider.paint_mark(ui, slider.marked(of, lasts), t.text_primary);
        }
        let chip = chip.map(|room| self.chip(ui, app, key, room));
        self.take_off(ui, app, key, below);
        self.last.bands.push(BandRects {
            path: path.key.clone(),
            key,
            track,
            window: shows,
            chip,
            colours: colours.into_iter().flatten().collect(),
            off: below,
        });
    }

    /// What takes a series off the map again, in `rect`.
    fn take_off(&self, ui: &mut Ui, app: &mut App, key: SeriesKey, rect: Rect) {
        let id = Id::unique(("take off map", key));
        let button = carbon::danger_icon_button_at(ui, rect, id, Icon::Close);
        if button.clicked() {
            app.act(Action::TakeOffMap(key));
        }
        let name = app.label(key);
        button.hint(match app.pane.model.contains(key) {
            true => tr!("map-take-off-stays", name = name.text()),
            false => tr!("map-take-off", name = name.text()),
        });
    }

    /// The name of a series beside its slider, as its plot has it and turned to stand, at the
    /// foot of `room`. A click selects the series, and it can be dragged to the plots.
    fn chip(&mut self, ui: &mut Ui, app: &mut App, key: SeriesKey, room: Rect) -> Rect {
        const PAD: f32 = 10.0;
        let t = carbon::of(ui);
        let font = carbon::sans(carbon::LABEL);
        // From its foot up the grip, the dot and the name, each as far from the next as there.
        let before = 6.0 + 12.0 + 4.0 + 8.0 + 6.0;
        let most = (room.height() - before - PAD).max(0.0);
        let name = app.legend(key).fitted(ui.ctx(), &font, most);
        let wide = name.width(ui.ctx(), &font);
        let high = (before + wide.ceil() + PAD).min(room.height());
        let rect = room.with_min_y(room.bottom() - high);
        let response = ui.interact(rect, Id::unique(("map chip", key)), Sense::click_and_drag());
        let selected = app.selection == Selection::Series(key);
        let hot = response.hovered() || response.dragged();
        let (fill, ink) = if selected {
            (t.layer_selected_inverse, t.text_inverse)
        } else {
            (if hot { t.tag_gray.hover } else { t.tag_gray.background }, t.tag_gray.text)
        };
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same((rect.width() / 2.0) as u8), fill);
        let x = rect.center().x;
        let grip = Pos2::new(x, rect.bottom() - 6.0 - 6.0);
        let grip = Rect::from_center_size(grip, Vec2::splat(12.0));
        // Both are turned as the name is: the colours go from the bottom up, as beside it.
        carbon::paint_upright_icon(p, grip, Icon::Draggable, ink.gamma_multiply(0.75));
        if let Some(swatch) = app.map_swatch(key) {
            swatch.upright_dot(p, Pos2::new(x, grip.top() - 4.0 - 4.0), 4.0);
        }
        if most >= 16.0 {
            let galley = ui.fonts_mut(|f| f.layout_job(name.job_on(&font, ink, fill)));
            let at = Pos2::new(x - galley.size().y / 2.0, rect.bottom() - before);
            let name = egui::epaint::TextShape::new(at.round(), galley, ink);
            p.add(name.with_angle(-std::f32::consts::FRAC_PI_2));
        }
        if response.clicked() {
            app.act(Action::Select(Selection::Series(key)));
        }
        if response.drag_started() {
            app.pane.start_drag(Dragged::Series(key), app.legend(key), app.map_swatch(key));
        }
        let mut acts = Vec::new();
        carbon::context_menu(&response).show(|ui| {
            path_menu::of_series(ui, app, key, &mut acts, &mut self.last.menu);
        });
        for act in acts {
            app.act(act);
        }
        let name = app.label(key);
        response.on_hover_cursor(CursorIcon::Grab).hint(match app.pane.model.contains(key) {
            true => tr!("map-chip.hint", name = name.text()),
            false => tr!("map-chip-drag.hint", name = name.text()),
        });
        rect
    }

    /// The button below the slider of a path, and the menu it opens.
    fn settings(&mut self, ui: &mut Ui, app: &mut App, path: &Shown, rect: Rect) {
        let id = path_menu::button_id(&path.key);
        let button = carbon::icon_button_at(ui, rect, id, Icon::Settings);
        let (find, seen) = (&mut self.find, &mut self.last.menu);
        for act in path_menu::show(&button, app, &path.key, path.colour, find, seen) {
            app.act(act);
        }
        button.hint(tr!("map-path-menu.hint", path = app.path_name(&path.key).text()));
        self.last.settings.push((path.key.clone(), rect));
    }
}

/// Mark where the part of each path begins that the plots show, and where it ends, if that is not
/// all of it, and which way it went there: the one empty and the other one filled, beside that
/// part, for nothing of it to be under them. `at` is where a place of a path is at a time.
pub(super) fn paint_ends(
    p: &egui::Painter,
    shown: &[Shown],
    ground: Color32,
    at: impl Fn(&PathKey, [f64; 2], f64) -> Option<Pos2>,
) -> Vec<End> {
    /// Which way it went is seen by where it was so many points on, or nearly so many.
    const ON: f32 = 8.0;
    let mut ends = Vec::new();
    for s in shown {
        let far = s.track.length();
        let [first, last] = s.window.map(|t| s.track.distance_at(t));
        let no_way = far * 1e-6;
        if last - first <= no_way || (first <= no_way && last >= far - no_way) {
            continue;
        }
        let place = |d: f64, stay: Stay| {
            let time = s.track.time_at(d, stay);
            at(&s.key, s.track.at(time)?, time)
        };
        for (start, d) in [(true, first), (false, last)] {
            // It stood there after the one, and before the other.
            let Some(at) = place(d, if start { Stay::Left } else { Stay::Reached }) else {
                continue;
            };
            let way = |part: f64| {
                let on = (last - first) * part;
                let by = if start { d + on } else { d - on };
                let there = place(by, Stay::Reached)?;
                Some(if start { there - at } else { at - there })
            };
            let parts = (0..=14).rev().map(|k| 0.5f64.powi(k));
            let ways: Vec<Vec2> = parts.filter_map(way).collect();
            let way = ways.iter().find(|way| way.length() >= ON).or(ways.last());
            let Some(way) = way.map(|way| way.normalized()).filter(|way| *way != Vec2::ZERO) else {
                continue;
            };
            let mark = at + way * if start { -END } else { END };
            paint_end(p, mark, way, start, s.colour, ground);
            ends.push(End { path: s.key.clone(), start, at, mark, way });
        }
    }
    ends
}

/// What marks an end of the part of a path that the plots show: a disc, empty where that begins
/// and filled where it ends, and on it which way it went. That is Carbon's chevron, as lines: an
/// icon is drawn for one way, and would be blurred turned any other.
fn paint_end(
    p: &egui::Painter,
    at: Pos2,
    way: Vec2,
    start: bool,
    colour: Color32,
    ground: Color32,
) {
    const EDGE: f32 = 1.75;
    /// The least contrast of what is on it, as the web's guidelines have it for what is no text.
    const LEAST: f32 = 3.0;
    p.circle_filled(at, END + bands::CASING, ground);
    p.circle_filled(at, END, colour);
    let ink = if start {
        p.circle_filled(at, END - EDGE, ground);
        colour
    } else if colourmap::contrast(colour, ground) >= LEAST {
        ground
    } else {
        colourmap::on_top_of(colour)
    };
    let to = |along: f32, across: f32| at + way * along + way.rot90() * across;
    let line = vec![to(-1.75, -3.75), to(2.0, 0.0), to(-1.75, 3.75)];
    p.line(line, Stroke::new(1.75, ink));
}

/// How wide the button of a path is, with a name that is so wide.
fn path_width(name: f32) -> f32 {
    4.0 * PATH_PAD + 2.0 * SWATCH + name
}

/// A colour after the other over `rect`, from the bottom up, as `ink` makes them. One that is none
/// leaves what is there.
fn rows(rect: Rect, colours: &[Option<Color32>], ink: impl Fn(Color32) -> Color32) -> egui::Mesh {
    let mut mesh = egui::Mesh::default();
    let high = rect.height() / colours.len().max(1) as f32;
    // One ends where the next begins, to the last digit.
    let edge = |i: usize| rect.bottom() - high * i as f32;
    for (i, colour) in colours.iter().enumerate() {
        let Some(colour) = colour else { continue };
        let row = rect.with_min_y(edge(i + 1)).with_max_y(edge(i));
        mesh.add_colored_rect(row, ink(*colour));
    }
    mesh
}

/// What there is beside a map: how the room for the sliders is shared out.
#[derive(Debug, PartialEq)]
struct Columns {
    /// There is room for what is written beside the sliders of the paths, and for the names beside
    /// those of the series.
    says: bool,
    chips: bool,
    /// Of each path that has room for its slider how many of the series beside it have that.
    of: Vec<usize>,
    width: f32,
}

impl Columns {
    /// For paths with so many series each, in what is `room` wide with the map. The sliders get
    /// what they need to say what they are at, if that leaves the map the most of it; else they are
    /// told by their colour and what they say under the pointer.
    fn of(with: &[usize], room: f32) -> Columns {
        let narrow = pane::TRACK_H + SLIDERS_APART;
        let path = |says: bool| narrow + if says { SAYS_W } else { 0.0 };
        let band = |chips: bool| narrow + if chips { CHIP_W + CHIP_GAP } else { 0.0 };
        let all = |says: bool, chips: bool| -> f32 {
            with.iter().map(|&n| path(says) + n as f32 * band(chips)).sum()
        };
        let (says, chips) = match () {
            () if all(true, true) <= room * 0.4 => (true, true),
            () if all(false, true) <= room * 0.5 => (false, true),
            () => (false, false),
        };
        let (mut of, mut width) = (Vec::new(), 0.0);
        for &n in with {
            let left = room * 0.5 - width - path(says);
            // The first has one however little room there is.
            if left < 0.0 && !of.is_empty() {
                break;
            }
            let there = n.min((left.max(0.0) / band(chips)) as usize);
            width += path(says) + there as f32 * band(chips);
            of.push(there);
            if there < n {
                break;
            }
        }
        if !says && !with.is_empty() && width + TAG_W <= room * 0.5 {
            width += TAG_W;
        }
        Columns { says, chips, of, width }
    }
}

/// The paths of a kind that there are, without what is beside them yet.
pub(super) fn shown(app: &App, kind: Kind) -> Vec<Shown> {
    let offsets = app.file_offsets(app.pane.align_starts);
    let all = [f64::NEG_INFINITY, f64::INFINITY];
    let window = app.pane.x_view.or(app.pane.extent).unwrap_or(all);
    let of_kind = app.geo.shown().iter().filter(|p| p.channels.kind == kind);
    let shown = of_kind.filter_map(|p| {
        let offset = offsets.get(&p.file).copied().unwrap_or(0.0);
        Some(Shown {
            key: p.clone(),
            track: app.geo.track(p)?.clone(),
            colour: app.geo.colour(p, app.dark),
            offset,
            window: window.map(|t| t - offset),
            bands: Vec::new(),
            groups: app.highlights_on_path(p, offset, &offsets),
        })
    });
    shown.collect()
}

/// Where every path is at the time that is pointed at in the plots. That of the plot under the
/// pointer has a ring, if it is one, and is the last, over the others.
fn spots(app: &App, shown: &[Shown]) -> Vec<Spot> {
    let Some(said) = app.pane.last.cursors.first() else { return Vec::new() };
    let item = app.pane.model.item(said.row.item);
    let of = item.map(|item| app.paths_of(&pane::row_members(item, said.row)));
    let own = of.as_deref().and_then(|of| match of {
        [one] => Some(one),
        _ => None,
    });
    let spot = |s: &Shown| {
        let time = said.x - s.offset;
        Some(Spot::new(s, s.track.at(time)?, time, Some(&s.key) == own))
    };
    let mut spots: Vec<Spot> = shown.iter().filter_map(spot).collect();
    spots.sort_by_key(|s| s.ring);
    spots
}

/// A number to as many places as tell it from one `apart` from it.
pub(super) fn about(x: f64, apart: f64) -> String {
    let places = if apart > 0.0 { (-apart.log10()).ceil().clamp(0.0, 9.0) } else { 0.0 };
    i18n::to_decimals(x, places as usize)
}

/// The plots' window once that of a path is moved to the distances `to`: what did not move of it
/// stays. The ends of the path are those of everything, so that nothing there is past an end.
fn times_of(
    track: &Track,
    offset: f64,
    moved: Moved,
    to: [f64; 2],
    [v0, v1]: [f64; 2],
    [e0, e1]: [f64; 2],
) -> [f64; 2] {
    let far = track.length();
    let no_way = far * 1e-9;
    let least = (e1 - e0) * 1e-9;
    let start = |d: f64| match d <= no_way {
        true => e0,
        false => track.time_at(d, Stay::Reached) + offset,
    };
    let end = |d: f64| match d >= far - no_way {
        true => e1,
        false => track.time_at(d, Stay::Left) + offset,
    };
    match moved {
        Moved::Start => [start(to[0]).min(v1 - least), v1],
        Moved::End => [v0, end(to[1]).max(v0 + least)],
        // It stood for as long as the window is: it is as long where it goes.
        Moved::Both if to[1] - to[0] <= no_way => {
            let width = (v1 - v0).min(e1 - e0);
            let at = track.time_at(to[0], Stay::Reached) + offset - width / 2.0;
            // Not as `clamp`: rounded, the end can be a hair before the start.
            let at = at.min(e1 - width).max(e0);
            [at, at + width]
        }
        Moved::Both => [start(to[0]), end(to[1])],
    }
}

impl Map {
    /// What the figure has around the map itself, as far as that is known.
    fn around(&self) -> [f32; 4] {
        self.around.unwrap_or([GUTTERS[0], FEET[0], RIGHT_GUTTER, FEET[1]])
    }

    /// The figure with the paths on it, moved by the pointer first. Its pane.
    fn draw(&mut self, ui: &mut Ui, app: &App, rect: Rect, metres: bool, on: On<'_>) -> Rect {
        let On { shown, spots, bands, snapped } = on;
        let t = carbon::of(ui);
        let around = self.around();
        let view = self.view.get_or_insert_with(|| {
            let mut figure = figure::base_figure();
            // All of these are done here, for both ways at once.
            let _ = figure.set_bool("viewGestures", false);
            figure::view_of(figure).with_label(tr!("map-name"))
        });
        view.strokes = if app.settings.antialias { Strokes::Feathered } else { Strokes::Triangles };
        let paint = Paint {
            dark: app.dark,
            drawing: app.settings.line_mode,
            clock: false,
            ground: t.background,
            pane: t.background,
            crosshair: false,
            decimal: i18n::current().decimal,
        };
        if self.paint != Some(paint) {
            paint.apply(&mut view.figure);
            self.paint = Some(paint);
        }
        let labels = axis_names(metres);
        if self.labels.as_ref() != Some(&labels) {
            let _ = view.figure.set_text("xLabel", &labels[0]);
            let _ = view.figure.set_text("yLabel", &labels[1]);
            self.labels = Some(labels);
        }

        let pane_in = |[left, top, right, bottom]: [f32; 4]| {
            Rect::from_min_max(
                rect.min + Vec2::new(left, top),
                (rect.max - Vec2::new(right, bottom)).max(rect.min + Vec2::new(left, top)),
            )
        };
        let pane = pane_in(around);
        // Another map altogether is shown from its beginning.
        if !shown.is_empty() {
            if !shown.iter().any(|s| self.had.contains(&s.key)) {
                self.place = None;
            }
            self.had = shown.iter().map(|s| s.key.clone()).collect();
        }
        let bounds = bounds(shown).unwrap_or([0.0, 1.0, 0.0, 1.0]);

        let builder = UiBuilder::new().max_rect(rect).id_salt("map");
        let mut child = ui.new_child(builder);
        // What the pointer did to it in this frame, before it is drawn.
        let id = child.next_auto_id();
        let response = ui.ctx().read_response(id).filter(|_| !shown.is_empty());
        let all = Place::of(bounds, pane.size());
        if let Some(only) = self.only.take() {
            let one = shown.iter().find(|s| s.key == only);
            self.place = one.map(|s| Place::of(s.track.bounds(), pane.size()));
        }
        if let Some(response) = &response {
            // As close as numbers go that far from 0, and so far off that the paths are a dot.
            let far = bounds.iter().fold(1e-6f64, |far, d| far.max(d.abs()));
            let most = f64::from(pane.size().min_elem().max(1.0)) / (far * 1e-9);
            let per = [(all.per / 1000.0).min(most), most.max(all.per)];
            for moved in moves(ui, app, response, pane, &mut self.band, Wheel::Zooms) {
                let is = self.place.unwrap_or(all);
                self.place = match moved {
                    Move::By(by) => Some(is.panned(by)),
                    Move::Nearer(factor, from) => Some(is.zoomed(factor, from, per)),
                    Move::Turned(..) => self.place,
                    Move::All => None,
                };
            }
        }
        let place = self.place.unwrap_or(all);
        let sees = place.view(pane.size());

        let good = self.lines.as_ref().is_some_and(|lines| {
            let [x0, x1, y0, y1] = lines.area;
            let there = sees[0] >= x0 && sees[1] <= x1 && sees[2] >= y0 && sees[3] <= y1;
            let as_large = (0.6..=2.0).contains(&(place.per / lines.per));
            there && as_large && lines.of.iter().cloned().eq(shown.iter().map(track_id))
        });
        if !good {
            // Some way around what is shown, so that it can be moved a little without.
            let (w, h) = ((sees[1] - sees[0]) / 2.0, (sees[3] - sees[2]) / 2.0);
            let area = [sees[0] - w, sees[1] + w, sees[2] - h, sees[3] + h];
            let lines = plane_lines(shown, area, place.per);
            let of = shown.iter().map(track_id).collect();
            self.lines = Some(Lines { lines, of, area, per: place.per });
            self.drawn = None;
        }
        let (Some(view), Some(lines)) = (&mut self.view, &self.lines) else { return pane };
        let of =
            shown.iter().map(|s| (s.colour, s.window, s.is_banded(), s.groups.clone())).collect();
        let manner = Manner::of(&app.settings);
        let drawn = (of, t.background, manner.on_top);
        if self.drawn.as_ref() != Some(&drawn) {
            draw_lines(&mut view.figure, shown, &lines.lines, t, (1.0, manner.on_top));
            self.drawn = Some(drawn);
        }
        let _ = view.figure.set_view(sees[0], sees[1], sees[2], sees[3]);
        let across = [([sees[0], sees[1]], false)];
        self.room.make(ui.ctx(), &mut view.figure, &across, false);
        let response = view.show(&mut child);
        if let Some(scene) = view.last_scene() {
            let a = &scene.area;
            let is = [
                a.x as f32,
                a.y as f32,
                (scene.width - a.x - a.width) as f32,
                rect.height() - (a.y + a.height) as f32,
            ];
            if is.iter().zip(around).any(|(is, was)| (is - was).abs() > 0.25) {
                // The room it has was reckoned from what it had around it before.
                self.around = Some(is);
                ui.ctx().request_repaint();
            }
        }
        let pane = pane_in(self.around.unwrap_or(around));
        if let Some((from, to)) = self.band.zip(response.interact_pointer_pos()) {
            paint_band(app, ui, pane, from, to);
        }
        let under = response.hover_pos().filter(|&at| pane.contains(at) && !snapped);
        let under = under.map(|at| {
            let part = (at - pane.min) / pane.size();
            let x = sees[0] + (sees[1] - sees[0]) * f64::from(part.x);
            [x, sees[3] - (sees[3] - sees[2]) * f64::from(part.y)]
        });
        let p = ui.painter().with_clip_rect(pane.intersect(ui.clip_rect()));
        let on_screen = |[x, y]: [f64; 2]| {
            let across = (x - sees[0]) / (sees[1] - sees[0]) * f64::from(pane.width());
            let up = (y - sees[2]) / (sees[3] - sees[2]) * f64::from(pane.height());
            pane.left_bottom() + Vec2::new(across as f32, -up as f32)
        };
        let (per, road) = (place.per, road(shown, metres));
        bands.make(shown, sees, per, |_, _| 0.25 / per, |_, _| [per; 2], |_| [road; 2], |at| at);
        let ground = Ground::on_screen(t, None, manner);
        let of: Vec<&Arc<Line>> = lines.lines.iter().collect();
        if !bands.paint(&p, shown, &ground, on_screen, |at| at) {
            Bands::paint_lines(&p, (shown, &of), &ground, on_screen, |at| at);
        }
        highlights::paint_stretches(&p, shown, &of, bands, &ground, on_screen, |at| at);
        self.told = Told::paint(&p, t, pane, spots, under, |[x, y]| {
            let [x, y] = [x, y].map(|v| about(v, 1.0 / place.per));
            let unit = if metres { " m" } else { "" };
            format!("X {x}{unit}, Y {y}{unit}")
        });
        pane
    }
}

/// The mouse on a map, as on a plot: the left button moves it, the wheel zooms it, the right
/// button zooms to what it is dragged over, and a double click shows everything. Two fingers
/// spread on a touchpad zoom it too. What else the wheel does is said by `wheel`, the key for
/// that in Options ▸ Controls. `from` is where a drag with the right button began.
pub(super) fn moves(
    ui: &Ui,
    app: &App,
    response: &egui::Response,
    pane: Rect,
    from: &mut Option<Pos2>,
    wheel: Wheel,
) -> Vec<Move> {
    let controls = &app.settings.controls;
    let axes = controls.axes(ui.input(|i| i.modifiers));
    let mut out = Vec::new();
    if response.dragged_by(PointerButton::Primary) {
        // It is no drag before it is some points long: those are not lost, or what was taken
        // hold of would not be under the pointer.
        let by = match response.drag_started_by(PointerButton::Primary) {
            true => response.total_drag_delta().unwrap_or_default(),
            false => response.drag_delta(),
        };
        let by = axes.confine(Pos2::ZERO, by.to_pos2());
        if by != Pos2::ZERO {
            out.push(Move::By(by.to_vec2()));
        }
    }
    let over = match wheel {
        // What it is over has things on it that have the pointer for themselves.
        Wheel::Turns => Some(pane.center()),
        Wheel::Zooms | Wheel::TurnsWithKey => response.hover_pos().filter(|_| response.hovered()),
    };
    if let Some(p) = over {
        let turning = |e: &egui::Event| match (e, wheel) {
            (egui::Event::MouseWheel { .. }, Wheel::Turns) => true,
            (egui::Event::MouseWheel { modifiers, .. }, Wheel::TurnsWithKey) => {
                controls.rotates(*modifiers)
            }
            _ => false,
        };
        let [notches, turned] = ui.input(|i| {
            [false, true].map(|with| {
                let those = i.events.iter().filter(|e| turning(e) == with);
                controls.turned(those.map(controls::notches).sum())
            })
        });
        if turned.abs() > 0.01 {
            out.push(Move::Turned(f64::from(turned) * TURN_NOTCH, p - pane.center()));
        }
        let spread = ui.input(|i| {
            let spread = i.events.iter().map(|e| match e {
                egui::Event::Zoom(factor) => f64::from(*factor),
                _ => 1.0,
            });
            spread.product::<f64>()
        });
        let turned = if notches.abs() > 0.01 { NOTCH.powf(f64::from(notches)) } else { 1.0 };
        let factor = turned * spread;
        if factor != 1.0 && factor.is_finite() && factor > 0.0 {
            out.push(Move::Nearer(factor, p - pane.center()));
        }
    }
    if response.drag_started_by(PointerButton::Secondary) {
        *from = ui.input(|i| i.pointer.press_origin());
    }
    if response.drag_stopped_by(PointerButton::Secondary) {
        let to = response.interact_pointer_pos();
        if let Some((from, to)) = from.take().zip(to) {
            let band = band(app, ui, pane, from, to);
            let pulled = to - from;
            // As a plot has it, a band of next to nothing is none.
            let wide = !axes.x() || pulled.x.abs() >= 4.0;
            let high = !axes.y() || pulled.y.abs() >= 4.0;
            if wide && high {
                let (across, up) = (pane.width() / band.width(), pane.height() / band.height());
                // Along one axis it is all of the other that is dragged over.
                let factor = match axes {
                    controls::Axes::X => across,
                    controls::Axes::Y => up,
                    controls::Axes::Both => across.min(up),
                };
                out.push(Move::By(pane.center() - band.center()));
                out.push(Move::Nearer(f64::from(factor), Vec2::ZERO));
            }
        }
    }
    if response.double_clicked_by(PointerButton::Primary) {
        out.push(Move::All);
    }
    out
}

/// What the axes of the map of x and y are named.
pub(super) fn axis_names(metres: bool) -> [String; 2] {
    let unit = if metres { " [m]" } else { "" };
    Kind::Plane.axes().map(|axis| format!("{axis}{unit}"))
}

/// What a drag from one point to another is over, in `pane`: all of it along an axis that it
/// does not zoom.
fn band(app: &App, ui: &Ui, pane: Rect, from: Pos2, to: Pos2) -> Rect {
    let axes = app.settings.controls.axes(ui.input(|i| i.modifiers));
    let mut band = Rect::from_two_pos(pane.clamp(from), pane.clamp(to));
    if !axes.x() {
        band = Rect::from_x_y_ranges(pane.x_range(), band.y_range());
    }
    if !axes.y() {
        band = Rect::from_x_y_ranges(band.x_range(), pane.y_range());
    }
    band
}

/// Tells a path from what it was before it was made anew.
pub(super) fn track_id(s: &Shown) -> Same<Track> {
    Same::of(&s.track)
}

/// The range of x and of y all paths are in, `[x0, x1, y0, y1]`.
pub(super) fn bounds(shown: &[Shown]) -> Option<[f64; 4]> {
    shown
        .iter()
        .map(|s| s.track.bounds())
        .reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].max(b[3])])
}

/// How wide a road is at the most, on a plane that is in metres or in nobody says what.
pub(super) fn road(shown: &[Shown], metres: bool) -> f64 {
    let [x0, x1, y0, y1] = bounds(shown).unwrap_or_default();
    let far = (x1 - x0).max(y1 - y0);
    if metres || far <= 0.0 {
        ROAD
    } else {
        far * PART
    }
}

/// What a drag with the right button is over.
pub(super) fn paint_band(app: &App, ui: &Ui, pane: Rect, from: Pos2, to: Pos2) {
    let t = carbon::of(ui);
    let p = ui.painter().with_clip_rect(pane.intersect(ui.clip_rect()));
    let fill = t.interactive.gamma_multiply(figure::SELECTS);
    let edge = Stroke::new(1.0, t.interactive);
    p.rect(band(app, ui, pane, from, to), CornerRadius::ZERO, fill, edge, StrokeKind::Inside);
}

/// The line of a path where the plots do not show it, on a ground, and so many times as wide as on
/// the screen.
pub(super) fn faint(s: &Shown, ground: Color32, wider: f32) -> Stroke {
    Stroke::new(FAINT_W * wider, ground.lerp_to_gamma(s.colour, FAINT))
}

/// The lines of the paths as far as they are in `area`, on a plane where a metre is `per` points.
pub(super) fn plane_lines(shown: &[Shown], area: [f64; 4], per: f64) -> Vec<Arc<Line>> {
    let map = OnMap { scale: [per; 2], place: |at| at };
    shown.iter().map(|s| Arc::new(Line::new(&s.track, area, 0.25 / per, &map))).collect()
}

/// Those lines on a figure, so many times as wide as on the screen: what the plots do not show of
/// them, faint, and over that what they show; or if that is not to be on top, each path in the
/// order it was driven. Not those of paths with series beside them, which are
/// painted with these, nor what is highlighted, which is over all of that.
pub(super) fn draw_lines(
    figure: &mut Figure,
    shown: &[Shown],
    lines: &[Arc<Line>],
    t: &carbon::Tokens,
    (wider, on_top): (f32, bool),
) {
    let _ = figure.clear();
    let mut add = |line: &[[f64; 2]], stroke: Stroke| {
        let (x, y): (Vec<f64>, Vec<f64>) = line.iter().map(|[x, y]| (*x, *y)).unzip();
        if x.is_empty() {
            return;
        }
        if let Ok(line) = figure.add_path(&x, &y, "") {
            let _ = figure.set_line_colour(line, Some(figure::rgba(stroke.color, 1.0)));
            let _ = figure.set_line_number(line, "width", f64::from(stroke.width));
        }
    };
    let alone: Vec<_> = shown.iter().zip(lines).filter(|(s, _)| !s.is_banded()).collect();
    for (n, part) in Part::order(alone.len(), on_top) {
        let (s, line) = alone[n];
        let stroke = match part {
            Part::Shown => Stroke::new(BRIGHT_W * wider, s.colour),
            _ => faint(s, t.background, wider),
        };
        let Some(times) = part.times(s) else { continue };
        add(&line.between(times, |t| s.track.at(t)), stroke);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNIT: [f64; 2] = [1.0, 1.0];

    /// 10 s to the east at 1 m/s, 10 s there, and 10 s more on at 2 m/s.
    fn drive() -> Track {
        let x = |t: f64| match t {
            t if t <= 10.0 => t,
            t if t <= 20.0 => 10.0,
            t => 10.0 + 2.0 * (t - 20.0),
        };
        Track::new((0..=30).map(|t| (f64::from(t), x(f64::from(t)), 0.0)), |_| UNIT).unwrap()
    }

    #[test]
    fn the_colours_of_a_slider_are_on_it_and_nowhere_else() {
        let track = Rect::from_min_max(Pos2::new(10.0, 20.0), Pos2::new(32.0, 120.0));
        let colours: Vec<_> = (0..100).map(|i| Some(Color32::from_gray(i))).collect();
        let mesh = rows(track, &colours, |c| c);
        assert_eq!(mesh.calc_bounds(), track);
        // The first is at its foot.
        let low = mesh.vertices.iter().max_by(|a, b| a.pos.y.total_cmp(&b.pos.y)).unwrap();
        assert_eq!(low.color, Color32::from_gray(0));
    }

    #[test]
    fn the_room_is_shared_and_neither_gets_too_little() {
        let full = Rect::from_min_size(Pos2::ZERO, Vec2::new(500.0, 1009.0));
        let [map, band, plots] = split(full, 0.5);
        assert_eq!((map.height(), band.height(), plots.height()), (500.0, 9.0, 500.0));
        assert_eq!(split(full, 0.01)[0].height(), LEAST);
        assert_eq!(split(full, 0.99)[2].height(), LEAST);
        assert_eq!(split(full, f32::NAN)[0].height(), 550.0);
        let low = split(full.with_max_y(109.0), 0.9);
        assert_eq!((low[0].height(), low[2].height()), (50.0, 50.0));
        assert!(split(full.with_max_y(3.0), 0.5)[0].height() == 0.0);
    }

    #[test]
    fn the_sliders_have_what_room_there_is() {
        let of = |with: &[usize], room| Columns::of(with, room);
        assert_eq!(
            of(&[0, 0], 800.0),
            Columns { says: true, chips: true, of: vec![0, 0], width: 156.0 }
        );
        let two = of(&[2], 800.0);
        assert_eq!((two.says, two.chips, &two.of[..], two.width), (true, true, &[2][..], 190.0));
        // First what the sliders say goes, then the names, and then what has no room.
        let of = |room| {
            let is = of(&[2, 1], room);
            (is.says, is.chips, is.of)
        };
        assert_eq!(of(900.0), (true, true, vec![2, 1]));
        assert_eq!(of(500.0), (false, true, vec![2, 1]));
        assert_eq!(of(320.0), (false, false, vec![2, 1]));
        assert_eq!(of(280.0), (false, false, vec![2, 0]));
        assert_eq!(of(220.0), (false, false, vec![2]));
        assert_eq!(of(140.0), (false, false, vec![1]));
        assert_eq!(of(10.0), (false, false, vec![0]));
    }

    #[test]
    fn a_map_is_as_long_one_way_as_the_other() {
        let pane = Vec2::new(400.0, 200.0);
        let place = Place::of([0.0, 10.0, 0.0, 10.0], pane);
        let [x0, x1, y0, y1] = place.view(pane);
        assert!(x0 < 0.0 && x1 > 10.0 && y0 < 0.0 && y1 > 10.0);
        // Points a metre, across and up.
        let (across, up) = (400.0 / (x1 - x0), 200.0 / (y1 - y0));
        assert!((across - up).abs() < 1e-9 && (up - place.per).abs() < 1e-9);
        // Where it stood still there is a view of it as well.
        let still = Place::of([5.0, 5.0, 7.0, 7.0], pane).view(pane);
        assert!(still[0] < 5.0 && still[1] > 5.0 && still.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn what_is_under_the_pointer_stays_there_when_it_is_zoomed() {
        let pane = Vec2::new(400.0, 200.0);
        let place = Place { middle: [3.0, 4.0], per: 10.0 };
        let from = Vec2::new(100.0, -50.0);
        let at = |p: &Place| {
            let [x0, x1, y0, y1] = p.view(pane);
            let (x, y) = (0.5 + f64::from(from.x / pane.x), 0.5 - f64::from(from.y / pane.y));
            [x0 + (x1 - x0) * x, y0 + (y1 - y0) * y]
        };
        let zoomed = place.zoomed(1.25, from, [0.0, 1e9]);
        assert_eq!(zoomed.per, 12.5);
        for (a, b) in at(&place).iter().zip(at(&zoomed)) {
            assert!((a - b).abs() < 1e-12, "{a} {b}");
        }
        assert_eq!(place.zoomed(100.0, from, [1.0, 20.0]).per, 20.0);
        // Moved to the right, what is in the middle is what was left of it.
        let moved = place.panned(Vec2::new(10.0, 10.0));
        assert_eq!(moved.middle, [2.0, 5.0]);
    }

    #[test]
    fn the_edges_of_a_stay_are_when_it_began_and_when_it_ended() {
        let t = drive();
        assert_eq!(t.length(), 30.0);
        let of = |moved, to, view| times_of(&t, 0.0, moved, to, view, [-5.0, 40.0]);
        assert_eq!(of(Moved::Start, [10.0, 30.0], [0.0, 25.0]), [10.0, 25.0]);
        assert_eq!(of(Moved::End, [0.0, 10.0], [5.0, 25.0]), [5.0, 20.0]);
        // Only the edge that was moved is at another time.
        assert_eq!(of(Moved::Start, [4.0, 10.0], [0.0, 13.0]), [4.0, 13.0]);
        assert_eq!(of(Moved::Both, [4.0, 20.0], [0.0, 13.0]), [4.0, 25.0]);
        // The ends of the path are those of all there is.
        assert_eq!(of(Moved::Both, [0.0, 30.0], [3.0, 4.0]), [-5.0, 40.0]);
        assert_eq!(of(Moved::Start, [0.0, 20.0], [3.0, 25.0]), [-5.0, 25.0]);
        // An edge does not go past the other.
        let [a, b] = of(Moved::Start, [20.0, 20.0], [0.0, 12.0]);
        assert!(a < b && b == 12.0);
    }

    #[test]
    fn a_window_in_a_stay_is_as_long_where_it_goes() {
        let t = drive();
        let of = |to, view| times_of(&t, 100.0, Moved::Both, to, view, [100.0, 130.0]);
        assert_eq!(of([5.0, 5.0], [112.0, 116.0]), [103.0, 107.0]);
        assert_eq!(of([0.0, 0.0], [112.0, 116.0]), [100.0, 104.0]);
        assert_eq!(of([30.0, 30.0], [112.0, 116.0]), [126.0, 130.0]);
    }

    #[test]
    fn distances_have_the_places_that_tell_them_apart() {
        assert_eq!(about(1133.472, 2.2), "1133");
        assert_eq!(about(16.5529, 0.03), "16.55");
        assert_eq!(about(0.0, 0.0), "0");
    }
}
