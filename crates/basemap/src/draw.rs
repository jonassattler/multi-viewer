//! How a vector tile looks: the colours and the widths of what is on it, light and dark, and the
//! picture that is made of it. The map is to be under something, so it is paler than most are.

use egui::{Color32, ColorImage, Theme};
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};

use crate::camera::TILE;
use crate::shortbread::{Area, Level, Line, Road, Scene, Shape, Way};
use crate::TileId;

/// How a tile is wanted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pen {
    pub theme: Theme,
    /// How many pixels wide it is.
    pub side: u32,
}

// --- the colours ---------------------------------------------------------------------------

/// A colour of the light map, and the one of the dark map.
pub(crate) type Ink = [u32; 2];

pub(crate) fn colour(ink: Ink, theme: Theme) -> Color32 {
    let [_, r, g, b] = ink[usize::from(theme == Theme::Dark)].to_be_bytes();
    Color32::from_rgb(r, g, b)
}

pub(crate) const GROUND: Ink = [0xf5f4f0, 0x1f2123];

fn of_area(area: Area) -> Ink {
    match area {
        Area::Homes => [0xeceae5, 0x27292c],
        Area::Works => [0xe8e5e6, 0x2a2a2e],
        Area::Field => [0xf1eddd, 0x25251f],
        Area::Grass => [0xe0ebd2, 0x232b24],
        Area::Garden => [0xd6e7c8, 0x243025],
        Area::Scrub => [0xd7e3c6, 0x232d23],
        Area::Forest => [0xcadfbe, 0x202e23],
        Area::Graves => [0xd3e0ca, 0x262e28],
        Area::Rock => [0xe1dfda, 0x2b2c2c],
        Area::Sand => [0xf3e9c8, 0x302d22],
        Area::Wet => [0xd2e4da, 0x1f2c2b],
        Area::Site => [0xeee6e0, 0x2d2b2c],
        Area::Parking => [0xeeecea, 0x2a2c2f],
        Area::Water => [0xaed2ea, 0x152b3c],
        Area::Ice => [0xeef7fb, 0x2c3940],
        Area::Pier => GROUND,
        Area::Bridge => [0xe6e3dd, 0x2b2d30],
        Area::Square => [0xfaf8f3, 0x313438],
        Area::Runway => [0xdcdde2, 0x36393f],
        Area::Building => [0xdcd6cd, 0x34373b],
    }
}

const WALL: Ink = [0xc9c1b6, 0x42464b];

fn of_line(line: Line) -> Ink {
    match line {
        Line::Stream | Line::River => of_area(Area::Water),
        Line::Pier => [0xe6e3dd, 0x2b2d30],
        Line::Ferry => [0x7fb0d3, 0x2b4f6b],
        Line::Cable => [0xa9a6a2, 0x55595e],
        Line::State => [0xc3b2c9, 0x50465a],
        Line::Disputed => [0xc9b6cd, 0x554a60],
        Line::Country => [0x9d7fa8, 0x7b6a8a],
    }
}

/// The colour of a way, and that of its edges if it has any.
pub(crate) fn of_way(way: Way) -> (Ink, Option<Ink>) {
    let edges = |ink, edge| (ink, Some(edge));
    match way {
        Way::Path => ([0xcdbfa8, 0x454138], None),
        Way::Track => ([0xd3c29f, 0x48432f], None),
        Way::Service => edges([0xffffff, 0x36393d], [0xdad5cc, 0x1a1c1e]),
        Way::Taxiway | Way::Runway => (of_area(Area::Runway), None),
        Way::Minor => edges([0xffffff, 0x3b3f44], [0xcfc9be, 0x191b1d]),
        Way::Tertiary => edges([0xffffff, 0x43474d], [0xc5beb1, 0x191b1d]),
        Way::Secondary => edges([0xfdf3cf, 0x4b4a45], [0xcfbf8c, 0x191b1d]),
        Way::Primary => edges([0xfce4a4, 0x575140], [0xd2b163, 0x191b1d]),
        Way::Trunk => edges([0xf9cf9a, 0x64553f], [0xd09a56, 0x191b1d]),
        Way::Motorway => edges([0xf4b183, 0x775a41], [0xc97f48, 0x191b1d]),
        Way::Tram => ([0xb5b1ac, 0x474b50], None),
        Way::Rail => ([0x9b9894, 0x52565b], None),
    }
}

/// What is under the ground is nearer to the colour of it.
fn buried(ink: Ink) -> Ink {
    let mix = |a: u32, b: u32| {
        [0, 8, 16].map(|by| (((a >> by & 255) * 2 + (b >> by & 255) * 3) / 5) << by).iter().sum()
    };
    [mix(ink[0], GROUND[0]), mix(ink[1], GROUND[1])]
}

// --- the widths ----------------------------------------------------------------------------

/// How many points wide something is at some zooms. Between them it grows evenly by the zoom,
/// before the first it is as wide as there, and from the last on it is as wide on the Earth.
type Widths = &'static [(f32, f32)];

fn width(of: Widths, zoom: f32) -> f32 {
    let [first, .., last] = of else { return of.first().map_or(0.0, |w| w.1) };
    if zoom >= last.0 {
        return last.1 * (zoom - last.0).exp2();
    }
    let next = of.iter().position(|w| w.0 > zoom).unwrap_or(0);
    if next == 0 {
        return first.1;
    }
    let (a, b) = (of[next - 1], of[next]);
    a.1 * (b.1 / a.1).powf((zoom - a.0) / (b.0 - a.0))
}

fn way_widths(way: Way) -> Widths {
    match way {
        Way::Motorway => {
            &[(4.0, 0.6), (6.0, 1.0), (10.0, 2.4), (14.0, 5.0), (16.0, 11.0), (18.0, 36.0)]
        }
        Way::Trunk => &[(5.0, 0.6), (10.0, 2.0), (14.0, 4.6), (16.0, 10.0), (18.0, 32.0)],
        Way::Primary => &[(8.0, 0.6), (10.0, 1.5), (14.0, 4.2), (16.0, 9.0), (18.0, 30.0)],
        Way::Secondary => &[(9.0, 0.5), (12.0, 1.6), (14.0, 3.6), (16.0, 8.0), (18.0, 28.0)],
        Way::Tertiary => &[(10.0, 0.5), (12.0, 1.2), (14.0, 3.0), (16.0, 7.0), (18.0, 25.0)],
        Way::Minor => &[(12.0, 0.6), (14.0, 2.0), (16.0, 5.4), (18.0, 21.0)],
        Way::Service => &[(13.0, 0.5), (14.0, 1.0), (16.0, 3.0), (18.0, 12.0)],
        Way::Track => &[(13.0, 0.6), (16.0, 1.6), (18.0, 6.0)],
        Way::Path => &[(13.0, 0.5), (16.0, 1.2), (18.0, 4.0)],
        Way::Runway => &[(11.0, 2.0), (14.0, 12.0), (16.0, 48.0)],
        Way::Taxiway => &[(11.0, 0.6), (14.0, 4.0), (16.0, 16.0)],
        Way::Tram => &[(12.0, 0.5), (14.0, 0.8), (16.0, 1.4), (18.0, 4.0)],
        Way::Rail => &[(8.0, 0.5), (12.0, 0.9), (14.0, 1.3), (16.0, 2.0), (18.0, 5.0)],
    }
}

/// How wide the edge of a road is, on either side. From afar it has none.
const EDGE: Widths = &[(11.0, 0.35), (14.0, 0.6), (18.0, 1.4), (24.0, 3.0)];
const EDGES_FROM: f32 = 11.0;
/// From afar what only leads to others is a blot on them.
const LINKS_FROM: f32 = 12.0;

fn line_widths(line: Line) -> Widths {
    match line {
        Line::Stream => &[(11.0, 0.5), (14.0, 1.0), (16.0, 2.0), (18.0, 6.0)],
        Line::River => &[(8.0, 0.6), (12.0, 1.4), (14.0, 3.0), (16.0, 7.0), (18.0, 26.0)],
        Line::Pier => &[(12.0, 0.8), (14.0, 1.6), (16.0, 4.0), (18.0, 14.0)],
        Line::Ferry => &[(9.0, 0.6), (14.0, 1.0), (24.0, 2.0)],
        Line::Cable => &[(12.0, 0.6), (24.0, 2.0)],
        Line::State => &[(3.0, 0.5), (8.0, 0.9), (14.0, 1.6), (24.0, 3.0)],
        Line::Disputed => &[(2.0, 0.6), (8.0, 1.2), (14.0, 2.0), (24.0, 4.0)],
        Line::Country => &[(0.0, 0.6), (4.0, 0.9), (8.0, 1.5), (14.0, 2.4), (24.0, 5.0)],
    }
}

// --- the picture ---------------------------------------------------------------------------

/// Where on a picture things are, and how far over its edges they are drawn.
struct Sheet {
    /// What part of the tile the things are on is drawn: from where, and how many pixels all of
    /// it would be wide.
    from: [f64; 2],
    per: f64,
    side: f64,
    /// How many pixels a point is.
    point: f32,
    picture: Pixmap,
    theme: Theme,
}

/// Draw a tile from what is known of it, or of a larger one that it is a part of.
pub fn draw(scene: &Scene, of: TileId, id: TileId, pen: Pen) -> Option<ColorImage> {
    let by = id.zoom.checked_sub(of.zoom)?;
    let across = (1u64 << by) as f64;
    let side = f64::from(pen.side);
    let mut sheet = Sheet {
        from: [
            f64::from(id.x) / across - f64::from(of.x),
            f64::from(id.y) / across - f64::from(of.y),
        ],
        per: side * across,
        side,
        point: (side / TILE) as f32,
        picture: Pixmap::new(pen.side, pen.side)?,
        theme: pen.theme,
    };
    let paint = sheet.paint(GROUND);
    if let tiny_skia::Shader::SolidColor(ground) = paint.shader {
        sheet.picture.fill(ground);
    }
    let zoom = f32::from(id.zoom);
    for same in scene.areas.chunk_by(|a, b| a.0 == b.0) {
        let Some(path) = sheet.path(same.iter().map(|(_, shape)| shape), true, 2.0) else {
            continue;
        };
        sheet.fill(&path, of_area(same[0].0));
        if same[0].0 == Area::Building && zoom > 14.0 {
            sheet.stroke(&path, WALL, 0.7, LineCap::Butt);
        }
    }
    for same in scene.lines.chunk_by(|a, b| a.0 == b.0) {
        let line = same[0].0;
        let width = width(line_widths(line), zoom);
        if let Some(path) = sheet.path(same.iter().map(|(_, shape)| shape), false, width) {
            sheet.stroke(&path, of_line(line), width, LineCap::Round);
        }
    }
    for level in scene.roads.chunk_by(|a, b| a.0.level == b.0.level) {
        sheet.roads(level, zoom);
    }
    let size = [pen.side as usize; 2];
    let pixels = sheet.picture.data().chunks_exact(4);
    // None of them can be seen through, so they are as egui has them.
    let pixels = pixels.map(|p| Color32::from_rgb(p[0], p[1], p[2])).collect();
    Some(ColorImage::new(size, pixels))
}

impl Sheet {
    fn paint(&self, ink: Ink) -> Paint<'static> {
        let [r, g, b, a] = colour(ink, self.theme).to_array();
        let mut paint = Paint::default();
        paint.set_color_rgba8(r, g, b, a);
        paint
    }

    fn fill(&mut self, path: &Path, ink: Ink) {
        let paint = self.paint(ink);
        self.picture.fill_path(path, &paint, FillRule::Winding, Transform::identity(), None);
    }

    /// `width` is in points.
    fn stroke(&mut self, path: &Path, ink: Ink, width: f32, cap: LineCap) {
        let paint = self.paint(ink);
        let width = width * self.point;
        // Nobody sees how a thin line turns, and that takes long.
        let (line_join, line_cap) = match width < 2.0 {
            true => (LineJoin::Miter, LineCap::Butt),
            false => (LineJoin::Round, cap),
        };
        let stroke = Stroke { width, line_join, line_cap, ..Stroke::default() };
        self.picture.stroke_path(path, &paint, &stroke, Transform::identity(), None);
    }

    /// The roads of one level: first the edges of all, so that none is across another that it
    /// leads into.
    fn roads(&mut self, roads: &[(Road, Shape)], zoom: f32) {
        let mut drawn = Vec::new();
        for same in roads.chunk_by(|a, b| a.0 == b.0) {
            let road = same[0].0;
            if road.link && zoom < LINKS_FROM {
                continue;
            }
            let width = width(way_widths(road.way), zoom) * if road.link { 0.6 } else { 1.0 };
            let path = self.path(same.iter().map(|(_, shape)| shape), false, width + 8.0);
            drawn.extend(path.map(|path| (road, width, path)));
        }
        let ink = |road: &Road, ink: Ink| match road.level {
            Level::Tunnel => buried(ink),
            _ => ink,
        };
        for (road, width, path) in &drawn {
            let Some(edge) = of_way(road.way).1.filter(|_| zoom >= EDGES_FROM) else { continue };
            // That of a bridge ends with it, and is not around its end.
            let cap = if road.level == Level::Ground { LineCap::Round } else { LineCap::Butt };
            self.stroke(path, ink(road, edge), width + 2.0 * self::width(EDGE, zoom), cap);
        }
        for (road, width, path) in &drawn {
            self.stroke(path, ink(road, of_way(road.way).0), *width, LineCap::Round);
        }
    }

    /// Some shapes as one path on the picture: where they are over one another it is drawn once.
    /// What is so far off it that nothing of it is seen, with `around` points to each side, is
    /// left out, as a tile that is drawn much larger has things on it that are very far away.
    fn path<'a>(
        &self,
        shapes: impl Iterator<Item = &'a Shape>,
        closed: bool,
        around: f32,
    ) -> Option<Path> {
        let around = f64::from(around * self.point) + 2.0;
        let room = [-around, self.side + around];
        let mut to = PathBuilder::new();
        let mut draw = |part: &[[f64; 2]]| {
            let [first, rest @ ..] = part else { return };
            to.move_to(first[0] as f32, first[1] as f32);
            rest.iter().for_each(|p| to.line_to(p[0] as f32, p[1] as f32));
            if closed {
                to.close();
            }
        };
        let mut part = Vec::new();
        for shape in shapes {
            let [x0, x1, y0, y1] = shape.bounds;
            let ([x0, y0], [x1, y1]) = (self.at([x0, y0]), self.at([x1, y1]));
            if x1 < room[0] || x0 > room[1] || y1 < room[0] || y0 > room[1] {
                continue;
            }
            let within = x0 >= room[0] && x1 <= room[1] && y0 >= room[0] && y1 <= room[1];
            for places in &shape.parts {
                part.clear();
                part.extend(places.iter().map(|&p| self.at(p)));
                match (within, closed) {
                    (true, _) => draw(&part),
                    (false, true) => draw(&area_within(&part, room)),
                    (false, false) => lines_within(&part, room, &mut draw),
                }
            }
        }
        to.finish()
    }

    fn at(&self, [x, y]: [f32; 2]) -> [f64; 2] {
        [(f64::from(x) - self.from[0]) * self.per, (f64::from(y) - self.from[1]) * self.per]
    }
}

/// What of an area is in a square from `room[0]` to `room[1]`. Where it goes on outside, there is
/// an edge along the side of that instead.
fn area_within(places: &[[f64; 2]], room: [f64; 2]) -> Vec<[f64; 2]> {
    let mut is = places.to_vec();
    for (axis, limit, sign) in
        [(0, room[0], 1.0), (0, room[1], -1.0), (1, room[0], 1.0), (1, room[1], -1.0)]
    {
        let from = std::mem::take(&mut is);
        let inside = |p: &[f64; 2]| (p[axis] - limit) * sign >= 0.0;
        let Some(mut last) = from.last().copied() else { break };
        for place in from {
            if inside(&place) != inside(&last) {
                is.push(crossing(last, place, axis, limit));
            }
            if inside(&place) {
                is.push(place);
            }
            last = place;
        }
    }
    is
}

/// Where the line between two places is at `limit`.
fn crossing(a: [f64; 2], b: [f64; 2], axis: usize, limit: f64) -> [f64; 2] {
    let u = (limit - a[axis]) / (b[axis] - a[axis]);
    let mut at = [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u];
    at[axis] = limit;
    at
}

/// What of a line is in such a square: some pieces of it, each as long as it stays in there.
fn lines_within(places: &[[f64; 2]], room: [f64; 2], draw: &mut impl FnMut(&[[f64; 2]])) {
    let mut piece: Vec<[f64; 2]> = Vec::new();
    for pair in places.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        // From where to where of it, of 1.
        let (mut from, mut to) = (0.0f64, 1.0f64);
        for axis in 0..2 {
            let by = b[axis] - a[axis];
            if by == 0.0 {
                if a[axis] < room[0] || a[axis] > room[1] {
                    to = -1.0;
                }
                continue;
            }
            let [u, v] = room.map(|limit| (limit - a[axis]) / by);
            (from, to) = (from.max(u.min(v)), to.min(u.max(v)));
        }
        if from > to {
            continue;
        }
        let at = |u: f64| [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u];
        if from > 0.0 || piece.is_empty() {
            draw(&piece);
            piece.clear();
            piece.push(at(from));
        }
        piece.push(if to < 1.0 { at(to) } else { b });
        if to < 1.0 {
            draw(&piece);
            piece.clear();
        }
    }
    draw(&piece);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shortbread::made::{tile, Layer};

    const TOP: TileId = TileId { zoom: 14, x: 100, y: 200 };

    fn scene() -> Scene {
        let square: &[[i32; 2]] = &[[0, 0], [2048, 0], [2048, 2048], [0, 2048]];
        Scene::read(&tile(vec![
            Layer::new("streets")
                .with(&[("kind", "primary")], false, &[&[[-64, 2048], [4160, 2048]]])
                .with(&[("kind", "rail")], false, &[&[[3072, -64], [3072, 4160]]]),
            Layer::new("land").with(&[("kind", "forest")], true, &[square]),
        ]))
        .unwrap()
    }

    fn ink(ink: Ink, theme: Theme) -> Color32 {
        let [_, r, g, b] = ink[usize::from(theme == Theme::Dark)].to_be_bytes();
        Color32::from_rgb(r, g, b)
    }

    #[test]
    fn a_tile_has_its_things_where_they_are_in_the_colours_of_its_theme() {
        for theme in [Theme::Light, Theme::Dark] {
            let is = draw(&scene(), TOP, TOP, Pen { theme, side: 512 }).unwrap();
            assert_eq!(is.resolution(), [512, 512]);
            assert_eq!(is[(100, 100)], ink(of_area(Area::Forest), theme));
            assert_eq!(is[(400, 400)], ink(GROUND, theme));
            for x in [0, 255, 300, 511] {
                assert_eq!(is[(x, 256)], ink(of_way(Way::Primary).0, theme), "{x}");
            }
            // It is thinner than the two pixels it is on.
            assert_ne!(is[(384, 20)], ink(GROUND, theme));
            assert_eq!(is[(384, 20)], is[(383, 20)]);
        }
    }

    #[test]
    fn closer_than_its_data_a_tile_is_as_sharp() {
        let pen = Pen { theme: Theme::Light, side: 512 };
        let primary = ink(of_way(Way::Primary).0, pen.theme);
        for zoom in 15..=24 {
            // The part that has the crossing at its north west corner.
            let half = 1 << (zoom - 15);
            let n = half * 2;
            let id = TileId { zoom, x: TOP.x * n + half, y: TOP.y * n + half };
            let is = draw(&scene(), TOP, id, pen).unwrap();
            let wide = width(way_widths(Way::Primary), f32::from(zoom)) / 2.0;
            if wide < 500.0 {
                let y = wide as usize;
                assert_eq!(is[(0, y.saturating_sub(1))], primary, "{zoom}");
                // Its edge, and then the ground, with nothing between them.
                let edge = width(EDGE, f32::from(zoom)).ceil() as usize;
                assert_eq!(is[(0, y + edge + 2)], ink(GROUND, pen.theme), "{zoom}");
            } else {
                assert!(is.pixels().iter().all(|&p| p == primary), "{zoom}");
            }
        }
    }

    #[test]
    fn neighbours_go_on_into_one_another() {
        let pen = Pen { theme: Theme::Light, side: 300 };
        let scene = scene();
        let part = |x: usize, y: usize| {
            draw(&scene, TOP, TileId { zoom: 16, x: 400 + x as u32, y: 800 + y as u32 }, pen)
                .unwrap()
        };
        for (x, y) in (0..3).flat_map(|x| (0..4).map(move |y| (x, y))) {
            let (here, east) = (part(x, y), part(x + 1, y));
            for row in 0..300 {
                let off = |a: u8, b: u8| a.abs_diff(b) < 12;
                let ([r, g, b, _], [r1, g1, b1, _]) =
                    (here[(299, row)].to_array(), east[(0, row)].to_array());
                // The forest ends in the middle, and so between two of them.
                let ends = x == 1 && y < 2;
                assert!(ends || off(r, r1) && off(g, g1) && off(b, b1), "{x} {y} {row}");
            }
        }
    }

    #[test]
    fn lines_and_areas_are_cut_off_outside() {
        let room = [0.0, 10.0];
        let pieces = |places: &[[f64; 2]]| {
            let mut all = Vec::new();
            lines_within(places, room, &mut |p| {
                if !p.is_empty() {
                    all.push(p.to_vec());
                }
            });
            all
        };
        assert_eq!(pieces(&[[-5.0, 5.0], [15.0, 5.0]]), [[[0.0, 5.0], [10.0, 5.0]]]);
        let out_and_in = [[5.0, 5.0], [5.0, 15.0], [8.0, 15.0], [8.0, 5.0], [9.0, 5.0]];
        let two = [vec![[5.0, 5.0], [5.0, 10.0]], vec![[8.0, 10.0], [8.0, 5.0], [9.0, 5.0]]];
        assert_eq!(pieces(&out_and_in), two);
        assert!(pieces(&[[-5.0, -5.0], [-5.0, 15.0], [5.0, 15.0]]).is_empty());
        assert!(pieces(&[[-9.0, 5.0], [5.0, 25.0]]).is_empty());

        let around = [[-5.0, -5.0], [15.0, -5.0], [15.0, 15.0], [-5.0, 15.0]];
        let corners = area_within(&around, room);
        assert_eq!(corners.len(), 4);
        assert!(corners.iter().flatten().all(|v| room.contains(v)));
        assert!(area_within(&[[20.0, 0.0], [30.0, 0.0], [30.0, 9.0]], room).is_empty());
        assert!(area_within(&[], room).is_empty());
    }

    #[test]
    fn widths_grow_with_the_zoom() {
        let of: Widths = &[(10.0, 1.0), (12.0, 4.0)];
        assert_eq!([3.0, 10.0, 11.0, 12.0, 14.0].map(|z| width(of, z)), [1.0, 1.0, 2.0, 4.0, 16.0]);
        for way in [Way::Path, Way::Minor, Way::Primary, Way::Motorway, Way::Rail, Way::Runway] {
            let at = |zoom: i16| width(way_widths(way), f32::from(zoom));
            assert!((0..24).all(|z| at(z) > 0.0 && at(z + 1) >= at(z)), "{way:?}");
        }
    }
}
