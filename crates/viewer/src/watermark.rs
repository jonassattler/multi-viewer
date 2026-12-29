//! The watermark: a text, once or again and again, or an image over the whole application, and
//! lines under it, for what is not to be shown around without a mark on it. Set in Options ▸ Watermarking, and switched
//! on and off in the menu itself.
//!
//! It is painted last and above everything, dialogs and menus too, and takes no click: there
//! is nothing in its layer but shapes.

use std::path::Path;

use egui::emath::Rot2;
use egui::{
    pos2, vec2, Color32, ColorImage, Context, Id, LayerId, Mesh, Order, Painter, Pos2, Rangef,
    Rect, Sense, Shape, Stroke, StrokeKind, TextureHandle, Ui, Vec2,
};
use serde::{Deserialize, Serialize};

use crate::carbon::{self, Button, Hint, Icon, Severity};
use crate::export::sheet::{Fonts, Ink as Shade, Sheet, What};
use crate::files::{Jobs, Msg};
use crate::lettering::{self, Face};
use crate::text;
use crate::tr;
use resvg::tiny_skia::PathBuilder;

// --- what is set -----------------------------------------------------------------------------

/// What is over the application.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Text,
    /// The text in a size of its own, over and over.
    Repeated,
    Image,
}

/// The colour of the text: some of Carbon's, each in the shade that is read on the theme's
/// ground.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ink {
    #[default]
    Red,
    Magenta,
    Purple,
    Blue,
    Teal,
    Green,
    Gray,
}

impl Ink {
    pub const ALL: [Ink; 7] =
        [Ink::Red, Ink::Magenta, Ink::Purple, Ink::Blue, Ink::Teal, Ink::Green, Ink::Gray];

    pub fn label(self) -> &'static str {
        match self {
            Ink::Red => tr!("options-ink-red"),
            Ink::Magenta => tr!("options-ink-magenta"),
            Ink::Purple => tr!("options-ink-purple"),
            Ink::Blue => tr!("options-ink-blue"),
            Ink::Teal => tr!("options-ink-teal"),
            Ink::Green => tr!("options-ink-green"),
            Ink::Gray => tr!("options-ink-gray"),
        }
    }

    /// Carbon's shade 60 on a light ground, and 50 on a dark one.
    pub fn colour(self, dark: bool) -> Color32 {
        let [light, dim] = match self {
            Ink::Red => [0xda1e28, 0xfa4d56],
            Ink::Magenta => [0xd02670, 0xee5396],
            Ink::Purple => [0x8a3ffc, 0xa56eff],
            Ink::Blue => [0x0f62fe, 0x4589ff],
            Ink::Teal => [0x007d79, 0x009d9a],
            Ink::Green => [0x198038, 0x24a148],
            Ink::Gray => [0x6f6f6f, 0x8d8d8d],
        };
        let [_, r, g, b] = u32::to_be_bytes(if dark { dim } else { light });
        Color32::from_rgb(r, g, b)
    }
}

/// Which way the lines run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    #[default]
    Vertical,
    Horizontal,
    /// Up to the right, as the text does.
    Rising,
    /// Down to the right, across the text.
    Falling,
}

impl Direction {
    pub const ALL: [Direction; 4] =
        [Direction::Vertical, Direction::Horizontal, Direction::Rising, Direction::Falling];

    pub fn label(self) -> &'static str {
        match self {
            Direction::Vertical => tr!("options-vertical"),
            Direction::Horizontal => tr!("options-horizontal"),
            Direction::Rising => tr!("options-rising"),
            Direction::Falling => tr!("options-falling"),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Direction::Vertical => Icon::LineVertical,
            Direction::Horizontal => Icon::LineHorizontal,
            Direction::Rising => Icon::LineRising,
            Direction::Falling => Icon::LineFalling,
        }
    }
}

/// Options ▸ Watermarking. How opaque something is, and how dense the lines are, in percent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Watermark {
    pub enabled: bool,
    pub kind: Kind,
    pub text: String,
    /// How large a repeated text is, in points.
    pub font_size: u8,
    pub ink: Ink,
    /// Where the image is.
    pub image: String,
    pub opacity: u8,
    pub lines: bool,
    pub direction: Direction,
    pub density: u8,
    pub lines_opacity: u8,
}

impl Default for Watermark {
    fn default() -> Self {
        Watermark {
            enabled: false,
            kind: Kind::Text,
            text: "CONFIDENTIAL".to_owned(),
            font_size: 24,
            ink: Ink::Red,
            image: String::new(),
            opacity: 30,
            lines: true,
            direction: Direction::Vertical,
            density: 80,
            lines_opacity: 10,
        }
    }
}

/// How small and how large a repeated text can be.
pub const FONT_SIZES: std::ops::RangeInclusive<u8> = 8..=96;

/// How far apart the lines are, from the fewest to the most of them.
const SPACING: [f32; 2] = [64.0, 4.0];

impl Watermark {
    /// From one line to the next, in points: each step of the density takes as large a part of
    /// it away.
    fn spacing(&self) -> f32 {
        let [far, near] = SPACING;
        far * (near / far).powf(f32::from(self.density.min(100)) / 100.0)
    }

    /// How large the repeated text is, whatever the settings say.
    fn font_size(&self) -> f32 {
        f32::from(self.font_size.clamp(*FONT_SIZES.start(), *FONT_SIZES.end()))
    }

    /// The image it needs, if it needs one.
    fn wants_image(&self) -> Option<&str> {
        let path = self.image.trim();
        (self.enabled && self.kind == Kind::Image && !path.is_empty()).then_some(path)
    }
}

fn part(percent: u8) -> f32 {
    f32::from(percent.min(100)) / 100.0
}

// --- the text --------------------------------------------------------------------------------

/// The text as it was drawn last, kept until it or the window is another.
#[derive(Default)]
pub struct Letters {
    /// What was drawn, and in how many pixels.
    of: Option<(String, [u32; 2])>,
    /// Where in the window it is, in points. None if there was nothing to draw.
    drawn: Option<(TextureHandle, Rect)>,
}

impl Letters {
    fn paint(&mut self, p: &Painter, window: Rect, text: &str, ink: Color32) {
        if text.is_empty() || ink == Color32::TRANSPARENT {
            return;
        }
        let ctx = p.ctx();
        let most = ctx.input(|i| i.max_texture_side) as f32;
        // A pixel for a pixel, unless a texture cannot be that large.
        let longest = window.width().max(window.height()).max(1.0);
        let ppp = ctx.pixels_per_point().min(most / longest);
        let pixels = window.size() * ppp;
        let of = (text.to_owned(), [pixels.x.round() as u32, pixels.y.round() as u32]);
        if self.of.as_ref() != Some(&of) {
            self.of = Some(of);
            let (image, part) = letters_across(text, pixels);
            self.drawn = part.is_positive().then(|| {
                let options = egui::TextureOptions::LINEAR;
                (ctx.load_texture("watermark text", image, options), part / ppp)
            });
        }
        if let Some((texture, part)) = &self.drawn {
            let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
            p.image(texture.id(), part.translate(window.min.to_vec2()), whole, ink);
        }
    }
}

/// The repeated text as it was drawn last: once, turned as it is seen, to be put wherever it is
/// repeated. So a small text over a large window costs no picture of that size.
#[derive(Default)]
pub struct Tile {
    /// What was drawn, how large and with how many pixels to a point.
    of: Option<(String, [u32; 2])>,
    drawn: Option<Drawn>,
}

struct Drawn {
    texture: TextureHandle,
    /// Where it is around its middle, and how large the text is, in points.
    around: Rect,
    size: Vec2,
}

impl Tile {
    fn paint(&mut self, p: &Painter, window: Rect, text: &str, points: f32, ink: Color32) {
        if text.is_empty() || ink == Color32::TRANSPARENT {
            return;
        }
        let ctx = p.ctx();
        let ppp = ctx.pixels_per_point();
        let of = (text.to_owned(), [points.to_bits(), ppp.to_bits()]);
        if self.of.as_ref() != Some(&of) {
            self.of = Some(of);
            let most = ctx.input(|i| i.max_texture_side) as f32;
            self.drawn = letters_once(text, points, ppp, most).map(|(image, around, size)| {
                let options = egui::TextureOptions::LINEAR;
                Drawn { texture: ctx.load_texture("watermark tile", image, options), around, size }
            });
        }
        let Some(Drawn { texture, around, size }) = &self.drawn else { return };
        let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        let mut mesh = Mesh::with_texture(texture.id());
        for middle in repeated(window, *size, points) {
            // A pixel for a pixel: one that is between two would be blurred, each in its own way.
            let at = (middle + around.min.to_vec2()) * ppp;
            let rect = Rect::from_min_size(at.round() / ppp, around.size());
            mesh.add_rect_with_uv(rect, whole, ink);
        }
        p.add(Shape::mesh(mesh));
    }
}

/// `text` drawn once, `points` large and turned as it is when it is repeated: where that is around
/// its middle and how large the text is, both in points. With `ppp` pixels to a point, or fewer if
/// a side were longer than `most` pixels.
fn letters_once(text: &str, points: f32, ppp: f32, most: f32) -> Option<(ColorImage, Rect, Vec2)> {
    let letters = lettering::letters(text, &Face::all(&carbon::semibold(1.0).family))?;
    let size = letters.size * points;
    // Some more around it: a letter may reach over the line it is on.
    let room = upright(size) + Vec2::splat(points);
    let ppp = ppp.min(most / room.max_elem());
    let pixels = (room * ppp).ceil();
    let centre = (pixels / 2.0).round();
    let (image, part) = letters.draw(points * ppp, SLANT, centre, pixels);
    part.is_positive().then(|| (image, part.translate(-centre) / ppp, size))
}

/// The angle of a repeated text, up to the right.
const SLANT: f32 = -std::f32::consts::FRAC_PI_6;

/// What is between a repeated text and the next one in its row, and from row to row, in its size.
const APART: Vec2 = vec2(2.5, 3.5);

/// The upright box that a text of `size` is in when it is turned.
fn upright(size: Vec2) -> Vec2 {
    let (sin, cos) = (SLANT.sin().abs(), SLANT.cos());
    vec2(size.x * cos + size.y * sin, size.x * sin + size.y * cos)
}

/// Where the middle of a text of `size` is, `points` large, each time it is repeated: in rows all
/// over `window`, every other one of them half a step further along, one of them in the middle.
fn repeated(window: Rect, size: Vec2, points: f32) -> Vec<Pos2> {
    let step = vec2(size.x + APART.x * points, APART.y * points);
    let turn = Rot2::from_angle(SLANT);
    let near = window.expand2(upright(size) / 2.0 + Vec2::splat(points));
    // The corners of that, seen from the middle along the rows and across them.
    let corners = [near.left_top(), near.right_top(), near.left_bottom(), near.right_bottom()]
        .map(|corner| turn.inverse() * (corner - window.center()));
    let far = |of: fn(&Vec2) -> f32| corners.iter().map(of).fold(0.0, f32::max);
    let (columns, rows) = ((far(|c| c.x) / step.x).ceil(), (far(|c| c.y) / step.y).ceil());
    let mut all = Vec::new();
    for row in -(rows as i32)..=rows as i32 {
        let shift = if row % 2 == 0 { 0.0 } else { 0.5 };
        for column in -(columns as i32) - 1..=columns as i32 {
            let at = vec2((column as f32 + shift) * step.x, row as f32 * step.y);
            all.push(window.center() + turn * at);
        }
    }
    all.retain(|at| near.contains(*at));
    all
}

/// What a text is weighed as to fit it: one of some size, so that a point does not count as a
/// pixel.
const TRIAL: f32 = 100.0;

/// `text` on the diagonal of a window of `size` pixels, as large as fits: what of the window it
/// is in, and where that is.
fn letters_across(text: &str, size: Vec2) -> (ColorImage, Rect) {
    let faces = Face::all(&carbon::semibold(1.0).family);
    let Some(letters) = lettering::letters(text, &faces) else {
        return (ColorImage::default(), Rect::NOTHING);
    };
    let (scale, angle) = diagonal(size, letters.size * TRIAL);
    letters.draw(TRIAL * scale, angle, size / 2.0, size)
}

// --- the image -------------------------------------------------------------------------------

/// The image over the application: read on a thread of its own, once another is named.
#[derive(Default)]
pub struct Picture {
    path: String,
    state: State,
}

#[derive(Default)]
enum State {
    #[default]
    Reading,
    /// Read, and not painted yet.
    Read(ColorImage),
    Shown(TextureHandle),
    Failed(String),
}

/// The longer side of an image, in pixels, beyond which it is made smaller.
const IMAGE_MOST: u32 = 2048;

impl Picture {
    /// Have the image at `path`.
    fn want(&mut self, jobs: &Jobs, path: &str) {
        if self.path == path {
            return;
        }
        self.path = path.to_owned();
        self.state = State::Reading;
        let path = path.to_owned();
        jobs.spawn(move |send| {
            let result = crate::files::surely(|| read_image(Path::new(&path)));
            send(Msg::Watermark { path: path.clone(), result });
        });
    }

    /// What a thread read; why it could not, if it is still wanted.
    pub fn read(&mut self, path: &str, result: Result<ColorImage, String>) -> Option<String> {
        if self.path != path {
            return None;
        }
        let failure = result.as_ref().err().cloned();
        self.state = result.map_or_else(State::Failed, State::Read);
        failure
    }

    /// The image, once it is read.
    fn texture(&mut self, ctx: &Context) -> Option<&TextureHandle> {
        if let State::Read(image) = &mut self.state {
            let image = std::mem::take(image);
            let options = egui::TextureOptions::LINEAR;
            self.state = State::Shown(ctx.load_texture("watermark", image, options));
        }
        match &self.state {
            State::Shown(texture) => Some(texture),
            _ => None,
        }
    }

    /// Why the image at `path` is not there.
    fn failure(&self, path: &str) -> Option<&str> {
        match &self.state {
            State::Failed(why) if self.path == path => Some(why),
            _ => None,
        }
    }
}

/// How large the file of an image may be.
const FILE_MOST: u64 = 256 << 20;

/// An image file as pixels, one that is larger than needed made smaller.
fn read_image(path: &Path) -> Result<ColorImage, String> {
    let bytes = crate::files::read_whole(path, FILE_MOST).map_err(|e| e.to_string())?;
    let svg = path.extension().is_some_and(|x| x.eq_ignore_ascii_case("svg"));
    if svg {
        read_svg(&bytes)
    } else {
        read_pixels(&bytes)
    }
}

fn read_svg(bytes: &[u8]) -> Result<ColorImage, String> {
    use resvg::{tiny_skia, usvg};
    let options = usvg::Options::default();
    let tree = usvg::Tree::from_data(bytes, &options, &usvg::Resolvers::default())
        .map_err(text::quoted)?;
    // It is drawn without fonts, and a logo without its name is worse than none.
    if bytes.windows(5).any(|w| w == b"<text") {
        return Err(tr!("options-svg-text").to_owned());
    }
    let size = tree.size();
    let scale = IMAGE_MOST as f32 / size.width().max(size.height());
    let pixels = |side: f32| (side * scale).round().clamp(1.0, IMAGE_MOST as f32) as u32;
    let (w, h) = (pixels(size.width()), pixels(size.height()));
    let mut map = tiny_skia::Pixmap::new(w, h).ok_or(tr!("options-svg-size"))?;
    let scale = tiny_skia::Transform::from_scale(scale, scale);
    resvg::render(&tree, scale, &mut map.as_mut());
    Ok(ColorImage::from_rgba_premultiplied([w as usize, h as usize], map.data()))
}

fn read_pixels(bytes: &[u8]) -> Result<ColorImage, String> {
    let image = image::load_from_memory(bytes).map_err(text::quoted)?;
    let image = if image.width().max(image.height()) > IMAGE_MOST {
        image.resize(IMAGE_MOST, IMAGE_MOST, image::imageops::FilterType::Triangle)
    } else {
        image
    };
    let image = image.into_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    Ok(ColorImage::from_rgba_unmultiplied(size, image.as_raw()))
}

// --- the painting ----------------------------------------------------------------------------

/// How much of the window the text and the image take at the most.
const TEXT_PART: f32 = 0.9;
const IMAGE_PART: f32 = 0.7;

/// Paint it over the whole window, if it is on.
pub fn paint(
    ctx: &Context,
    mark: &Watermark,
    picture: &mut Picture,
    letters: &mut (Letters, Tile),
    jobs: &Jobs,
) {
    // As large as the window, it is not kept for nothing.
    if !mark.enabled || mark.kind != Kind::Text {
        letters.0 = Letters::default();
    }
    if !mark.enabled || mark.kind != Kind::Repeated {
        letters.1 = Tile::default();
    }
    if !mark.enabled {
        return;
    }
    let window = ctx.content_rect();
    // Over menus and tooltips too. A layer with no area in it is under no pointer.
    let p = ctx.layer_painter(LayerId::new(Order::Debug, Id::unique("watermark")));
    let dark = ctx.global_style().visuals.dark_mode;
    if mark.lines {
        let ink = carbon::tokens(dark).text_primary.gamma_multiply(part(mark.lines_opacity));
        p.add(lines(window, mark.direction, mark.spacing(), ctx.pixels_per_point(), ink));
    }
    let ink = mark.ink.colour(dark).gamma_multiply(part(mark.opacity));
    match mark.kind {
        Kind::Text => letters.0.paint(&p, window, mark.text.trim(), ink),
        Kind::Repeated => {
            letters.1.paint(&p, window, mark.text.trim(), mark.font_size(), ink);
        }
        Kind::Image => {
            let Some(path) = mark.wants_image() else { return };
            picture.want(jobs, path);
            if let Some(texture) = picture.texture(ctx) {
                let rect = fitted(window, texture.resolution_vec2());
                let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
                p.image(
                    texture.id(),
                    rect,
                    whole,
                    Color32::WHITE.gamma_multiply(part(mark.opacity)),
                );
            }
        }
    }
}

/// The image of a watermark, if it is one: read here and now, or why it cannot be.
pub fn image_of(mark: &Watermark) -> Result<Option<ColorImage>, String> {
    if mark.kind != Kind::Image {
        return Ok(None);
    }
    let path = mark.image.trim();
    let read = if path.is_empty() {
        Err(tr!("options-no-image").to_owned())
    } else {
        read_image(Path::new(path))
    };
    read.map(Some).map_err(|why| tr!("options-watermark-unread", path = path, why = why))
}

/// Put it over all of a picture, as it is over the whole window, whether it is switched on or
/// not. `image` is what [`image_of`] read, and `pixel` how many pixels of the picture are one of
/// the screen it looks as on: a line is a pixel wide there.
pub fn onto(
    sheet: &mut Sheet,
    mark: &Watermark,
    image: Option<ColorImage>,
    dark: bool,
    pixel: f32,
    fonts: &mut Fonts,
) {
    let of = |colour: Color32, percent: u8| Shade { alpha: part(percent), ..colour.into() };
    let whole = sheet.rect();
    if mark.lines {
        let ink = of(carbon::tokens(dark).text_primary, mark.lines_opacity);
        let wide = pixel.round().max(1.0) / sheet.scale;
        let (spacing, ppp) = (mark.spacing(), sheet.scale);
        // All of them in one: where two meet neither is seen through the other.
        let mut path = PathBuilder::new();
        let mut line = |a: Pos2, b: Pos2| {
            path.move_to(a.x, a.y);
            path.line_to(b.x, b.y);
        };
        let middle = |r: Rangef| r.min + wide / 2.0;
        match mark.direction {
            Direction::Vertical => bars(whole.x_range(), spacing, ppp)
                .map(middle)
                .for_each(|x| line(pos2(x, whole.top()), pos2(x, whole.bottom()))),
            Direction::Horizontal => bars(whole.y_range(), spacing, ppp)
                .map(middle)
                .for_each(|y| line(pos2(whole.left(), y), pos2(whole.right(), y))),
            Direction::Rising | Direction::Falling => {
                diagonals(whole, mark.direction == Direction::Rising, spacing, ppp)
                    .for_each(|[a, b]| line(a, b));
            }
        }
        if let Some(path) = path.finish() {
            sheet.push(What::Line(path, wide, ink.into()), None);
        }
    }
    match (mark.kind, image) {
        (Kind::Text, _) => {
            let family = carbon::semibold(1.0).family;
            let Some(letters) = fonts.letters(mark.text.trim(), &family) else { return };
            let (scale, angle) = diagonal(whole.size(), letters.size * TRIAL);
            let centre = whole.center().to_vec2();
            if let Some(path) = letters.across(TRIAL * scale, angle, centre) {
                sheet.push(What::Fill(path, of(mark.ink.colour(dark), mark.opacity).into()), None);
            }
        }
        (Kind::Repeated, _) => {
            let family = carbon::semibold(1.0).family;
            let Some(letters) = fonts.letters(mark.text.trim(), &family) else { return };
            let points = mark.font_size();
            // All of them in one, as the lines are.
            let mut path = PathBuilder::new();
            for middle in repeated(whole, letters.size * points, points) {
                if let Some(one) = letters.across(points, SLANT, middle.to_vec2()) {
                    path.push_path(&one);
                }
            }
            if let Some(path) = path.finish() {
                sheet.push(What::Fill(path, of(mark.ink.colour(dark), mark.opacity).into()), None);
            }
        }
        (Kind::Image, Some(image)) => {
            let [w, h] = image.resolution().map(|side| side as f32);
            let rect = fitted(whole, vec2(w, h));
            sheet.push(What::Image(rect, image.into(), part(mark.opacity)), None);
        }
        (Kind::Image, None) => {}
    }
}

/// Lines a pixel wide, `spacing` apart whichever way they run, over the whole window.
fn lines(window: Rect, direction: Direction, spacing: f32, ppp: f32, ink: Color32) -> Shape {
    match direction {
        Direction::Vertical => {
            let bars = bars(window.x_range(), spacing, ppp);
            mesh(bars.map(|x| Rect::from_x_y_ranges(x, window.y_range())), ink)
        }
        Direction::Horizontal => {
            let bars = bars(window.y_range(), spacing, ppp);
            mesh(bars.map(|y| Rect::from_x_y_ranges(window.x_range(), y)), ink)
        }
        Direction::Rising | Direction::Falling => {
            let ends = diagonals(window, direction == Direction::Rising, spacing, ppp);
            let stroke = Stroke::new(1.0 / ppp, ink);
            Shape::Vec(ends.map(|ends| Shape::line_segment(ends, stroke)).collect())
        }
    }
}

/// Rectangles as one mesh: there can be a thousand of them.
fn mesh(rects: impl Iterator<Item = Rect>, ink: Color32) -> Shape {
    let mut mesh = Mesh::default();
    rects.for_each(|rect| mesh.add_colored_rect(rect, ink));
    Shape::mesh(mesh)
}

/// Where the lines across `range` are: on whole pixels, so that each is as wide and as strong
/// as the others.
fn bars(range: Rangef, spacing: f32, ppp: f32) -> impl Iterator<Item = Rangef> {
    let step = (spacing * ppp).round().max(2.0);
    let first = (range.min * ppp).round() + (step / 2.0).floor();
    let count = ((range.max * ppp - first) / step).ceil().max(0.0) as usize;
    (0..count).map(move |i| {
        let at = first + i as f32 * step;
        Rangef::new(at / ppp, (at + 1.0) / ppp)
    })
}

/// The ends of the lines at 45 degrees, `rising` to the right or falling, each from the top of
/// the window to its bottom: those at its sides reach beyond it.
fn diagonals(
    window: Rect,
    rising: bool,
    spacing: f32,
    ppp: f32,
) -> impl Iterator<Item = [Pos2; 2]> {
    // Along the top they are further apart than they are across. A whole number of pixels, so
    // that all of them are smoothed alike.
    let step = (spacing * std::f32::consts::SQRT_2 * ppp).round().max(2.0) / ppp;
    let height = window.height();
    let count = ((window.width() + height) / step).ceil() as usize;
    let (left, over) =
        if rising { (window.left(), -height) } else { (window.left() - height, height) };
    (0..=count).map(move |i| {
        let x = left + i as f32 * step;
        [pos2(x, window.top()), pos2(x + over, window.bottom())]
    })
}

/// How a text of `size` is laid along the diagonal of `window`: what it is scaled by to fit,
/// and its angle, up to the right.
fn diagonal(window: Vec2, size: Vec2) -> (f32, f32) {
    let angle = window.y.atan2(window.x);
    let (sin, cos) = angle.sin_cos();
    // The upright box around the turned text fits the window.
    let wide = window.x / (size.x * cos + size.y * sin).max(1.0);
    let tall = window.y / (size.x * sin + size.y * cos).max(1.0);
    (TEXT_PART * wide.min(tall), -angle)
}

/// Where an image of `size` goes: in the middle, as large as it may be, in its own shape.
fn fitted(window: Rect, size: Vec2) -> Rect {
    let scale = (window.width() / size.x.max(1.0)).min(window.height() / size.y.max(1.0));
    Rect::from_center_size(window.center(), size * scale * IMAGE_PART)
}

// --- the dialog ------------------------------------------------------------------------------

/// Where the dialog drew its widgets last frame, for the self-test.
#[derive(Clone, Copy, Debug)]
pub struct Geom {
    pub rect: Rect,
    pub enabled: Rect,
    /// A text, a repeated one, and an image.
    pub kinds: [Rect; 3],
    /// The text, or the path of the image.
    pub field: Rect,
    /// How large the text is, if it is repeated.
    pub font_size: Rect,
    pub inks: [Rect; Ink::ALL.len()],
    pub opacity: Rect,
    pub lines: Rect,
    pub directions: [Rect; Direction::ALL.len()],
    pub density: Rect,
    pub lines_opacity: Rect,
    pub discard: Rect,
    pub apply: Rect,
}

impl Default for Geom {
    fn default() -> Geom {
        let none = Rect::NOTHING;
        Geom {
            rect: none,
            enabled: none,
            kinds: [none; 3],
            field: none,
            font_size: none,
            inks: [none; Ink::ALL.len()],
            opacity: none,
            lines: none,
            directions: [none; Direction::ALL.len()],
            density: none,
            lines_opacity: none,
            discard: none,
            apply: none,
        }
    }
}

/// What the dialog was closed with, or what it wants done while it stays open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Apply,
    Discard,
    /// An image is to be picked in the system's dialog.
    Choose,
}

const MODAL_W: f32 = 480.0;
/// The field of the font size.
const SIZE_W: f32 = 120.0;
/// The button beside the field of the image.
const CHOOSE_W: f32 = 120.0;
/// A colour to pick, and what is between two.
const SWATCH: f32 = 32.0;
const SWATCH_GAP: f32 = 8.0;

/// Options ▸ Watermarking: a dialog over everything else. What is picked in `draft` is seen at
/// once, over the dialog too; Apply keeps it, and Discard, or Escape, has it as it was.
pub fn window(
    ctx: &Context,
    draft: &mut Watermark,
    picture: &Picture,
    geom: &mut Geom,
) -> Option<Answer> {
    let mut answer = None;
    let modal = carbon::modal(ctx, "watermarking", MODAL_W, |ui| {
        carbon::modal_body(ui, tr!("chrome-watermark"), |ui| {
            let enabled = carbon::checkbox(ui, &mut draft.enabled, tr!("options-watermark-show"));
            geom.enabled = enabled.rect;
            enabled.hint(tr!("options-watermark-show.hint"));
            ui.add_space(4.0);

            ui.label(carbon::key(ui, tr!("export-watermark")));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                let kinds = [
                    (Kind::Text, tr!("options-text")),
                    (Kind::Repeated, tr!("options-text-repeated")),
                    (Kind::Image, tr!("options-image")),
                ];
                geom.kinds = kinds
                    .map(|(kind, name)| carbon::radio_value(ui, &mut draft.kind, kind, name).rect);
            });
            let width = ui.available_width();
            match draft.kind {
                Kind::Text | Kind::Repeated => {
                    let hint = "CONFIDENTIAL";
                    let size = vec2(width, 32.0);
                    let field =
                        carbon::text_field(ui, &mut draft.text, "watermark text", hint, size);
                    geom.field = field.rect;
                    if draft.kind == Kind::Repeated {
                        ui.add_space(4.0);
                        ui.label(carbon::key(ui, tr!("options-font-size")));
                        let value = carbon::number(&mut draft.font_size).range(FONT_SIZES);
                        let value = value.speed(0.2).suffix(" pt").update_while_editing(false);
                        geom.font_size = carbon::number_field(ui, vec2(SIZE_W, 32.0), value).rect;
                    }
                }
                Kind::Image => {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 1.0;
                        let size = vec2(width - CHOOSE_W - 1.0, 32.0);
                        let hint = tr!("options-image-hint");
                        let field =
                            carbon::text_field(ui, &mut draft.image, "watermark image", hint, size);
                        geom.field = field.rect;
                        if ui.add(Button::secondary(tr!("post-choose")).width(CHOOSE_W)).clicked() {
                            answer = Some(Answer::Choose);
                        }
                    });
                    if let Some(why) = draft.wants_image().and_then(|path| picture.failure(path)) {
                        carbon::notification(ui, Severity::Error, |ui| {
                            ui.add(egui::Label::new(tr!("options-image-unread", why = why)).wrap())
                        });
                    }
                }
            }
            ui.add_space(4.0);

            ui.label(carbon::key(ui, tr!("options-color")));
            let text = draft.kind != Kind::Image;
            ui.add_enabled_ui(text, |ui| geom.inks = swatches(ui, &mut draft.ink));
            ui.add_space(4.0);
            geom.opacity = percent(ui, tr!("options-opacity"), &mut draft.opacity, true);

            ui.add_space(8.0);
            let lines = carbon::checkbox(ui, &mut draft.lines, tr!("options-lines"));
            geom.lines = lines.rect;
            lines.hint(tr!("options-pattern.hint"));
            ui.add_enabled_ui(draft.lines, |ui| {
                let all = Direction::ALL.map(|d| (d, d.icon(), d.label()));
                geom.directions = carbon::icon_switcher(ui, &mut draft.direction, all);
            });
            geom.density = percent(ui, tr!("options-density"), &mut draft.density, draft.lines);
            geom.lines_opacity =
                percent(ui, tr!("options-lines-opacity"), &mut draft.lines_opacity, draft.lines);
        });
        let [discard, apply] =
            carbon::modal_buttons(ui, MODAL_W, tr!("common-discard"), tr!("common-apply"));
        if discard.clicked() {
            answer = Some(Answer::Discard);
        }
        if apply.clicked() {
            answer = Some(Answer::Apply);
        }
        (geom.discard, geom.apply) = (discard.rect, apply.rect);
    });
    if answer.is_none() && carbon::left(&modal) {
        answer = Some(Answer::Discard);
    }
    geom.rect = modal.response.rect;
    answer
}

/// The colours there are, the one that is picked in a frame, as a selected tile of Carbon's.
fn swatches(ui: &mut Ui, ink: &mut Ink) -> [Rect; Ink::ALL.len()] {
    let t = carbon::of(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = SWATCH_GAP;
        Ink::ALL.map(|one| {
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(SWATCH), Sense::click());
            let enabled = ui.is_enabled();
            let colour = one.colour(t.dark);
            let colour = if enabled { colour } else { colour.gamma_multiply(0.3) };
            let p = ui.painter();
            if enabled && *ink == one {
                p.rect_filled(rect.shrink(5.0), 0.0, colour);
                p.rect_stroke(rect, 0.0, Stroke::new(2.0, t.icon_primary), StrokeKind::Inside);
            } else if enabled && (response.hovered() || response.has_focus()) {
                let edge = if response.has_focus() { t.focus } else { t.border_strong_01 };
                p.rect_filled(rect.shrink(5.0), 0.0, colour);
                p.rect_stroke(rect, 0.0, Stroke::new(1.0, edge), StrokeKind::Inside);
            } else {
                p.rect_filled(rect.shrink(3.0), 0.0, colour);
            }
            if response.clicked() {
                *ink = one;
            }
            let picked = *ink == one;
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::RadioButton, enabled, picked, one.label())
            });
            response.hint(one.label()).hint_disabled(tr!("options-ink.disabled"));
            rect
        })
    })
    .inner
}

/// A share in percent under its name: a slider, and the number beside it. Where the slider is.
fn percent(ui: &mut Ui, name: &str, value: &mut u8, enabled: bool) -> Rect {
    ui.add_enabled_ui(enabled, |ui| {
        let size = [ui.available_width(), 24.0];
        carbon::percent(ui, name, value, 1..=100, size).rect
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_is_drawn_across_the_window_a_pixel_for_a_pixel() {
        for size in [vec2(1500.0, 900.0), vec2(500.0, 1600.0)] {
            for text in ["CONFIDENTIAL", "i", "Draft — do not share"] {
                let (image, part) = letters_across(text, size);
                assert_eq!(image.resolution(), [part.width() as usize, part.height() as usize]);
                assert!(Rect::from_min_size(Pos2::ZERO, size).contains_rect(part), "{part:?}");
                // Its capitals are in the middle: letters that hang below them are beside it.
                assert!((part.center() - size / 2.0).to_vec2().length() < 0.1 * size.length());
            }
        }
    }

    #[test]
    fn a_repeated_text_is_all_over_the_window_and_never_on_itself() {
        for size in [vec2(1500.0, 900.0), vec2(500.0, 1600.0), vec2(3840.0, 2160.0)] {
            let window = Rect::from_min_size(pos2(10.0, 20.0), size);
            for text in ["CONFIDENTIAL", "i", "Draft — do not share this with anybody at all"] {
                for points in [8.0, 24.0, 96.0] {
                    let (image, around, large) =
                        letters_once(text, points, 1.0, 16_384.0).expect("letters");
                    let pixels =
                        [around.width().round() as usize, around.height().round() as usize];
                    assert_eq!(image.resolution(), pixels, "a pixel for a pixel");
                    let all = repeated(window, large, points);
                    assert!(all.len() < 40_000, "{text}, {points}: {}", all.len());
                    // Along the rows and across them: whole steps, so that none is on another.
                    let turn = Rot2::from_angle(SLANT).inverse();
                    let seen: Vec<Vec2> =
                        all.iter().map(|at| turn * (*at - window.center())).collect();
                    assert!(seen.iter().any(|at| at.length() < 0.1), "one is in the middle");
                    for (i, a) in seen.iter().enumerate().take(200) {
                        for b in &seen[i + 1..] {
                            let off = (*a - *b).abs();
                            assert!(
                                off.x > large.x || off.y > large.y,
                                "{text}, {points}: {off:?}"
                            );
                        }
                    }
                    // Wherever one looks there is one within a step or so.
                    let reach = vec2(large.x + APART.x * points, 2.0 * APART.y * points);
                    for i in 0..=20 {
                        for k in 0..=20 {
                            let part = vec2(i as f32, k as f32) / 20.0;
                            let at = turn * (window.min + size * part - window.center());
                            let near = |s: &Vec2| {
                                let off = (*s - at).abs();
                                off.x <= reach.x / 2.0 + 1.0 && off.y <= reach.y / 2.0 + 1.0
                            };
                            assert!(seen.iter().any(near), "{text}, {points}: none by {part:?}");
                        }
                    }
                }
            }
        }
        // A texture has a largest size: what is larger is drawn with fewer pixels.
        let long = "a very long text indeed ".repeat(20);
        let (image, around, _) = letters_once(&long, 96.0, 2.0, 2048.0).unwrap();
        assert!(image.resolution().iter().all(|side| *side <= 2048));
        assert!(around.width() > 2048.0);
        assert!(letters_once("", 24.0, 1.0, 2048.0).is_none());
    }

    #[test]
    fn a_watermark_from_before_is_read_as_it_was() {
        let was = r#"{"enabled":true,"kind":"Text","text":"ACME","ink":"Blue","opacity":40}"#;
        let is: Watermark = serde_json::from_str(was).unwrap();
        let want = Watermark {
            enabled: true,
            text: "ACME".into(),
            ink: Ink::Blue,
            opacity: 40,
            ..Watermark::default()
        };
        assert_eq!(is, want);
        assert_eq!(is.font_size, 24);
        let now = Watermark { kind: Kind::Repeated, font_size: 200, ..is };
        let back: Watermark = serde_json::from_str(&serde_json::to_string(&now).unwrap()).unwrap();
        assert_eq!(back, now);
        assert_eq!(back.font_size(), 96.0, "no larger than it can be set");
    }

    #[test]
    fn it_is_off_until_it_is_switched_on_and_ready_then() {
        let w = Watermark::default();
        assert!(!w.enabled && w.lines && w.density > 50);
        assert_eq!(w.direction, Direction::Vertical);
        assert_eq!((w.kind, w.text.as_str(), w.ink), (Kind::Text, "CONFIDENTIAL", Ink::Red));
        assert_eq!(w.wants_image(), None);
        let image = Watermark { kind: Kind::Image, image: " a.png ".into(), ..w.clone() };
        assert_eq!(image.wants_image(), None, "nothing is read for one that is off");
        assert_eq!(Watermark { enabled: true, ..image }.wants_image(), Some("a.png"));
    }

    #[test]
    fn denser_lines_are_closer() {
        let at = |density| Watermark { density, ..Watermark::default() }.spacing();
        assert!((at(0) - SPACING[0]).abs() < 1e-3 && (at(100) - SPACING[1]).abs() < 1e-3);
        assert!((1..=100).all(|d| at(d) < at(d - 1)));
        assert_eq!(at(255), at(100));
    }

    #[test]
    fn the_lines_are_a_pixel_wide_and_on_whole_pixels() {
        for ppp in [1.0, 1.25, 2.0] {
            let all: Vec<Rangef> = bars(Rangef::new(0.0, 100.0), 8.0, ppp).collect();
            assert!((all.len() as f32 - 100.0 / 8.0).abs() <= 1.0, "{}", all.len());
            for line in all {
                let left = line.min * ppp;
                assert!((left - left.round()).abs() < 1e-3);
                assert!((line.span() * ppp - 1.0).abs() < 1e-3 && line.max <= 100.0);
            }
        }
    }

    #[test]
    fn diagonal_lines_are_as_far_apart_and_cover_the_window() {
        let window = Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 120.0));
        for (rising, ppp) in [(true, 1.0), (false, 1.0), (true, 1.5), (false, 2.0)] {
            let all: Vec<[Pos2; 2]> = diagonals(window, rising, 10.0, ppp).collect();
            for [top, bottom] in &all {
                let down = *bottom - *top;
                assert_eq!((down.x.abs(), down.y), (120.0, 120.0), "at 45 degrees");
                assert_eq!(down.x < 0.0, rising);
            }
            let apart = (all[1][0].x - all[0][0].x) / std::f32::consts::SQRT_2;
            assert!((apart - 10.0).abs() < 0.5, "{apart}");
            // No corner is further from a line than the lines are from one another.
            for corner in
                [window.left_top(), window.right_top(), window.left_bottom(), window.right_bottom()]
            {
                let across = |[top, bottom]: &[Pos2; 2]| {
                    let x = top.x + (corner.y - top.y) * (bottom.x - top.x) / (bottom.y - top.y);
                    (corner.x - x).abs()
                };
                let nearest = all.iter().map(across).fold(f32::MAX, f32::min);
                assert!(nearest <= 10.5 * std::f32::consts::SQRT_2, "{corner:?}: {nearest}");
            }
        }
    }

    #[test]
    fn the_text_fits_the_window_on_its_diagonal() {
        for window in [vec2(1500.0, 900.0), vec2(500.0, 1600.0), vec2(800.0, 800.0)] {
            for size in [vec2(780.0, 130.0), vec2(40.0, 130.0), vec2(9000.0, 130.0)] {
                let (scale, angle) = diagonal(window, size);
                let corners = [vec2(0.0, 0.0), vec2(size.x, 0.0), vec2(0.0, size.y), size]
                    .map(|c| Rot2::from_angle(angle) * (c * scale));
                let span = |of: fn(&Vec2) -> f32| {
                    let v = corners.iter().map(of);
                    v.clone().fold(f32::MIN, f32::max) - v.fold(f32::MAX, f32::min)
                };
                let (w, h) = (span(|c| c.x) / window.x, span(|c| c.y) / window.y);
                assert!(angle < 0.0, "up to the right");
                assert!(w <= TEXT_PART + 1e-3 && h <= TEXT_PART + 1e-3, "{w} {h}");
                assert!(w.max(h) > TEXT_PART - 1e-3, "as large as it may be: {w} {h}");
            }
        }
    }

    #[test]
    fn images_are_read_and_made_small_enough() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10">
            <rect width="10" height="10" fill="red"/></svg>"#;
        let image = read_svg(svg).unwrap();
        assert_eq!(image.resolution(), [IMAGE_MOST as usize, IMAGE_MOST as usize / 2]);
        assert_eq!(image.pixels()[0], Color32::from_rgb(255, 0, 0));
        assert_eq!(image.pixels().last(), Some(&Color32::TRANSPARENT));
        assert!(read_svg(b"<svg").is_err());
        let text = br#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10">
            <text>ACME</text></svg>"#;
        assert!(read_svg(text).is_err_and(|why| why.contains("paths")));
        // The logo has a picture in it, its ground.
        let logo = read_svg(include_bytes!("../../../packaging/multi-viewer.svg")).unwrap();
        let (w, n) = (logo.resolution()[0], logo.pixels().len());
        assert_ne!(logo.pixels()[n / 2 + w / 8], Color32::TRANSPARENT);

        let mut bytes = std::io::Cursor::new(Vec::new());
        let png = image::RgbaImage::from_pixel(3000, 30, image::Rgba([0, 0, 255, 128]));
        png.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        let image = read_pixels(bytes.get_ref()).unwrap();
        assert_eq!(image.resolution(), [2048, 20]);
        assert_eq!(image.pixels()[0], Color32::from_rgba_unmultiplied(0, 0, 255, 128));
        let mut bytes = std::io::Cursor::new(Vec::new());
        let jpeg = image::RgbImage::from_pixel(8, 8, image::Rgb([255, 255, 255]));
        jpeg.write_to(&mut bytes, image::ImageFormat::Jpeg).unwrap();
        assert_eq!(read_pixels(bytes.get_ref()).unwrap().resolution(), [8, 8]);
        assert!(read_pixels(b"no image").is_err());
        assert!(read_image(Path::new("/there/is/none.png")).is_err());
    }

    #[test]
    fn an_image_keeps_its_shape_in_the_middle() {
        let window = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 500.0));
        let rect = fitted(window, vec2(100.0, 100.0));
        assert_eq!((rect.center(), rect.size()), (window.center(), vec2(350.0, 350.0)));
        let rect = fitted(window, vec2(4000.0, 100.0));
        assert!((rect.width() - 700.0).abs() < 1e-3 && (rect.height() - 17.5).abs() < 1e-3);
    }
}
