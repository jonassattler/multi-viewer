//! What is drawn out of several pieces that have to fit, on the pixels of the screen: the brackets
//! of a slider and those on a band over a plot.
//!
//! On a screen that is scaled by 1.1 or 1.25 two points are no whole number of pixels, and neither
//! is where they begin. egui puts each line it draws on pixels by itself, and one end of a bracket
//! came to be beside the track and the other on it, with a shade of the rest of a pixel around both.
//! Here every place is put on the edge of a pixel and every width is a number of them, before
//! anything is made of it: so what is as wide in points is as wide on the screen, and what is to
//! touch does.

use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Ui, Vec2};

/// The pixels of a screen: how many there are to a point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pixels(f32);

impl Pixels {
    #[cfg(test)]
    pub fn new(per_point: f32) -> Pixels {
        Pixels(per_point)
    }

    pub fn of(ui: &Ui) -> Pixels {
        Pixels(ui.pixels_per_point())
    }

    /// The edge of a pixel that is the nearest to a place.
    pub fn at(self, place: f32) -> f32 {
        (place * self.0).round() / self.0
    }

    fn at_both(self, p: Pos2) -> Pos2 {
        Pos2::new(self.at(p.x), self.at(p.y))
    }

    /// A width as the pixels that come the nearest to it: one at the least.
    pub fn wide(self, width: f32) -> f32 {
        self.count(width) as f32 / self.0
    }

    /// How many pixels that is.
    pub fn count(self, width: f32) -> usize {
        (width * self.0).round().max(1.0) as usize
    }

    /// Half of a width that is on pixels, and of the one in its middle all.
    pub fn half(self, width: f32) -> f32 {
        ((width * self.0).round() / 2.0).ceil() / self.0
    }

    /// Whether one width is less than another, by a pixel and not by what is lost in counting.
    pub fn less(self, a: f32, b: f32) -> bool {
        (b - a) * self.0 > 0.5
    }

    /// Lines that go along the sides of a rectangle, and from those into it, as the rectangles they
    /// are: `wide`, of which `out` is outside of where they were to be, seen from the middle of them
    /// all. What is at one side is the mirror image of what is at the other.
    pub fn along_sides(self, lines: &[Vec<Pos2>], wide: f32, out: f32) -> Vec<Rect> {
        let mut all = Rect::NOTHING;
        lines.iter().flatten().for_each(|p| all.extend_with(*p));
        let (wide, out) = (self.wide(wide), self.wide(out));
        // The square of a line around a point of it.
        let square = |p: Pos2| {
            let from = p - all.center();
            let way = Vec2::new(1f32.copysign(from.x), 1f32.copysign(from.y));
            let outer = self.at_both(p) + way * out;
            Rect::from_two_pos(outer, outer - way * wide)
        };
        let of = |line: &Vec<Pos2>| -> Vec<Rect> {
            line.windows(2).map(|ends| square(ends[0]).union(square(ends[1]))).collect()
        };
        lines.iter().flat_map(of).collect()
    }
}

/// Fill rectangles that are on pixels, as they are: without the soft edge egui gives one, and
/// without its idea of where that should be.
pub(crate) fn fill(p: &Painter, rects: impl IntoIterator<Item = Rect>, ink: Color32) {
    let mut mesh = Mesh::default();
    rects.into_iter().for_each(|rect| mesh.add_colored_rect(rect, ink));
    p.add(Shape::mesh(mesh));
}

/// The scales of screens there are, those of a fraction among them.
#[cfg(test)]
pub(crate) const SCREENS: [f32; 13] =
    [0.75, 1.0, 1.1, 1.15, 1.2, 1.25, 1.333_333_4, 1.5, 1.75, 2.0, 2.2, 2.5, 3.0];

/// A rectangle in pixels, which is on them.
#[cfg(test)]
pub(crate) fn on_pixels(rect: Rect, per_point: f32) -> [i32; 4] {
    [rect.left(), rect.top(), rect.right(), rect.bottom()].map(|v| {
        let pixels = v * per_point;
        assert!((pixels - pixels.round()).abs() < 0.01, "{rect:?} at {per_point}: {pixels}");
        pixels.round() as i32
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_width_is_a_number_of_pixels_wherever_it_is() {
        for screen in SCREENS {
            let px = Pixels::new(screen);
            for width in [0.1, 1.0, 2.0, 3.0, 5.0, 22.0] {
                let n = px.count(width);
                assert!(n >= 1 && (n as f32 - width * screen).abs() <= 1.0, "{width} at {screen}");
                for place in [0.0, 0.3, 17.77, 1978.18] {
                    let from = px.at(place);
                    let rect =
                        Rect::from_min_size(Pos2::new(from, from), Vec2::splat(px.wide(width)));
                    let [l, _, r, _] = on_pixels(rect, screen);
                    assert_eq!(r - l, n as i32, "{width} at {place}, {screen}");
                }
            }
        }
    }

    #[test]
    fn the_marks_on_a_band_are_the_same_at_all_of_its_sides() {
        for screen in SCREENS {
            let px = Pixels::new(screen);
            for at in [0.0, 0.37, 0.71] {
                let band = Rect::from_min_size(Pos2::new(100.0 + at, 50.0), Vec2::new(80.3, 40.6));
                let (l, t, r, b) = (band.left(), band.top(), band.right(), band.bottom());
                let of = |points: [[f32; 2]; 3]| points.map(Pos2::from).to_vec();
                let corners = [
                    of([[l + 8.0, t], [l, t], [l, t + 8.0]]),
                    of([[r - 8.0, t], [r, t], [r, t + 8.0]]),
                    of([[l + 8.0, b], [l, b], [l, b - 8.0]]),
                    of([[r - 8.0, b], [r, b], [r, b - 8.0]]),
                ];
                let is = px.along_sides(&corners, 3.0, 1.0);
                let is: Vec<_> = is.into_iter().map(|rect| on_pixels(rect, screen)).collect();
                let sides = on_pixels(
                    Rect::from_min_max(px.at_both(band.min), px.at_both(band.max)),
                    screen,
                );
                let (wide, out) = (px.count(3.0) as i32, px.count(1.0) as i32);
                // Each of a corner is as wide, and as far out of the band.
                assert_eq!(is[0][1], sides[1] - out);
                assert_eq!(is[0][3] - is[0][1], wide);
                assert_eq!(is[1][0], sides[0] - out);
                assert_eq!(is[1][2] - is[1][0], wide);
                assert_eq!([is[7][2], is[7][3]], [sides[2] + out, sides[3] + out]);
                assert_eq!([is[7][2] - is[7][0], is[6][3] - is[6][1]], [wide; 2]);
            }
        }
    }
}
