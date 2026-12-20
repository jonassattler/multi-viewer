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

/// How large all of some places can be in a room.
fn fits([x0, x1, y0, y1]: [f64; 4], size: Vec2) -> f64 {
    let room = |points: f32| f64::from(points.max(1.0)) * (1.0 - AROUND);
    (room(size.x) / (x1 - x0)).min(room(size.y) / (y1 - y0))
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
        let places: Vec<_> = there(places).collect();
        (!places.is_empty()).then(|| Camera::around(&places, size, turn))
    }

    /// Turned as it has to be for all of some places to be as large as they can be in `size`:
    /// as little as that takes, and no further than to either side.
    pub fn best(places: impl IntoIterator<Item = [f64; 2]>, size: Vec2) -> Option<Camera> {
        /// What is larger by less than this is not worth to turn the map for.
        const WORTH: f64 = 1.0005;
        let places = hull(there(places).collect());
        let per = |degrees: f64| fits(extent(&places, Turn::degrees(degrees)), size);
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
        (!places.is_empty()).then(|| Camera::around(&places, size, Turn::degrees(about)))
    }

    fn around(places: &[[f64; 2]], size: Vec2, turn: Turn) -> Camera {
        let all @ [x0, x1, y0, y1] = extent(places, turn);
        let middle = turn.back([(x0 + x1) / 2.0, (y0 + y1) / 2.0]);
        // One place alone is as near as anything can be.
        Camera { middle, per: fits(all, size), turn }.within(size)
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
    /// is not a number.
    pub fn line(&self, on_world: &[[f64; 2]], stroke: Stroke) -> Vec<Shape> {
        on_world
            .split(|p| p.iter().any(|v| v.is_nan()))
            .filter(|run| run.len() > 1)
            .map(|run| Shape::line(run.iter().map(|&p| self.on_screen(p)).collect(), stroke))
            .collect()
    }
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
        let camera = Camera::best(diagonal.iter().copied(), size).unwrap();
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
        let turn = Camera::best(upright, size).unwrap().turn().in_degrees();
        assert!(turn.abs() < 90.0, "{turn}");
        // What is best as it is, is not turned; and one place alone is none to turn for.
        let corners = [[0.0, 0.0], [0.016, 0.0], [0.016, 0.01], [0.0, 0.01]];
        let corners = corners.map(|[a, b]| degrees([x + a, y + b]));
        assert_eq!(Camera::best(corners, size).unwrap().turn(), Turn::NORTH);
        assert_eq!(Camera::best([MUNICH], size).unwrap().turn(), Turn::NORTH);
        assert_eq!(Camera::best([], size), None);
        // No other turn has it larger.
        let many: Vec<_> = (0..400)
            .map(|i| {
                let a = f64::from(i) * 0.7;
                [11.0 + 0.3 * a.cos() + 0.1 * (3.1 * a).sin(), 48.0 + 0.1 * a.sin()]
            })
            .collect();
        let best = Camera::best(many.iter().copied(), size).unwrap();
        for degrees in -900..900 {
            let turn = Turn::degrees(f64::from(degrees) / 10.0);
            let other = Camera::over_turned(many.iter().copied(), size, turn).unwrap();
            assert!(other.per <= best.per * 1.001, "{degrees}");
        }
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
    }
}
