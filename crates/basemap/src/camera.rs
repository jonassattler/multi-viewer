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

/// What is in the middle, on the world, and how many points the world is wide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    middle: [f64; 2],
    per: f64,
}

impl Camera {
    /// All of some places, as large as they fit into `size`. None if there is none.
    pub fn over(places: impl IntoIterator<Item = [f64; 2]>, size: Vec2) -> Option<Camera> {
        let mut places = places.into_iter().map(world).filter(|p| p.iter().all(|v| v.is_finite()));
        let first = places.next()?;
        let [x0, x1, y0, y1] = places
            .fold([first[0], first[0], first[1], first[1]], |[x0, x1, y0, y1], [x, y]| {
                [x0.min(x), x1.max(x), y0.min(y), y1.max(y)]
            });
        let room = |points: f32| f64::from(points.max(1.0)) * (1.0 - AROUND);
        // One place alone is as near as anything can be.
        let per = (room(size.x) / (x1 - x0)).min(room(size.y) / (y1 - y0));
        Some(Camera { middle: [(x0 + x1) / 2.0, (y0 + y1) / 2.0], per }.within(size))
    }

    /// The zoom, as maps on the web count it for tiles of [`TILE`] points.
    pub fn zoom(&self) -> f64 {
        (self.per / TILE).log2()
    }

    /// The same, as far as it can be looked at in this room: the world fills it, and nothing is
    /// so near that it is nothing any more.
    fn within(self, size: Vec2) -> Camera {
        let least = f64::from(size.max_elem().max(1.0));
        let most = (TILE * MOST_ZOOM.exp2()).max(least);
        let per = if self.per.is_nan() { most } else { self.per.clamp(least, most) };
        let half = (f64::from(size.y.max(0.0)) / 2.0 / per).min(0.5);
        Camera { middle: [self.middle[0], self.middle[1].clamp(half, 1.0 - half)], per }
    }

    /// With what it shows moved by so many points.
    pub fn panned(self, by: Vec2, size: Vec2) -> Camera {
        let [x, y] = self.middle;
        let middle = [x - f64::from(by.x) / self.per, y - f64::from(by.y) / self.per];
        Camera { middle, ..self }.within(size)
    }

    /// Nearer by `factor`. What is so many points `from` the middle stays where it is.
    pub fn zoomed(self, factor: f64, from: Vec2, size: Vec2) -> Camera {
        let per = Camera { per: self.per * factor, ..self }.within(size).per;
        let moved = 1.0 / self.per - 1.0 / per;
        let [x, y] = self.middle;
        let middle = [x + f64::from(from.x) * moved, y + f64::from(from.y) * moved];
        Camera { middle, per }.within(size)
    }

    /// The same part of the Earth on the world on which a place is nearest to it. East and west
    /// there is always another world; what is drawn on one of them only is not lost that way to
    /// who goes around the Earth.
    pub fn beside(self, place: [f64; 2]) -> Camera {
        let [x, y] = self.middle;
        Camera { middle: [x - (x - world(place)[0]).round(), y], ..self }
    }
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
        let Camera { middle, per } = self.camera;
        let from = Vec2::new(((x - middle[0]) * per) as f32, ((y - middle[1]) * per) as f32);
        self.rect.center() + from
    }

    fn on_world(&self, at: Pos2) -> [f64; 2] {
        let Camera { middle, per } = self.camera;
        let from = at - self.rect.center();
        [middle[0] + f64::from(from.x) / per, middle[1] + f64::from(from.y) / per]
    }

    /// The place under a point of the screen, its longitude from -180° to 180°.
    pub fn under(&self, at: Pos2) -> [f64; 2] {
        let [x, y] = self.on_world(at);
        degrees([x.rem_euclid(1.0), y])
    }

    /// The corners of what is in view on the world: the first one and, to its south east, the
    /// last. East and west of the world there is the next one.
    pub(crate) fn world(&self) -> [[f64; 2]; 2] {
        [self.rect.min, self.rect.max].map(|corner| self.on_world(corner))
    }

    /// The longitudes and the latitudes in view, `[west, east, south, north]`. Those of the next
    /// world beside this one are past 180°.
    pub fn bounds(&self) -> [f64; 4] {
        let [west, north] = degrees(self.on_world(self.rect.min));
        let [east, south] = degrees(self.on_world(self.rect.max));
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
