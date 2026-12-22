//! What is written on a vector map: which of the names on its tiles there is room for, the more
//! important ones first, and where they are. They are not part of the pictures of the tiles, but
//! are written over them: that way they are as large at every zoom, and go on from one tile to
//! the next.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use egui::emath::{GuiRounding, Rot2};
use egui::epaint::TextShape;
use egui::text::LayoutJob;
use egui::{
    Align, Color32, CornerRadius, FontFamily, FontId, Galley, Painter, Pos2, Rect, Shape, Stroke,
    StrokeKind, Theme, Vec2,
};

use crate::camera::{Turn, View, TILE};
use crate::draw::{colour, of_way, Ink};
use crate::globe::EARTH;
use crate::shortbread::{Called, Name, Way};
use crate::TileId;

/// The letters that names are written in.
#[derive(Clone, Debug, PartialEq)]
pub struct Faces {
    pub plain: FontFamily,
    /// For what is larger than the others.
    pub strong: FontFamily,
    /// For water.
    pub slanted: FontFamily,
}

/// What is drawn over the map and is not to be written on: lines, by where on the world they are.
#[derive(Clone, Debug, Default)]
pub struct Over<'a> {
    pub lines: Vec<&'a [[f64; 2]]>,
    /// How many times they have changed: as long as they have not, they are not looked at again.
    pub round: u64,
    /// What is in the corners of the map, on the screen. No name is seen half behind it.
    pub notes: Vec<Rect>,
}

// --- how they look -------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Face {
    Plain,
    Strong,
    Slanted,
}

#[derive(Clone, Copy, Debug)]
struct Style {
    /// The zooms it is written at.
    zooms: [f32; 2],
    /// How many points high it is at the first of these, and by how many more at each further
    /// one, until it is how many.
    size: [f32; 3],
    face: Face,
    ink: Ink,
}

impl Style {
    /// A few sizes only: the letters of each are drawn and kept.
    fn size(&self, zoom: f32) -> f32 {
        let [first, more, last] = self.size;
        (first + more * (zoom - self.zooms[0])).min(last).floor()
    }
}

const PLACES: Ink = [0x2b2e31, 0xe3e6e8];
const PARTS: Ink = [0x55595e, 0xb0b5ba];
const COUNTRIES: Ink = [0x604a69, 0xcdbdd6];
const STATES: Ink = [0x86708f, 0x9f8dab];
const WATERS: Ink = [0x336f9b, 0x6fa7cd];
const STREETS: Ink = [0x46443f, 0xc6cace];
const NUMBERS: Ink = [0x453323, 0xf2e8de];
/// Around all letters, for them to be read on whatever is under them.
const HALO: Ink = [0xfcfbf9, 0x191b1d];
const HALO_W: f32 = 1.25;

fn style(of: Called) -> Style {
    let is = |from, to, size, face, ink| Style { zooms: [from, to], size, face, ink };
    const EVER: f32 = f32::INFINITY;
    match of {
        Called::Country => is(1.0, 7.0, [12.0, 0.8, 16.0], Face::Strong, COUNTRIES),
        Called::State => is(4.5, 9.0, [11.0, 0.6, 14.0], Face::Plain, STATES),
        Called::Capital => is(3.0, 15.0, [13.0, 0.5, 17.0], Face::Strong, PLACES),
        Called::City => is(4.0, 15.0, [12.0, 0.5, 16.0], Face::Strong, PLACES),
        Called::Town => is(7.0, 15.5, [11.0, 0.5, 14.0], Face::Strong, PLACES),
        Called::Village => is(10.0, 16.5, [11.0, 0.4, 13.0], Face::Plain, PLACES),
        Called::Suburb => is(10.5, 16.5, [11.0, 0.4, 13.0], Face::Strong, PARTS),
        Called::Quarter => is(12.0, 17.0, [11.0, 0.4, 13.0], Face::Plain, PARTS),
        Called::Hamlet => is(12.0, 17.0, [11.0, 0.4, 12.0], Face::Plain, PARTS),
        Called::Spot => is(13.5, EVER, [11.0, 0.0, 11.0], Face::Plain, PARTS),
        Called::Lake => is(9.0, EVER, [11.0, 0.4, 13.0], Face::Slanted, WATERS),
        Called::River => is(9.0, EVER, [11.0, 0.4, 13.0], Face::Slanted, WATERS),
        Called::Stream => is(14.0, EVER, [10.0, 0.5, 12.0], Face::Slanted, WATERS),
        Called::Square => is(14.5, EVER, [10.0, 0.5, 12.0], Face::Plain, STREETS),
        Called::Street(way) => {
            let from = match way {
                Way::Motorway | Way::Trunk | Way::Primary => 12.0,
                Way::Secondary => 12.5,
                Way::Tertiary => 13.0,
                Way::Minor => 13.8,
                _ => 15.0,
            };
            is(from, EVER, [10.0, 0.5, 13.0], Face::Plain, STREETS)
        }
        Called::Number(way) => {
            let from = match way {
                Way::Motorway => 7.0,
                Way::Trunk => 9.0,
                Way::Primary => 10.5,
                _ => 12.5,
            };
            is(from, EVER, [10.0, 0.25, 11.0], Face::Strong, NUMBERS)
        }
    }
}

/// What is written first: what comes later has only the room that is left.
fn rank(of: Called) -> u8 {
    match of {
        Called::Country => 0,
        Called::Capital => 1,
        Called::City => 2,
        Called::State => 3,
        Called::Town => 4,
        Called::Number(Way::Motorway | Way::Trunk) => 5,
        Called::Village | Called::Suburb => 6,
        Called::River => 7,
        Called::Lake => 8,
        Called::Number(_) => 9,
        Called::Street(Way::Motorway | Way::Trunk | Way::Primary | Way::Secondary) => 10,
        Called::Quarter | Called::Hamlet => 11,
        Called::Street(Way::Tertiary) => 12,
        Called::Square => 13,
        Called::Street(Way::Minor) => 14,
        Called::Spot => 15,
        Called::Stream => 16,
        Called::Street(_) => 17,
    }
}

/// How many points the same name is away from itself at the least.
fn apart(of: Called) -> f32 {
    match of {
        Called::Number(_) => 200.0,
        Called::Street(_) | Called::River | Called::Stream => 240.0,
        _ => 120.0,
    }
}

/// How many points are left free around each, to the sides, and over and under it.
const FREE: Vec2 = Vec2::new(5.0, 2.0);
/// How far a name that is along a line turns from one letter to the next, and in all of it.
const BEND: f32 = 0.25;
const BENDS: f32 = 1.3;
/// The middle of most letters is so much over the line they stand on, for each point of their
/// size.
const MIDDLE: f32 = 0.3;
/// How much room there is around a number on its plate.
const PLATE: Vec2 = Vec2::new(3.0, 0.0);
/// Water is called something once it is so many points across.
const LAKE: f64 = 36.0;
/// How far a name that is moved off a line is from it, beside half of its own height.
const BESIDE: f32 = 5.0;
/// No more names than this are tried, the first ones first, for a frame not to take long.
const MOST: usize = 5000;

fn size_of(galley: &Galley) -> f32 {
    galley.job.sections.first().map_or(0.0, |s| s.format.font_id.size)
}

/// The letters of a name, those of a place in up to three lines under one another.
fn letters(p: &Painter, text: &str, of: Called, font: FontId, line: bool) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font.clone(), Color32::PLACEHOLDER);
    if !line && !matches!(of, Called::Number(_)) {
        // It is not to be broken within a word.
        let words = text.split([' ', '-']).map(|word| word.chars().count());
        job.wrap.max_width = font.size * (0.7 * words.max().unwrap_or(0) as f32 + 1.0).max(9.0);
        job.wrap.max_rows = 3;
        job.halign = Align::Center;
    }
    p.layout_job(job)
}

// --- where they are ------------------------------------------------------------------------

/// Some of a tile that is painted: what of the world that is, `[west, north, east, south]`. East
/// of the world that is past 1.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Part {
    pub of: TileId,
    pub world: [f64; 4],
}

/// All that a name is where it is for.
#[derive(Clone, Debug, PartialEq)]
struct Asked {
    per: f64,
    turn: Turn,
    pixels_per_point: f32,
    faces: Faces,
    parts: Vec<Part>,
    over: u64,
}

/// A name that there is room for.
struct Written {
    of: Called,
    text: String,
    font: FontId,
    /// The middle of it, in points from the first of what was asked for, on the map as it is
    /// turned.
    at: Pos2,
    /// Where the middle of each letter is from there, and how far that is turned. Without any it
    /// is a name that is not turned.
    letters: Vec<(Vec2, f32)>,
    bounds: Rect,
}

#[derive(Default)]
pub(crate) struct Names {
    /// Each letter of a name that is turned is a text of its own: for where these are not painted
    /// as they are, but looked at for what they say.
    apart: bool,
    asked: Option<Asked>,
    written: Vec<Written>,
    /// Those that were painted last, and where.
    seen: Vec<(usize, Rect)>,
}

/// A tile with the names on it, where it is.
struct Sheet<'a> {
    names: &'a [Name],
    /// Its corner, in points from the first of what was asked for, and how many it is wide: here
    /// and in what follows on a map with north up.
    corner: [f64; 2],
    side: f64,
    /// How far the map is turned.
    turn: Turn,
    /// What of it is painted.
    parts: Vec<Rect>,
    all: Rect,
}

/// Where something is on a map once that is turned.
fn turned(turn: Turn, at: Pos2) -> Pos2 {
    let [x, y] = turn.out([f64::from(at.x), f64::from(at.y)]);
    Pos2::new(x as f32, y as f32)
}

impl Sheet<'_> {
    /// Where something on it is on the map as it is turned.
    fn at(&self, at: [f32; 2]) -> Pos2 {
        turned(self.turn, self.flat(at))
    }

    /// The same with north up.
    fn flat(&self, [x, y]: [f32; 2]) -> Pos2 {
        let [x0, y0] = self.corner;
        let (x, y) = (x0 + f64::from(x) * self.side, y0 + f64::from(y) * self.side);
        Pos2::new(x as f32, y as f32)
    }

    /// Whether this, with north up, is of it, and not of another tile that is painted beside it.
    fn has(&self, at: Pos2) -> bool {
        let on = |r: &Rect| at.x >= r.min.x && at.y >= r.min.y && at.x < r.max.x && at.y < r.max.y;
        self.parts.iter().any(on)
    }
}

/// Somewhere that a name could be.
struct Wish<'a> {
    name: &'a Name,
    sheet: usize,
    at: Pos2,
    /// How far along its line that is, how far it is from there to the next one, and the how
    /// manieth of the places on it.
    along: f32,
    gap: f32,
    round: u32,
    /// How much there is of it.
    size: f32,
}

/// A line, with how far along it each place on it is.
struct Along {
    places: Vec<Pos2>,
    far: Vec<f32>,
}

impl Along {
    fn new(places: Vec<Pos2>) -> Along {
        let mut sum = 0.0;
        let mut far = vec![0.0];
        far.extend(places.windows(2).map(|w| {
            sum += w[0].distance(w[1]);
            sum
        }));
        Along { places, far }
    }

    fn long(&self) -> f32 {
        self.far.last().copied().unwrap_or(0.0)
    }

    /// Before it begins, and after it ends, it goes straight on.
    fn at(&self, far: f32) -> Pos2 {
        let next = self.far.partition_point(|&f| f <= far).clamp(1, self.places.len() - 1);
        let (a, b) = (self.places[next - 1], self.places[next]);
        let long = (self.far[next] - self.far[next - 1]).max(f32::MIN_POSITIVE);
        a + (b - a) * ((far - self.far[next - 1]) / long)
    }

    /// The same without its small corners, by what is up to so far `around` there.
    fn smooth(&self, far: f32, around: f32) -> Pos2 {
        let near = [-1.0, -0.5, 0.0, 0.5, 1.0].map(|by| self.at(far + by * around).to_vec2());
        (near.into_iter().fold(Vec2::ZERO, |sum, at| sum + at) / 5.0).to_pos2()
    }

    /// To the side of it, at a place on it: to the one that is further down.
    fn side(&self, far: f32) -> Vec2 {
        let side = (self.at(far + 1.0) - self.at(far - 1.0)).normalized().rot90();
        if side.y < 0.0 {
            -side
        } else {
            side
        }
    }

    /// A line so far `off` this one to one side, along what is up to so far `around` a place on it;
    /// and how far along that one it is there. On the inside of a bend it is shorter than this.
    fn beside(&self, far: f32, around: f32, off: f32, size: f32) -> (Along, f32) {
        let steps = (2.0 * around / size).ceil() as i32;
        let place = |i: i32| {
            let at = far + i as f32 * size / 2.0;
            let onward = self.smooth(at + 0.4 * size, size) - self.smooth(at - 0.4 * size, size);
            self.smooth(at, size) + off * onward.normalized().rot90()
        };
        let line = Along::new((-steps..=steps).map(place).collect());
        let far = line.far[steps as usize];
        (line, far)
    }

    /// Where the letters of a name are with its middle so `far` along. None if it would be bent
    /// too much.
    fn letters(&self, far: f32, galley: &Galley) -> Option<Vec<(Pos2, f32)>> {
        let [row] = &galley.rows[..] else { return None };
        let half = row.size.x / 2.0;
        if far < half || far + half > self.long() {
            return None;
        }
        let chord = self.at(far + half) - self.at(far - half);
        // It is read from left to right, and straight up from below.
        let back = chord.x < -0.01 * half || (chord.x <= 0.01 * half && chord.y > 0.0);
        let onward = if back { -1.0 } else { 1.0 };
        let size = size_of(galley);
        let mut out: Vec<(Pos2, f32)> = Vec::with_capacity(row.glyphs.len());
        let mut turned = [0.0f32; 2];
        let mut first = None;
        for glyph in &row.glyphs {
            let at = far + onward * (glyph.pos.x + glyph.advance_width / 2.0 - half);
            let [from, to] = [-0.4, 0.4].map(|by| self.smooth(at + onward * by * size, size));
            let angle = (to - from).angle();
            // Against that of the first letter: no name goes around further than half a circle.
            let first = *first.get_or_insert(angle);
            let turn = (Rot2::from_angle(angle) * Rot2::from_angle(-first)).angle();
            let last = out.last().map_or(0.0, |(_, last)| last - first);
            turned = [turned[0].min(turn), turned[1].max(turn)];
            if (turn - last).abs() > BEND || turned[1] - turned[0] > BENDS {
                return None;
            }
            out.push((self.smooth(at, size), first + turn));
        }
        Some(out)
    }
}

/// What of a line from `a` to `b` is in a room, in parts of it.
fn within(a: Pos2, b: Pos2, room: Rect) -> Option<[f32; 2]> {
    let mut part = [0.0f32, 1.0f32];
    for axis in 0..2 {
        let (from, by) = (a[axis], b[axis] - a[axis]);
        let sides = [room.min[axis] - from, room.max[axis] - from];
        if by == 0.0 {
            if sides[0] > 0.0 || sides[1] < 0.0 {
                return None;
            }
            continue;
        }
        let [x, y] = sides.map(|side| side / by);
        part = [part[0].max(x.min(y)), part[1].min(x.max(y))];
    }
    (part[0] <= part[1]).then_some(part)
}

/// What is taken already.
#[derive(Default)]
struct Taken {
    /// The squares that what is drawn over the map goes through.
    lines: HashSet<(i32, i32)>,
    /// All of a name, and the parts of that that it is on.
    names: Vec<(Rect, Vec<Rect>)>,
    /// Where each is.
    by_text: HashMap<String, Vec<Pos2>>,
}

impl Taken {
    /// How many points wide the squares are that lines are kept in.
    const SQUARE: f32 = 5.0;

    /// With what of some lines is in a room.
    fn by_lines<'a>(lines: impl Iterator<Item = Vec<Pos2>> + 'a, room: Rect) -> Taken {
        let mut taken = Taken::default();
        let square = |at: Pos2| (at.to_vec2() / Taken::SQUARE).floor();
        for line in lines {
            for w in line.windows(2) {
                // It is broken where one is not a number.
                let there = w[0].is_finite() && w[1].is_finite();
                let Some([from, to]) = within(w[0], w[1], room).filter(|_| there) else { continue };
                let [from, to] = [from, to].map(|part| w[0] + (w[1] - w[0]) * part);
                let steps = (from.distance(to) / (Taken::SQUARE / 2.0)).ceil().max(1.0);
                taken.lines.extend((0..=steps as u32).map(|i| {
                    let at = square(from + (to - from) * (i as f32 / steps));
                    (at.x as i32, at.y as i32)
                }));
            }
        }
        taken
    }

    /// Whether no line goes through any of these.
    fn off_lines(&self, parts: &[Rect]) -> bool {
        let squares = |from: f32, to: f32| {
            (from / Taken::SQUARE).floor() as i32..=(to / Taken::SQUARE).floor() as i32
        };
        self.lines.is_empty()
            || !parts.iter().any(|part| {
                let mut all = squares(part.min.y, part.max.y)
                    .flat_map(|y| squares(part.min.x, part.max.x).map(move |x| (x, y)));
                all.any(|square| self.lines.contains(&square))
            })
    }

    fn free(&self, all: Rect, parts: &[Rect]) -> bool {
        let on = |a: &Rect, b: &Rect| {
            a.min.x < b.max.x && b.min.x < a.max.x && a.min.y < b.max.y && b.min.y < a.max.y
        };
        let near = self.names.iter().filter(|(other, _)| on(other, &all));
        !near.flat_map(|(_, others)| others).any(|other| parts.iter().any(|part| on(part, other)))
    }

    fn is_near(&self, text: &str, at: Pos2, apart: f32) -> bool {
        self.by_text.get(text).is_some_and(|all| all.iter().any(|p| p.distance(at) < apart))
    }

    fn take(&mut self, text: &str, at: Pos2, all: Rect, parts: Vec<Rect>) {
        self.names.push((all, parts));
        self.by_text.entry(text.to_owned()).or_default().push(at);
    }
}

/// Where on the world the first of some parts begins: places are counted from there.
fn origin(parts: &[Part]) -> [f64; 2] {
    parts.first().map_or([0.0; 2], |part| [part.world[0], part.world[1]])
}

impl Names {
    pub fn new(apart: bool) -> Names {
        Names { apart, ..Names::default() }
    }

    /// Nothing is written.
    pub fn clear(&mut self) {
        self.seen.clear();
    }

    /// What was written last, and where.
    pub fn seen(&self) -> impl Iterator<Item = (&str, Rect)> {
        self.seen.iter().map(|&(i, rect)| (self.written[i].text.as_str(), rect))
    }

    /// Write what is called something on what is painted of the map.
    pub fn paint(
        &mut self,
        p: &Painter,
        view: &View,
        theme: Theme,
        faces: &Faces,
        over: &Over,
        painted: Vec<(Part, Arc<Vec<Name>>)>,
    ) {
        let (parts, names): (Vec<_>, Vec<_>) = painted.into_iter().unzip();
        let pixels_per_point = p.pixels_per_point();
        let asked = Asked {
            per: view.world_width(),
            turn: view.camera().turn(),
            pixels_per_point,
            faces: faces.clone(),
            parts,
            over: over.round,
        };
        if self.asked.as_ref() != Some(&asked) {
            self.written = place(p, &asked, &names, over);
        }
        let from = view.on_screen(origin(&asked.parts));
        self.asked = Some(asked);
        self.seen.clear();
        for (i, name) in self.written.iter().enumerate() {
            let at = (from + name.at.to_vec2()).round_to_pixels(pixels_per_point);
            let rect = name.bounds.translate(at.to_vec2());
            let behind = || over.notes.iter().any(|note| note.intersects(rect));
            if rect.intersects(view.rect()) && !behind() {
                name.paint(p, at, theme, self.apart);
                self.seen.push((i, rect));
            }
        }
    }
}

impl Written {
    fn paint(&self, p: &Painter, at: Pos2, theme: Theme, apart: bool) {
        let galley = letters(p, &self.text, self.of, self.font.clone(), !self.letters.is_empty());
        let ink = colour(style(self.of).ink, theme);
        if let Called::Number(way) = self.of {
            let (ground, edge) = of_way(way);
            let plate = self.bounds.translate(at.to_vec2());
            let edge = Stroke::new(1.0, colour(edge.unwrap_or(ground), theme));
            p.rect(plate, CornerRadius::same(2), colour(ground, theme), edge, StrokeKind::Outside);
            p.galley(at - galley.rect.center().to_vec2(), galley, ink);
            return;
        }
        let texts = match self.letters.is_empty() {
            true => vec![TextShape::new(at - galley.rect.center().to_vec2(), galley, ink)],
            false if apart => one_by_one(p, &galley, &self.letters, at, ink),
            false => vec![TextShape::new(at, bent(&galley, &self.letters), ink)],
        };
        let halo = colour(HALO, theme);
        // What is around all of it first: no letter has its halo over the one before.
        for text in &texts {
            p.add(Shape::Vec(around(text, halo)));
        }
        p.extend(texts.into_iter().map(Shape::Text));
    }
}

/// What is around a text, for it to be read on anything: the text itself, so many times.
fn around(text: &TextShape, halo: Color32) -> Vec<Shape> {
    let by = |i: u8| HALO_W * Vec2::angled(std::f32::consts::TAU * f32::from(i) / 8.0);
    let moved = |i| TextShape { pos: text.pos + by(i), ..text.clone() };
    (0..8).map(|i| moved(i).with_override_text_color(halo).into()).collect()
}

/// The letters of a line each where it is said to be, and turned, as a text of its own.
fn one_by_one(
    p: &Painter,
    straight: &Galley,
    letters: &[(Vec2, f32)],
    at: Pos2,
    ink: Color32,
) -> Vec<TextShape> {
    let size = size_of(straight);
    let Some(row) = straight.rows.first() else { return Vec::new() };
    let font = straight.job.sections.first().map(|s| s.format.font_id.clone());
    let font = font.unwrap_or_default();
    let letter = |(glyph, &(to, angle)): (&egui::epaint::text::Glyph, &(Vec2, f32))| {
        let one = p.layout_no_wrap(glyph.chr.to_string(), font.clone(), ink);
        let there = one.rows.first()?;
        let from = there.pos + there.glyphs.first()?.pos.to_vec2();
        let middle = from + Vec2::new(glyph.advance_width / 2.0, -MIDDLE * size);
        let corner = at + to - Rot2::from_angle(angle) * middle.to_vec2();
        Some(TextShape::new(corner, one, ink).with_angle(angle))
    };
    row.glyphs.iter().zip(letters).filter_map(letter).collect()
}

/// A line of letters with each where it is said to be, and turned.
fn bent(straight: &Galley, letters: &[(Vec2, f32)]) -> Arc<Galley> {
    let mut galley = straight.clone();
    let size = size_of(straight);
    let Some(placed) = galley.rows.first_mut() else { return Arc::new(galley) };
    placed.pos = Pos2::ZERO;
    let row = Arc::make_mut(&mut placed.row);
    let ends = row.glyphs.iter().skip(1).map(|g| g.first_vertex as usize);
    let ends = ends.chain([row.visuals.glyph_vertex_range.end]);
    let mut bounds = Rect::NOTHING;
    for ((glyph, end), &(to, angle)) in row.glyphs.iter().zip(ends).zip(letters) {
        let middle = glyph.pos + Vec2::new(glyph.advance_width / 2.0, -MIDDLE * size);
        let turn = Rot2::from_angle(angle);
        let vertices = row.visuals.mesh.vertices.get_mut(glyph.first_vertex as usize..end);
        for vertex in vertices.into_iter().flatten() {
            vertex.pos = to.to_pos2() + turn * (vertex.pos - middle);
            bounds.extend_with(vertex.pos);
        }
    }
    row.visuals.mesh_bounds = bounds;
    galley.mesh_bounds = bounds;
    galley.rect = bounds;
    Arc::new(galley)
}

/// All names that there is room for.
fn place(p: &Painter, asked: &Asked, names: &[Arc<Vec<Name>>], over: &Over) -> Vec<Written> {
    let zoom = (asked.per / TILE).log2() as f32;
    let sheets = sheets(asked, names);
    let mut wishes: Vec<(u8, Wish)> = Vec::new();
    for (i, sheet) in sheets.iter().enumerate() {
        for name in sheet.names {
            let style = style(name.of);
            if !(style.zooms[0]..style.zooms[1]).contains(&zoom) {
                continue;
            }
            let rank = rank(name.of);
            match name.line[..] {
                [at] => {
                    let flat = sheet.flat(at);
                    let at = sheet.at(at);
                    // Water that is hardly seen is not to be called anything.
                    let across = f64::from(name.size).sqrt() / (EARTH * std::f64::consts::TAU);
                    let seen = name.of != Called::Lake || across * asked.per > LAKE;
                    if seen && sheet.has(flat) {
                        let size = name.size;
                        wishes.push((
                            rank,
                            Wish { name, sheet: i, at, along: 0.0, gap: 0.0, round: 0, size },
                        ));
                    }
                }
                _ => along(name, i, sheet, zoom, |wish| wishes.push((rank, wish))),
            }
        }
    }
    // The same ones every time, whatever the order of the tiles.
    wishes.sort_by(|(rank, a), (other, b)| {
        let first = (rank, a.round).cmp(&(other, b.round));
        let larger = first.then(b.size.total_cmp(&a.size));
        larger.then(a.at.x.total_cmp(&b.at.x)).then(a.at.y.total_cmp(&b.at.y))
    });
    let from = origin(&asked.parts);
    let local = |at: &[f64; 2]| {
        let [x, y] = asked.turn.out([0, 1].map(|i| (at[i] - from[i]) * asked.per));
        Pos2::new(x as f32, y as f32)
    };
    let room = sheets.iter().fold(Rect::NOTHING, |all, sheet| {
        let r = sheet.all;
        let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()];
        all | Rect::from_points(&corners.map(|at| turned(asked.turn, at)))
    });
    let lines = over.lines.iter().map(|line| line.iter().map(local).collect());
    let mut taken = Taken::by_lines(lines, room);
    let wishes = wishes.iter().take(MOST).filter_map(|(_, wish)| {
        let size = style(wish.name.of).size(zoom);
        room_for(p, &asked.faces, size, &sheets[wish.sheet], wish, &mut taken)
    });
    wishes.collect()
}

/// The tiles that the names are on, each of them once: some are on more than one that is painted.
fn sheets<'a>(asked: &Asked, names: &'a [Arc<Vec<Name>>]) -> Vec<Sheet<'a>> {
    let from = origin(&asked.parts);
    let local = |x: f64, y: f64| [(x - from[0]) * asked.per, (y - from[1]) * asked.per];
    let mut at = HashMap::new();
    let mut sheets: Vec<Sheet> = Vec::new();
    for (part, names) in asked.parts.iter().zip(names) {
        let [west, north, east, south] = part.world;
        let [min, max] =
            [local(west, north), local(east, south)].map(|[x, y]| Pos2::new(x as f32, y as f32));
        let rect = Rect::from_min_max(min, max);
        let turn = west.floor();
        let i = *at.entry((part.of, turn as i64)).or_insert_with(|| {
            let many = (1u64 << part.of.zoom) as f64;
            let corner = local(turn + f64::from(part.of.x) / many, f64::from(part.of.y) / many);
            let side = asked.per / many;
            let (turn, parts) = (asked.turn, Vec::new());
            sheets.push(Sheet { names, corner, side, turn, parts, all: Rect::NOTHING });
            sheets.len() - 1
        });
        sheets[i].parts.push(rect);
        sheets[i].all |= rect;
    }
    sheets
}

/// The places on a line where its name could be: in the middle, then halfway from there to its
/// ends, and so on for as long as that is not too near. They stay where they are on the Earth
/// when it is looked at from nearer.
fn along<'a>(name: &'a Name, i: usize, sheet: &Sheet, zoom: f32, mut wish: impl FnMut(Wish<'a>)) {
    let long = f64::from(name.long) * sheet.side;
    // Narrow letters are some 0.3 of their size wide. Most names are longer than their street.
    let least = match name.of {
        Called::Number(_) => 60.0,
        of => name.text.chars().count() as f32 * style(of).size(zoom) * 0.3,
    };
    let [west, east, north, south] = name.bounds;
    let all = Rect::from_min_max(sheet.flat([west, north]), sheet.flat([east, south]));
    if long < f64::from(least) || !all.intersects(sheet.all) {
        return;
    }
    let halves = (2.0 * long / f64::from(apart(name.of))).log2().floor().clamp(1.0, 30.0) as u32;
    let step = long / f64::from(1u32 << halves);
    let mut far = 0.0f64;
    for w in name.line.windows(2) {
        let (a, b) = (sheet.flat(w[0]), sheet.flat(w[1]));
        let by = f64::from((w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])) * sheet.side;
        let begin = far;
        far += by;
        let Some([from, to]) = within(a, b, sheet.all) else { continue };
        let [from, to] = [from, to].map(|part| begin + f64::from(part) * by);
        let (first, last) = ((from / step).ceil().max(1.0), (to / step).floor());
        let most = f64::from((1u32 << halves) - 1);
        for n in first as u32..=last.min(most) as u32 {
            let along = f64::from(n) * step;
            let at = a + (b - a) * ((along - begin) / by.max(f64::MIN_POSITIVE)) as f32;
            if sheet.has(at) {
                let round = halves - 1 - n.trailing_zeros();
                let (along, gap, size) = (along as f32, step as f32, long as f32);
                let at = turned(sheet.turn, at);
                wish(Wish { name, sheet: i, at, along, gap, round, size });
            }
        }
    }
}

/// What a name is written as: as they do there, if there are letters for it, and else as it is
/// called abroad.
fn said<'a>(p: &Painter, name: &'a Name, font: &FontId) -> Option<&'a str> {
    let can = |text: &str| text.is_ascii() || p.fonts_mut(|f| f.has_glyphs(font, text));
    [Some(&name.text), name.abroad.as_ref()].into_iter().flatten().find(|t| can(t)).map(|t| &**t)
}

/// A name where it is wished for if there is room, or near that: on a line up to halfway to where
/// it is wished for next.
fn room_for(
    p: &Painter,
    faces: &Faces,
    size: f32,
    sheet: &Sheet,
    wish: &Wish,
    taken: &mut Taken,
) -> Option<Written> {
    let of = wish.name.of;
    let family = match style(of).face {
        Face::Plain => &faces.plain,
        Face::Strong => &faces.strong,
        Face::Slanted => &faces.slanted,
    };
    let font = FontId::new(size, family.clone());
    let is_line = wish.name.line.len() > 1;
    if taken.is_near(&wish.name.text, wish.at, apart(of)) {
        return None;
    }
    let text = said(p, wish.name, &font)?;
    let galley = letters(p, text, of, font.clone(), is_line);
    // Whether what is drawn over the map was in the way: only then it goes farther from its place.
    let mut in_the_way = false;
    let mut write =
        |at: Pos2, letters: Vec<(Vec2, f32)>, bounds: Rect, parts: Vec<Rect>, anyway| {
            if is_line && taken.is_near(&wish.name.text, at, apart(of)) {
                return (None, in_the_way);
            }
            let all = bounds.translate(at.to_vec2()).expand2(FREE);
            let free: Vec<Rect> = parts.iter().map(|part| part.expand2(FREE)).collect();
            if !taken.free(all, &free) {
                return (None, in_the_way);
            }
            if !(anyway || taken.off_lines(&parts)) {
                in_the_way = true;
                return (None, in_the_way);
            }
            taken.take(&wish.name.text, at, all, free);
            let written =
                Written { of, text: text.to_owned(), font: font.clone(), at, letters, bounds };
            (Some(written), in_the_way)
        };
    let beside = galley.size().y / 2.0 + BESIDE;
    let flat = Rect::from_center_size(Pos2::ZERO, galley.size());
    if !is_line {
        let mut put = |x: f32, y: f32, anyway| {
            let at = wish.at + Vec2::new(x * (galley.size().x / 2.0 + BESIDE), y * beside);
            write(at, Vec::new(), flat, vec![flat.translate(at.to_vec2())], anyway)
        };
        // It is somewhere in what it is of: it may as well be a little over or under that.
        let mut lines = false;
        for y in [0.0, -1.0, 1.0] {
            let (written, in_the_way) = put(0.0, y, false);
            if written.is_some() {
                return written;
            }
            lines |= in_the_way;
        }
        if !lines {
            return None;
        }
        let farther = [(1.0, 0.0), (-1.0, 0.0), (0.0, -2.0), (0.0, 2.0)];
        let written = farther.into_iter().find_map(|(x, y)| put(x, y, false).0);
        // What is large is written on a line rather than not at all.
        let large = rank(of) <= rank(Called::Town);
        return written.or_else(|| put(0.0, 0.0, large).0);
    }
    let line = Along::new(wish.name.line.iter().map(|&at| sheet.at(at)).collect());
    let number = matches!(of, Called::Number(_));
    let mut put = |far: f32, off: f32| {
        if number {
            if !(0.0..=line.long()).contains(&far) {
                return (None, false);
            }
            let at = line.at(far) + off * line.side(far);
            let plate = flat.expand2(PLATE);
            return write(at, Vec::new(), plate, vec![plate.translate(at.to_vec2())], false);
        }
        let half = galley.size().x / 2.0;
        let letters = match off == 0.0 {
            true => line.letters(far, &galley),
            // It is as long as it would be on the street, or it is not there either.
            false if far < half || far + half > line.long() => None,
            false => {
                let (beside, far) = line.beside(far, 1.5 * half + size, off, size);
                beside.letters(far, &galley)
            }
        };
        let Some(letters) = letters else { return (None, false) };
        let at = line.at(far);
        // Each letter is in a square, whichever way it is turned.
        let part = |&(to, _): &(Pos2, f32)| Rect::from_center_size(to, Vec2::splat(size));
        let parts: Vec<Rect> = letters.iter().map(part).collect();
        let bounds = parts.iter().fold(Rect::NOTHING, |all, part| all | *part);
        let letters = letters.iter().map(|&(to, angle)| (to - at, angle)).collect();
        write(at, letters, bounds.translate(-at.to_vec2()), parts, false)
    };
    let by = (wish.gap / 8.0).max(galley.size().x * 0.3);
    let tries = (wish.gap / 2.0 / by).min(4.0) as i32;
    let places = (0..=tries).flat_map(|i| [i, -i].into_iter().take(if i == 0 { 1 } else { 2 }));
    let places: Vec<f32> = places.map(|i| wish.along + i as f32 * by).collect();
    for off in [0.0, -beside, beside] {
        let mut lines = false;
        for &far in &places {
            let (written, in_the_way) = put(far, off);
            if written.is_some() {
                return written;
            }
            lines |= in_the_way;
        }
        if !lines {
            break;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Camera;
    use crate::degrees;
    use egui::{Context, RawInput};

    const TILE_ID: TileId = TileId { zoom: 14, x: 8717, y: 5685 };
    const ROOM: Vec2 = Vec2::new(512.0, 512.0);

    fn name(of: Called, text: &str, line: &[[f32; 2]]) -> Name {
        let long = line.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum();
        let bounds = line.iter().fold([1.0, 0.0, 1.0, 0.0f32], |[a, b, c, d], &[x, y]| {
            [a.min(x), b.max(x), c.min(y), d.max(y)]
        });
        let (text, line) = (text.to_owned(), line.to_vec());
        Name { of, text, abroad: None, size: 0.0, long, bounds, line }
    }

    fn part(of: TileId) -> Part {
        let many = (1u64 << of.zoom) as f64;
        let (x, y) = (f64::from(of.x), f64::from(of.y));
        Part { of, world: [x, y, x + 1.0, y + 1.0].map(|v| v / many) }
    }

    /// The whole of a tile at its own zoom, or nearer.
    fn view(nearer: f64) -> View {
        let room = Rect::from_min_size(Pos2::ZERO, ROOM);
        let [west, north, east, south] = part(TILE_ID).world;
        let middle = degrees([(west + east) / 2.0, (north + south) / 2.0]);
        let near = Camera::over([middle], ROOM).unwrap();
        View::new(near.zoomed((14.0 + nearer - near.zoom()).exp2(), Vec2::ZERO, ROOM), room)
    }

    fn faces() -> Faces {
        let family = FontFamily::Proportional;
        Faces { plain: family.clone(), strong: family.clone(), slanted: family }
    }

    fn paint(to: &mut Names, names: Vec<Name>, view: &View, over: &Over) -> Vec<(String, Rect)> {
        let painted = vec![(part(TILE_ID), Arc::new(names))];
        let ctx = Context::default();
        let input = RawInput { screen_rect: Some(view.rect()), ..RawInput::default() };
        ctx.run_ui(input, |ui| {
            to.paint(ui.painter(), view, Theme::Light, &faces(), over, painted.clone());
        })
        .drop_without_applying_deltas();
        to.seen().map(|(text, rect)| (text.to_owned(), rect)).collect()
    }

    /// What is written on the one tile, and all of where that is.
    fn written(names: Vec<Name>, nearer: f64, over: &Over) -> Vec<Written> {
        let mut to = Names::default();
        paint(&mut to, names, &view(nearer), over);
        to.written
    }

    fn street(text: &str, line: &[[f32; 2]]) -> Name {
        name(Called::Street(Way::Primary), text, line)
    }

    #[test]
    fn the_more_important_names_are_there_and_none_is_over_another() {
        let mut names = Vec::new();
        for i in 0..400u32 {
            // All over the tile, and always the same.
            let at = [i * 7919 % 1000, i * 104_729 % 1000].map(|v| v as f32 / 1000.0);
            let of =
                [Called::Quarter, Called::Suburb, Called::Village, Called::Spot][i as usize % 4];
            names.push(name(of, &format!("Number {i}"), &[at]));
        }
        names.push(name(Called::City, "The City", &[[0.5, 0.5]]));
        let there = written(names.clone(), 0.0, &Over::default());
        assert!(there.len() > 20, "{}", there.len());
        assert_eq!(there[0].text, "The City");
        for (i, a) in there.iter().enumerate() {
            let of = |w: &Written| w.bounds.translate(w.at.to_vec2());
            for b in &there[i + 1..] {
                assert!(!of(a).intersects(of(b)), "{} is over {}", a.text, b.text);
            }
        }
        // The order they are on the tile in does not matter.
        names.reverse();
        let again = written(names, 0.0, &Over::default());
        let texts = |all: &[Written]| all.iter().map(|w| w.text.clone()).collect::<Vec<_>>();
        assert_eq!(texts(&there), texts(&again));
    }

    #[test]
    fn on_a_map_that_is_turned_names_are_where_their_places_are_and_read_as_ever() {
        let at = [[0.3, 0.4], [0.7, 0.8]];
        let names = vec![
            name(Called::Town, "Upper Town", &[at[0]]),
            name(Called::Town, "Lower Town", &[at[1]]),
            street("Long Street", &[[0.1, 0.6], [0.9, 0.6]]),
        ];
        let north = view(0.0);
        let [west, top, ..] = part(TILE_ID).world;
        let many = f64::from(1u32 << TILE_ID.zoom);
        for (degrees, upright) in [(0.0, false), (90.0, true), (-90.0, true), (180.0, false)] {
            let camera = north.camera().turned(Turn::degrees(degrees), Vec2::ZERO, ROOM);
            let v = View::new(camera, north.rect());
            let mut to = Names::default();
            let seen = paint(&mut to, names.clone(), &v, &Over::default());
            let of = |text: &str| seen.iter().find(|(t, _)| t == text).map(|(_, rect)| *rect);
            for (text, [x, y]) in ["Upper Town", "Lower Town"].into_iter().zip(at) {
                let place = v.on_screen([west + f64::from(x) / many, top + f64::from(y) / many]);
                let rect = of(text).unwrap_or_else(|| panic!("{degrees}: no {text} in {seen:?}"));
                // Not turned itself, so wider than high.
                assert!(rect.center().distance(place) < 1.0, "{degrees}: {rect} {place}");
                assert!(rect.width() > rect.height());
            }
            let rect = of("Long Street").unwrap();
            assert_eq!(rect.height() > rect.width(), upright, "{degrees}: {rect}");
            // From left to right, or upwards.
            let letters = &to.written.iter().find(|w| w.text == "Long Street").unwrap().letters;
            let by = letters[letters.len() - 1].0 - letters[0].0;
            assert!(if upright { by.y < 0.0 } else { by.x > 0.0 }, "{degrees}: {by}");
        }
    }

    #[test]
    fn a_street_has_its_name_along_it_the_right_way_up() {
        let flat: &[[f32; 2]] = &[[0.1, 0.5], [0.9, 0.5]];
        let (down, up) = ([[0.5, 0.1], [0.5, 0.9]], [[0.5, 0.9], [0.5, 0.1]]);
        let arc: Vec<[f32; 2]> = (0..=40)
            .map(|i| (i as f32 / 40.0 - 0.5) * 2.0)
            .map(|a| [0.5 + 0.4 * a.sin(), 0.9 - 0.4 * a.cos()])
            .collect();
        let back = |line: &[[f32; 2]]| line.iter().rev().copied().collect::<Vec<_>>();
        let quarter = -std::f32::consts::FRAC_PI_2;
        for (line, angles) in [
            (flat.to_vec(), Some(0.0)),
            (back(flat), Some(0.0)),
            (down.to_vec(), Some(quarter)),
            (up.to_vec(), Some(quarter)),
            (arc.clone(), None),
            (back(&arc), None),
        ] {
            let there = written(vec![street("Long Meadow Lane", &line)], 0.0, &Over::default());
            assert_eq!(there.len(), 1, "{line:?}");
            let Written { at, letters, .. } = &there[0];
            assert_eq!(letters.len(), 16);
            let on = Along::new(line.iter().map(|p| Pos2::new(p[0], p[1]) * 512.0).collect());
            for (i, &(by, angle)) in letters.iter().enumerate() {
                let place = *at + by;
                let off = (0..=400).map(|i| on.at(on.long() * i as f32 / 400.0).distance(place));
                let off = off.fold(f32::INFINITY, f32::min);
                assert!(off < 2.0, "{off} from the street");
                assert!(angles.is_none_or(|is| (is - angle).abs() < 1e-3), "{angle}");
                // Its letters are from left to right, or from below if that is the same.
                if let Some(&(next, _)) = letters.get(i + 1) {
                    let on = next - by;
                    assert!(on.x > 0.1 || (on.x.abs() < 0.01 && on.y < -0.1), "{on}");
                }
            }
        }
        // It is bent with the arc, up and down again.
        let there = written(vec![street("Long Meadow Lane", &arc)], 0.0, &Over::default());
        let angles: Vec<f32> = there[0].letters.iter().map(|l| l.1).collect();
        assert!(angles[0] < -0.1 && angles[15] > 0.1, "{angles:?}");

        // There is none where it is not long enough, nor around a corner.
        let nowhere: [&[[f32; 2]]; 2] =
            [&[[0.4, 0.5], [0.5, 0.5]], &[[0.4, 0.5], [0.5, 0.5], [0.5, 0.4]]];
        for line in nowhere {
            assert!(
                written(vec![street("Long Meadow Lane", line)], 0.0, &Over::default()).is_empty()
            );
        }
    }

    #[test]
    fn a_name_is_beside_what_is_drawn_over_the_map() {
        let many = f64::from(1u32 << TILE_ID.zoom);
        let on_world = |[x, y]: [f32; 2]| {
            [
                (f64::from(TILE_ID.x) + f64::from(x)) / many,
                (f64::from(TILE_ID.y) + f64::from(y)) / many,
            ]
        };
        let road = [[0.0, 0.4], [1.0, 0.6]];
        let path = road.map(on_world);
        let names = vec![
            street("Main Road", &road),
            name(Called::Number(Way::Primary), "B 1", &road),
            name(Called::Village, "A Village", &[[0.25, 0.45]]),
        ];
        let off_path = |at: Pos2| {
            let onward = Vec2::new(1.0, 0.2).normalized();
            ((at - Pos2::new(0.0, 0.4 * 512.0)).dot(onward.rot90())).abs()
        };
        let free = written(names.clone(), 0.0, &Over::default());
        assert_eq!(free.len(), 3);
        assert!(free.iter().all(|w| off_path(w.at) < 1.0));

        let over = Over { lines: vec![&path], round: 1, notes: Vec::new() };
        let there = written(names, 0.0, &over);
        assert_eq!(there.len(), 3);
        for w in &there {
            let squares: Vec<Pos2> = match w.letters.is_empty() {
                // A line through a box is between its corners.
                true => [w.bounds.left_top(), w.bounds.right_top(), w.bounds.left_bottom()]
                    .into_iter()
                    .chain([w.bounds.right_bottom()])
                    .map(|corner| w.at + corner.to_vec2())
                    .collect(),
                false => w.letters.iter().map(|&(by, _)| w.at + by).collect(),
            };
            let onward = Vec2::new(-0.2, 1.0).normalized();
            let sides = squares.iter().map(|&at| (at - Pos2::new(0.0, 0.4 * 512.0)).dot(onward));
            let [least, most] =
                sides.fold([f32::INFINITY, f32::NEG_INFINITY], |[a, b], v| [a.min(v), b.max(v)]);
            assert!(least > 0.0 || most < 0.0, "{} is on the path: {least} {most}", w.text);
            assert!(least.abs().min(most.abs()) < 40.0, "{} is far from it", w.text);
        }

        // Around a bend, on the inside of it: its letters are as far from one another as ever.
        let bend: Vec<[f32; 2]> = (0..=60)
            .map(|i| (i as f32 / 60.0 - 0.5) * 2.4)
            .map(|a| [0.5 + 0.2 * a.sin(), 0.5 - 0.2 * a.cos()])
            .collect();
        let path: Vec<_> = bend.iter().map(|&at| on_world(at)).collect();
        // What is outside of it is taken by another path.
        let outside = bend.iter().map(|[x, y]| [0.5 + (x - 0.5) * 1.12, 0.5 + (y - 0.5) * 1.12]);
        let outside: Vec<_> = outside.map(on_world).collect();
        let over = Over { lines: vec![&path, &outside], round: 1, notes: Vec::new() };
        let there = written(vec![street("Main Road", &bend)], 0.0, &over);
        assert_eq!(there.len(), 1);
        let inside = Pos2::new(256.0, 256.0).distance(there[0].at + there[0].letters[4].0);
        assert!(inside < 0.2 * 512.0 - 8.0, "{inside}");
        let apart = |w: &Written| {
            w.letters.windows(2).map(|l| (l[1].0 - l[0].0).length()).collect::<Vec<_>>()
        };
        let straight =
            &written(vec![street("Main Road", &[[0.0, 0.5], [1.0, 0.5]])], 0.0, &Over::default())
                [0];
        for (a, b) in apart(&there[0]).iter().zip(apart(straight)) {
            assert!((a - b).abs() < 1.0, "{a} {b}");
        }

        // A path that is broken is in nobody's way where it is not.
        let nan = [f64::NAN; 2];
        let broken = [on_world([0.0, 0.1]), nan, on_world([1.0, 0.1]), nan];
        let over = Over { lines: vec![&broken], round: 1, notes: Vec::new() };
        let there = written(vec![name(Called::Village, "A Village", &[[0.0, 0.0]])], 0.0, &over);
        assert!(there[0].at == Pos2::ZERO, "{}", there[0].at);

        // Lines all over: a street has no name then, and a town has.
        let hatched: Vec<[[f64; 2]; 2]> = (0..100)
            .map(|i| i as f32 / 100.0)
            .map(|y| [[0.0, y], [1.0, y]].map(on_world))
            .collect();
        let lines = hatched.iter().map(|line| &line[..]).collect();
        let names = vec![street("Main Road", &road), name(Called::Town, "A Town", &[[0.2, 0.2]])];
        let there = written(names, 0.0, &Over { lines, round: 1, notes: Vec::new() });
        assert_eq!(there.iter().map(|w| w.text.as_str()).collect::<Vec<_>>(), ["A Town"]);
    }

    #[test]
    fn a_long_street_says_its_name_again_and_stays_where_it_said_it() {
        let names = || vec![street("Main Road", &[[0.0, 0.5], [1.0, 0.5]])];
        let on_tile = |nearer: f64| -> Vec<f64> {
            let side = 512.0 * nearer.exp2();
            let all = written(names(), nearer, &Over::default());
            let mut at: Vec<f64> = all.iter().map(|w| f64::from(w.at.x) / side).collect();
            at.sort_by(f64::total_cmp);
            at
        };
        assert_eq!(on_tile(0.0), [0.5]);
        let nearer = [1.0, 2.0, 3.0].map(on_tile);
        for (at, zoom) in nearer.iter().zip([1.0f64, 2.0, 3.0]) {
            let apart = at.windows(2).map(|w| (w[1] - w[0]) * 512.0 * zoom.exp2());
            assert!(apart.clone().all(|d| (239.0..=520.0).contains(&d)), "{at:?}");
            assert!(at.len() > 1);
        }
        for (far, near) in nearer.iter().zip(&nearer[1..]) {
            for at in far {
                assert!(near.iter().any(|other| (at - other).abs() < 1e-3), "{at} not in {near:?}");
            }
        }
    }

    #[test]
    fn names_move_with_the_map_and_are_not_half_behind_what_is_in_its_corners() {
        let names = || {
            vec![
                name(Called::Town, "A Town", &[[0.5, 0.5]]),
                street("Main Road", &[[0.0, 0.8], [1.0, 0.8]]),
            ]
        };
        let mut to = Names::default();
        let first = view(0.0);
        let there = paint(&mut to, names(), &first, &Over::default());
        assert_eq!(there.len(), 2);
        let moved = View::new(first.camera().panned(Vec2::new(31.0, -17.0), ROOM), first.rect());
        let then = paint(&mut to, names(), &moved, &Over::default());
        for ((text, a), (other, b)) in there.iter().zip(&then) {
            assert!(text == other && (b.min - a.min - Vec2::new(31.0, -17.0)).length() < 0.1);
        }
        let notes = vec![Rect::from_center_size(then[0].1.right_top(), Vec2::splat(4.0))];
        let left = paint(&mut to, names(), &moved, &Over { notes, ..Over::default() });
        assert_eq!(left, then[1..]);
    }

    #[test]
    fn what_there_are_no_letters_for_is_called_as_it_is_abroad() {
        let at = |x| [[x, 0.5]];
        let town = |text: &str, abroad: Option<&str>, x| Name {
            abroad: abroad.map(str::to_owned),
            ..name(Called::Town, text, &at(x))
        };
        let there = written(
            vec![
                town("\u{6771}\u{4eac}", Some("Tokyo"), 0.2),
                town("\u{6771}\u{753a}", None, 0.5),
                town("\u{39c}\u{3cc}\u{3c3}\u{3c7}\u{3b1}", Some("Munich"), 0.8),
            ],
            0.0,
            &Over::default(),
        );
        let mut texts: Vec<&str> = there.iter().map(|w| w.text.as_str()).collect();
        texts.sort_unstable();
        assert_eq!(texts, ["Tokyo", "\u{39c}\u{3cc}\u{3c3}\u{3c7}\u{3b1}"]);
    }

    #[test]
    fn letters_that_are_not_turned_are_as_egui_has_them() {
        let ctx = Context::default();
        let run = |p: &Painter| {
            let font = FontId::new(13.0, FontFamily::Proportional);
            let galley = letters(p, "Quay \u{c4}gypten", Called::Stream, font, true);
            let line = Along::new(vec![Pos2::new(0.0, 100.0), Pos2::new(500.0, 100.0)]);
            let there = line.letters(250.0, &galley).unwrap();
            let is: Vec<(Vec2, f32)> =
                there.iter().map(|&(at, angle)| (at.to_vec2(), angle)).collect();
            let bent = bent(&galley, &is);
            let all = |galley: &Galley| {
                let row = &galley.rows[0];
                row.visuals
                    .mesh
                    .vertices
                    .iter()
                    .map(|v| row.pos + v.pos.to_vec2())
                    .collect::<Vec<_>>()
            };
            let by: Vec<Vec2> = all(&bent).iter().zip(all(&galley)).map(|(a, b)| *a - b).collect();
            assert!(
                by.len() >= 11 * 4 && by.iter().all(|v| (*v - by[0]).length() < 1e-2),
                "{by:?}"
            );
            // The line goes through the middle of the small letters.
            let small = galley.rows[0].glyphs[1].first_vertex as usize;
            let [top, bottom] = [0, 3].map(|i| all(&bent)[small + i].y);
            assert!(top < 100.0 && bottom > 100.0, "{top} {bottom}");
        };
        ctx.run_ui(RawInput::default(), |ui| run(ui.painter())).drop_without_applying_deltas();
    }

    #[test]
    fn letters_one_by_one_are_where_they_are_together() {
        let ctx = Context::default();
        let run = |p: &Painter| {
            let font = FontId::new(13.0, FontFamily::Proportional);
            let galley = letters(p, "Ring Avenue", Called::Stream, font, true);
            let bow = (0..=60).map(|i| i as f32 / 60.0 * 3.0);
            let line = Along::new(bow.map(|a| Pos2::ZERO + 90.0 * Vec2::angled(a)).collect());
            let there = line.letters(line.long() / 2.0, &galley).unwrap();
            let is: Vec<_> = there.iter().map(|&(at, angle)| (at.to_vec2(), angle)).collect();
            let at = Pos2::new(200.0, 100.0);
            let ones = one_by_one(p, &galley, &is, at, Color32::BLACK);
            assert_eq!(ones.len(), "Ring Avenue".chars().count());
            let together = bent(&galley, &is);
            let row = &together.rows[0];
            for (one, glyph) in ones.iter().zip(&row.glyphs).filter(|(_, g)| g.chr != ' ') {
                let corners = |galley: &Galley, first: usize| -> Vec<Pos2> {
                    let vertices = &galley.rows[0].row.visuals.mesh.vertices;
                    vertices[first..first + 4].iter().map(|v| v.pos).collect()
                };
                let first = one.galley.rows[0].glyphs[0].first_vertex as usize;
                let alone = corners(&one.galley, first);
                let turn = Rot2::from_angle(one.angle);
                let from = one.galley.rows[0].pos.to_vec2();
                let alone = alone.iter().map(|v| one.pos + turn * (v.to_vec2() + from));
                let of = corners(&together, glyph.first_vertex as usize);
                // The painter puts a letter on a pixel, and each of these on one of its own.
                for (a, b) in alone.zip(of) {
                    let off = a.distance(at + b.to_vec2());
                    assert!(off < 0.3, "{} is {off} from where it is", glyph.chr);
                }
            }
        };
        let mut fine = RawInput::default();
        let window = fine.viewports.entry(egui::ViewportId::ROOT).or_default();
        window.native_pixels_per_point = Some(4.0);
        ctx.run_ui(fine, |ui| run(ui.painter())).drop_without_applying_deltas();
    }
}
