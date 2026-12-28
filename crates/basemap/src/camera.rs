//! What part of the world is looked at, and where that is on the screen.

use egui::{Pos2, Rect, Shape, Stroke, Vec2};

use crate::globe::{degrees, metres_across, world};

/// How many points wide a tile is at a whole zoom: at zoom 0 one tile is the world, and at each
/// further one it is twice as wide.
pub const TILE: f64 = 512.0;

/// A tile of this zoom is some two metres wide.
pub(crate) const MOST_ZOOM: f64 = 24.0;

/// How much of the room is left empty around what all of is to be seen.
const AROUND: f64 = 0.1;

/// What is in the middle, on the world, how many points the world is wide, and how far it is
/// turned.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    middle: [f64; 2],
    per: f64,
    turn: Turn,
}

/// How far a map is turned, clockwise: at 90° north is at the right. Kept as the sine and the
/// cosine of that, which are whole numbers for a quarter of a circle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    sin: f64,
    cos: f64,
}

impl Default for Turn {
    fn default() -> Turn {
        Turn::NORTH
    }
}

impl Turn {
    /// North is up.
    pub const NORTH: Turn = Turn { sin: 0.0, cos: 1.0 };

    pub fn degrees(degrees: f64) -> Turn {
        let whole = degrees.rem_euclid(360.0);
        let quarter = (whole / 90.0).round();
        if (whole - quarter * 90.0).abs() < 1e-9 {
            let (sin, cos) =
                [(0.0, 1.0), (1.0, 0.0), (0.0, -1.0), (-1.0, 0.0)][quarter as usize % 4];
            return Turn { sin, cos };
        }
        let (sin, cos) = whole.to_radians().sin_cos();
        Turn { sin, cos }
    }

    /// From -180° to 180°.
    pub fn in_degrees(self) -> f64 {
        self.sin.atan2(self.cos).to_degrees()
    }

    /// Whether what is upright is upright or lies flat.
    pub(crate) fn is_square(self) -> bool {
        self.sin == 0.0 || self.cos == 0.0
    }

    /// From the world to the screen.
    pub(crate) fn out(self, [x, y]: [f64; 2]) -> [f64; 2] {
        [self.cos * x - self.sin * y, self.sin * x + self.cos * y]
    }

    /// From the screen to the world.
    fn back(self, [x, y]: [f64; 2]) -> [f64; 2] {
        Turn { sin: -self.sin, ..self }.out([x, y])
    }

    /// How wide and how high a room on the screen is on the world, with all of it in that.
    fn around(self, size: Vec2) -> [f64; 2] {
        let [w, h] = [size.x, size.y].map(|v| f64::from(v.max(0.0)));
        let (sin, cos) = (self.sin.abs(), self.cos.abs());
        [cos * w + sin * h, sin * w + cos * h]
    }
}

/// What is around some places on the world once that is turned, in the directions of the screen.
fn extent(places: &[[f64; 2]], turn: Turn) -> [f64; 4] {
    let none = [f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY];
    places
        .iter()
        .map(|&at| turn.out(at))
        .fold(none, |[x0, x1, y0, y1], [x, y]| [x0.min(x), x1.max(x), y0.min(y), y1.max(y)])
}

/// How wide and how high what is left of a room is, with some of it empty around that.
fn room(size: Vec2) -> [f64; 2] {
    [size.x, size.y].map(|points| f64::from(points.max(1.0)) * (1.0 - AROUND))
}

/// How large all of some places can be in a room.
fn fits([x0, x1, y0, y1]: [f64; 4], size: Vec2) -> f64 {
    let [w, h] = room(size);
    (w / (x1 - x0)).min(h / (y1 - y0))
}

/// The places that are around all others, in the order they are passed in on the way around.
fn hull(mut places: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    places.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    places.dedup();
    if places.len() < 3 {
        return places;
    }
    let half = |places: &mut dyn Iterator<Item = [f64; 2]>| {
        let mut out: Vec<[f64; 2]> = Vec::new();
        for at in places {
            while let [.., a, b] = out[..] {
                let left = (b[0] - a[0]) * (at[1] - a[1]) - (b[1] - a[1]) * (at[0] - a[0]);
                if left > 0.0 {
                    break;
                }
                out.pop();
            }
            out.push(at);
        }
        out.pop();
        out
    };
    let mut all = half(&mut places.iter().copied());
    all.extend(half(&mut places.iter().rev().copied()));
    all
}

/// How all of some places are put into a room: how far the map is turned for that, how large they
/// are of what there is room for, and in what that leaves, how far from its middle to its edges
/// they are: from -1, at the left or at the top, to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    turn: Turn,
    share: f64,
    lean: [f64; 2],
}

impl Default for Fit {
    fn default() -> Fit {
        Turn::NORTH.into()
    }
}

/// As large as can be on a map that is turned so far, in the middle.
impl From<Turn> for Fit {
    fn from(turn: Turn) -> Fit {
        Fit { turn, share: 1.0, lean: [0.0; 2] }
    }
}

/// A part of a room that is better left to what else is there: where that is, from the upper left
/// corner of the room, and how much smaller all may be for none of it to be there, at the most.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keep {
    pub clear: Rect,
    pub worth: f64,
}

impl Keep {
    /// How much smaller all may be for this place not to be there. One that is only just there is
    /// in the way as well, if not by as much as one in the midst of it.
    fn costs(&self, [x, y]: [f64; 2], size: Vec2) -> f64 {
        const JUST: f64 = 0.4;
        let r = self.clear;
        let [left, right, top, bottom] = [r.left(), r.right(), r.top(), r.bottom()].map(f64::from);
        if x <= left || x >= right || y <= top || y >= bottom {
            return 0.0;
        }
        // The way out of it, which is never over an edge of the room.
        let (wide, high) = (f64::from(size.x), f64::from(size.y));
        let outs = [
            (left > 0.0, (x - left) / (right - left)),
            (right < wide, (right - x) / (right - left)),
            (top > 0.0, (y - top) / (bottom - top)),
            (bottom < high, (bottom - y) / (bottom - top)),
        ];
        let out = outs.into_iter().filter(|(is, _)| *is).map(|(_, far)| far).fold(1.0, f64::min);
        self.worth * (JUST + (1.0 - JUST) * out)
    }
}

impl Fit {
    pub fn turn(&self) -> Turn {
        self.turn
    }

    /// How many points what is `all` around some places is moved by, where a world is `per` wide.
    fn moved(&self, [x0, x1, y0, y1]: [f64; 4], per: f64, size: Vec2) -> [f64; 2] {
        let [w, h] = room(size);
        let left = [w - (x1 - x0) * per, h - (y1 - y0) * per];
        [0, 1].map(|i| self.lean[i] * left[i].max(0.0) / 2.0)
    }

    /// As large as all of some places can be in `size`, on a map that is turned so far, with none of
    /// them in `clear`, which is given from the upper left corner: beside the middle for that, if
    /// that will do, and else smaller too. In the middle where nothing would.
    pub fn clear_of(
        places: impl IntoIterator<Item = [f64; 2]>,
        size: Vec2,
        turn: Turn,
        clear: Rect,
    ) -> Fit {
        /// Smaller than this they are not for that.
        const LEAST: i32 = 40;
        const LEANS: [f64; 9] = [0.0, -0.25, 0.25, -0.5, 0.5, -0.75, 0.75, -1.0, 1.0];
        let turned: Vec<[f64; 2]> = there(places).map(|at| turn.out(at)).collect();
        let all @ [x0, x1, y0, y1] = extent(&turned, Turn::NORTH);
        let fits = fits(all, size);
        let whole = Fit::from(turn);
        if turned.is_empty() || !fits.is_finite() {
            return whole;
        }
        let [left, right] = [clear.left(), clear.right()].map(f64::from);
        let [top, bottom] = [clear.top(), clear.bottom()].map(f64::from);
        let [middle_x, middle_y] = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
        let [half_w, half_h] = [f64::from(size.x) / 2.0, f64::from(size.y) / 2.0];
        let mut leans: Vec<[f64; 2]> = LEANS.iter().flat_map(|&x| LEANS.map(|y| [x, y])).collect();
        leans.sort_by(|a, b| (a[0].hypot(a[1])).total_cmp(&b[0].hypot(b[1])));
        let tries =
            (LEAST..=100).rev().flat_map(|share| leans.iter().map(move |lean| (share, lean)));
        let fit = tries.map(|(share, &lean)| Fit { turn, share: f64::from(share) / 100.0, lean });
        let is_clear = |fit: &Fit| {
            let per = fits * fit.share;
            let by = fit.moved(all, per, size);
            !turned.iter().any(|[x, y]| {
                let x = half_w + by[0] + (x - middle_x) * per;
                let y = half_h + by[1] + (y - middle_y) * per;
                x > left && x < right && y > top && y < bottom
            })
        };
        fit.into_iter().find(is_clear).unwrap_or(whole)
    }

    /// Turned as it has to be for all of some places to be as large as they can be in `size`: as
    /// little as that takes. Where there is something to keep clear of, that can be any way round,
    /// and they can be a little smaller, and beside the middle.
    pub fn best(
        places: impl IntoIterator<Item = [f64; 2]>,
        size: Vec2,
        keep: &[Keep],
    ) -> Option<Fit> {
        let places: Vec<_> = there(places).collect();
        let around = hull(places.clone());
        let (turn, per) = largest(&around, size)?;
        if keep.is_empty() || !per.is_finite() {
            return Some(Turn::degrees(turn).into());
        }
        /// What is better by less than this is not worth to turn the map for.
        const WORTH: f64 = 1.0005;
        /// What it costs to be at an edge of the room, and not in the middle.
        const BESIDE: f64 = 0.01;
        const SHARES: [f64; 7] = [1.0, 0.95, 0.9, 0.85, 0.8, 0.75, 0.7];
        const LEANS: [f64; 5] = [0.0, -0.5, 0.5, -1.0, 1.0];
        let mut best = (Fit::from(Turn::degrees(turn)), f64::NEG_INFINITY);
        let mut turned = Vec::new();
        let mut search = |degrees: f64, worth: f64| {
            let turn = Turn::degrees(degrees);
            let all @ [x0, x1, y0, y1] = extent(&around, turn);
            let fits = fits(all, size);
            turned.clear();
            let middle = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
            turned.extend(places.iter().map(|&at| {
                let [x, y] = turn.out(at);
                [x - middle[0], y - middle[1]]
            }));
            for share in SHARES {
                let large = fits / per * share;
                // Nor can it be the best if nothing were in the way.
                if large <= best.1 * worth {
                    break;
                }
                for lean in LEANS.iter().flat_map(|&x| LEANS.map(|y| [x, y])) {
                    let fit = Fit { turn, share, lean };
                    let beside = BESIDE * (lean[0].abs() + lean[1].abs());
                    let most = large * (1.0 - beside);
                    if most <= best.1 * worth {
                        continue;
                    }
                    let per = fits * share;
                    let by = fit.moved(all, per, size);
                    let half = [f64::from(size.x) / 2.0, f64::from(size.y) / 2.0];
                    let cost = keep.iter().map(|keep| {
                        let of = |at: &[f64; 2]| {
                            keep.costs([0, 1].map(|i| half[i] + by[i] + at[i] * per), size)
                        };
                        turned.iter().map(of).fold(0.0, f64::max)
                    });
                    let good = most * (1.0 - cost.sum::<f64>());
                    if good > best.1 * worth {
                        best = (fit, good);
                    }
                }
            }
            best.0.turn.in_degrees()
        };
        let mut about = turn;
        for step in 0..=36 {
            for side in [5.0, -5.0] {
                about = search(turn + f64::from(step) * side, WORTH);
            }
        }
        for by in [1.0, 0.1] {
            let from = about;
            for step in -5..=5 {
                about = search(from + f64::from(step) * by, 1.0);
            }
        }
        Some(best.0)
    }
}

/// How far the map has to be turned for all of some places, which are those around them, to be as
/// large as they can be, and how large that is. As little as that takes, and no further than to
/// either side: the other way round they are as large.
fn largest(around: &[[f64; 2]], size: Vec2) -> Option<(f64, f64)> {
    /// What is larger by less than this is not worth to turn the map for.
    const WORTH: f64 = 1.0005;
    if around.is_empty() {
        return None;
    }
    let per = |degrees: f64| fits(extent(around, Turn::degrees(degrees)), size);
    let mut best = (0.0, per(0.0));
    let mut search = |degrees: f64, worth: f64| {
        let per = per(degrees);
        if per > best.1 * worth {
            best = (degrees, per);
        }
        best.0
    };
    let mut about = 0.0;
    for step in 1..=180 {
        for side in [0.5, -0.5] {
            about = search(f64::from(step) * side, WORTH);
        }
    }
    // It is the best where two sides of it are as near to the edges, between these steps.
    for by in [0.05, 0.005] {
        let from = about;
        for step in -10..=10 {
            about = search(from + f64::from(step) * by, 1.0);
        }
    }
    Some(best)
}

impl Camera {
    /// All of some places, as large as they fit into `size`, with north up. None if there is none.
    pub fn over(places: impl IntoIterator<Item = [f64; 2]>, size: Vec2) -> Option<Camera> {
        Camera::over_turned(places, size, Turn::NORTH)
    }

    /// The same on a map that is turned.
    pub fn over_turned(
        places: impl IntoIterator<Item = [f64; 2]>,
        size: Vec2,
        turn: Turn,
    ) -> Option<Camera> {
        Camera::fitted(places, size, turn.into())
    }

    /// All of some places, put into `size` like this.
    pub fn fitted(
        places: impl IntoIterator<Item = [f64; 2]>,
        size: Vec2,
        fit: Fit,
    ) -> Option<Camera> {
        let places: Vec<_> = there(places).collect();
        (!places.is_empty()).then(|| {
            let all @ [x0, x1, y0, y1] = extent(&places, fit.turn);
            // One place alone is as near as anything can be.
            let per = fits(all, size) * fit.share;
            let [x, y] = fit.moved(all, per, size).map(|by| if per.is_finite() { by } else { 0.0 });
            let middle = fit.turn.back([(x0 + x1) / 2.0 - x / per, (y0 + y1) / 2.0 - y / per]);
            Camera { middle, per, turn: fit.turn }.within(size)
        })
    }

    /// How far it is turned.
    pub fn turn(&self) -> Turn {
        self.turn
    }

    /// Turned so far, about what is so many points `from` the middle.
    pub fn turned(self, turn: Turn, from: Vec2, size: Vec2) -> Camera {
        let from = [from.x, from.y].map(|v| f64::from(v) / self.per);
        let (was, is) = (self.turn.back(from), turn.back(from));
        let middle = [0, 1].map(|i| self.middle[i] + was[i] - is[i]);
        Camera { middle, turn, ..self }.within(size)
    }

    /// The zoom, as maps on the web count it for tiles of [`TILE`] points.
    pub fn zoom(&self) -> f64 {
        (self.per / TILE).log2()
    }

    /// The same, as far as it can be looked at in this room: the world fills it, and nothing is
    /// so near that it is nothing any more.
    fn within(self, size: Vec2) -> Camera {
        let around = self.turn.around(size);
        let least = around[0].max(around[1]).max(1.0);
        let most = (TILE * MOST_ZOOM.exp2()).max(least);
        let per = if self.per.is_nan() { most } else { self.per.clamp(least, most) };
        let half = (around[1] / 2.0 / per).min(0.5);
        let middle = [self.middle[0], self.middle[1].clamp(half, 1.0 - half)];
        Camera { middle, per, ..self }
    }

    /// With what it shows moved by so many points.
    pub fn panned(self, by: Vec2, size: Vec2) -> Camera {
        let by = self.turn.back([by.x, by.y].map(|v| f64::from(v) / self.per));
        let middle = [0, 1].map(|i| self.middle[i] - by[i]);
        Camera { middle, ..self }.within(size)
    }

    /// Nearer by `factor`. What is so many points `from` the middle stays where it is.
    pub fn zoomed(self, factor: f64, from: Vec2, size: Vec2) -> Camera {
        let per = Camera { per: self.per * factor, ..self }.within(size).per;
        let moved = 1.0 / self.per - 1.0 / per;
        let from = self.turn.back([from.x, from.y].map(|v| f64::from(v) * moved));
        let middle = [0, 1].map(|i| self.middle[i] + from[i]);
        Camera { middle, per, ..self }.within(size)
    }

    /// The same part of the Earth on the world on which a place is nearest to it. East and west
    /// there is always another world; what is drawn on one of them only is not lost that way to
    /// who goes around the Earth.
    pub fn beside(self, place: [f64; 2]) -> Camera {
        let [x, y] = self.middle;
        Camera { middle: [x - (x - world(place)[0]).round(), y], ..self }
    }
}

/// Those of some places that are around all others. However a map is turned, they alone say how
/// large all of them are on it.
pub fn outline(places: impl IntoIterator<Item = [f64; 2]>) -> Vec<[f64; 2]> {
    hull(there(places).collect()).into_iter().map(degrees).collect()
}

/// Places on the world, without those that are nowhere.
fn there(places: impl IntoIterator<Item = [f64; 2]>) -> impl Iterator<Item = [f64; 2]> {
    places.into_iter().map(world).filter(|p| p.iter().all(|v| v.is_finite()))
}

/// A part of the world on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    camera: Camera,
    rect: Rect,
}

impl View {
    pub fn new(camera: Camera, rect: Rect) -> View {
        View { camera: camera.within(rect.size()), rect }
    }

    /// The nearest there is to it on which a tile is a whole number of pixels wide: one that is
    /// drawn as wide is seen as it is. Nothing is half a pixel from where it was for each tile
    /// that it is away from the middle.
    pub fn in_pixels(self, pixels_per_point: f32) -> View {
        let tiles = self.camera.zoom().round().max(0.0).exp2();
        let pixel = tiles / f64::from(pixels_per_point.max(0.1));
        let per = (self.camera.per / pixel).round() * pixel;
        let is = View::new(Camera { per, ..self.camera }, self.rect);
        // The world has to fill the room all the same.
        if is.camera.per == per {
            return is;
        }
        let per = if per < is.camera.per { per + pixel } else { per - pixel };
        View::new(Camera { per, ..self.camera }, self.rect)
    }

    pub fn camera(&self) -> Camera {
        self.camera
    }

    /// Where on the screen it is.
    pub fn rect(&self) -> Rect {
        self.rect
    }

    /// Where on the screen a place is, which need not be in view.
    pub fn place(&self, place: [f64; 2]) -> Pos2 {
        self.on_screen(world(place))
    }

    /// Where on the screen somewhere on the world is.
    pub fn on_screen(&self, [x, y]: [f64; 2]) -> Pos2 {
        let Camera { middle, per, turn } = self.camera;
        let [x, y] = turn.out([(x - middle[0]) * per, (y - middle[1]) * per]);
        self.rect.center() + Vec2::new(x as f32, y as f32)
    }

    fn on_world(&self, at: Pos2) -> [f64; 2] {
        let Camera { middle, per, turn } = self.camera;
        let from = at - self.rect.center();
        let from = turn.back([from.x, from.y].map(|v| f64::from(v) / per));
        [middle[0] + from[0], middle[1] + from[1]]
    }

    /// The place under a point of the screen, its longitude from -180° to 180°.
    pub fn under(&self, at: Pos2) -> [f64; 2] {
        let [x, y] = self.on_world(at);
        degrees([x.rem_euclid(1.0), y])
    }

    /// The corners of what is in view on the world: the first one and, to its south east, the
    /// last. East and west of the world there is the next one. On a map that is turned there is
    /// more between them than what is in view.
    pub(crate) fn world(&self) -> [[f64; 2]; 2] {
        let r = self.rect;
        let corners = [r.min, r.max, r.right_top(), r.left_bottom()].map(|at| self.on_world(at));
        let [x0, x1, y0, y1] = extent(&corners, Turn::NORTH);
        [[x0, y0], [x1, y1]]
    }

    /// The longitudes and the latitudes in view, `[west, east, south, north]`. Those of the next
    /// world beside this one are past 180°. Where the map is turned, not all of these are.
    pub fn bounds(&self) -> [f64; 4] {
        let [[west, north], [east, south]] = self.world().map(degrees);
        [west, east, south, north]
    }

    /// How many points the world is wide.
    pub fn world_width(&self) -> f64 {
        self.camera.per
    }

    /// How many metres a point is at a latitude: ever fewer away from the equator.
    pub fn metres_per_point(&self, lat: f64) -> f64 {
        metres_across(lat) / self.camera.per
    }

    /// A line from place to place, each given by where it is on the world, and broken where one
    /// is not a number. What of it is out of view is left out.
    pub fn line(&self, on_world: &[[f64; 2]], stroke: Stroke) -> Vec<Shape> {
        let seen = self.rect.expand(2.0 * stroke.width.max(1.0));
        let mut out = Vec::new();
        for run in on_world.split(|p| p.iter().any(|v| v.is_nan())) {
            let mut line: Vec<Pos2> = Vec::new();
            let mut from: Option<Pos2> = None;
            let mut end = |line: &mut Vec<Pos2>| {
                if !line.is_empty() {
                    out.push(Shape::line(std::mem::take(line), stroke));
                }
            };
            for to in run.iter().map(|&p| self.on_screen(p)) {
                let Some(from) = from.replace(to) else { continue };
                if !seen.intersects(Rect::from_two_pos(from, to)) {
                    end(&mut line);
                    continue;
                }
                if line.is_empty() {
                    line.push(from);
                }
                line.push(to);
            }
            end(&mut line);
        }
        out
    }

    /// The same, round at its ends and where it turns sharply. Its colour is to be one that
    /// nothing is seen through: there it is over itself.
    pub fn round_line(&self, on_world: &[[f64; 2]], stroke: Stroke) -> Vec<Shape> {
        let mut out = self.line(on_world, stroke);
        round_off(&mut out, stroke);
        out
    }
}

/// Have lines be round at their ends and where they turn sharply.
pub fn round_off(lines: &mut Vec<Shape>, stroke: Stroke) {
    /// The cosine of how far one turns where that is not seen.
    const SHARP: f32 = 0.6;
    round_off_beyond(SHARP, lines, stroke);
}

/// The same with a dot at their ends, and else only where egui cuts a line off, which it does where
/// one turns by more than a right angle: for lines with so many turns that each dot counts.
pub fn round_off_few(lines: &mut Vec<Shape>, stroke: Stroke) {
    /// A little less than a right angle.
    const CUT: f32 = 0.02;
    round_off_beyond(CUT, lines, stroke);
}

/// Where the cosine of how far a line turns is less than `sharp`.
fn round_off_beyond(sharp: f32, lines: &mut Vec<Shape>, stroke: Stroke) {
    let dot = |at: Pos2| Shape::circle_filled(at, stroke.width / 2.0, stroke.color);
    let mut dots = Vec::new();
    for shape in &*lines {
        let Shape::Path(path) = shape else { continue };
        dots.extend([path.points.first(), path.points.last()].into_iter().flatten().copied());
        dots.extend(path.points.windows(3).filter_map(|w| {
            let (a, b) = ((w[1] - w[0]).normalized(), (w[2] - w[1]).normalized());
            (a.dot(b) < sharp).then_some(w[1])
        }));
    }
    lines.extend(dots.into_iter().map(dot));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::distance;

    const MUNICH: [f64; 2] = [11.5755, 48.1374];
    const VIENNA: [f64; 2] = [16.3725, 48.2083];

    fn room() -> Rect {
        Rect::from_min_size(Pos2::new(30.0, 40.0), Vec2::new(800.0, 500.0))
    }

    fn view(of: &[[f64; 2]]) -> View {
        View::new(Camera::over(of.iter().copied(), room().size()).unwrap(), room())
    }

    fn same(a: [f64; 2], b: [f64; 2]) -> bool {
        distance(a, b) < 1e-3
    }

    #[test]
    fn a_fit_leaves_a_corner_to_what_is_in_it() {
        let size = room().size();
        let corner = Rect::from_min_size(Pos2::new(size.x - 120.0, 0.0), Vec2::splat(120.0));
        let at = |x: f64, y: f64| [11.0 + x, 48.0 + y];
        let on = |places: &[[f64; 2]], turn: f64| {
            let turn = Turn::degrees(turn);
            let fit = Fit::clear_of(places.iter().copied(), size, turn, corner);
            let view = View::new(
                Camera::fitted(places.iter().copied(), size, fit).unwrap(),
                Rect::from_min_size(Pos2::ZERO, size),
            );
            let there: Vec<Pos2> = places.iter().map(|&place| view.place(place)).collect();
            assert!(there.iter().all(|at| view.rect().contains(*at)), "{there:?}");
            (fit, there)
        };
        // A frame would be in it, whichever way it is turned: beside it, it is a little smaller.
        let frame: Vec<[f64; 2]> = (0..=40)
            .map(|i| f64::from(i) / 40.0)
            .flat_map(|k| [at(k, 0.0), at(k, 0.5), at(0.0, k / 2.0), at(1.0, k / 2.0)])
            .collect();
        for turn in [0.0, 30.0, 90.0, 180.0, -100.0] {
            let (fit, there) = on(&frame, turn);
            assert!(!there.iter().any(|at| corner.contains(*at)), "{turn}: {fit:?}");
            assert!(fit.share > 0.7, "{turn}: {fit:?}");
        }
        // What is not in it is as large as without, and in the middle.
        let slope = [at(0.0, 0.5), at(0.5, 0.25), at(1.0, 0.0)];
        assert_eq!(on(&slope, 0.0).0, Fit::default());
        // Up into it: as large, to the side of it.
        let up = [at(0.0, 0.0), at(0.0, 0.5), at(0.3, 0.5)];
        assert_eq!(on(&up, 0.0).0.share, 1.0);
        // One place is in the middle of everything.
        assert_eq!(on(&[MUNICH], 0.0).0, Fit::default());
    }

    #[test]
    fn of_a_line_only_what_is_in_view_is_drawn() {
        let v = view(&[MUNICH, VIENNA]);
        let stroke = Stroke::new(2.0, egui::Color32::RED);
        let line = |places: &[[f64; 2]]| {
            let on_world: Vec<_> = places.iter().map(|&p| world(p)).collect();
            let shapes = v.line(&on_world, stroke);
            let points = |shape: Shape| match shape {
                Shape::Path(path) => path.points.len(),
                _ => 0,
            };
            shapes.into_iter().map(points).collect::<Vec<_>>()
        };
        let (paris, rome, nowhere) = ([2.35, 48.86], [12.5, 41.9], [f64::NAN; 2]);
        assert_eq!(line(&[MUNICH, VIENNA]), [2]);
        assert_eq!(line(&[MUNICH, nowhere, VIENNA, MUNICH]), [2]);
        // Out of it and in again, somewhere else.
        assert_eq!(line(&[MUNICH, rome, [12.4, 41.8], rome, VIENNA]), [2, 2]);
        // From one side of it to the other.
        assert_eq!(line(&[paris, [30.0, 47.5]]), [2]);
        assert_eq!(line(&[rome, [12.4, 41.8]]), [0; 0]);
        // One that stands still is there.
        assert_eq!(line(&[MUNICH, MUNICH]), [2]);
    }

    #[test]
    fn all_that_is_to_be_seen_is_in_view_and_fills_it() {
        let v = view(&[MUNICH, VIENNA]);
        let (a, b) = (v.place(MUNICH), v.place(VIENNA));
        assert!((b.x - a.x - 720.0).abs() < 0.01 && b.y < a.y, "{a} {b}");
        let middle = a + (b - a) / 2.0;
        assert!(middle.distance(room().center()) < 0.01);
        assert_eq!(Camera::over([], room().size()), None);
        assert_eq!(Camera::over([[f64::NAN, 0.0]], room().size()), None);
        // One place alone has some metres around it.
        let v = view(&[MUNICH]);
        assert_eq!(v.place(MUNICH), room().center());
        assert!((v.camera().zoom() - MOST_ZOOM).abs() < 1e-9);
        assert!(v.metres_per_point(48.0) < 0.01);
    }

    #[test]
    fn a_point_is_over_the_place_that_is_under_it() {
        let v = view(&[MUNICH, VIENNA]);
        assert!(same(v.under(v.place(MUNICH)), MUNICH) || v.metres_per_point(48.0) > 1e-3);
        for at in [room().min, room().center(), room().max] {
            assert!(v.place(v.under(at)).distance(at) < 1e-2);
        }
        let [west, east, south, north] = v.bounds();
        assert!(v.place([west, north]).distance(room().min) < 1e-2);
        assert!(v.place([east, south]).distance(room().max) < 1e-2);
    }

    #[test]
    fn it_is_moved_with_the_pointer_and_zoomed_about_it() {
        let (v, size) = (view(&[MUNICH, VIENNA]), room().size());
        let by = Vec2::new(120.0, -33.0);
        let moved = View::new(v.camera().panned(by, size), room());
        assert!(moved.place(MUNICH).distance(v.place(MUNICH) + by) < 0.01);
        let at = room().center() + Vec2::new(200.0, 90.0);
        for factor in [1.25, 40.0, 0.8] {
            let zoomed = View::new(v.camera().zoomed(factor, at - room().center(), size), room());
            assert!(zoomed.place(v.under(at)).distance(at) < 0.01, "{factor}");
            assert!((zoomed.world_width() / v.world_width() - factor).abs() < 1e-9);
        }
    }

    #[test]
    fn a_map_that_is_turned_has_its_places_where_they_are_seen() {
        let (v, size) = (view(&[MUNICH, VIENNA]), room().size());
        let c = room().center();
        // North, and then east, is where it is said to be.
        for (degrees, to) in [(0.0, -Vec2::Y), (90.0, Vec2::X), (180.0, Vec2::Y), (-90.0, -Vec2::X)]
        {
            let turned = v.camera().turned(Turn::degrees(degrees), Vec2::ZERO, size);
            assert!(turned.turn().is_square());
            let is = View::new(turned, room());
            let [lon, lat] = is.under(c);
            let north = is.place([lon, lat + 0.01]) - c;
            assert!((north.normalized() - to).length() < 1e-3, "{degrees}: {north}");
        }
        for degrees in [17.0, 90.0, 213.0] {
            // About the pointer, whose place stays.
            let at = c + Vec2::new(-150.0, 120.0);
            let turned = v.camera().turned(Turn::degrees(degrees), at - c, size);
            let is = View::new(turned, room());
            assert!(is.place(v.under(at)).distance(at) < 0.01, "{degrees}");
            assert!((is.camera().turn().in_degrees().rem_euclid(360.0) - degrees).abs() < 1e-9);
            assert_eq!(is.world_width(), v.world_width());
            // It is moved and zoomed as any other.
            let by = Vec2::new(40.0, 25.0);
            let moved = View::new(turned.panned(by, size), room());
            assert!(moved.place(MUNICH).distance(is.place(MUNICH) + by) < 0.01);
            let nearer = View::new(turned.zoomed(3.0, at - c, size), room());
            assert!(nearer.place(is.under(at)).distance(at) < 0.01);
            for at in [room().min, room().center(), room().max, room().right_top()] {
                let place = is.under(at);
                assert!(is.place(place).distance(at) < 1e-2);
                let [west, east, south, north] = is.bounds();
                assert!((west..=east).contains(&place[0]) && (south..=north).contains(&place[1]));
            }
        }
    }

    #[test]
    fn all_is_as_large_as_it_can_be_on_a_map_that_is_turned_for_it() {
        let size = room().size();
        // A way to the north east, in a room that is wider than it is high.
        let diagonal: Vec<_> = (0..50)
            .map(|i| {
                let lon = 10.0 + 0.01 * f64::from(i);
                let [x, y] = world([lon, 48.0]);
                let from = world([10.0, 48.0]);
                degrees([x, y - (x - from[0])])
            })
            .collect();
        let all = |places: &[[f64; 2]], camera: Camera| {
            let v = View::new(camera, room());
            places
                .iter()
                .map(|&p| v.place(p))
                .fold(Rect::NOTHING, |r, at| r | Rect::from_min_max(at, at))
        };
        // The longest there is in a room is from corner to corner.
        let best = |places: &[[f64; 2]]| {
            let fit = Fit::best(places.iter().copied(), size, &[])?;
            Camera::fitted(places.iter().copied(), size, fit)
        };
        let camera = best(&diagonal).unwrap();
        let turn = 45.0 - (450.0f64 / 720.0).atan().to_degrees();
        assert!((camera.turn().in_degrees() - turn).abs() < 0.01, "{:?}", camera.turn());
        let is = all(&diagonal, camera);
        assert!((is.size() - Vec2::new(720.0, 450.0)).length() < 1.0, "{is}");
        assert!(is.center().distance(room().center()) < 0.1);
        let north = all(&diagonal, Camera::over(diagonal.iter().copied(), size).unwrap());
        assert!(north.width() < 460.0);
        // Never by more than a quarter: the other way round it is as large.
        let [x, y] = world(MUNICH);
        let upright = [degrees([x, y]), degrees([x, y + 0.01])];
        let turn = best(&upright).unwrap().turn().in_degrees();
        assert!(turn.abs() < 90.0, "{turn}");
        // What is best as it is, is not turned; and one place alone is none to turn for.
        let corners = [[0.0, 0.0], [0.016, 0.0], [0.016, 0.01], [0.0, 0.01]];
        let corners = corners.map(|[a, b]| degrees([x + a, y + b]));
        assert_eq!(best(&corners).unwrap().turn(), Turn::NORTH);
        assert_eq!(best(&[MUNICH]).unwrap().turn(), Turn::NORTH);
        assert_eq!(best(&[]), None);
        // No other turn has it larger.
        let many: Vec<_> = (0..400)
            .map(|i| {
                let a = f64::from(i) * 0.7;
                [11.0 + 0.3 * a.cos() + 0.1 * (3.1 * a).sin(), 48.0 + 0.1 * a.sin()]
            })
            .collect();
        let best = best(&many).unwrap();
        for degrees in -900..900 {
            let turn = Turn::degrees(f64::from(degrees) / 10.0);
            let other = Camera::over_turned(many.iter().copied(), size, turn).unwrap();
            assert!(other.per <= best.per * 1.001, "{degrees}");
        }
    }

    #[test]
    fn what_is_to_be_kept_clear_is_if_that_costs_little() {
        let size = room().size();
        let corner = |w: f32, h: f32, top: bool| {
            let y = if top { 0.0 } else { size.y - h };
            Rect::from_min_size(Pos2::new(size.x - w, y), Vec2::new(w, h))
        };
        let keep = |worth| [Keep { clear: corner(240.0, 120.0, false), worth }];
        let from = world(MUNICH);
        let way = |at: fn(f64) -> [f64; 2]| -> Vec<[f64; 2]> {
            let on = |i: i32| at(f64::from(i) / 200.0).map(|v| v * 0.001);
            (0..=200).map(on).map(|[x, y]| degrees([from[0] + x, from[1] + y])).collect()
        };
        let there = |places: &[[f64; 2]], fit: Fit, keep: &Keep| {
            let camera = Camera::fitted(places.iter().copied(), size, fit).unwrap();
            let v = View::new(camera, Rect::from_min_size(Pos2::ZERO, size));
            assert!(places.iter().all(|&p| v.rect().shrink(20.0).contains(v.place(p))));
            let on = places.iter().filter(|&&p| keep.clear.contains(v.place(p))).count();
            (on, v.world_width())
        };
        // From corner to corner it is the longest, from the upper left one as from the lower left.
        let line = way(|x| [x, x * 0.625]);
        let free = Fit::best(line.iter().copied(), size, &[]).unwrap();
        assert!(there(&line, free, &keep(0.3)[0]).0 > 0);
        let fit = Fit::best(line.iter().copied(), size, &keep(0.3)).unwrap();
        let (on, per) = there(&line, fit, &keep(0.3)[0]);
        assert_eq!(on, 0, "{fit:?}");
        assert!((per / there(&line, free, &keep(0.3)[0]).1 - 1.0).abs() < 0.01, "{fit:?}");
        // An L has its corner where nothing has to be, though that takes to turn it all around.
        let bent = way(|x| if x < 0.5 { [2.0 * x, 0.7] } else { [1.0, 1.4 * (1.0 - x)] });
        let fit = Fit::best(bent.iter().copied(), size, &keep(0.3)).unwrap();
        assert_eq!(there(&bent, fit, &keep(0.3)[0]).0, 0, "{fit:?}");
        // One that is everywhere is a little smaller, and no smaller than it is worth.
        let round = way(|x| {
            let (sin, cos) = (x * std::f64::consts::TAU).sin_cos();
            [
                0.8 + 0.8 * cos.signum() * cos.abs().powf(0.3),
                0.5 * sin.signum() * sin.abs().powf(0.3),
            ]
        });
        let free = Fit::best(round.iter().copied(), size, &[]).unwrap();
        let whole = there(&round, free, &keep(0.3)[0]).1;
        for worth in [0.0, 0.05, 0.3] {
            let fit = Fit::best(round.iter().copied(), size, &keep(worth)).unwrap();
            let per = there(&round, fit, &keep(worth)[0]).1;
            assert!(per >= whole * (1.0 - worth) * 0.999, "{worth}: {fit:?}");
            if worth == 0.0 {
                assert_eq!(fit.share, 1.0);
            }
        }
        // What matters more is kept clear rather than what matters less.
        let both = [
            Keep { clear: corner(240.0, 120.0, false), worth: 0.3 },
            Keep { clear: corner(100.0, 100.0, true), worth: 0.05 },
        ];
        let fit = Fit::best(bent.iter().copied(), size, &both).unwrap();
        assert_eq!(there(&bent, fit, &both[0]).0, 0, "{fit:?}");
        // And there is no less of one place, or of none.
        assert!(Fit::best([MUNICH], size, &both).is_some());
        assert_eq!(Fit::best([], size, &both), None);
    }

    #[test]
    fn a_tile_is_a_whole_number_of_pixels_wide() {
        for pixels_per_point in [1.0f32, 1.1, 1.25, 2.0] {
            for factor in [1.0, 1.09, 1.3, 1.71, 0.4] {
                let v = view(&[MUNICH, VIENNA]);
                let v = View::new(v.camera().zoomed(factor, Vec2::ZERO, room().size()), room());
                let is = v.in_pixels(pixels_per_point);
                let tiles = v.camera().zoom().round().exp2();
                let wide = is.world_width() / tiles * f64::from(pixels_per_point);
                assert!((wide - wide.round()).abs() < 1e-6, "{wide}");
                assert!((is.world_width() / v.world_width() - 1.0).abs() < 0.0015);
                assert_eq!(is.camera().turn(), v.camera().turn());
                assert!(is.place(MUNICH).distance(v.place(MUNICH)) < 0.75);
                assert_eq!(is.in_pixels(pixels_per_point).world_width(), is.world_width());
            }
        }
        // As far off as it goes the world still fills the room.
        let wide = Rect::from_min_size(Pos2::ZERO, Vec2::new(801.3, 500.0));
        let far = Camera::over([[-170.0, -60.0], [170.0, 70.0]], wide.size()).unwrap();
        let far = View::new(far.zoomed(1e-9, Vec2::ZERO, wide.size()), wide).in_pixels(1.1);
        assert!(far.world_width() >= 801.3 && far.world_width() < 803.0);
    }

    #[test]
    fn it_ends_where_the_world_does() {
        let (v, size) = (view(&[MUNICH, VIENNA]), room().size());
        let far = View::new(v.camera().zoomed(1e-9, Vec2::ZERO, size), room());
        assert_eq!(far.world_width(), 800.0, "the world fills the room");
        for by in [1e7, -1e7] {
            let edge = View::new(far.camera().panned(Vec2::new(0.0, by), size), room());
            let [.., south, north] = edge.bounds();
            let most = crate::MOST_NORTH + 1e-6;
            assert!(south >= -most && north <= most, "{south} {north}");
        }
        // Turned, the corners of the room are still on it.
        let turned = far.camera().turned(Turn::degrees(30.0), Vec2::ZERO, size);
        let [[_, north], [_, south]] = View::new(turned, room()).world();
        assert!(north >= -1e-9 && south <= 1.0 + 1e-9, "{north} {south}");
        let near = v.camera().zoomed(1e12, Vec2::ZERO, size);
        assert!((near.zoom() - MOST_ZOOM).abs() < 1e-9);
        // A room larger than a world is wide at first, and one of no size, have a view too.
        let camera = Camera::over([MUNICH, VIENNA], Vec2::new(9000.0, 100.0)).unwrap();
        assert!(camera.per >= 9000.0);
        assert!(Camera::over([MUNICH], Vec2::ZERO).unwrap().per.is_finite());
    }

    #[test]
    fn who_goes_around_the_earth_is_back() {
        let (size, fiji, samoa) = (room().size(), [178.4, -18.1], [188.2, -13.8]);
        let v = view(&[fiji, samoa]);
        // It goes on over 180°, and the place under a point is one there is.
        assert!(v.place(samoa).x > v.place(fiji).x);
        let [lon, _] = v.under(v.place(samoa));
        assert!((lon - (188.2 - 360.0)).abs() < 1e-3, "{lon}");
        let around = Vec2::new(v.world_width() as f32, 0.0);
        let once = v.camera().panned(around, size);
        let back = View::new(once.beside(fiji), room());
        assert!(back.place(fiji).distance(v.place(fiji)) < 0.1);
        // Half way around it is as near one way as the other, and stays.
        assert_eq!(v.camera().beside(fiji), v.camera());
    }

    #[test]
    fn a_line_is_broken_where_there_is_no_place() {
        let v = view(&[MUNICH, VIENNA]);
        let [a, b] = [MUNICH, VIENNA].map(world);
        let none = [f64::NAN; 2];
        let stroke = Stroke::new(2.0, egui::Color32::RED);
        let shapes = v.line(&[a, b, none, a, none, none, b, a, b], stroke);
        let lengths: Vec<usize> = shapes
            .iter()
            .map(|s| match s {
                Shape::Path(p) => p.points.len(),
                _ => 0,
            })
            .collect();
        assert_eq!(lengths, [2, 3]);
        assert!(v.line(&[], stroke).is_empty());
        // Round at the ends of both, and where the second one turns back.
        let round = v.round_line(&[a, b, none, a, none, none, b, a, b], stroke);
        let dots: Vec<Pos2> = round
            .iter()
            .filter_map(|s| match s {
                Shape::Circle(c) => Some(c.center),
                _ => None,
            })
            .collect();
        let [a, b] = [MUNICH, VIENNA].map(|p| v.place(p));
        assert_eq!(dots, [a, b, b, b, a]);
    }

    #[test]
    fn a_line_has_dots_where_it_ends_and_where_it_turns() {
        let to = |x: f32, y: f32| Pos2::new(x, y);
        // By a little, by some 60 degrees, and back.
        let turns = vec![to(0.0, 0.0), to(9.0, 0.0), to(18.0, 1.0), to(23.0, 10.0), to(18.0, 2.0)];
        let stroke = Stroke::new(3.0, egui::Color32::RED);
        let dots = |round: fn(&mut Vec<Shape>, Stroke)| {
            let mut all = vec![Shape::line(turns.clone(), stroke)];
            round(&mut all, stroke);
            let at = |s: &Shape| match s {
                Shape::Circle(c) => Some(c.center),
                _ => None,
            };
            all.iter().filter_map(at).collect::<Vec<_>>()
        };
        let (ends, cut) = ([turns[0], turns[4]], turns[3]);
        assert_eq!(dots(round_off), [ends[0], ends[1], turns[2], cut]);
        assert_eq!(dots(round_off_few), [ends[0], ends[1], cut]);
    }
}
