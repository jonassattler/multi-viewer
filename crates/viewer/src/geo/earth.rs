//! The map of what is given in degrees: the Earth as `basemap` projects it, and the paths on it
//! by egui's own lines, over the map that is picked of those the user has. In place of axes it
//! says how long something on it is, and what place is under the pointer.

use std::collections::{HashMap, HashSet};

use egui::{Color32, CornerRadius, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

use basemap::{Camera, Corner, Faces, Fit, Keep, Layer, Look, Over, Sight, Turn, View};

use super::bands::{Ground, CASING};
use super::map::{self, Move, On, Shown, Told, Wheel};
use super::{rose, PathKey};
use crate::app::App;
use crate::carbon;

/// What is between the map and the sliders at its right.
const BESIDE: f32 = 14.0;
/// Two points of a line nearer to one another than this cannot be told apart.
const FINE: f64 = 0.25;
/// What the plots do not show of a path lets the map through, by so much of its colour.
const THROUGH: f32 = 0.6;
/// How wide the corner is that the places and the values in it are written into, and how much
/// smaller the paths may be for none of them to be under those; to a lesser extent under the wind
/// rose, which says less; and hardly for the scale and for whom the map is of, which hide little.
const READOUT_W: f32 = 240.0;
const READOUT: f64 = 0.3;
const ROSE: f64 = 0.1;
const OTHERS: f64 = 0.04;

/// The lines of the paths, by where on the world they are.
struct Drawn {
    of: map::Lines,
    /// What of the Earth they were made for, `[west, east, south, north]`, and how many points
    /// the world was wide.
    area: [f64; 4],
    per: f64,
    /// With each the colour of its path, which the line is in where the plots show it, and whether
    /// there are series beside that.
    lines: Vec<(Vec<[f64; 2]>, Stroke, Color32, bool)>,
}

#[derive(Default)]
pub(super) struct Earth {
    /// None shows everything, whatever there is, put into the room like this.
    camera: Option<Camera>,
    fit: Fit,
    /// The path that is to be shown as large as it can be.
    pub only: Option<PathKey>,
    /// The map is to be turned for something to be as large as it can be: for a path, or for all
    /// of them.
    pub best: Option<Option<PathKey>>,
    /// What is around each path, by where that is in memory.
    outlines: HashMap<usize, Vec<[f64; 2]>>,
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
            self.outlines.retain(|of, _| shown.iter().any(|s| map::track_id(s) == *of));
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
        let all = self.over(shown.iter(), size);
        if let Some(only) = self.only.take() {
            self.camera = self.over(shown.iter().filter(|s| s.key == only), size);
        }
        let id = Id::unique("the map of the Earth");
        let response = ui.interact(pane, id, Sense::click_and_drag());
        let label = || egui::WidgetInfo::labeled(egui::Role::Image, true, "Map");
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
            self.lines(app, view, shown, t.background);
            let on_map = matches!(self.sight, Some(Sight::Map | Sight::Rough));
            // What is around them can not be seen through: it is over itself where a path is.
            let under = t.background;
            let lines = || self.drawn.iter().flat_map(|d| &d.lines);
            for (line, stroke, colour, _) in lines().filter(|(_, s, c, _)| s.color != *c) {
                let stroke = match on_map {
                    true => Stroke::new(stroke.width + 1.0, colour.gamma_multiply(THROUGH)),
                    false => *stroke,
                };
                p.extend(view.line(line, stroke));
            }
            let fine = |s: &Shown, area: [f64; 4]| fine(view, s, area);
            bands.make(shown, view.bounds(), view.world_width(), fine, basemap::world);
            let ground = Ground { colour: t.background, casing: on_map.then_some(under) };
            bands.paint(&p, shown, &ground, |s| map::window(app, s), |at| view.on_screen(at));
            for (line, stroke, _, banded) in lines().filter(|(_, s, c, _)| s.color == *c) {
                if on_map && !banded {
                    let wide = stroke.width + 2.0 * CASING;
                    p.extend(view.round_line(line, Stroke::new(wide, under)));
                }
                p.extend(view.round_line(line, *stroke));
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
                    (None, _) => Some(format!("{name}: its file is not there any more")),
                    (Some(Sight::TooFar), _) if !elsewhere => {
                        Some(format!("Zoom in to see {name}"))
                    }
                    (Some(Sight::Nothing), Some(why)) => Some(format!("{name}: {why}")),
                    (Some(Sight::Rough), _) if !elsewhere => {
                        Some(format!("{name} has no closer look at this"))
                    }
                    (Some(Sight::Nothing | Sight::TooFar | Sight::Rough), _) => {
                        Some(format!("{name} has nothing here"))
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
                basemap::coordinates([lon, lat], view.metres_per_point(lat))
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
                let plain = carbon::sans(carbon::LABEL);
                let slanted = carbon::italic(&plain).family;
                let strong = carbon::semibold(carbon::LABEL).family;
                let faces = Faces { plain: plain.family, strong, slanted };
                let lines = self.drawn.iter().flat_map(|d| &d.lines).map(|(line, ..)| &line[..]);
                let over = Over { lines: lines.collect(), round: self.round, notes };
                layer.paint_names(&p, view, &faces, &over);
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
            let of = self.outlines.entry(map::track_id(s)).or_insert_with(|| {
                let [x0, x1, y0, y1] = s.track.bounds();
                // Less than that is not seen when all of it is.
                let fine = basemap::distance([x0, y0], [x1, y1]) / 4000.0;
                let (x, y) = s.track.drawn(s.track.times(), s.track.bounds(), fine);
                basemap::outline(x.into_iter().zip(y).map(|(x, y)| [x, y]))
            });
            out.extend_from_slice(of);
        }
        out
    }

    /// All of some paths in a room, on the map as it is turned.
    fn over<'a>(&mut self, shown: impl Iterator<Item = &'a Shown>, size: Vec2) -> Option<Camera> {
        if self.fit != Fit::default() {
            return Camera::fitted(self.around(shown), size, self.fit);
        }
        let corners = shown.flat_map(|s| {
            let [x0, x1, y0, y1] = s.track.bounds();
            [[x0, y0], [x1, y1]]
        });
        Camera::over(corners, size)
    }

    /// Have the lines made anew, if those there are would not do.
    fn lines(&mut self, app: &App, view: &View, shown: &[Shown], ground: Color32) {
        let of = map::Lines::of(app, shown, ground);
        let sees = view.bounds();
        let per = view.world_width();
        let good = self.drawn.as_ref().is_some_and(|d| {
            let [w, e, s, n] = d.area;
            let there = sees[0] >= w && sees[1] <= e && sees[2] >= s && sees[3] <= n;
            d.of == of && there && (0.3..=2.0).contains(&(per / d.per))
        });
        if good {
            return;
        }
        // Some way around what is shown, so that it can be moved a little without.
        let (w, h) = ((sees[1] - sees[0]) / 2.0, (sees[3] - sees[2]) / 2.0);
        let area = [sees[0] - w, sees[1] + w, sees[2] - h, sees[3] + h];
        let mut lines = Vec::new();
        map::each_line(app, shown, ground, |s, times, stroke| {
            let (x, y) = s.track.drawn(times, area, fine(view, s, area));
            lines.push((on_world(&x, &y, FINE / per), stroke, s.colour, s.is_banded()));
        });
        self.drawn = Some(Drawn { of, area, per, lines });
        self.round += 1;
    }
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
    let lines: usize = shown.iter().map(|s| 1 + s.seen().count()).sum();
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
fn fine(view: &View, s: &Shown, area: [f64; 4]) -> f64 {
    // A point is the fewest metres where the path is the farthest from the equator.
    let [.., south, north] = s.track.bounds();
    let [south, north] = [south, north].map(|v| v.clamp(area[2], area[3]));
    FINE * view.metres_per_point(south.abs().max(north.abs()).min(89.0))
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

/// Where a line from place to place is on the world, without those of its points that are no
/// farther than `fine` from the one before. Where it ends, and where it is broken, stays.
fn on_world(x: &[f64], y: &[f64], fine: f64) -> Vec<[f64; 2]> {
    let mut out: Vec<[f64; 2]> = Vec::new();
    for (i, (&x_i, &y_i)) in x.iter().zip(y).enumerate() {
        let at = basemap::world([x_i, y_i]);
        let ends = x.get(i + 1).is_none_or(|next| next.is_nan());
        // One next to no place is as far from it as nobody knows.
        let near = out.last().is_some_and(|last| (at[0] - last[0]).hypot(at[1] - last[1]) <= fine);
        if ends || !near {
            out.push(at);
        }
    }
    out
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

    #[test]
    fn a_line_keeps_its_ends_and_its_gaps_and_little_of_what_stood_still() {
        const NAN: f64 = f64::NAN;
        let x = [10.0, 10.0, 10.0, 10.1, 10.1, NAN, 10.1, 10.1, 11.0, 11.0];
        let y = [50.0, 50.0, 50.0, 50.0, 50.0, NAN, 50.0, 50.0, 50.0, 50.0];
        let line = on_world(&x, &y, 1e-6);
        let lons: Vec<f64> = line.iter().map(|p| (p[0] - 0.5) * 360.0).collect();
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9 || a.is_nan() && b.is_nan();
        let is = [10.0, 10.1, 10.1, NAN, 10.1, 11.0, 11.0];
        assert!(
            lons.len() == is.len() && lons.iter().zip(is).all(|(a, b)| near(*a, b)),
            "{lons:?}"
        );
    }
}
