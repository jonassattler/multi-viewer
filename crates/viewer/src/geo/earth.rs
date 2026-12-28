//! The map of what is given in degrees: the Earth as `basemap` projects it, and the paths on it
//! by egui's own lines, over the map that is picked of those the user has. In place of axes it
//! says how long something on it is, and what place is under the pointer.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use egui::{CornerRadius, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

use basemap::{Camera, Corner, Faces, Fit, Keep, Layer, Look, Over, Sight, Turn, View};
use tsmodel::Track;

use super::aside::ROAD;
use super::bands::{right_of_line, Bands, Ground, Manner, Part, CASING};
use super::highlights;
use super::line::{Line, OnMap};
use super::map::{self, track_id, Move, On, Shown, Told, Wheel};
use super::{rose, PathKey};
use crate::app::App;
use crate::carbon;
use crate::same::Same;
use crate::tr;

/// What is between the map and the sliders at its right.
const BESIDE: f32 = 14.0;
/// Two points of a line nearer to one another than this cannot be told apart.
const FINE: f64 = 0.25;
/// How wide the corner is that the places and the values in it are written into, and how much
/// smaller the paths may be for none of them to be under those; to a lesser extent under the wind
/// rose, which says less; and hardly for the scale and for whom the map is of, which hide little.
const READOUT_W: f32 = 240.0;
const READOUT: f64 = 0.3;
const ROSE: f64 = 0.1;
const OTHERS: f64 = 0.04;

/// The lines of the paths, by where on the world they are.
pub(super) struct Drawn {
    /// What of the Earth they were made for, `[west, east, south, north]`, and how many points
    /// the world was wide.
    area: [f64; 4],
    per: f64,
    /// Each with the path it is of.
    lines: Vec<(Same<Track>, Arc<Line>)>,
}

/// What a fit clear of the wind rose depends on: the paths, how wide they are with what is beside
/// them, how large the map is, and how far it is turned.
type ClearOf = (Vec<Same<Track>>, f32, Vec2, Turn);

#[derive(Default)]
pub(super) struct Earth {
    /// None shows everything, whatever there is, put into the room like this.
    camera: Option<Camera>,
    fit: Fit,
    /// How that is for nothing to be under the wind rose, and of what it was found.
    clear: Option<(ClearOf, Fit)>,
    /// The path that is to be shown as large as it can be.
    pub only: Option<PathKey>,
    /// The map is to be turned for something to be as large as it can be: for a path, or for all
    /// of them.
    pub best: Option<Option<PathKey>>,
    /// What is around each path.
    outlines: HashMap<Same<Track>, Vec<[f64; 2]>>,
    /// What it showed last, and where.
    view: Option<View>,
    drawn: Option<Drawn>,
    /// How many times the lines were made.
    round: u64,
    /// Where a drag with the right button began.
    band: Option<Pos2>,
    /// The paths that were on it.
    had: Vec<PathKey>,
    /// The scale as it was drawn last, and the places in its corner.
    pub scale: Option<(Rect, basemap::ScaleBar)>,
    pub told: Told,
    pub rose: Option<rose::Geom>,
    /// What there was of the map under it, if there is one; whom that names, and why there is
    /// none to be seen of it.
    pub sight: Option<Sight>,
    pub credit: Option<String>,
    pub credited: Option<Rect>,
    pub note: Option<String>,
    /// What is written on it, and where.
    pub names: Vec<(String, Rect)>,
}

impl Earth {
    /// Show all of every path again. The map stays turned as it is.
    pub fn show_all(&mut self) {
        self.camera = None;
        self.fit = self.fit.turn().into();
    }

    pub fn view(&self) -> Option<&View> {
        self.view.as_ref()
    }

    /// The map with the paths on it, moved by the pointer first. Where it is. `layer` is the map
    /// under them, where there is one and its file is there, and in what colours it is.
    pub fn draw(
        &mut self,
        ui: &mut Ui,
        app: &App,
        layer: Option<(&mut Layer, egui::Theme)>,
        rect: Rect,
        on: On<'_>,
    ) -> Rect {
        let On { shown, spots, bands, snapped } = on;
        let t = carbon::of(ui);
        let pane = rect.with_max_x((rect.right() - BESIDE).max(rect.left()));
        let size = pane.size();
        // Another map altogether is shown from its beginning.
        if !shown.is_empty() {
            if !shown.iter().any(|s| self.had.contains(&s.key)) {
                (self.camera, self.fit) = (None, Fit::default());
            }
            self.had = shown.iter().map(|s| s.key.clone()).collect();
            self.outlines.retain(|of, _| shown.iter().any(|s| track_id(s) == *of));
        }
        if let Some(of) = self.best.take() {
            let those = || shown.iter().filter(|s| of.as_ref().is_none_or(|of| s.key == *of));
            let places: Vec<_> = those().flat_map(places).collect();
            // Those are where they were in the last frame.
            let others = [self.scale.map(|(rect, _)| rect), self.credited];
            let others = others.into_iter().flatten().map(|r| r.translate(-pane.min.to_vec2()));
            let keep: Vec<_> = keep(shown, size, others).collect();
            if let Some(best) = Fit::best(places, size, &keep) {
                self.fit = best;
                // All of them are shown like that for as long as nothing is moved.
                self.camera = match of {
                    Some(_) => Camera::fitted(self.around(those()), size, best),
                    None => None,
                };
            }
        }
        if let Some(only) = self.only.take() {
            let those: Vec<&Shown> = shown.iter().filter(|s| s.key == only).collect();
            self.camera = self.over(&those, size);
        }
        let all = self.over(&shown.iter().collect::<Vec<_>>(), size);
        let id = Id::unique("the map of the Earth");
        let response = ui.interact(pane, id, Sense::click_and_drag());
        let label = || egui::WidgetInfo::labeled(egui::Role::Image, true, tr!("map-name"));
        response.widget_info(label);
        // While there is no path yet, it is loading: there is nothing to show.
        if let Some(all) = all {
            // Over the wind rose it is that which is turned, and not what is under the pointer.
            let rose = self.rose.is_some_and(|rose| ui.rect_contains_pointer(rose.rect));
            let wheel = if rose { Wheel::Turns } else { Wheel::TurnsWithKey };
            for moved in map::moves(ui, app, &response, pane, &mut self.band, wheel) {
                let is = self.camera.unwrap_or(all);
                self.camera = match moved {
                    Move::By(by) => Some(is.panned(by, size)),
                    Move::Nearer(factor, from) => Some(is.zoomed(factor, from, size)),
                    Move::Turned(by, from) => {
                        let turn = Turn::degrees(is.turn().in_degrees() + by);
                        Some(is.turned(turn, from, size))
                    }
                    Move::All => None,
                };
                self.fit = self.camera.map_or(self.fit.turn(), |camera| camera.turn()).into();
            }
        }
        // All paths are on one world, whichever it is that was moved to.
        let camera = self.camera.zip(middle(shown)).map(|(camera, home)| camera.beside(home));
        let pixels = ui.pixels_per_point();
        let view = camera.or(all).map(|camera| View::new(camera, pane).in_pixels(pixels));
        self.view = view;
        (self.scale, self.told, self.rose) = (None, Told::default(), None);
        (self.sight, self.credit, self.note) = (None, None, None);
        self.credited = None;
        self.names.clear();
        let p = ui.painter().with_clip_rect(pane.intersect(ui.clip_rect()));
        p.rect_filled(pane, CornerRadius::ZERO, t.background);
        if let Some(view) = &view {
            let map = app.shown_map();
            self.sight = layer.as_ref().map(|_| Sight::Nothing);
            let mut failure = None;
            let mut layer = layer;
            if let Some((layer, theme)) = &mut layer {
                self.sight = Some(layer.paint(&p, view, *theme));
                failure = layer.failure().map(str::to_owned);
            }
            self.lines(view, shown);
            let on_map = matches!(self.sight, Some(Sight::Map | Sight::Rough));
            let looks = layer.as_ref().map(|(layer, _)| layer.looks()).filter(|_| on_map);
            let ground = Ground::on_screen(t, looks, Manner::of(&app.settings));
            if let Some(drawn) = &self.drawn {
                drawn.paint(&p, view, shown, bands, &ground);
            }
            let look = Look {
                ink: t.text_secondary,
                ground: t.background.gamma_multiply(0.8),
                font: carbon::mono(carbon::LABEL),
            };
            let words = Look { font: carbon::sans(carbon::LABEL), ..look.clone() };
            let scale = basemap::paint_scale(&p, view, &look, Corner::SouthWest);
            self.scale = Some(scale);
            let mut notes = vec![scale.0];
            let mut credit = None;
            if let Some(map) = map {
                if on_map && !map.about.credit.is_empty() {
                    let says = &map.about.credit;
                    let corner = (Corner::NorthWest, None);
                    credit = Some(basemap::paint_note(&p, view, &words, corner, says));
                    notes.extend(credit);
                    self.credited = credit;
                    self.credit = Some(says.clone());
                }
                let name = &map.name;
                let elsewhere = map.about.bounds.is_some_and(|of| !meet(of, view.bounds()));
                self.note = match (self.sight, failure) {
                    (None, _) => Some(tr!("map-file-gone", name = name)),
                    (Some(Sight::TooFar), _) if !elsewhere => Some(tr!("map-zoom-in", name = name)),
                    (Some(Sight::Nothing), Some(why)) => Some(format!("{name}: {why}")),
                    (Some(Sight::Rough), _) if !elsewhere => {
                        Some(tr!("map-no-closer", name = name))
                    }
                    (Some(Sight::Nothing | Sight::TooFar | Sight::Rough), _) => {
                        Some(tr!("map-nothing-here", name = name))
                    }
                    (Some(Sight::Map | Sight::Loading), _) => None,
                };
                if let Some(note) = &self.note {
                    let corner = (Corner::NorthWest, credit);
                    notes.push(basemap::paint_note(&p, view, &words, corner, note));
                }
            }
            // At a path the place is that, and not the one next to it.
            let under = response.hover_pos().filter(|&at| pane.contains(at) && !snapped);
            let under = under.map(|at| view.under(at));
            self.told = Told::paint(&p, t, pane, spots, under, |[lon, lat]| {
                // A path can go on past 180°, and a place there is said as it is on any map.
                let lon = lon - 360.0 * ((lon + 180.0) / 360.0).floor();
                super::place_said([lon, lat], view.metres_per_point(lat))
            });
            notes.extend(self.told.rect);
            if let Some((rose, clicked)) = rose::show(ui, &p, pane, view.camera().turn()) {
                self.rose = Some(rose);
                notes.push(rose.rect);
                if let Some(turn) = clicked {
                    self.fit = turn.into();
                    self.camera = self.camera.map(|is| is.turned(turn, Vec2::ZERO, size));
                    ui.ctx().request_repaint();
                }
            }
            if let Some((layer, _)) = layer {
                let lines = self.drawn.iter().flat_map(Drawn::over).collect();
                let over = Over { lines, round: self.round, notes };
                layer.paint_names(&p, view, &faces(), &over);
                self.names.extend(layer.names().map(|(text, at)| (text.to_owned(), at)));
            }
        }
        if let Some((from, to)) = self.band.zip(response.interact_pointer_pos()) {
            map::paint_band(app, ui, pane, from, to);
        }
        let edge = Stroke::new(1.0, t.border_subtle_01);
        ui.painter().rect_stroke(pane, CornerRadius::ZERO, edge, StrokeKind::Inside);
        pane
    }

    /// What is around some paths: however the map is turned, this is how large they are.
    fn around<'a>(&mut self, shown: impl Iterator<Item = &'a Shown>) -> Vec<[f64; 2]> {
        let mut out = Vec::new();
        for s in shown {
            let of = self.outlines.entry(track_id(s));
            out.extend_from_slice(of.or_insert_with(|| outline_of(s)));
        }
        out
    }

    /// All of some paths in a room, on the map as it is turned, with none of them under the wind
    /// rose.
    fn over(&mut self, shown: &[&Shown], size: Vec2) -> Option<Camera> {
        let turn = self.fit.turn();
        if self.fit != turn.into() {
            // That has been found with the rose in mind.
            return Camera::fitted(self.around(shown.iter().copied()), size, self.fit);
        }
        let of = (shown.iter().map(|s| track_id(s)).collect(), widest(shown), size, turn);
        let fit = match &self.clear {
            Some((was, fit)) if *was == of => *fit,
            _ => {
                let fit = clear_of_rose(shown, size, turn);
                self.clear = Some((of, fit));
                fit
            }
        };
        Camera::fitted(self.around(shown.iter().copied()), size, fit)
    }

    /// The lines of the paths, as they were drawn last.
    pub(super) fn lines_drawn(&self) -> impl Iterator<Item = &Arc<Line>> {
        self.drawn.iter().flat_map(Drawn::lines)
    }

    /// Have the lines made anew, if those there are would not do.
    fn lines(&mut self, view: &View, shown: &[Shown]) {
        let good = self.drawn.as_ref().is_some_and(|d| {
            let ([w, e, s, n], sees) = (d.area, view.bounds());
            let there = sees[0] >= w && sees[1] <= e && sees[2] >= s && sees[3] <= n;
            let as_large = (0.6..=2.0).contains(&(view.world_width() / d.per));
            there
                && as_large
                && d.lines.iter().map(|(of, _)| of.clone()).eq(shown.iter().map(track_id))
        });
        if !good {
            self.drawn = Some(Drawn::new(view, shown));
            self.round += 1;
        }
    }
}

impl Drawn {
    /// The lines as they are in a view of the map.
    pub fn new(view: &View, shown: &[Shown]) -> Drawn {
        let (sees, per) = (view.bounds(), view.world_width());
        // Some way around what is shown, so that it can be moved a little without.
        let (w, h) = ((sees[1] - sees[0]) / 2.0, (sees[3] - sees[2]) / 2.0);
        let area = [sees[0] - w, sees[1] + w, sees[2] - h, sees[3] + h];
        let line =
            |s: &Shown| Line::new(&s.track, area, fine(view, s, area), &on_map(per, s, area));
        Drawn { area, per, lines: shown.iter().map(|s| (track_id(s), Arc::new(line(s)))).collect() }
    }

    /// The line of each path.
    pub(super) fn lines(&self) -> impl Iterator<Item = &Arc<Line>> {
        self.lines.iter().map(|(_, line)| line)
    }

    /// Where the paths go, for no name to be written on them.
    pub fn over(&self) -> impl Iterator<Item = &[[f64; 2]]> {
        self.lines().map(|line| &line.at[..])
    }

    /// Paint the paths over the map: first what the plots do not show of them, then those with
    /// series beside them, what the plots show, and last what is around what is highlighted. Where
    /// what the plots show is not to be on top, each path is painted in the order it was driven.
    pub fn paint(
        &self,
        p: &egui::Painter,
        view: &View,
        shown: &[Shown],
        bands: &mut Bands,
        ground: &Ground,
    ) {
        let wider = ground.wider;
        let world = basemap::world;
        // Those with series beside them are painted with these.
        let alone: Vec<_> = shown.iter().zip(&self.lines).filter(|(s, _)| !s.is_banded()).collect();
        let paint = |(n, part): (usize, Part)| {
            let (s, (_, line)) = alone[n];
            let (stroke, around) = match part {
                Part::Shown => (Stroke::new(map::BRIGHT_W * wider, s.colour), ground.colour),
                _ => (map::faint(s, ground.pale, wider), ground.pale),
            };
            let Some(times) = part.times(s) else { return };
            let line = line.between(times, |t| s.track.at(t).map(world));
            if ground.on_map {
                // It can not be seen through: it is over itself where a path is.
                let around = Stroke::new(stroke.width + 2.0 * CASING * wider, around);
                p.extend(view.round_line(&line, around));
            }
            p.extend(view.round_line(&line, stroke));
        };
        let on_top = ground.manner.on_top;
        let parts = Part::order(alone.len(), on_top).into_iter();
        let (below, above): (Vec<_>, _) =
            parts.partition(|(_, part)| on_top && *part != Part::Shown);
        below.into_iter().for_each(paint);
        let fine = |s: &Shown, area: [f64; 4]| fine(view, s, area);
        let per = view.world_width();
        let large = |s: &Shown, area: [f64; 4]| on_map(per, s, area).scale;
        let road = |s: &Shown| {
            let [.., south, north] = s.track.bounds();
            [ROAD, ROAD / view.metres_per_point((south + north) / 2.0) / per]
        };
        bands.make(shown, view.bounds(), per, fine, large, road, world);
        let of: Vec<&Arc<Line>> = self.lines().collect();
        let on_screen = |at| view.on_screen(at);
        if !bands.paint(p, shown, ground, on_screen, world) {
            Bands::paint_lines(p, (shown, &of), ground, on_screen, world);
        }
        above.into_iter().for_each(paint);
        highlights::paint_stretches(p, shown, &of, bands, ground, on_screen, world);
    }
}

/// What is around a path.
pub(super) fn outline_of(s: &Shown) -> Vec<[f64; 2]> {
    let [x0, x1, y0, y1] = s.track.bounds();
    // Less than that is not seen when all of it is.
    let fine = basemap::distance([x0, y0], [x1, y1]) / 4000.0;
    let (x, y) = s.track.drawn(s.track.times(), s.track.bounds(), fine);
    basemap::outline(x.into_iter().zip(y).map(|(x, y)| [x, y]))
}

/// The letters of the names on a map.
pub(super) fn faces() -> Faces {
    let plain = carbon::sans(carbon::LABEL);
    let slanted = carbon::italic(&plain).family;
    let strong = carbon::semibold(carbon::LABEL).family;
    Faces { plain: plain.family, strong, slanted }
}

/// Where a path is, as far as that matters to whether it is under something in a corner of the
/// map: no two places are much nearer to one another than a letter is large.
fn places(s: &Shown) -> Vec<[f64; 2]> {
    const APART: f64 = 1.0 / 80.0;
    let [x0, x1, y0, y1] = s.track.bounds();
    let fine = basemap::distance([x0, y0], [x1, y1]) * APART / 2.0;
    let (x, y) = s.track.drawn(s.track.times(), s.track.bounds(), fine);
    let side = ((x1 - x0).max(y1 - y0) * APART).max(f64::MIN_POSITIVE);
    let mut there = HashSet::new();
    let cell = |v: f64, from: f64| ((v - from) / side) as u32;
    let all = x.into_iter().zip(y).filter(|(x, y)| !x.is_nan() && !y.is_nan());
    all.filter(|(x, y)| there.insert((cell(*x, x0), cell(*y, y0)))).map(|(x, y)| [x, y]).collect()
}

/// How far to the right of any of the paths there is something, with the series beside them.
fn widest(shown: &[&Shown]) -> f32 {
    right_of_line(shown.iter().map(|s| s.bands.len()).max().unwrap_or(0))
}

/// Put some paths into a room so that nothing of them is under the wind rose, if there is one.
pub(super) fn clear_of_rose(shown: &[&Shown], size: Vec2, turn: Turn) -> Fit {
    // What is between two of the places that are looked at may be so much farther.
    const AROUND: f32 = 10.0;
    if !rose::fits(size) {
        return turn.into();
    }
    let side = rose::INSET + rose::SIDE + AROUND + widest(shown);
    let clear = Rect::from_min_size(Pos2::new(size.x - side, 0.0), Vec2::splat(side));
    Fit::clear_of(shown.iter().flat_map(|s| places(s)), size, turn, clear)
}

/// The corners of a map that something is written into, or drawn, over whatever is there; what is
/// in the `others` is there already.
fn keep(
    shown: &[Shown],
    size: Vec2,
    others: impl Iterator<Item = Rect>,
) -> impl Iterator<Item = Keep> {
    // What is between two of the places that are looked at may be so much farther.
    const AROUND: f32 = 10.0;
    let room = Rect::from_min_size(Pos2::ZERO, size);
    let lines: usize = shown.iter().map(|s| 1 + s.bands.len()).sum();
    // However much there is to be said, the paths are to be somewhere too.
    let told = (Told::size(READOUT_W, lines.max(1)) + Vec2::splat(AROUND)).min(size / 2.0);
    let told = Rect::from_min_max(room.max - told, room.max);
    let rose = rose::fits(size).then(|| {
        let side = rose::INSET + rose::SIDE + AROUND;
        let clear = Rect::from_min_size(Pos2::new(size.x - side, 0.0), Vec2::splat(side));
        Keep { clear, worth: ROSE }
    });
    // The others are in a corner too, and there is nothing between them and the edges.
    let others = others.map(move |r| {
        let r = r.expand(AROUND);
        let far = 2.0 * AROUND;
        Rect::from_min_max(
            Pos2::new(
                if r.left() < far { 0.0 } else { r.left() },
                if r.top() < far { 0.0 } else { r.top() },
            ),
            Pos2::new(
                if r.right() > size.x - far { size.x } else { r.right() },
                if r.bottom() > size.y - far { size.y } else { r.bottom() },
            ),
        )
    });
    let others = others.map(|clear| Keep { clear, worth: OTHERS });
    std::iter::once(Keep { clear: told, worth: READOUT }).chain(rose).chain(others)
}

/// The distance on a path that cannot be told apart, in a part of the Earth.
pub(super) fn fine(view: &View, s: &Shown, area: [f64; 4]) -> f64 {
    // A point is the fewest metres where the path is the farthest from the equator.
    FINE * view.metres_per_point(farthest(s, area))
}

/// The latitude of a path in a part of the Earth where that is drawn the largest.
fn farthest(s: &Shown, area: [f64; 4]) -> f64 {
    let [.., south, north] = s.track.bounds();
    let [south, north] = [south, north].map(|v| v.clamp(area[2], area[3]));
    south.abs().max(north.abs()).min(89.0)
}

/// Where the places of a path are on the world, which is so many points wide.
fn on_map(per: f64, s: &Shown, area: [f64; 4]) -> OnMap<impl Fn([f64; 2]) -> [f64; 2]> {
    let degree = per / 360.0;
    let up = degree / farthest(s, area).to_radians().cos();
    OnMap { scale: [degree, up], place: basemap::world }
}

/// Whether two parts of the Earth, `[west, east, south, north]`, have something in common. One of
/// them may go on over 180°.
fn meet(a: [f64; 4], b: [f64; 4]) -> bool {
    let up = a[2] < b[3] && b[2] < a[3];
    let around = (-2..=2).map(|n| f64::from(n) * 360.0);
    up && around.into_iter().any(|by| a[0] + by < b[1] && b[0] < a[1] + by)
}

/// The place in the middle of all paths.
fn middle(shown: &[Shown]) -> Option<[f64; 2]> {
    let [x0, x1, y0, y1] = map::bounds(shown)?;
    Some([(x0 + x1) / 2.0, (y0 + y1) / 2.0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_of_the_earth_meet_on_either_side_of_180_degrees() {
        let fiji = [176.0, 182.0, -20.0, -15.0];
        assert!(meet([-180.0, -179.0, -18.0, -17.0], fiji));
        assert!(meet([177.0, 180.0, -18.0, -17.0], fiji));
        assert!(meet([-180.0, 180.0, -85.0, 85.0], fiji));
        assert!(!meet([-178.0, -170.0, -18.0, -17.0], fiji));
        assert!(!meet([177.0, 180.0, -14.0, 14.0], fiji));
    }
}
