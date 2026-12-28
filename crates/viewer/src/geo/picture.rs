//! The map in a picture ([`crate::export`]): the same paths, series and names as in the window,
//! laid out anew for the room they have there, and beside them a legend that says which is which.
//! In the window the sliders do that, and what is under the pointer: a picture has neither.
//!
//! What there is to draw is taken as it is when it is asked for, a [`Chart`], and drawn by whoever
//! has it, on any thread. The tiles of a map are put together to one image; everything over them
//! is made of shapes, as the plots are.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use egui::{
    pos2, vec2, Align2, Color32, ColorImage, Context, FontId, Galley, Painter, Pos2, Rect, Stroke,
    StrokeKind, Vec2,
};
use plotcore::{Figure, Scene, SceneRequest, TextRole, FORM_BARS, FORM_RUNS};
use serde::{Deserialize, Serialize};

use basemap::{Camera, Layer, Over, Sight, View};

use super::bands::{Bands, Ground, Manner};
use super::earth::{self, Drawn};
use super::highlights::{self, Labels};
use super::line::Line;
use super::map::{self, Place, Shown};
use super::{maps, rose, Kind};
use crate::app::App;
use crate::carbon;
use crate::colourmap::{Scale, Shows};
use crate::export::picture::{self, AxisNames, Corner, Look};
use crate::figure::{self, Paint};
use crate::files::SeriesKey;
use crate::i18n;
use crate::names::{Name, Parts};
use crate::tr;

/// What is to be in a picture of the map, besides the paths. Kept for the next time.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    /// The plots are below it, and how many percent of the height the map has then.
    pub plots: bool,
    pub share: u8,
    /// All of every path, or what of them the window shows.
    pub all: bool,
    /// The map that is under the paths.
    pub tiles: bool,
    /// How long something on it is, and where north is.
    pub scale: bool,
}

impl Default for Choices {
    fn default() -> Choices {
        let share = (map::SHARE * 100.0) as u8;
        Choices { plots: false, share, all: false, tiles: true, scale: true }
    }
}

/// The least and the most percent of the height a map has over some plots.
pub const SHARES: std::ops::RangeInclusive<u8> = 20..=80;

impl Choices {
    /// As they may be, whatever was read.
    pub fn checked(mut self) -> Choices {
        self.share = self.share.clamp(*SHARES.start(), *SHARES.end());
        self
    }

    /// What the map has of a height it shares with some plots.
    pub fn part(&self) -> f32 {
        f32::from(self.share) / 100.0
    }
}

/// How high a map is at the least, in units: lower, its legend and its scale are all there is.
pub(crate) const LEAST: f32 = 220.0;
/// How long a picture waits for the tiles of its map.
const PATIENCE: Duration = Duration::from_secs(60);

/// What there is of the map, as it was shown when it was asked for.
pub struct Chart {
    kind: Kind,
    paths: Vec<Route>,
    sees: Sees,
    /// How large it is on the screen: the paths' part of it, and with the numbers around that.
    pane: Vec2,
    whole: Vec2,
    tiles: Option<basemap::Map>,
    colours: maps::Colours,
    manner: Manner,
    metres: bool,
    /// Where the labels of what is highlighted are on the screen.
    labels: Labels,
}

/// What of it the window shows.
enum Sees {
    Earth(Camera),
    Plane(Place),
}

/// A path, and what a legend says of it.
struct Route {
    shown: Shown,
    /// Its colour on a light ground, and on a dark one.
    colours: [Color32; 2],
    name: Name,
    series: Vec<Listed>,
}

/// The same of a series beside it.
struct Listed {
    key: SeriesKey,
    parts: Parts,
    shows: Shows,
}

impl map::MapState {
    /// What there is of it for a picture, if there is a path on it.
    pub(crate) fn chart(&self, app: &App) -> Option<Chart> {
        let (kind, pane) = (self.last.kind?, self.last.pane?);
        let whole = match kind {
            Kind::LatLon => pane,
            Kind::Plane => self.last.figure?,
        };
        let mut shown = map::shown(app, kind);
        self.bands.beside(app, &mut shown, true);
        let sees = match kind {
            Kind::LatLon => Sees::Earth(self.camera()?),
            Kind::Plane => Sees::Plane(Place::seen(self.view(kind)?, pane.size())),
        };
        let metres = shown.iter().all(|s| app.geo.in_metres(&s.key));
        let route = |shown: Shown| Route {
            colours: [false, true].map(|dark| app.geo.colour(&shown.key, dark)),
            name: app.path_name(&shown.key),
            series: shown
                .bands
                .iter()
                .map(|band| Listed {
                    key: band.key,
                    parts: app.parts(band.key, &figure::unit_shown(app, band.key)),
                    shows: app.shows(band.key),
                })
                .collect(),
            shown,
        };
        let paths: Vec<Route> = shown.into_iter().map(route).collect();
        let tiles = app.shown_map().filter(|map| kind == Kind::LatLon && map.there).cloned();
        (!paths.is_empty()).then_some(Chart {
            kind,
            paths,
            sees,
            pane: pane.size(),
            whole: whole.size(),
            tiles,
            colours: app.settings.map_colours,
            manner: Manner::of(&app.settings),
            metres,
            labels: app.map.labels.clone(),
        })
    }
}

/// What pictures of the map are drawn with, kept from one to the next: reading its tiles takes the
/// longest of all.
#[derive(Default)]
pub struct Kit {
    layer: Option<(PathBuf, Layer)>,
    bands: Bands,
}

/// A map that is laid out, and what is under everything on it.
pub(crate) struct Laid<'a> {
    chart: &'a Chart,
    look: &'a Look,
    choices: Choices,
    /// Where it is, and in a figure what is around that.
    pub pane: Rect,
    /// What the tiles make of it, until it is on the sheet; and whether there is a map under it.
    pub ground: Option<ColorImage>,
    on_map: bool,
    shown: Vec<Shown>,
    on: On,
}

/// What it is drawn on.
enum On {
    Earth { view: View, drawn: Drawn },
    Plane { place: Place, rect: Rect, scene: Box<Scene> },
}

impl Chart {
    /// How large it is on the screen.
    pub fn size(&self) -> Vec2 {
        self.whole
    }

    /// Whether there is a map that can be under its paths, and whether north can be anywhere.
    pub fn has_tiles(&self) -> bool {
        self.tiles.is_some()
    }

    pub fn is_earth(&self) -> bool {
        self.kind == Kind::LatLon
    }

    /// Every series on it that has a colour, with what its legend can say.
    pub fn series(&self) -> impl Iterator<Item = (SeriesKey, &Parts, &Scale)> {
        self.paths.iter().flat_map(|path| {
            let of = path.series.iter().zip(&path.shown.bands);
            of.filter_map(|(of, band)| Some((of.key, &of.parts, band.scale.as_ref()?)))
        })
    }

    /// Whether something is highlighted on a path.
    pub fn highlighted(&self) -> bool {
        self.paths.iter().any(|path| !path.shown.groups.is_empty())
    }

    /// A name for its file: the paths on it.
    pub fn name(&self) -> Name {
        let names: Vec<Name> = self.paths.iter().map(|path| path.name.clone()).collect();
        Name::around("map-of", &Name::list(&names, 3))
    }

    /// How much of what is on it is known: ever more, while that is being read.
    pub fn known(&self) -> usize {
        self.paths.len() + self.series().count()
    }

    /// Lay it out in `rect`, and have its tiles there. An error if those cannot be read: without
    /// them it would not be what was asked for.
    pub(crate) fn lay<'a>(
        &'a self,
        kit: &mut Kit,
        ctx: &Context,
        rect: Rect,
        look: &'a Look,
        choices: Choices,
    ) -> Result<Laid<'a>, String> {
        let colour = |path: &Route| Shown {
            colour: path.colours[usize::from(look.dark)],
            groups: path.shown.groups.iter().filter(|_| look.highlights).cloned().collect(),
            ..path.shown.clone()
        };
        let shown: Vec<Shown> = self.paths.iter().map(colour).collect();
        let (pane, on, image) = match &self.sees {
            Sees::Earth(camera) => {
                // Its edges are where pixels are: so are those of the tiles.
                let on_pixel = |v: f32| (v * look.scale).round() / look.scale;
                let pane = Rect::from_min_max(
                    pos2(on_pixel(rect.left()), on_pixel(rect.top())),
                    pos2(on_pixel(rect.right()), on_pixel(rect.bottom())),
                );
                let all = || {
                    let places = shown.iter().flat_map(earth::outline_of);
                    let those: Vec<&Shown> = shown.iter().collect();
                    let fit = match choices.scale {
                        true => earth::clear_of_rose(&those, pane.size(), camera.turn()),
                        false => camera.turn().into(),
                    };
                    Camera::fitted(places, pane.size(), fit)
                };
                let camera = match choices.all {
                    true => all().unwrap_or(*camera),
                    false => {
                        let nearer = nearer(self.pane, pane.size());
                        camera.zoomed(f64::from(nearer), Vec2::ZERO, pane.size())
                    }
                };
                let view = View::new(camera, pane).in_pixels(look.scale);
                let image = match self.tiles.as_ref().filter(|_| choices.tiles) {
                    Some(map) => self.tiles(kit, ctx, map, &view, look)?,
                    None => None,
                };
                let drawn = Drawn::new(&view, &shown);
                (pane, On::Earth { view, drawn }, image)
            }
            Sees::Plane(place) => {
                let (pane, place, scene) = self.figure(ctx, rect, look, choices, *place, &shown)?;
                (pane, On::Plane { place, rect, scene: Box::new(scene) }, None)
            }
        };
        let on_map = image.is_some();
        Ok(Laid { chart: self, look, choices, pane, ground: image, on_map, shown, on })
    }

    fn tiles(
        &self,
        kit: &mut Kit,
        ctx: &Context,
        map: &basemap::Map,
        view: &View,
        look: &Look,
    ) -> Result<Option<ColorImage>, String> {
        if kit.layer.as_ref().is_none_or(|(path, _)| *path != map.path) {
            kit.layer = Some((map.path.clone(), Layer::for_pictures(map, ctx)));
        }
        let Some((_, layer)) = &mut kit.layer else { return Ok(None) };
        let theme = self.colours.theme(look.dark);
        let (sight, image) = layer.still(ctx, view, look.scale, theme, PATIENCE);
        match (sight, layer.failure()) {
            _ if layer.loading() => Err(tr!("map-picture-slow", name = map.name)),
            (Sight::Nothing, Some(why)) => {
                Err(tr!("map-picture-failed", name = map.name, why = why))
            }
            _ => Ok(image),
        }
    }

    /// The figure the paths are on that are given by an x and a y, what of it they are in, and
    /// where that is.
    fn figure(
        &self,
        ctx: &Context,
        rect: Rect,
        look: &Look,
        choices: Choices,
        seen: Place,
        shown: &[Shown],
    ) -> Result<(Rect, Place, Scene), String> {
        let t = carbon::tokens(look.dark);
        let ground = t.background;
        let mut figure = figure::base_figure();
        picture::measure_with(&mut figure, ctx);
        let drawing = crate::settings::LineMode::default();
        let clock = false;
        Paint {
            dark: look.dark,
            drawing,
            clock,
            ground,
            pane: ground,
            crosshair: false,
            decimal: i18n::current().decimal,
        }
        .apply(&mut figure);
        let _ = figure.set_text("grid", if look.grid { "loose" } else { "none" });
        if look.axes != AxisNames::None {
            let [x, y] = map::axis_names(self.metres);
            let _ = figure.set_text("xLabel", &x);
            let _ = figure.set_text("yLabel", &y);
        }
        let [w, h] = [rect.width(), rect.height()].map(|side| f64::from(side.max(1.0)));
        figure.set_size(w, h, f64::from(look.scale)).map_err(|e| e.to_string())?;
        let bounds = map::bounds(shown).unwrap_or([0.0, 1.0, 0.0, 1.0]);
        // What is around the map goes by its numbers, and they by how large it is: some turns, and
        // it holds still.
        let [left, right] = [figure::GUTTERS[0], figure::RIGHT_GUTTER];
        let mut pane = Rect::from_min_max(rect.min + vec2(left, 8.0), rect.max - vec2(right, 40.0));
        let mut room = figure::Room::default();
        let mut place = seen;
        for turn in 0..5 {
            let size = pane.size().max(Vec2::splat(1.0));
            place = match choices.all {
                true => Place::of(bounds, size),
                false => seen.nearer(f64::from(nearer(self.pane, size))),
            };
            let [x0, x1, y0, y1] = place.view(size);
            if turn == 0 {
                let (w, h) = (x1 - x0, y1 - y0);
                let area = [x0 - w, x1 + w, y0 - h, y1 + h];
                let lines = map::plane_lines(shown, area, place.per());
                map::draw_lines(&mut figure, shown, &lines, t, (look.wider, self.manner.on_top));
            }
            let _ = figure.set_view(x0, x1, y0, y1);
            room.make(ctx, &mut figure, &[([x0, x1], false)], false);
            let scene = scene(&mut figure, 0)?;
            let now = picture::area_of(&scene).translate(rect.min.to_vec2());
            let still = (now.min - pane.min).length() + (now.max - pane.max).length() < 0.25;
            pane = now;
            if still {
                break;
            }
        }
        Ok((pane, place, scene(&mut figure, FORM_RUNS | FORM_BARS)?))
    }
}

fn scene(figure: &mut Figure, forms: i32) -> Result<Scene, String> {
    let request = SceneRequest { forms, transparent: true, ..SceneRequest::default() };
    figure.scene_for(&request).map_err(|e| e.to_string())
}

/// How much larger all of what was seen in a room is in another.
fn nearer(was: Vec2, is: Vec2) -> f32 {
    let by = is / was.max(Vec2::splat(1.0));
    by.x.min(by.y).max(1e-3)
}

// --- the drawing --------------------------------------------------------------------------------

impl Laid<'_> {
    /// Paint everything that is over the tiles.
    pub(crate) fn paint(&self, p: &Painter, kit: &mut Kit) {
        let t = carbon::tokens(self.look.dark);
        let on_map = self.on_map;
        let looks = kit.layer.as_ref().map(|(_, layer)| layer.looks()).filter(|_| on_map);
        let on_screen = Ground::on_screen(t, looks, self.chart.manner);
        let ground = Ground { wider: self.look.wider, outlines: true, ..on_screen };
        let inside = p.with_clip_rect(self.pane);
        // What is in the corners already, for the legend to keep clear of.
        let mut corners = [None; 4];
        let mut notes = Vec::new();
        let mut plane = Vec::new();
        match &self.on {
            On::Earth { view, drawn } => {
                drawn.paint(&inside, view, &self.shown, &mut kit.bands, &ground);
                self.around(&inside, view, on_map, &mut corners);
                notes.extend(corners.into_iter().flatten());
            }
            On::Plane { place, rect, scene } => {
                let fonts: [FontId; TextRole::ALL.len()] = TextRole::ALL.map(figure::font_of);
                let lines = picture::lines_of(scene, rect.min);
                plotcore_egui::paint_frame(p, rect.min.to_vec2(), scene, &fonts, &lines);
                let sees = place.view(self.pane.size());
                let (per, fine) = (place.per(), 0.25 / place.per());
                let road = [map::road(&self.shown, self.chart.metres); 2];
                let (fine, large) = (|_: &Shown, _| fine, |_: &Shown, _| [per; 2]);
                kit.bands.make(&self.shown, sees, per, fine, large, |_| road, |at| at);
                let at = |place| self.place(place);
                kit.bands.paint(&inside, &self.shown, &ground, at, |at| at);
                plane = map::plane_lines(&self.shown, sees, per);
                let of: Vec<&Arc<Line>> = plane.iter().collect();
                let bands = &mut kit.bands;
                highlights::paint_stretches(&inside, &self.shown, &of, bands, &ground, at, |at| at);
            }
        }
        map::paint_ends(&inside, &self.shown, t.background, |path, place, time| {
            Some(self.place(place) + kit.bands.moved(path, time))
        });
        let lines: Vec<&Arc<Line>> = match &self.on {
            On::Earth { drawn, .. } => drawn.lines().collect(),
            On::Plane { .. } => plane.iter().collect(),
        };
        let on_screen = |at: [f64; 2]| match &self.on {
            On::Earth { view, .. } => view.on_screen(at),
            On::Plane { .. } => self.place(at),
        };
        let avoid: Vec<Rect> = corners.iter().flatten().copied().collect();
        let look = highlights::Look {
            dark: self.look.dark,
            wider: self.look.wider,
            left: kit.bands.left(),
            moves: kit.bands.moves(),
            // A picture is made once.
            view: [f64::NAN; 5],
        };
        let marked = highlights::paint(
            &inside,
            self.pane,
            (&self.shown, &lines),
            look,
            on_screen,
            |path, place, time| Some(self.place(place) + kit.bands.moved(path, time)),
            &mut self.chart.labels.clone(),
            &avoid,
        );
        let labels: Vec<Rect> = marked.iter().filter_map(|marked| marked.label).collect();
        notes.extend(self.legend(&inside, &corners, &labels));
        notes.extend(labels);
        if let (On::Earth { view, drawn }, Some((_, layer))) = (&self.on, &mut kit.layer) {
            if on_map {
                let lines = drawn.over().collect();
                // Each picture is another to it: nothing was written before.
                layer.paint_names(&inside, view, &earth::faces(), &Over { lines, round: 0, notes });
            }
        }
        if self.chart.is_earth() {
            let edge = Stroke::new(1.0, t.border_subtle_01);
            p.rect_stroke(self.pane, 0.0, edge, StrokeKind::Inside);
        }
    }

    /// Where a place is.
    fn place(&self, [x, y]: [f64; 2]) -> Pos2 {
        match &self.on {
            On::Earth { view, .. } => view.place([x, y]),
            On::Plane { place, .. } => {
                let [x0, _, y0, _] = place.view(self.pane.size());
                let by = [x - x0, y - y0].map(|by| (by * place.per()) as f32);
                self.pane.left_bottom() + vec2(by[0], -by[1])
            }
        }
    }

    /// What is written on a map of the Earth, and drawn: whom it is of, which is to be said
    /// wherever it is seen, how long something is, and where north is. Which `corners` they are in,
    /// in the order of [`CORNERS`].
    fn around(&self, p: &Painter, view: &View, on_map: bool, corners: &mut [Option<Rect>; 4]) {
        let t = carbon::tokens(self.look.dark);
        let words = basemap::Look {
            ink: t.text_secondary,
            ground: t.background.gamma_multiply(0.8),
            font: carbon::sans(carbon::LABEL),
        };
        let credit = self.chart.tiles.as_ref().map(|map| map.about.credit.as_str());
        if let Some(credit) = credit.filter(|says| on_map && !says.is_empty()) {
            let corner = (basemap::Corner::NorthWest, None);
            corners[2] = Some(basemap::paint_note(p, view, &words, corner, credit));
        }
        if !self.choices.scale {
            return;
        }
        let numbers = basemap::Look { font: carbon::mono(carbon::LABEL), ..words };
        let (scale, _) = basemap::paint_scale(p, view, &numbers, basemap::Corner::SouthWest);
        corners[3] = Some(scale);
        corners[1] = rose::draw(p, t, self.pane, view.camera().turn());
    }

    /// The lines on it, as long as they are seen.
    fn lines(&self) -> Vec<Vec<Pos2>> {
        match &self.on {
            On::Earth { view, drawn } => {
                let at = |line: &[[f64; 2]]| line.iter().map(|&at| view.on_screen(at)).collect();
                drawn.over().map(at).collect()
            }
            On::Plane { place, .. } => {
                let sees = place.view(self.pane.size());
                let lines = map::plane_lines(&self.shown, sees, place.per());
                let at = |line: &Arc<Line>| line.at.iter().map(|&at| self.place(at)).collect();
                lines.iter().map(at).collect()
            }
        }
    }
}

// --- the legend ---------------------------------------------------------------------------------

/// The corners a legend can be in, the one it is in first where it hides as little in another.
const CORNERS: [Corner; 4] =
    [Corner::BottomRight, Corner::TopRight, Corner::TopLeft, Corner::BottomLeft];
/// How high the name of a path or of a series is, the bar with the colours of its values under
/// that, and the numbers these are from and to; and what is after them.
const ROW: f32 = 18.0;
const BAR: f32 = 8.0;
const NUMBERS: f32 = 15.0;
const AFTER: f32 = 5.0;
/// How wide a bar is at the least, and around everything.
const WIDE: f32 = 144.0;
const PAD: f32 = 8.0;
/// The piece of its line before the name of a path.
const SWATCH: f32 = 16.0;

/// What a legend says, one below the other.
enum Entry<'a> {
    Path(Color32, Arc<Galley>),
    Series(Arc<Galley>, &'a Scale, [Arc<Galley>; 2]),
    /// How many there are besides, where there is no room for them.
    More(Arc<Galley>),
}

impl Entry<'_> {
    fn size(&self) -> Vec2 {
        match self {
            Entry::Path(_, name) => vec2(SWATCH + PAD + name.size().x, ROW),
            Entry::Series(name, _, [from, to]) => {
                let numbers = from.size().x + 12.0 + to.size().x;
                vec2(name.size().x.max(numbers).max(WIDE), ROW + BAR + NUMBERS + AFTER)
            }
            Entry::More(says) => vec2(says.size().x, ROW),
        }
    }
}

impl Laid<'_> {
    fn entries(&self, p: &Painter, most: Vec2) -> Vec<Entry<'_>> {
        let t = carbon::tokens(self.look.dark);
        let (sans, mono) = (carbon::sans(carbon::LABEL), carbon::mono(carbon::LABEL));
        let set = |name: &Name, room: f32| {
            let name = name.fitted(p.ctx(), &sans, room);
            p.layout_job(name.job_on(&sans, t.text_primary, t.background))
        };
        let mut all = Vec::new();
        for (path, shown) in self.chart.paths.iter().zip(&self.shown) {
            all.push(Entry::Path(shown.colour, set(&path.name, most.x - SWATCH - PAD)));
            for (of, band) in path.series.iter().zip(&shown.bands) {
                let Some(scale) = &band.scale else { continue };
                let own = self.look.names.get(&of.key).map(|n| n.trim()).filter(|n| !n.is_empty());
                let name = own.map_or_else(|| of.parts.said(self.look.called), Name::plain);
                let [from, to] = scale.range.map(|v| of.shows.value(v));
                let numbers = [from, to].map(|v| {
                    let says = map::about(v, (to - from).abs() / 100.0);
                    p.layout_no_wrap(says, mono.clone(), t.text_secondary)
                });
                all.push(Entry::Series(set(&name, most.x), scale, numbers));
            }
        }
        // Those there is room for, and how many there are besides.
        let mut high = 0.0;
        let fits = all.iter().take_while(|entry| {
            high += entry.size().y;
            high <= most.y
        });
        let mut fit = fits.count();
        if fit < all.len() {
            fit = fit.saturating_sub(1);
            let says = tr!("map-more", n = all.len() - fit);
            all.truncate(fit);
            all.push(Entry::More(p.layout_no_wrap(says, sans.clone(), t.text_secondary)));
        }
        all
    }

    /// Say which path is which, and what the colours of the series stand for, in the corner that
    /// was asked for or the one where that hides the least of the paths: farther from it, where
    /// there is something in it. Where that is.
    /// The legend, in a corner where it is over as little as it can be of the paths and of the
    /// `labels` on them, if it may choose.
    fn legend(&self, p: &Painter, corners: &[Option<Rect>; 4], labels: &[Rect]) -> Option<Rect> {
        const GAP: f32 = 8.0;
        let asked = self.look.legend?;
        let inside = self.pane.shrink(GAP);
        let wide = inside.width().min(320.0).max(0.4 * inside.width());
        let entries = self.entries(p, vec2(wide, inside.height()) - Vec2::splat(2.0 * PAD));
        let sizes = entries.iter().map(Entry::size);
        let size = sizes.fold(Vec2::ZERO, |all, one| vec2(all.x.max(one.x), all.y + one.y));
        let size = size.ceil() + Vec2::splat(2.0 * PAD);
        let place = |(corner, taken): (&Corner, &Option<Rect>)| {
            let rect = corner.place(self.pane, size, GAP);
            let Some(taken) = taken else { return rect };
            let down = match corner {
                Corner::TopLeft | Corner::TopRight => taken.bottom() + GAP - rect.top(),
                _ => taken.top() - GAP - rect.bottom(),
            };
            rect.translate(vec2(0.0, down))
        };
        let places: Vec<Rect> = CORNERS.iter().zip(corners).map(place).collect();
        let rect = match CORNERS.iter().position(|corner| *corner == asked) {
            Some(i) => places[i],
            None => {
                let lines = self.lines();
                let hides = |rect: &Rect| {
                    let pairs = lines.iter().flat_map(|line| line.windows(2));
                    let long: f32 = pairs.map(|w| picture::within(*rect, w[0], w[1])).sum();
                    // One that is not all on the map says less than one over a path.
                    let out = rect.area() - rect.intersect(inside).area().max(0.0);
                    let over = labels.iter().map(|label| label.intersect(*rect));
                    let over: f32 = over.filter(|r| r.is_positive()).map(|r| r.area()).sum();
                    long + over + 10.0 * out.max(0.0)
                };
                let judged = places.iter().map(|rect| (rect, hides(rect)));
                // Another corner has to be better by more than nobody would see.
                *judged.reduce(|a, b| if b.1 + 8.0 < a.1 { b } else { a })?.0
            }
        };
        let t = carbon::tokens(self.look.dark);
        let edge = Stroke::new(1.0, t.border_subtle_01);
        p.rect(rect, 0.0, t.background.gamma_multiply(0.9), edge, StrokeKind::Inside);
        let (left, right) = (rect.left() + PAD, rect.right() - PAD);
        let mut y = rect.top() + PAD;
        for entry in entries {
            let high = entry.size().y;
            let middle = y + ROW / 2.0;
            match entry {
                Entry::Path(colour, name) => {
                    let line = Stroke::new(map::BRIGHT_W * self.look.wider.min(3.0), colour);
                    p.hline(left..=left + SWATCH, middle, line);
                    let x = left + SWATCH + PAD;
                    carbon::paint_centred(p, x, middle, name, 0.0, t.text_primary);
                }
                Entry::Series(name, scale, [from, to]) => {
                    carbon::paint_centred(p, left, middle, name, 0.0, t.text_primary);
                    let bar = Rect::from_min_max(pos2(left, y + ROW), pos2(right, y + ROW + BAR));
                    paint_bar(p, bar, scale);
                    let under = bar.bottom() + NUMBERS / 2.0 + 1.0;
                    let end = right - to.size().x;
                    carbon::paint_centred(p, left, under, from, 0.0, t.text_secondary);
                    carbon::paint_centred(p, end, under, to, 0.0, t.text_secondary);
                }
                Entry::More(says) => {
                    let at = Align2::LEFT_CENTER.anchor_size(pos2(left, middle), says.size());
                    p.galley(at.min, says, t.text_secondary);
                }
            }
            y += high;
        }
        Some(rect)
    }
}

/// The colours of a series, from that of the least value to that of the most.
fn paint_bar(p: &Painter, bar: Rect, scale: &Scale) {
    let steps = (bar.width() / 1.5).ceil().max(1.0) as usize;
    let [lo, hi] = scale.range;
    let x = |i: usize| bar.left() + bar.width() * i as f32 / steps as f32;
    for i in 0..steps {
        let value = lo + (hi - lo) * (i as f64 + 0.5) / steps as f64;
        let one = Rect::from_x_y_ranges(x(i)..=x(i + 1), bar.y_range());
        p.rect_filled(one, 0.0, scale.colour(value));
    }
}
