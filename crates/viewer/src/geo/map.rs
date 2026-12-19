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
use tsmodel::{Stay, Track};

use super::earth::Earth;
use super::{dialog, length_unit, Kind, PathKey, PathState};
use crate::app::App;
use crate::carbon::{self, Hint, Icon};
use crate::controls;
use crate::pane::{self, Paint};
use crate::slider::{Hold, Moved, Slider};

/// How much of the height the map has, until it is dragged.
pub const SHARE: f32 = 0.55;
/// Neither the map nor the plots are lower than this, if there is room for both.
const LEAST: f32 = 200.0;
/// The band between them.
const DIVIDER: f32 = 9.0;
/// Between the line under the head and what is below it.
const GAP: f32 = 4.0;
/// The tabs of the two maps.
const TABS_W: f32 = 72.0;
const TAB_H: f32 = 32.0;
/// The dialog beside the map, and where there is no map.
const DIALOG_W: f32 = 300.0;
const DIALOG_ALONE_W: f32 = 380.0;
/// What is written beside a slider, and what is between two of them.
const SAYS_W: f32 = 48.0;
const SLIDERS_APART: f32 = 8.0;
/// The line of a path where the plots do not show it, and where they do.
const FAINT_W: f64 = 2.0;
const BRIGHT_W: f64 = 3.5;
/// How much of its colour a path keeps where the plots do not show it.
const FAINT: f32 = 0.45;
/// The mark at the time that is pointed at, and the ring around that of the plot it is in.
const MARK: f32 = 5.0;
const RING: f32 = 9.0;
/// What one notch of the wheel zooms a map by, as plotcore does a plot.
const NOTCH: f64 = 1.25;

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
    hold: Option<(PathKey, Hold)>,
    /// What numbers the distances.
    ruler: Option<Figure>,
    /// Where it drew everything last frame, for the tests.
    pub last: Geometry,
}

impl MapState {
    /// Show all of every path again.
    pub fn fit(&mut self) {
        self.earth.fit();
        self.plane.place = None;
    }

    /// The range of x and of y a map shows, `[x0, x1, y0, y1]`.
    pub fn view(&self, kind: Kind) -> Option<[f64; 4]> {
        match kind {
            Kind::LatLon => Some(self.earth.view()?.bounds()),
            Kind::Plane => Some(self.plane.view.as_ref()?.figure.view()),
        }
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

/// Where the map drew what there is on it.
#[derive(Clone, Debug, Default)]
pub struct Geometry {
    pub kind: Option<Kind>,
    /// The tabs, if there are both maps.
    pub tabs: Vec<(Kind, Rect)>,
    pub fit: Option<Rect>,
    pub legend: Vec<(PathKey, Rect)>,
    /// The figure, and the pane in it that the paths are in.
    pub figure: Option<Rect>,
    pub pane: Option<Rect>,
    pub sliders: Vec<SliderRects>,
    /// The mark of each path at the time that is pointed at, and whether it has a ring.
    pub marks: Vec<(PathKey, Pos2, bool)>,
    /// On the map of the Earth: what says how long something is, and the place under the
    /// pointer, as it is written.
    pub scale: Option<(Rect, basemap::ScaleBar)>,
    pub says: Option<String>,
    /// There too: the lists of what can be under the paths; what there is of the map that is, and
    /// in what colours if it has none of its own; whether there is more to come; whom it names,
    /// and why there is nothing of it; and what is written on it, and where.
    pub lists: super::maps::Lists,
    pub sight: Option<basemap::Sight>,
    pub theme: Option<egui::Theme>,
    pub loading: bool,
    pub credit: Option<String>,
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
}

/// What the map of x and y shows: what is in the middle of it, and how many points a metre is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    middle: [f64; 2],
    per: f64,
}

impl Place {
    /// All of `bounds`, and a little around it, in a pane this large.
    fn of([x0, x1, y0, y1]: [f64; 4], pane: Vec2) -> Place {
        let room = |points: f32, length: f64| f64::from(points.max(1.0)) * 0.9 / length;
        let per = room(pane.x, x1 - x0).min(room(pane.y, y1 - y0));
        // Where it only ever stood, some metres around that.
        let per = if per.is_finite() { per } else { f64::from(pane.min_elem().max(1.0)) / 20.0 };
        Place { middle: [(x0 + x1) / 2.0, (y0 + y1) / 2.0], per }
    }

    /// The range of x and of y it is in a pane this large.
    fn view(&self, pane: Vec2) -> [f64; 4] {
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
    /// Everything is to be seen again.
    All,
}

/// A path as it goes on a map.
pub(super) struct Shown {
    pub key: PathKey,
    pub track: Arc<Track>,
    pub colour: Color32,
    /// What a time of its file is moved by on the plots' axis.
    pub offset: f64,
}

/// What the lines of a map were made of: they are made again once that differs, or they are too
/// coarse for what is shown, or not there where that is.
#[derive(PartialEq)]
pub(super) struct Lines {
    /// The path, by where it is in memory, its colour, and the window of its times.
    of: Vec<(usize, Color32, [f64; 2])>,
    ground: Color32,
}

impl Lines {
    pub fn of(app: &App, shown: &[Shown], ground: Color32) -> Lines {
        Lines {
            of: shown.iter().map(|s| (track_id(s), s.colour, window(app, s))).collect(),
            ground,
        }
    }
}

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
    lines: Option<(Lines, [f64; 4], f64)>,
    labels: Option<[String; 2]>,
    /// The numbers of the x axis, where those plotcore would write run into one another.
    numbers: Vec<(f64, String)>,
    /// Where a drag with the right button began.
    band: Option<Pos2>,
    /// The paths that were on it.
    had: Vec<PathKey>,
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
    response
        .on_hover_cursor(CursorIcon::ResizeVertical)
        .hint("Drag to give the map or the plots more room; double click: as it was");
}

impl MapState {
    fn frame(&mut self, ui: &mut Ui, app: &mut App, room: Rect) {
        let t = carbon::of(ui);
        let head = room.with_max_y(room.top() + carbon::HEAD_H);
        let head = head.expand2(Vec2::new(pane::MARGIN, 0.0));
        carbon::head_line(ui, head);
        let body = room.with_min_y(head.bottom() + GAP);
        let nothing = app.pane.model.plotted().next().is_none();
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
                let says = "Plot a time series to see where it was recorded";
                let font = carbon::sans(16.0);
                let ink = t.text_secondary;
                ui.painter().text(body.center(), Align2::CENTER_CENTER, says, font, ink);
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
        let offsets = app.file_offsets(app.pane.align_starts);
        let shown: Vec<Shown> = app
            .geo
            .shown()
            .iter()
            .filter(|p| p.channels.kind == kind)
            .filter_map(|p| {
                Some(Shown {
                    key: p.clone(),
                    track: app.geo.track(p)?.clone(),
                    colour: app.geo.colour(p, app.dark),
                    offset: offsets.get(&p.file).copied().unwrap_or(0.0),
                })
            })
            .collect();
        // The sliders get what they need to say what they are at, if that leaves the map the
        // most of it; else they are told by their colour and what they say under the pointer.
        let n = shown.len() as f32;
        let narrow = pane::TRACK_H + SLIDERS_APART;
        let wide = narrow + SAYS_W;
        let says = n * wide <= rest.width() * 0.4;
        let each = if says { wide } else { narrow };
        let most = ((rest.width() * 0.5 / each) as usize).max(1);
        let column = each * n.min(most as f32);
        let figure = rest.with_max_x((rest.right() - column).max(rest.left()));
        if figure.width() < 40.0 || figure.height() < 40.0 {
            return;
        }
        let metres = shown.iter().all(|s| app.geo.in_metres(&s.key));
        let pane = match kind {
            Kind::LatLon => {
                app.maps.show(ui.ctx(), app.settings.map);
                let mut open = app.maps.open.take();
                let theme = app.settings.map_colours.theme(app.dark);
                let layer = open.as_mut().map(|(_, layer)| (layer, theme));
                let pane = self.earth.draw(ui, app, layer, figure, &shown);
                let vector = self.last.lists.colour.is_some();
                self.last.theme = open.as_ref().filter(|_| vector).map(|_| theme);
                self.last.loading = open.as_ref().is_some_and(|(_, layer)| layer.loading());
                app.maps.open = open;
                pane
            }
            Kind::Plane => self.plane.draw(ui, app, figure, metres, &shown),
        };
        if kind == Kind::LatLon {
            self.last.scale = self.earth.scale;
            self.last.says = self.earth.says.clone();
            self.last.sight = self.earth.sight;
            self.last.credit = self.earth.credit.clone();
            self.last.note = self.earth.note.clone();
            self.last.names = self.earth.names.clone();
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
        self.marks(ui, app, pane, kind, &shown);
        for (i, path) in shown.iter().take(most).enumerate() {
            let x = figure.right() + each * i as f32;
            let track = Rect::from_min_max(
                Pos2::new(x, pane.top()),
                Pos2::new(x + pane::TRACK_H, pane.bottom()),
            );
            self.slider(ui, app, path, track, says);
        }
        if shown.len() > most {
            let more: Vec<_> = shown[most..].iter().map(|s| app.path_name(&s.key)).collect();
            let at = Pos2::new(rest.right(), rest.top());
            let font = carbon::sans(carbon::LABEL);
            let says = format!("+{}", more.len());
            let r = ui.painter().text(at, Align2::RIGHT_TOP, says, font, t.text_secondary);
            let names = crate::names::Name::list(&more, 20);
            ui.interact(r, Id::unique("more sliders"), Sense::hover())
                .hint(format!("There is no room for the sliders of {}", names.text()));
        }
    }

    /// The line over the map: what shows all of it, what its colours are, and what is under it.
    fn head(&mut self, ui: &mut Ui, app: &mut App, bar: Rect, kind: Option<Kind>) {
        const FIT: &str = "Fit";
        let size = Vec2::new(carbon::tool_width(ui, FIT), bar.height());
        let rect = Rect::from_min_size(bar.min, size);
        let id = Id::unique("fit map");
        let any = kind.is_some();
        let fit = carbon::tool_button(ui, rect, id, Icon::FitToScreen, Some(FIT), any);
        self.last.fit = Some(rect);
        if any && fit.clicked() {
            self.fit();
        }
        fit.hint("Show all of every path, as a double click on the map does");
        let mut end = bar.right() - pane::MARGIN;
        if kind == Some(Kind::LatLon) {
            let lists = super::maps::switcher(ui, app, bar);
            end = lists.colour.or(lists.map).map_or(end, |list| list.left() - 8.0);
            self.last.lists = lists;
        }
        let of_kind = |p: &&PathKey| Some(p.channels.kind) == kind;
        let paths: Vec<&PathKey> = app.geo.shown().iter().filter(of_kind).collect();
        if paths.is_empty() {
            return;
        }
        let t = carbon::of(ui);
        const SWATCH: f32 = 16.0;
        const APART: f32 = 16.0;
        let font = carbon::sans(carbon::LABEL);
        let mut x = rect.right() + APART;
        let room = end - x;
        let names: Vec<_> = paths.iter().map(|p| app.path_name(p)).collect();
        let widths: Vec<f32> = names.iter().map(|n| n.width(ui.ctx(), &font)).collect();
        let around = SWATCH + 6.0 + APART;
        // All as they are, or each as much as there is for one.
        let even = (room / paths.len() as f32 - around).max(0.0);
        let fits = widths.iter().map(|w| w + around).sum::<f32>() <= room;
        for ((path, name), width) in paths.into_iter().zip(names).zip(widths) {
            let width = if fits { width } else { width.min(even) };
            let y = bar.center().y;
            let line = [Pos2::new(x, y), Pos2::new(x + SWATCH, y)];
            let colour = app.geo.colour(path, app.dark);
            ui.painter().line_segment(line, Stroke::new(BRIGHT_W as f32, colour));
            if width >= 16.0 {
                let shown = name.fitted(ui.ctx(), &font, width);
                let galley = ui.fonts_mut(|f| f.layout_job(shown.job(&font, t.text_secondary)));
                let at = Pos2::new(x + SWATCH + 6.0, y - galley.size().y / 2.0);
                ui.painter().galley(at, galley, t.text_secondary);
            }
            let rect = Rect::from_min_size(
                Pos2::new(x, bar.top()),
                Vec2::new(SWATCH + 6.0 + width, bar.height()),
            );
            x = rect.right() + APART;
            let [cx, cy] = path.channels.kind.axes();
            let says = |ids| app.channel_names(path.file, ids).text().to_owned();
            let mut hint = format!(
                "{}\n{cy}: {}\n{cx}: {}",
                name.text(),
                says(&path.channels.y),
                says(&path.channels.x)
            );
            if let Some(track) = app.geo.track(path) {
                let long = super::distance(track.length(), app.geo.in_metres(path));
                hint.push_str(&format!("\n{long} long, {} positions", track.len()));
            }
            hint.push_str("\nClick to show it alone");
            let id = Id::unique(("path", path.file, path.channels.clone()));
            let response = ui.interact(rect, id, Sense::click());
            if response.clicked() {
                // It may be a dot among paths that are far from one another.
                let only = match path.channels.kind {
                    Kind::LatLon => &mut self.earth.only,
                    Kind::Plane => &mut self.plane.only,
                };
                *only = Some(path.clone());
                ui.ctx().request_repaint();
            }
            response.on_hover_cursor(CursorIcon::PointingHand).hint(hint);
            self.last.legend.push((path.clone(), rect));
        }
    }

    /// The tabs of the maps, one over the other: where something was on the Earth and how far it
    /// was from somewhere are not on one.
    fn tabs(&mut self, ui: &mut Ui, room: Rect, kinds: &[Kind], open: Kind) {
        let t = carbon::of(ui);
        for (i, &kind) in kinds.iter().enumerate() {
            let top = room.top() + TAB_H * i as f32;
            let size = Vec2::new(room.width(), TAB_H);
            let rect = Rect::from_min_size(Pos2::new(room.left(), top), size);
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
            let at = Pos2::new(rect.left() + 12.0, rect.center().y);
            p.text(at, Align2::LEFT_CENTER, kind.label(), font, ink);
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
                Kind::LatLon => "The paths given by a latitude and a longitude",
                Kind::Plane => "The paths given by an x and a y",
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

    /// Where every path is at the time that is pointed at in the plots. That of the plot under
    /// the pointer has a ring, if it is one.
    fn marks(&mut self, ui: &Ui, app: &App, pane: Rect, kind: Kind, shown: &[Shown]) {
        let Some(said) = app.pane.last.cursors.first() else { return };
        let item = app.pane.model.item(said.row.item);
        let of = item.map(|item| app.paths_of(&pane::row_members(item, said.row)));
        let own = of.as_deref().and_then(|of| match of {
            [one] => Some(one),
            _ => None,
        });
        let t = carbon::of(ui);
        let p = ui.painter().with_clip_rect(pane.intersect(ui.clip_rect()));
        let mut marks: Vec<(&Shown, Pos2)> = shown
            .iter()
            .filter_map(|s| Some((s, self.at(kind, pane, s.track.at(said.x - s.offset)?)?)))
            .collect();
        // Its own over the others.
        marks.sort_by_key(|(s, _)| Some(&s.key) == own);
        for (s, at) in marks {
            let ring = Some(&s.key) == own;
            if ring {
                p.circle(at, RING, t.background, Stroke::new(2.0, t.text_primary));
            }
            p.circle(at, MARK + 1.5, t.background, Stroke::NONE);
            p.circle_filled(at, MARK, s.colour);
            self.last.marks.push((s.key.clone(), at, ring));
        }
    }

    /// How far along a path the plots' window is, and what moves that.
    fn slider(&mut self, ui: &mut Ui, app: &mut App, path: &Shown, track: Rect, says: bool) {
        let t = carbon::of(ui);
        let Some(whole) = app.pane.extent else { return };
        let view = app.pane.x_view.unwrap_or(whole);
        let far = path.track.length();
        // Where it never moved there is nothing to slide along.
        let stood = far <= 0.0;
        let slider = Slider { track, upright: true, whole: [0.0, if stood { 1.0 } else { far }] };
        let along = |t: f64| path.track.distance_at(t - path.offset);
        let window = if stood { slider.whole } else { view.map(along) };
        let mut window = window;
        let id = Id::unique(("path slider", path.key.file, path.key.channels.clone()));
        let metres = app.geo.in_metres(&path.key);
        let name = app.path_name(&path.key);
        if stood {
            ui.interact(track, id, Sense::hover()).hint(format!("{}: it never moved", name.text()));
        } else {
            let mut hold = match &self.hold {
                Some((of, hold)) if *of == path.key => Some(*hold),
                _ => None,
            };
            let held = hold.is_some();
            let controls = app.settings.controls;
            let (response, moved) = slider.interact(ui, id, window, &mut hold, &controls);
            if hold.is_some() {
                self.hold = hold.map(|hold| (path.key.clone(), hold));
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
            response.hint(format!(
                "How far along the path of {} the part the plots show is.\n\
                 Drag the window to move it, its edges to resize it, the wheel to zoom; double \
                 click: everything",
                name.text()
            ));
        }
        slider.paint_ground(ui);
        let (unit, per) = if metres { length_unit(far) } else { ("", 1.0) };
        let ruler = self.ruler.get_or_insert_with(pane::base_figure);
        let height = f64::from(track.height());
        let steps = if stood {
            vec![(0.0, "0".to_owned())]
        } else {
            ruler.ticks_between(Axis::Y, 0.0, far * per, height).unwrap_or_default()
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
        if says {
            let x = track.right() + 4.0;
            let galley = |s: &str, ink| p.layout_no_wrap(s.to_owned(), font.clone(), ink);
            let h = galley("0", weak).size().y;
            let place = |at: f32| (at - h / 2.0).clamp(track.top(), track.bottom() - h);
            let mut taken: Vec<f32> = Vec::new();
            if let Some([a, b]) = &said {
                // The two of a narrow window move apart, the same way both.
                let (mut ya, mut yb) = (place(slider.at(window[0])), place(slider.at(window[1])));
                if ya - yb < h {
                    let middle =
                        ((ya + yb) / 2.0).clamp(track.top() + h / 2.0, track.bottom() - 1.5 * h);
                    (ya, yb) = (middle + h / 2.0, middle - h / 2.0);
                }
                for (y, text) in [(ya, a), (yb, b)] {
                    p.galley(Pos2::new(x, y), galley(text, strong), strong);
                    taken.push(y);
                }
            }
            for (value, text) in &steps {
                let y = place(slider.at(value / per));
                if taken.iter().all(|other| (other - y).abs() >= h) {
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
        });
    }
}

/// A number to as many places as tell it from one `apart` from it.
fn about(x: f64, apart: f64) -> String {
    let places = if apart > 0.0 { (-apart.log10()).ceil().clamp(0.0, 9.0) } else { 0.0 };
    format!("{x:.*}", places as usize)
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
            let at = at.clamp(e0, e1 - width);
            [at, at + width]
        }
        Moved::Both => [start(to[0]), end(to[1])],
    }
}

impl Map {
    /// The figure with the paths on it, moved by the pointer first. Its pane.
    fn draw(&mut self, ui: &mut Ui, app: &App, rect: Rect, metres: bool, shown: &[Shown]) -> Rect {
        let t = carbon::of(ui);
        let view = self.view.get_or_insert_with(|| {
            let mut figure = pane::base_figure();
            // All of these are done here, for both ways at once.
            let _ = figure.set_bool("viewGestures", false);
            let _ = figure.set_bool("cursor", false);
            pane::view_of(figure).with_label("Map")
        });
        view.strokes = if app.settings.antialias { Strokes::Feathered } else { Strokes::Triangles };
        let paint = Paint {
            dark: app.dark,
            drawing: app.settings.line_mode,
            clock: false,
            ground: t.background,
            pane: t.background,
        };
        if self.paint != Some(paint) {
            paint.apply(&mut view.figure);
            self.paint = Some(paint);
        }
        let unit = if metres { " [m]" } else { "" };
        let labels = Kind::Plane.axes().map(|axis| format!("{axis}{unit}"));
        if self.labels.as_ref() != Some(&labels) {
            let _ = view.figure.set_text("xLabel", &labels[0]);
            let _ = view.figure.set_text("yLabel", &labels[1]);
            self.labels = Some(labels);
        }

        let around = self.around.unwrap_or([70.0, 8.0, 14.0, 40.0]);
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
            for moved in moves(ui, app, response, pane, &mut self.band) {
                let is = self.place.unwrap_or(all);
                self.place = match moved {
                    Move::By(by) => Some(is.panned(by)),
                    Move::Nearer(factor, from) => Some(is.zoomed(factor, from, per)),
                    Move::All => None,
                };
            }
        }
        let place = self.place.unwrap_or(all);
        let sees = place.view(pane.size());

        let lines = Lines::of(app, shown, t.background);
        let there = |[x0, x1, y0, y1]: &[f64; 4]| {
            sees[0] >= *x0 && sees[1] <= *x1 && sees[2] >= *y0 && sees[3] <= *y1
        };
        let good = self.lines.as_ref().is_some_and(|(was, area, per)| {
            *was == lines && there(area) && (0.3..=2.0).contains(&(place.per / per))
        });
        let Some(view) = &mut self.view else { return pane };
        if !good {
            // Some way around what is shown, so that it can be moved a little without.
            let (w, h) = ((sees[1] - sees[0]) / 2.0, (sees[3] - sees[2]) / 2.0);
            let area = [sees[0] - w, sees[1] + w, sees[2] - h, sees[3] + h];
            draw_lines(&mut view.figure, app, shown, t.background, area, 0.25 / place.per);
            self.lines = Some((lines, area, place.per));
        }
        let _ = view.figure.set_view(sees[0], sees[1], sees[2], sees[3]);
        let numbers = numbers(ui, &view.figure, [sees[0], sees[1]], pane.width());
        if self.numbers != numbers {
            let (at, texts): (Vec<f64>, Vec<&str>) =
                numbers.iter().map(|(v, text)| (*v, text.as_str())).unzip();
            let _ = view.figure.set_ticks(Axis::X, &at, &texts);
            self.numbers = numbers;
        }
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
        pane
    }
}

/// The mouse on a map, as on a plot: the left button moves it, the wheel zooms it, the right
/// button zooms to what it is dragged over, and a double click shows everything. Two fingers
/// spread on a touchpad zoom it too. `from` is where a drag with the right button began.
pub(super) fn moves(
    ui: &Ui,
    app: &App,
    response: &egui::Response,
    pane: Rect,
    from: &mut Option<Pos2>,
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
    if let Some(p) = response.hover_pos().filter(|_| response.hovered()) {
        let notches = controls.turned(pane::wheel_notches(ui));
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

/// The numbers of an x axis from `x0` to `x1`, if those plotcore writes would not fit: it reckons
/// with those of a time, and an x that is counted from far off has more digits. None if they do.
fn numbers(ui: &Ui, figure: &Figure, [x0, x1]: [f64; 2], width: f32) -> Vec<(f64, String)> {
    let ticks = figure.ticks_between(Axis::X, x0, x1, f64::from(width)).unwrap_or_default();
    let font = pane::font_of(plotcore::TextRole::Tick);
    let wide = |text: &str| {
        let galley = ui.painter().layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE);
        galley.size().x
    };
    thinned(&ticks, wide, f64::from(width) / (x1 - x0)).unwrap_or_default()
}

/// Every second, fifth or tenth of the numbers of an axis, on which 1 is `per` points long, for
/// them to keep clear of one another: those of them that are round. None if all of them do.
fn thinned(
    ticks: &[(f64, String)],
    wide: impl Fn(&str) -> f32,
    per: f64,
) -> Option<Vec<(f64, String)>> {
    let fit = |ticks: &[(f64, String)]| {
        ticks.windows(2).all(|w| {
            let needs = (wide(&w[0].1) + wide(&w[1].1)) / 2.0 + 8.0;
            (w[1].0 - w[0].0) * per >= f64::from(needs)
        })
    };
    if fit(ticks) {
        return None;
    }
    let step = ticks[1].0 - ticks[0].0;
    let every = |n: f64| {
        let round = ticks.iter().filter(|(v, _)| (v / step).round() % n == 0.0);
        round.cloned().collect::<Vec<_>>()
    };
    let kept = [2.0, 5.0, 10.0, 20.0, 50.0].map(every);
    let kept = kept.into_iter().find(|kept| !kept.is_empty() && fit(kept));
    Some(kept.unwrap_or_else(|| ticks[..1].to_vec()))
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
fn track_id(s: &Shown) -> usize {
    Arc::as_ptr(&s.track) as usize
}

/// The plots' window, as times of the file a path is of.
fn window(app: &App, s: &Shown) -> [f64; 2] {
    let all = [f64::NEG_INFINITY, f64::INFINITY];
    app.pane.x_view.or(app.pane.extent).unwrap_or(all).map(|t| t - s.offset)
}

/// The range of x and of y all paths are in, `[x0, x1, y0, y1]`.
pub(super) fn bounds(shown: &[Shown]) -> Option<[f64; 4]> {
    shown
        .iter()
        .map(|s| s.track.bounds())
        .reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].max(b[3])])
}

/// What a drag with the right button is over.
pub(super) fn paint_band(app: &App, ui: &Ui, pane: Rect, from: Pos2, to: Pos2) {
    let t = carbon::of(ui);
    let p = ui.painter().with_clip_rect(pane.intersect(ui.clip_rect()));
    let fill = t.interactive.gamma_multiply(pane::SELECTS);
    let edge = Stroke::new(1.0, t.interactive);
    p.rect(band(app, ui, pane, from, to), CornerRadius::ZERO, fill, edge, StrokeKind::Inside);
}

/// Every line of the paths, by its path, the times it is from and to, and how it is drawn: all
/// of each, faint, and over those of every path what the plots show.
pub(super) fn each_line(
    app: &App,
    shown: &[Shown],
    ground: Color32,
    mut line: impl FnMut(&Shown, [f64; 2], Stroke),
) {
    for s in shown {
        let faint = ground.lerp_to_gamma(s.colour, FAINT);
        line(s, s.track.times(), Stroke::new(FAINT_W as f32, faint));
    }
    for s in shown {
        let [a, b] = window(app, s);
        let [t0, t1] = s.track.times();
        if a <= t1 && b >= t0 {
            line(s, [a.max(t0), b.min(t1)], Stroke::new(BRIGHT_W as f32, s.colour));
        }
    }
}

/// Those lines on a figure.
fn draw_lines(
    figure: &mut Figure,
    app: &App,
    shown: &[Shown],
    ground: Color32,
    area: [f64; 4],
    fine: f64,
) {
    let _ = figure.clear();
    each_line(app, shown, ground, |s, times, stroke| {
        let (x, y) = s.track.drawn(times, area, fine);
        if let Ok(line) = figure.add_path(&x, &y, "") {
            let _ = figure.set_line_colour(line, Some(pane::rgba(stroke.color, 1.0)));
            let _ = figure.set_line_number(line, "width", f64::from(stroke.width));
        }
    });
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

    #[test]
    fn numbers_that_would_run_into_one_another_are_left_out() {
        let step = |n: u32| f64::from(n) / 1000.0;
        let ticks: Vec<(f64, String)> =
            (151_212..=151_219).map(step).map(|v| (v, format!("{v:.5}"))).collect();
        // As wide as they are written, 7 points a character.
        let wide = |text: &str| 7.0 * text.len() as f32;
        let of = |width: f32| {
            let kept = thinned(&ticks, wide, f64::from(width) / 0.008);
            kept.map(|k| k.into_iter().map(|(v, _)| (v * 1000.0).round()).collect::<Vec<_>>())
        };
        assert_eq!(of(800.0), None, "there is room for all");
        assert_eq!(of(400.0).unwrap(), [151_212.0, 151_214.0, 151_216.0, 151_218.0]);
        // Round ones, and not every fifth from the first on.
        assert_eq!(of(200.0).unwrap(), [151_215.0]);
        // Where none is as round as that, one is left all the same.
        assert_eq!(thinned(&ticks[..3], wide, 1.0).unwrap().len(), 1);
        assert_eq!(thinned(&[], wide, 1.0), None);
    }
}
