//! The map of what is given in degrees: the Earth as `basemap` projects it, and the paths on it
//! by egui's own lines, over the map that is picked of those the user has. In place of axes it
//! says how long something on it is, and what place is under the pointer.

use egui::{Color32, CornerRadius, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

use basemap::{Camera, Corner, Faces, Layer, Look, Over, Sight, View};

use super::map::{self, Move, Shown};
use super::PathKey;
use crate::app::App;
use crate::carbon;

/// Around the map: over it the line under the head, at its right the sliders, and under it what
/// the unit of those needs.
const AROUND: [f32; 4] = [0.0, 8.0, 14.0, 22.0];
/// Two points of a line nearer to one another than this cannot be told apart.
const FINE: f64 = 0.25;
/// On a map of any colour a path is seen by what is under it, so much wider than it is; and what
/// the plots do not show of it lets the map through, by so much of its colour.
const CASING: f32 = 2.5;
const THROUGH: f32 = 0.6;

/// The lines of the paths, by where on the world they are.
struct Drawn {
    of: map::Lines,
    /// What of the Earth they were made for, `[west, east, south, north]`, and how many points
    /// the world was wide.
    area: [f64; 4],
    per: f64,
    /// With each the colour of its path, which the line is in where the plots show it.
    lines: Vec<(Vec<[f64; 2]>, Stroke, Color32)>,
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
    /// How many times the lines were made.
    round: u64,
    /// Where a drag with the right button began.
    band: Option<Pos2>,
    /// The paths that were on it.
    had: Vec<PathKey>,
    /// The scale as it was drawn last, and the place under the pointer as it was written.
    pub scale: Option<(Rect, basemap::ScaleBar)>,
    pub says: Option<String>,
    /// What there was of the map under it, if there is one; whom that names, and why there is
    /// none to be seen of it.
    pub sight: Option<Sight>,
    pub credit: Option<String>,
    pub note: Option<String>,
    /// What is written on it, and where.
    pub names: Vec<(String, Rect)>,
}

impl Earth {
    /// Show all of every path again.
    pub fn fit(&mut self) {
        self.camera = None;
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
        shown: &[Shown],
    ) -> Rect {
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
        (self.sight, self.credit, self.note) = (None, None, None);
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
            let under = t.background.gamma_multiply(0.8);
            for (line, stroke, colour) in self.drawn.iter().flat_map(|d| &d.lines) {
                let faint = stroke.color != *colour;
                let stroke = match on_map && faint {
                    true => Stroke::new(stroke.width + 1.0, colour.gamma_multiply(THROUGH)),
                    false => *stroke,
                };
                if on_map && !faint {
                    p.extend(view.line(line, Stroke::new(stroke.width + CASING, under)));
                }
                p.extend(view.line(line, stroke));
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
                    let corner = (Corner::SouthEast, None);
                    credit = Some(basemap::paint_note(&p, view, &words, corner, says));
                    notes.extend(credit);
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
                    let corner = (Corner::NorthWest, None);
                    notes.push(basemap::paint_note(&p, view, &words, corner, note));
                }
            }
            if let Some(at) = response.hover_pos().filter(|&at| pane.contains(at)) {
                let place = view.under(at);
                let says = basemap::coordinates(place, view.metres_per_point(place[1]));
                let corner = (Corner::SouthEast, credit);
                notes.push(basemap::paint_note(&p, view, &look, corner, &says));
                self.says = Some(says);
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
            lines.push((on_world(&x, &y, FINE / per), stroke, s.colour));
        });
        self.drawn = Some(Drawn { of, area, per, lines });
        self.round += 1;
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
