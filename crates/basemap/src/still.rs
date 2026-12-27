//! Tiles put together into one picture, pixel by pixel, for where there is no screen to paint them
//! on.

use egui::{Color32, ColorImage, Pos2, Rect, Vec2};

/// A part of an image, and where on the map its corners are: from the upper left one by the upper
/// right one.
pub(crate) struct Piece<'a> {
    pub image: &'a ColorImage,
    /// Which part of it, from 0 to 1.
    pub part: Rect,
    pub corners: [Pos2; 4],
}

/// A piece as it is asked for a pixel of the picture: what of the image is at its first pixel, and
/// how much farther that is with each pixel to the right and down, in its pixels.
struct Laid<'a> {
    image: &'a ColorImage,
    /// The same in parts of the piece, from 0 to 1: where that is something else, it is not there.
    from: Vec2,
    right: Vec2,
    down: Vec2,
    part: Rect,
    /// The rows and the columns of the picture that it can be in.
    rows: [usize; 2],
    columns: [usize; 2],
    /// So many places each way are looked at for a pixel, where it is seen smaller than it is.
    fine: u32,
}

/// The pieces as they are in `room`, with so many pixels a point. Where there is none, nothing is.
pub(crate) fn of(room: Rect, pixels_per_point: f32, pieces: &[Piece]) -> ColorImage {
    let size = [room.width(), room.height()];
    let [wide, high] = size.map(|side| (side * pixels_per_point).round().max(1.0) as usize);
    let mut out = ColorImage::filled([wide, high], Color32::TRANSPARENT);
    let laid: Vec<Laid> =
        pieces.iter().filter_map(|p| lay(p, room, pixels_per_point, [wide, high])).collect();
    // Some rows for each of the cores: a picture for print has tens of millions of pixels.
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let rows = high.div_ceil(cores).max(16);
    std::thread::scope(|threads| {
        for (n, pixels) in out.pixels_mut().chunks_mut(rows * wide).enumerate() {
            let laid = &laid;
            threads.spawn(move || {
                for (row, line) in pixels.chunks_mut(wide).enumerate() {
                    let y = n * rows + row;
                    laid.iter().for_each(|piece| piece.draw(y, line));
                }
            });
        }
    });
    out
}

fn lay<'a>(piece: &Piece<'a>, room: Rect, per: f32, [wide, high]: [usize; 2]) -> Option<Laid<'a>> {
    let corners = piece.corners.map(|at| ((at - room.min) * per).to_pos2());
    let [first, across, _, below] = corners;
    let (across, below) = (across - first, below - first);
    let turn = across.x * below.y - across.y * below.x;
    if turn == 0.0 || !turn.is_finite() {
        return None;
    }
    let part_of = |by: Vec2| {
        Vec2::new(by.x * below.y - by.y * below.x, across.x * by.y - across.y * by.x) / turn
    };
    let around = Rect::from_points(&corners);
    let within = |[from, to]: [f32; 2], most: usize| {
        [(from.floor().max(0.0) as usize).min(most), (to.ceil().max(0.0) as usize).min(most)]
    };
    // How many of its pixels are beside one another in one of the picture.
    let [w, h] = piece.image.resolution().map(|side| side as f32);
    let seen = piece.part.size() * Vec2::new(w, h);
    let small = (seen.x / across.length()).max(seen.y / below.length());
    Some(Laid {
        image: piece.image,
        from: part_of(-first.to_vec2()),
        right: part_of(Vec2::X),
        down: part_of(Vec2::Y),
        part: piece.part,
        rows: within([around.top(), around.bottom()], high),
        columns: within([around.left(), around.right()], wide),
        fine: (small - 0.05).ceil().clamp(1.0, 4.0) as u32,
    })
}

impl Laid<'_> {
    /// Draw what is of it in a row of the picture.
    fn draw(&self, y: usize, line: &mut [Color32]) {
        /// Right at the edge between two pieces neither is to say that it is the other's.
        const HAIR: f32 = 1e-4;
        if !(self.rows[0]..self.rows[1]).contains(&y) {
            return;
        }
        let n = self.fine;
        let at = |x: f32, y: f32| self.from + self.right * x + self.down * y;
        let inside = -HAIR..1.0 + HAIR;
        for (x, pixel) in line.iter_mut().enumerate().take(self.columns[1]).skip(self.columns[0]) {
            let (x, y) = (x as f32, y as f32);
            let middle = at(x + 0.5, y + 0.5);
            if !inside.contains(&middle.x) || !inside.contains(&middle.y) {
                continue;
            }
            let mut sum = [0.0f32; 4];
            for (i, j) in (0..n).flat_map(|j| (0..n).map(move |i| (i, j))) {
                let [i, j] = [i, j].map(|k| (k as f32 + 0.5) / n as f32);
                let one = self.seen(at(x + i, y + j));
                sum.iter_mut().zip(one).for_each(|(sum, one)| *sum += one);
            }
            let [r, g, b, a] = sum.map(|sum| (sum / (n * n) as f32).round() as u8);
            *pixel = Color32::from_rgba_premultiplied(r, g, b, a);
        }
    }

    /// The colour at a place on it, between those of the four pixels around that.
    fn seen(&self, at: Vec2) -> [f32; 4] {
        let [w, h] = self.image.resolution();
        let at = self.part.min.to_vec2() + at * self.part.size();
        let on = |part: f32, side: usize| {
            let at = (part * side as f32 - 0.5).clamp(0.0, (side - 1) as f32);
            let first = at as usize;
            (first, (first + 1).min(side - 1), at - first as f32)
        };
        let ((x0, x1, right), (y0, y1, down)) = (on(at.x, w), on(at.y, h));
        let of = |x: usize, y: usize| self.image.pixels()[y * w + x].to_array().map(f32::from);
        let mix = |a: [f32; 4], b: [f32; 4], part: f32| {
            std::array::from_fn(|i| a[i] + (b[i] - a[i]) * part)
        };
        mix(mix(of(x0, y0), of(x1, y0), right), mix(of(x0, y1), of(x1, y1), right), down)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::emath::Rot2;

    const WHOLE: Rect = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));

    fn grey(size: [usize; 2], of: impl Fn(usize, usize) -> u8) -> ColorImage {
        let at = |i: usize| Color32::from_gray(of(i % size[0], i / size[0]));
        ColorImage::new(size, (0..size[0] * size[1]).map(at).collect())
    }

    fn corners(r: Rect) -> [Pos2; 4] {
        [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()]
    }

    #[test]
    fn a_piece_as_large_as_it_is_is_as_it_is() {
        let image = grey([8, 4], |x, y| (x * 20 + y * 3) as u8);
        let room = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(4.0, 2.0));
        let piece = Piece { image: &image, part: WHOLE, corners: corners(room) };
        assert_eq!(of(room, 2.0, &[piece]).pixels(), image.pixels());
        // A part of it is where that is, and beside it there is nothing.
        let part = Rect::from_min_max(Pos2::new(0.5, 0.0), Pos2::new(1.0, 1.0));
        let left = room.with_max_x(room.center().x);
        let half = of(room, 2.0, &[Piece { image: &image, part, corners: corners(left) }]);
        assert_eq!(half[(0, 1)], image[(4, 1)]);
        assert_eq!(half[(3, 3)], image[(7, 3)]);
        assert_eq!(half[(4, 0)], Color32::TRANSPARENT);
    }

    #[test]
    fn a_piece_that_is_made_smaller_is_the_mean_of_what_it_was() {
        // Every other column black: of one in four pixels nobody would know.
        let image = grey([64, 64], |x, _| if x % 2 == 0 { 0 } else { 200 });
        let room = Rect::from_min_size(Pos2::ZERO, Vec2::splat(16.0));
        let small = of(room, 1.0, &[Piece { image: &image, part: WHOLE, corners: corners(room) }]);
        assert!(small.pixels().iter().all(|c| c.r().abs_diff(100) <= 2), "{:?}", small.pixels()[0]);
    }

    #[test]
    fn there_is_nothing_between_the_pieces_of_a_map_that_is_turned() {
        let image = grey([16, 16], |_, _| 77);
        let room = Rect::from_min_size(Pos2::ZERO, Vec2::splat(60.0));
        for degrees in [0.0f32, 12.0, 30.0, 45.0, 90.0, 201.5] {
            let turn = Rot2::from_angle(degrees.to_radians());
            let place = |x: i32, y: i32| {
                room.center() + turn * (Vec2::new(x as f32, y as f32) * 13.37 - Vec2::splat(3.3))
            };
            let cells = (-6..6).flat_map(|y| (-6..6).map(move |x| (x, y)));
            let pieces = cells.map(|(x, y)| Piece {
                image: &image,
                part: WHOLE,
                corners: [place(x, y), place(x + 1, y), place(x + 1, y + 1), place(x, y + 1)],
            });
            let all = of(room, 1.5, &pieces.collect::<Vec<_>>());
            assert_eq!(all.resolution(), [90, 90]);
            let odd = all.pixels().iter().filter(|c| **c != Color32::from_gray(77)).count();
            assert_eq!(odd, 0, "{degrees}°");
        }
    }
}
