//! The map of what is given in degrees: the Earth as `basemap` projects it, and the paths on it
//! by egui's own lines. In place of axes it says how long something on it is, and what place is
//! under the pointer.

use egui::{Color32, CornerRadius, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

use basemap::{Camera, Corner, Look, View};

use super::map::{self, Move, Shown};
use super::PathKey;
use crate::app::App;
use crate::carbon;

/// Around the map: over it the line under the head, at its right the sliders, and under it what
/// the unit of those needs.
const AROUND: [f32; 4] = [0.0, 8.0, 14.0, 22.0];
/// Two points of a line nearer to one another than this cannot be told apart.
const FINE: f64 = 0.25;

/// The lines of the paths, by where on the world they are.
struct Drawn {
    of: map::Lines,
    /// What of the Earth they were made for, `[west, east, south, north]`, and how many points
    /// the world was wide.
    area: [f64; 4],
    per: f64,
    lines: Vec<(Vec<[f64; 2]>, Stroke)>,
}

#[derive(Default)]
pub(super) struct Earth {
    /// None shows everything, whatever there is.
    camera: Option<Camera>,
    /// The path that is to be shown as large as it can be.
    pub only: Option<PathKey>,
    /// What it showed last, and where.
    view: Option<View>,
    drawn: Option<Drawn>,
    /// Where a drag with the right button began.
    band: Option<Pos2>,
    /// The paths that were on it.
    had: Vec<PathKey>,
    /// The scale as it was drawn last, and the place under the pointer as it was written.
    pub scale: Option<(Rect, basemap::ScaleBar)>,
    pub says: Option<String>,
}

impl Earth {
    /// Show all of every path again.
    pub fn fit(&mut self) {
        self.camera = None;
    }

    pub fn view(&self) -> Option<&View> {
        self.view.as_ref()
    }

    /// The map with the paths on it, moved by the pointer first. Where it is.
    pub fn draw(&mut self, ui: &mut Ui, app: &App, rect: Rect, shown: &[Shown]) -> Rect {
        let t = carbon::of(ui);
        let [left, top, right, bottom] = AROUND;
        let least = rect.min + Vec2::new(left, top);
        let pane = Rect::from_min_max(least, (rect.max - Vec2::new(right, bottom)).max(least));
        let size = pane.size();
        // Another map altogether is shown from its beginning.
        if !shown.is_empty() {
            if !shown.iter().any(|s| self.had.contains(&s.key)) {
                self.camera = None;
            }
            self.had = shown.iter().map(|s| s.key.clone()).collect();
        }
        let all = over(shown.iter(), size);
        if let Some(only) = self.only.take() {
            self.camera = over(shown.iter().filter(|s| s.key == only), size);
        }
        let id = Id::unique("the map of the Earth");
        let response = ui.interact(pane, id, Sense::click_and_drag());
        let label = || egui::WidgetInfo::labeled(egui::Role::Image, true, "Map");
        response.widget_info(label);
        // While there is no path yet, it is loading: there is nothing to show.
        if let Some(all) = all {
            for moved in map::moves(ui, app, &response, pane, &mut self.band) {
                let is = self.camera.unwrap_or(all);
                self.camera = match moved {
                    Move::By(by) => Some(is.panned(by, size)),
                    Move::Nearer(factor, from) => Some(is.zoomed(factor, from, size)),
                    Move::All => None,
                };
            }
        }
        // All paths are on one world, whichever it is that was moved to.
        let camera = self.camera.zip(middle(shown)).map(|(camera, home)| camera.beside(home));
        let view = camera.or(all).map(|camera| View::new(camera, pane));
        self.view = view;
        (self.scale, self.says) = (None, None);
        let p = ui.painter().with_clip_rect(pane.intersect(ui.clip_rect()));
        p.rect_filled(pane, CornerRadius::ZERO, t.background);
        if let Some(view) = &view {
            self.lines(app, view, shown, t.background);
            for (line, stroke) in self.drawn.iter().flat_map(|d| &d.lines) {
                p.extend(view.line(line, *stroke));
            }
            let look = Look {
                ink: t.text_secondary,
                ground: t.background.gamma_multiply(0.8),
                font: carbon::mono(carbon::LABEL),
            };
            self.scale = Some(basemap::paint_scale(&p, view, &look, Corner::Left));
            if let Some(at) = response.hover_pos().filter(|&at| pane.contains(at)) {
                let place = view.under(at);
                let says = basemap::coordinates(place, view.metres_per_point(place[1]));
                basemap::paint_note(&p, view, &look, Corner::Right, &says);
                self.says = Some(says);
            }
        }
        if let Some((from, to)) = self.band.zip(response.interact_pointer_pos()) {
            map::paint_band(app, ui, pane, from, to);
        }
        let edge = Stroke::new(1.0, t.border_subtle_01);
        ui.painter().rect_stroke(pane, CornerRadius::ZERO, edge, StrokeKind::Inside);
        pane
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
            // A point is the fewest metres where the path is the farthest from the equator.
            let [.., south, north] = s.track.bounds();
            let [south, north] = [south, north].map(|v| v.clamp(area[2], area[3]));
            let fine = FINE * view.metres_per_point(south.abs().max(north.abs()).min(89.0));
            let (x, y) = s.track.drawn(times, area, fine);
            lines.push((on_world(&x, &y, FINE / per), stroke));
        });
        self.drawn = Some(Drawn { of, area, per, lines });
    }
}

/// All of some paths in a room.
fn over<'a>(shown: impl Iterator<Item = &'a Shown>, size: Vec2) -> Option<Camera> {
    let corners = shown.flat_map(|s| {
        let [x0, x1, y0, y1] = s.track.bounds();
        [[x0, y0], [x1, y1]]
    });
    Camera::over(corners, size)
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
