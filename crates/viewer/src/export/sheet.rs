//! A picture as a list of shapes, and what is written of it: an SVG, a PDF ([`super::pdf`]), and
//! from the SVG the pixels of a PNG, a JPEG and of what is put on the clipboard.
//!
//! What is on a sheet is painted with egui's own painter, as everything in the window is, and
//! taken from there: so a plot looks on it as it does in the window. But it is kept as shapes.
//! Lines are lines, and a text is the outlines of its letters, which look the same wherever the
//! file is opened, whether the fonts are there or not.
//!
//! A sheet is laid out in units, which are the points of the window: a text 12 high there is 12
//! high here. How many pixels one of them has makes the picture larger, and nothing else.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;

use egui::epaint::{ClippedShape, ColorMode, PathShape, PathStroke, RectShape, TextShape};
use egui::text::LayoutSection;
use egui::{
    pos2, vec2, Color32, ColorImage, CornerRadius, FontFamily, Pos2, Rangef, Rect, Shape,
    StrokeKind, TextureId, Vec2,
};
use resvg::tiny_skia::{self, Path, PathBuilder, PathSegment, Pixmap, Transform};
use resvg::usvg;

use crate::{carbon, lettering};

/// A colour, and how much of it there is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ink {
    pub rgb: [u8; 3],
    pub alpha: f32,
}

impl From<Color32> for Ink {
    fn from(c: Color32) -> Ink {
        let [r, g, b, a] = c.to_srgba_unmultiplied();
        Ink { rgb: [r, g, b], alpha: f32::from(a) / 255.0 }
    }
}

/// What something is drawn in: one colour, or one for every height.
#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    One(Ink),
    ByHeight(Arc<Heights>),
}

/// Colours from one height of the sheet to another, as far from one another, each going over into
/// the next.
#[derive(Clone, Debug, PartialEq)]
pub struct Heights {
    pub top: f32,
    pub bottom: f32,
    pub colours: Vec<[u8; 3]>,
}

impl Heights {
    /// So many that nobody sees that what is between two of them is made up.
    const SO_MANY: usize = 257;

    fn of(rect: Rect, colour: impl Fn(Pos2) -> Color32) -> Heights {
        let at = |i: usize| i as f32 / (Self::SO_MANY - 1) as f32;
        let y = |i: usize| rect.top() + rect.height() * at(i);
        let colours = (0..Self::SO_MANY).map(|i| colour(pos2(rect.center().x, y(i))));
        let colours = colours.map(|c| [c.r(), c.g(), c.b()]).collect();
        Heights { top: rect.top(), bottom: rect.bottom(), colours }
    }
}

impl From<Ink> for Paint {
    fn from(ink: Ink) -> Paint {
        Paint::One(ink)
    }
}

impl From<Color32> for Paint {
    fn from(c: Color32) -> Paint {
        Paint::One(c.into())
    }
}

impl Paint {
    fn is_clear(&self) -> bool {
        matches!(self, Paint::One(ink) if ink.alpha <= 0.0)
    }
}

/// What is drawn.
#[derive(Clone, Debug)]
pub enum What {
    Fill(Path, Paint),
    Line(Path, f32, Paint),
    /// An image over a rectangle, and how much of it there is.
    Image(Rect, Arc<ColorImage>, f32),
}

/// What is drawn, and the part of the sheet it is seen in.
#[derive(Clone, Debug)]
pub struct Drawn {
    pub what: What,
    pub clip: Option<Rect>,
}

/// How large a file says its picture is: as many pixels as it has, or on paper.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Extent {
    #[default]
    Pixels,
    /// That many pixels an inch.
    Dpi(f32),
}

#[derive(Clone, Debug)]
pub struct Sheet {
    /// How large the picture is in pixels, and how many of them are one of its units.
    pub pixels: [u32; 2],
    pub scale: f32,
    pub extent: Extent,
    /// What it is called, for who cannot see it.
    pub title: String,
    /// What is behind it, if anything.
    pub ground: Option<Color32>,
    pub drawn: Vec<Drawn>,
    /// The images that are painted on it, by the number that a shape has for its texture.
    images: Vec<Arc<ColorImage>>,
}

/// The fonts a sheet's letters are taken from, kept from one sheet to the next.
#[derive(Default)]
pub struct Fonts(HashMap<FontFamily, Vec<Arc<dyn AsRef<[u8]> + Send + Sync>>>);

impl Fonts {
    pub fn letters(&mut self, text: &str, family: &FontFamily) -> Option<lettering::Lettering> {
        let faces = self.0.entry(family.clone()).or_insert_with(|| carbon::faces(family));
        let faces: Vec<&[u8]> = faces.iter().map(|f| (**f).as_ref()).collect();
        lettering::letters(text, &faces)
    }
}

impl Sheet {
    pub fn new(pixels: [u32; 2], scale: f32, extent: Extent) -> Sheet {
        let (title, drawn, images) = (String::new(), Vec::new(), Vec::new());
        Sheet { pixels, scale, extent, title, ground: None, drawn, images }
    }

    /// All of it, in its units.
    pub fn rect(&self) -> Rect {
        Rect::from_min_size(Pos2::ZERO, Vec2::from(self.pixels.map(|p| p as f32)) / self.scale)
    }

    /// The nearest place between two pixels.
    fn between(&self, v: f32) -> f32 {
        (v * self.scale).round() / self.scale
    }

    /// A line upright or level at `at`, `width` wide, as whole pixels: where its middle is, and
    /// how wide it is. Otherwise it would be a grey one of twice the width.
    pub fn crisp(&self, at: f32, width: f32) -> (f32, f32) {
        let pixels = (width * self.scale).round().max(1.0);
        let at = at * self.scale;
        let middle = if pixels % 2.0 == 1.0 { at.floor() + 0.5 } else { at.round() };
        (middle / self.scale, pixels / self.scale)
    }

    /// Put something on it, seen inside `clip` only.
    pub fn push(&mut self, what: What, clip: Option<Rect>) {
        let nothing = match &what {
            What::Fill(_, paint) => paint.is_clear(),
            What::Line(_, width, paint) => paint.is_clear() || *width <= 0.0,
            What::Image(rect, _, alpha) => *alpha <= 0.0 || !rect.is_positive(),
        };
        if nothing {
            return;
        }
        let reach = match &what {
            What::Fill(path, _) => of_skia(path.bounds()),
            What::Line(path, width, _) => of_skia(path.bounds()).expand(*width),
            What::Image(rect, ..) => *rect,
        };
        // What is all inside of it needs no clip, nor does the sheet's own edge cut anything.
        let clip = clip.filter(|c| !c.contains_rect(reach.intersect(self.rect())));
        self.drawn.push(Drawn { what, clip });
    }

    /// An image of a scene that begins at `min` as a shape, to be painted where it is among the
    /// others: there is no texture of it, but the sheet knows it when it takes what was painted.
    pub fn image(&mut self, image: &plotcore::Image, min: Pos2) -> Shape {
        let at = &image.rect;
        let [x, y, w, h] = [at.x, at.y, at.width, at.height].map(|v| v as f32);
        let texture = TextureId::User(self.images.len() as u64);
        let size = [image.width, image.height];
        self.images.push(Arc::new(ColorImage::from_rgba_premultiplied(size, &image.rgba)));
        let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        let rect = Rect::from_min_size(min + vec2(x, y), vec2(w, h));
        Shape::image(texture, rect, whole, Color32::WHITE)
    }

    /// Take what was painted.
    pub fn take(&mut self, shapes: Vec<ClippedShape>, fonts: &mut Fonts) {
        for (i, ClippedShape { clip_rect, shape, .. }) in shapes.iter().enumerate() {
            let next = shapes.get(i + 1).filter(|next| next.clip_rect == *clip_rect);
            let longer = next.and_then(|next| self.under_next(shape, &next.shape));
            self.shape(longer.as_ref().unwrap_or(shape), *clip_rect, fonts);
        }
    }

    fn fill(&mut self, path: Option<Path>, paint: impl Into<Paint>, clip: Rect) {
        if let Some(path) = path {
            self.push(What::Fill(path, paint.into()), Some(clip));
        }
    }

    fn line(&mut self, path: Option<Path>, width: f32, paint: impl Into<Paint>, clip: Rect) {
        if let Some(path) = path {
            self.push(What::Line(path, width, paint.into()), Some(clip));
        }
    }

    /// What a stroke is drawn in. One that says the colour of a place says it by its height: as
    /// the line of a plot does that is in the colours of its values.
    fn paint_of(&self, stroke: &PathStroke, clip: Rect) -> Paint {
        match &stroke.color {
            ColorMode::Solid(colour) => (*colour).into(),
            ColorMode::UV(of) => {
                let seen = clip.intersect(self.rect());
                Paint::ByHeight(Arc::new(Heights::of(seen, |at| of(seen, at))))
            }
        }
    }

    fn shape(&mut self, shape: &Shape, clip: Rect, fonts: &mut Fonts) {
        match shape {
            // The bars of a line are one thing, and nothing is seen between two of them.
            Shape::Vec(all) => match (bars(all), halo(all)) {
                (Some((path, stroke)), _) => {
                    let paint = self.paint_of(&stroke, clip);
                    self.fill(path, paint, clip);
                }
                (_, Some((text, wide))) => {
                    for (path, ink) in letters_of(&text, fonts) {
                        self.line(path, wide, ink, clip);
                    }
                }
                _ => all.iter().for_each(|s| self.shape(s, clip, fonts)),
            },
            Shape::Circle(c) => {
                let round = PathBuilder::from_circle(c.center.x, c.center.y, c.radius);
                self.fill(round.clone(), c.fill, clip);
                self.line(round, c.stroke.width, c.stroke.color, clip);
            }
            Shape::LineSegment { points: [a, b], stroke } => {
                let (mut a, mut b, mut width) = (*a, *b, stroke.width);
                if a.x == b.x {
                    (a.x, width) = self.crisp(a.x, width);
                    b.x = a.x;
                } else if a.y == b.y {
                    (a.y, width) = self.crisp(a.y, width);
                    b.y = a.y;
                }
                self.line(through(&[a, b], false), width, stroke.color, clip);
            }
            Shape::Path(p) => {
                let path = through(&p.points, p.closed);
                self.fill(path.clone(), p.fill, clip);
                let paint = self.paint_of(&p.stroke, clip);
                self.line(path, p.stroke.width, paint, clip);
            }
            Shape::Mesh(m) => match m.texture_id {
                TextureId::User(n) => {
                    let Some(image) = self.images.get(n as usize) else { return };
                    let what = What::Image(m.calc_bounds(), image.clone(), 1.0);
                    self.push(what, Some(clip));
                }
                TextureId::Managed(_) => self.ramp(m, clip),
            },
            Shape::Rect(r) => self.rectangle(r, clip),
            Shape::Text(t) => self.text(t, clip, fonts),
            // Nothing a plot is made of.
            Shape::Noop
            | Shape::Ellipse(_)
            | Shape::Band(_)
            | Shape::QuadraticBezier(_)
            | Shape::CubicBezier(_)
            | Shape::Callback(_) => {}
        }
    }

    /// A rectangle that goes from a colour at its top over to one at its foot, as plotcore has the
    /// pieces of a bar of colours; no other mesh is in a plot. Its edges are on whole pixels: there
    /// is nothing between two of them.
    fn ramp(&mut self, mesh: &egui::Mesh, clip: Rect) {
        let [a, b, c, d] = &mesh.vertices[..] else { return };
        let rect = Rect::from_points(&[a.pos, b.pos, c.pos, d.pos]);
        let whole = Rect::from_min_max(
            pos2(self.between(rect.left()), self.between(rect.top())),
            pos2(self.between(rect.right()), self.between(rect.bottom())),
        );
        let at = |y: f32| [a, b, c, d].into_iter().find(|v| v.pos.y == y).map(|v| v.color);
        let (Some(top), Some(foot)) = (at(rect.top()), at(rect.bottom())) else { return };
        let colours = [top, foot].map(|c| [c.r(), c.g(), c.b()]).to_vec();
        let heights = Heights { top: whole.top(), bottom: whole.bottom(), colours };
        self.fill(of_rect(whole), Paint::ByHeight(Arc::new(heights)), clip);
    }

    /// A rectangle on whole pixels, its edge inside it: no corner of Carbon's is round. One that is
    /// a line, as those of a grid are, is as many of them wide wherever it is.
    /// A box that ends where the next one begins, as those do that a bar of many colours is made of,
    /// going on under that: where that is inside a pixel, what is under both would be seen between
    /// them. None if they are not such boxes.
    fn under_next(&self, shape: &Shape, next: &Shape) -> Option<Shape> {
        let (Shape::Rect(one), Shape::Rect(next)) = (shape, next) else { return None };
        let plain = |r: &RectShape| {
            let filled = r.fill.is_opaque() && r.brush.is_none() && r.blur_width == 0.0;
            let square = r.corner_radius == CornerRadius::ZERO && r.angle == 0.0;
            filled && square && r.stroke.is_empty()
        };
        let (a, b) = (one.rect, next.rect);
        let touch =
            |a: Rangef, b: Rangef| (a.max - b.min).abs() < 1e-3 || (b.max - a.min).abs() < 1e-3;
        let in_line = a.x_range() == b.x_range() && touch(a.y_range(), b.y_range())
            || a.y_range() == b.y_range() && touch(a.x_range(), b.x_range());
        (plain(one) && plain(next) && in_line).then(|| {
            let rect = self.on_pixels(a).union(self.on_pixels(b));
            Shape::Rect(RectShape { rect, ..one.clone() })
        })
    }

    /// A box with its edges on the pixels, as the painter has it.
    fn on_pixels(&self, rect: Rect) -> Rect {
        let whole = |range: Rangef| {
            let min = self.between(range.min);
            let pixels = (range.span() * self.scale).round();
            let thin = pixels < 4.0 && range.span() > 0.0;
            Rangef::new(
                min,
                if thin { min + pixels.max(1.0) / self.scale } else { self.between(range.max) },
            )
        };
        Rect::from_x_y_ranges(whole(rect.x_range()), whole(rect.y_range()))
    }

    fn rectangle(&mut self, r: &RectShape, clip: Rect) {
        let rect = self.on_pixels(r.rect);
        self.fill(of_rect(rect), r.fill, clip);
        if r.stroke.width > 0.0 {
            let width = (r.stroke.width * self.scale).round().max(1.0) / self.scale;
            let by = match r.stroke_kind {
                StrokeKind::Inside => -width / 2.0,
                StrokeKind::Middle => 0.0,
                StrokeKind::Outside => width / 2.0,
            };
            self.line(of_rect(rect.expand(by)), width, r.stroke.color, clip);
        }
    }

    fn text(&mut self, t: &TextShape, clip: Rect, fonts: &mut Fonts) {
        for (path, ink) in letters_of(t, fonts) {
            self.fill(path, ink, clip);
        }
    }

    // --- what is written of it ------------------------------------------------------------

    /// It as an SVG.
    pub fn svg(&self) -> String {
        self.svg_from(0)
    }

    /// The same without the first `n` things on it, and without what is under those.
    fn svg_from(&self, n: usize) -> String {
        let size = self.rect().size();
        let [w, h] = self.pixels;
        let mut s = String::from("<svg xmlns=\"http://www.w3.org/2000/svg\"");
        let _ = match self.extent {
            Extent::Pixels => write!(s, " width=\"{w}\" height=\"{h}\""),
            Extent::Dpi(dpi) => {
                let mm = |px: u32| Num(px as f32 * 25.4 / dpi);
                write!(s, " width=\"{}mm\" height=\"{}mm\"", mm(w), mm(h))
            }
        };
        let _ = writeln!(s, " viewBox=\"0 0 {} {}\">", Num(size.x), Num(size.y));
        if !self.title.is_empty() {
            let _ = writeln!(s, "<title>{}</title>", escaped(&self.title));
        }
        if let Some(ground) = self.ground.filter(|_| n == 0) {
            let _ = write!(s, "<path d=\"M0 0H{}V{}H0Z\"", Num(size.x), Num(size.y));
            painted(&mut s, "fill", ground.into());
            s.push_str("/>\n");
        }
        // Named after what is in it: two pictures in one document do not take one another's.
        let name = self.name();
        let mut open: Option<Rect> = None;
        let mut clips: Vec<Rect> = Vec::new();
        let mut ramps: Vec<&Heights> = Vec::new();
        for Drawn { what, clip } in &self.drawn[n..] {
            if *clip != open {
                if open.is_some() {
                    s.push_str("</g>\n");
                }
                if let Some(c) = clip {
                    let n = clips.iter().position(|one| one == c).unwrap_or_else(|| {
                        let _ = writeln!(
                            s,
                            "<clipPath id=\"{name}-{}\"><path d=\"M{} {}H{}V{}H{}Z\"/></clipPath>",
                            clips.len(),
                            Num(c.left()),
                            Num(c.top()),
                            Num(c.right()),
                            Num(c.bottom()),
                            Num(c.left())
                        );
                        clips.push(*c);
                        clips.len() - 1
                    });
                    let _ = writeln!(s, "<g clip-path=\"url(#{name}-{n})\">");
                }
                open = *clip;
            }
            let ramp = match what {
                What::Fill(_, Paint::ByHeight(of)) | What::Line(_, _, Paint::ByHeight(of)) => {
                    Some(ramps.iter().position(|one| **one == **of).unwrap_or_else(|| {
                        going_over(&mut s, &format!("{name}-ramp-{}", ramps.len()), of);
                        ramps.push(of);
                        ramps.len() - 1
                    }))
                }
                _ => None,
            };
            let painted = |s: &mut String, with: &str, paint: &Paint| match (paint, ramp) {
                (Paint::One(ink), _) => painted(s, with, *ink),
                (Paint::ByHeight(_), n) => {
                    let _ = write!(s, " {with}=\"url(#{name}-ramp-{})\"", n.unwrap_or(0));
                }
            };
            match what {
                What::Fill(path, ink) => {
                    s.push_str("<path d=\"");
                    along(&mut s, path);
                    s.push('"');
                    painted(&mut s, "fill", ink);
                }
                What::Line(path, width, ink) => {
                    s.push_str("<path d=\"");
                    along(&mut s, path);
                    s.push_str("\" fill=\"none\"");
                    painted(&mut s, "stroke", ink);
                    let _ =
                        write!(s, " stroke-width=\"{}\" stroke-linejoin=\"round\"", Num(*width));
                }
                What::Image(rect, image, alpha) => {
                    let _ = write!(
                        s,
                        "<image x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" opacity=\"{}\" \
                         preserveAspectRatio=\"none\" href=\"data:image/png;base64,{}\"",
                        Num(rect.left()),
                        Num(rect.top()),
                        Num(rect.width()),
                        Num(rect.height()),
                        Num(*alpha),
                        base64(&png_of(image))
                    );
                }
            }
            s.push_str("/>\n");
        }
        if open.is_some() {
            s.push_str("</g>\n");
        }
        s.push_str("</svg>\n");
        s
    }

    /// A name for what is in it that no other picture has.
    fn name(&self) -> String {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.pixels.hash(&mut h);
        self.title.hash(&mut h);
        for d in &self.drawn {
            if let What::Fill(path, _) | What::Line(path, ..) = &d.what {
                for p in path.points() {
                    (p.x.to_bits(), p.y.to_bits()).hash(&mut h);
                }
            }
        }
        format!("plot-{:08x}", h.finish() as u32)
    }

    /// It in pixels, as many as it has.
    pub fn pixels(&self) -> Result<Pixmap, String> {
        self.pixels_at(self.pixels)
    }

    /// It in `size` pixels, however many it has.
    pub fn pixels_at(&self, [w, h]: [u32; 2]) -> Result<Pixmap, String> {
        let too_large = || format!("a picture of {w} × {h} pixels is too large");
        if u64::from(w) * u64::from(h) > MOST_PIXELS {
            return Err(too_large());
        }
        let mut map = Pixmap::new(w, h).ok_or_else(too_large)?;
        let there = self.images_under(&mut map);
        let options = usvg::Options::default();
        let resolvers = usvg::Resolvers::default();
        let tree = usvg::Tree::from_data(self.svg_from(there).as_bytes(), &options, &resolvers)
            .map_err(|e| e.to_string())?;
        let of = tree.size();
        let scale = Transform::from_scale(w as f32 / of.width(), h as f32 / of.height());
        resvg::render(&tree, scale, &mut map.as_mut());
        Ok(map)
    }

    /// Put the images that are under everything else, as a map is, into the pixels as they are:
    /// to have them written into a text and read out of it again takes the longest of all. How
    /// many of what is on the sheet that is.
    fn images_under(&self, map: &mut Pixmap) -> usize {
        let images: Vec<(&Rect, &ColorImage, f32)> = self
            .drawn
            .iter()
            .map_while(|d| match &d.what {
                What::Image(rect, image, alpha) if d.clip.is_none() => {
                    Some((rect, &**image, *alpha))
                }
                _ => None,
            })
            .collect();
        if images.is_empty() {
            return 0;
        }
        if let Some(c) = self.ground {
            let [r, g, b, a] = c.to_srgba_unmultiplied();
            map.fill(tiny_skia::Color::from_rgba8(r, g, b, a));
        }
        let size = self.rect().size();
        let scale = vec2(map.width() as f32 / size.x, map.height() as f32 / size.y);
        for (rect, image, opacity) in &images {
            let to =
                Rect::from_min_size((rect.min.to_vec2() * scale).to_pos2(), rect.size() * scale);
            let [across, down] =
                [to.width() / image.width() as f32, to.height() / image.height() as f32];
            // Of one that is many times as large every pixel counts, not each so manieth.
            let n = (1.0 / across.min(down)).floor().max(1.0) as usize;
            let small = (n > 1).then(|| smaller(image, n));
            let image = small.as_ref().unwrap_or(image);
            let [across, down] =
                [to.width() / image.width() as f32, to.height() / image.height() as f32];
            let [w, h] = image.size.map(|side| side as u32);
            let Some(pixels) = tiny_skia::PixmapRef::from_bytes(image.as_raw(), w, h) else {
                continue;
            };
            let as_it_is = [across, down].iter().all(|by| (by - 1.0).abs() < 1e-3);
            let quality = match as_it_is {
                true => tiny_skia::FilterQuality::Nearest,
                false => tiny_skia::FilterQuality::Bilinear,
            };
            let paint = tiny_skia::PixmapPaint { opacity: *opacity, quality, ..Default::default() };
            let place = match as_it_is {
                true => Transform::from_translate(to.left().round(), to.top().round()),
                false => Transform::from_row(across, 0.0, 0.0, down, to.left(), to.top()),
            };
            map.draw_pixmap(0, 0, pixels, &paint, place, None);
        }
        images.len()
    }
}

/// An image with one pixel for each `n` by `n` of its own, of their mean colour.
fn smaller(image: &ColorImage, n: usize) -> ColorImage {
    let [w, h] = image.size.map(|side| side.div_ceil(n));
    let one = |x: usize, y: usize| {
        let (rows, of) = (y * n..((y + 1) * n).min(image.height()), x * n..);
        let mut sum = [0u32; 4];
        let mut many = 0;
        for row in rows {
            let from = row * image.width();
            for p in &image.pixels[from + of.start..from + (of.start + n).min(image.width())] {
                sum.iter_mut().zip(p.to_array()).for_each(|(sum, one)| *sum += u32::from(one));
                many += 1;
            }
        }
        let [r, g, b, a] = sum.map(|sum| ((sum + many / 2) / many.max(1)) as u8);
        Color32::from_rgba_premultiplied(r, g, b, a)
    };
    let pixels = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| one(x, y));
    ColorImage::new([w, h], pixels.collect())
}

/// The most pixels a picture may have: half a gigabyte of them.
pub const MOST_PIXELS: u64 = 125_000_000;

/// A text as the outlines of its letters, part by part: each is in one font and one colour.
fn letters_of(t: &TextShape, fonts: &mut Fonts) -> Vec<(Option<Path>, Color32)> {
    let job = &t.galley.job;
    let mut out = Vec::new();
    // Where in the text the letters are that were laid out: egui leaves out some it has no glyph
    // for, and the ends of lines.
    let mut rest = job.text.char_indices();
    let mut section = 0;
    for row in &t.galley.rows {
        let mut parts: Vec<(usize, Pos2, String)> = Vec::new();
        for glyph in &row.glyphs {
            let mut ahead = rest.clone();
            if let Some((at, _)) = ahead.find(|(_, c)| *c == glyph.chr) {
                rest = ahead;
                let has =
                    |s: &LayoutSection| (s.byte_range.start.0..s.byte_range.end.0).contains(&at);
                section = job.sections.iter().position(has).unwrap_or(section);
            }
            match parts.last_mut() {
                Some((last, _, text)) if *last == section => text.push(glyph.chr),
                _ => parts.push((section, glyph.pos, glyph.chr.into())),
            }
        }
        for (section, first, text) in parts {
            let Some(format) = job.sections.get(section).map(|s| &s.format) else { continue };
            let own = match format.color {
                Color32::PLACEHOLDER => t.fallback_color,
                own => own,
            };
            let ink = t.override_text_color.unwrap_or(own).gamma_multiply(t.opacity_factor);
            let Some(letters) = fonts.letters(&text, &format.font_id.family) else { continue };
            let at = t.pos + row.pos.to_vec2() + first.to_vec2();
            out.push((letters.outlines(format.font_id.size, at, t.angle, t.pos), ink));
        }
    }
    out
}

/// What is around the letters of a name on a map: the name itself in one colour, so many times all
/// around where it is. On a sheet that is one line along the letters: the text where it is, and how
/// wide that line is.
fn halo(shapes: &[Shape]) -> Option<(TextShape, f32)> {
    let texts = shapes.iter().map(|s| match s {
        Shape::Text(t) => Some(t),
        _ => None,
    });
    let texts: Vec<&TextShape> = texts.collect::<Option<_>>()?;
    let [first, rest @ ..] = &texts[..] else { return None };
    let same = |t: &&TextShape| {
        Arc::ptr_eq(&t.galley, &first.galley) && t.override_text_color == first.override_text_color
    };
    if rest.len() < 3 || first.override_text_color.is_none() || !rest.iter().all(same) {
        return None;
    }
    let sum = texts.iter().fold(Vec2::ZERO, |sum, t| sum + t.pos.to_vec2());
    let middle = (sum / texts.len() as f32).to_pos2();
    Some((TextShape { pos: middle, ..(*first).clone() }, 2.0 * middle.distance(first.pos)))
}

/// The bars a dense line is drawn as, as one path, and what that is drawn in: the rectangles that
/// are not put on whole pixels, all in one colour, or in that of a stroke after them
/// ([`in_the_colours`]).
fn bars(shapes: &[Shape]) -> Option<(Option<Path>, PathStroke)> {
    let mut path = PathBuilder::new();
    let mut colour = None;
    let mut by = None;
    let shapes = match shapes.split_last() {
        Some((Shape::Path(p), rest)) if p.points.is_empty() => {
            by = Some(p.stroke.clone());
            rest
        }
        _ => shapes,
    };
    for s in shapes {
        let Shape::Rect(r) = s else { return None };
        if r.round_to_pixels != Some(false) || colour.is_some_and(|c| c != r.fill) {
            return None;
        }
        colour = Some(r.fill);
        let (min, max) = (r.rect.min, r.rect.max);
        if let Some(rect) = tiny_skia::Rect::from_ltrb(min.x, min.y, max.x, max.y) {
            path.push_rect(rect);
        }
    }
    let one = colour.map(|c| PathStroke::new(0.0, c));
    Some((path.finish(), by.or(one)?))
}

/// What says the colours of the bars before it: a stroke of nothing.
pub fn in_the_colours(of: PathStroke) -> Shape {
    Shape::Path(PathShape::line(Vec::new(), of))
}

/// The shape of a line's bar, for [`bars`].
pub fn bar(rect: Rect, colour: Color32) -> Shape {
    Shape::Rect(RectShape::filled(rect, 0.0, colour).with_round_to_pixels(false))
}

pub fn of_rect(r: Rect) -> Option<Path> {
    let rect = tiny_skia::Rect::from_ltrb(r.left(), r.top(), r.right(), r.bottom())?;
    Some(PathBuilder::from_rect(rect))
}

fn of_skia(r: tiny_skia::Rect) -> Rect {
    Rect::from_min_max(pos2(r.left(), r.top()), pos2(r.right(), r.bottom()))
}

pub fn through(points: &[Pos2], closed: bool) -> Option<Path> {
    let mut path = PathBuilder::with_capacity(points.len() + 1, points.len());
    let mut seen = points.iter().filter(|p| p.x.is_finite() && p.y.is_finite());
    let first = seen.next()?;
    path.move_to(first.x, first.y);
    seen.for_each(|p| path.line_to(p.x, p.y));
    if closed {
        path.close();
    }
    path.finish()
}

/// A number as short as it can be written: to a thousandth, which no one sees.
pub struct Num(pub f32);

impl std::fmt::Display for Num {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut text = format!("{:.3}", self.0);
        text.truncate(text.trim_end_matches('0').trim_end_matches('.').len());
        f.write_str(if text == "-0" { "0" } else { &text })
    }
}

/// `path` as an SVG writes one.
fn along(s: &mut String, path: &Path) {
    let mut to = |letter: char, points: &[tiny_skia::Point]| {
        s.push(letter);
        for (i, p) in points.iter().enumerate() {
            let gap = if i > 0 { " " } else { "" };
            let _ = write!(s, "{gap}{} {}", Num(p.x), Num(p.y));
        }
    };
    for segment in path.segments() {
        match segment {
            PathSegment::MoveTo(p) => to('M', &[p]),
            PathSegment::LineTo(p) => to('L', &[p]),
            PathSegment::QuadTo(a, p) => to('Q', &[a, p]),
            PathSegment::CubicTo(a, b, p) => to('C', &[a, b, p]),
            PathSegment::Close => to('Z', &[]),
        }
    }
}

/// Colours by height, as an SVG has them: those that go on as they are are said once.
fn going_over(s: &mut String, name: &str, of: &Heights) {
    let _ = write!(
        s,
        "<linearGradient id=\"{name}\" gradientUnits=\"userSpaceOnUse\" x1=\"0\" y1=\"{}\" \
         x2=\"0\" y2=\"{}\">",
        Num(of.top),
        Num(of.bottom)
    );
    let last = of.colours.len().saturating_sub(1).max(1);
    for (i, [r, g, b]) in of.colours.iter().enumerate() {
        let same = |k: Option<usize>| k.and_then(|k| of.colours.get(k)) == Some(&[*r, *g, *b]);
        if same(i.checked_sub(1)) && same(Some(i + 1)) {
            continue;
        }
        let at = i as f32 / last as f32;
        let _ = write!(s, "<stop offset=\"{at:.4}\" stop-color=\"#{r:02x}{g:02x}{b:02x}\"/>");
    }
    s.push_str("</linearGradient>\n");
}

fn painted(s: &mut String, with: &str, Ink { rgb: [r, g, b], alpha }: Ink) {
    let _ = write!(s, " {with}=\"#{r:02x}{g:02x}{b:02x}\"");
    if alpha < 1.0 {
        let _ = write!(s, " {with}-opacity=\"{}\"", Num(alpha));
    }
}

fn escaped(text: &str) -> String {
    let visible = text.chars().filter(|c| !c.is_control());
    visible.fold(String::new(), |mut out, c| {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
        out
    })
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let at = |i: usize| u32::from(three.get(i).copied().unwrap_or(0));
        let bits = at(0) << 16 | at(1) << 8 | at(2);
        for i in 0..4 {
            let six = (bits >> (18 - 6 * i)) as usize & 63;
            out.push(if i <= three.len() { char::from(LETTERS[six]) } else { '=' });
        }
    }
    out
}

// --- files of pixels ---------------------------------------------------------------------------

/// The pixels of a picture as a program takes them: each its red, green, blue and alpha, the
/// alpha not in the others.
pub fn rgba(map: &Pixmap) -> Vec<u8> {
    let whole = |p: &tiny_skia::PremultipliedColorU8| {
        let c = p.demultiply();
        [c.red(), c.green(), c.blue(), c.alpha()]
    };
    map.pixels().iter().flat_map(whole).collect()
}

fn rgb(map: &Pixmap) -> Vec<u8> {
    map.pixels().iter().flat_map(|p| [p.red(), p.green(), p.blue()]).collect()
}

fn opaque(map: &Pixmap) -> bool {
    map.pixels().iter().all(|p| p.alpha() == 255)
}

/// A PNG, which says how large it is if it is for paper.
pub fn png(map: &Pixmap, extent: Extent) -> Result<Vec<u8>, String> {
    let (colour, bytes) = match opaque(map) {
        true => (png::ColorType::Rgb, rgb(map)),
        false => (png::ColorType::Rgba, rgba(map)),
    };
    write_png([map.width(), map.height()], colour, &bytes, extent).map_err(|e| e.to_string())
}

fn write_png(
    [w, h]: [u32; 2],
    colour: png::ColorType,
    bytes: &[u8],
    extent: Extent,
) -> Result<Vec<u8>, png::EncodingError> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, w, h);
    encoder.set_color(colour);
    encoder.set_depth(png::BitDepth::Eight);
    if let Extent::Dpi(dpi) = extent {
        let a_metre = (dpi / 0.0254).round() as u32;
        encoder.set_pixel_dims(Some(png::PixelDimensions {
            xppu: a_metre,
            yppu: a_metre,
            unit: png::Unit::Meter,
        }));
    }
    let mut writer = encoder.write_header()?;
    writer.write_image_data(bytes)?;
    writer.finish()?;
    Ok(out)
}

/// An image as a PNG, for an SVG that has it in it.
fn png_of(image: &ColorImage) -> Vec<u8> {
    let bytes: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
    let size = image.size.map(|side| side as u32);
    write_png(size, png::ColorType::Rgba, &bytes, Extent::Pixels).unwrap_or_default()
}

/// How good a JPEG is: thin lines have edges around them in one that is smaller.
const QUALITY: u8 = 95;

/// A JPEG, on white where the picture is clear: it knows nothing that can be seen through.
pub fn jpeg(map: &Pixmap, extent: Extent) -> Result<Vec<u8>, String> {
    use image::codecs::jpeg::{JpegEncoder, PixelDensity};
    let on_white = |p: &tiny_skia::PremultipliedColorU8| {
        let rest = 255 - p.alpha();
        [p.red() + rest, p.green() + rest, p.blue() + rest]
    };
    let bytes: Vec<u8> = map.pixels().iter().flat_map(on_white).collect();
    let mut out = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut out, QUALITY);
    if let Extent::Dpi(dpi) = extent {
        encoder.set_pixel_density(PixelDensity::dpi(dpi.round() as u16));
    }
    encoder
        .encode(&bytes, map.width(), map.height(), image::ExtendedColorType::Rgb8)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLACK: Color32 = Color32::BLACK;

    /// A sheet of 100 by 50 units, on white.
    fn sheet(scale: f32) -> Sheet {
        let pixels = [100.0, 50.0].map(|side| (side * scale) as u32);
        let mut sheet = Sheet::new(pixels, scale, Extent::Pixels);
        sheet.ground = Some(Color32::WHITE);
        sheet
    }

    fn put(sheet: &mut Sheet, shape: Shape) {
        let clip = sheet.rect();
        sheet.shape(&shape, clip, &mut Fonts::default());
    }

    /// The columns of a picture that are not white, at half its height, and the reds there.
    fn dark(map: &Pixmap) -> Vec<(u32, u8)> {
        let row = map.height() / 2;
        let red = |x| map.pixel(x, row).map_or(255, |p| p.red());
        (0..map.width()).map(|x| (x, red(x))).filter(|(_, red)| *red < 255).collect()
    }

    #[test]
    fn thin_lines_are_as_wide_wherever_they_are() {
        for scale in [1.0, 1.25, 1.5, 2.7777777] {
            let wide = f32::round(scale) as usize;
            for x in [10.0, 10.2, 10.5, 10.8, 33.3] {
                let rect = Rect::from_min_size(pos2(x, 0.0), vec2(1.0, 50.0));
                let line = Shape::line_segment([pos2(x, 0.0), pos2(x, 50.0)], (1.0, BLACK));
                for shape in [Shape::rect_filled(rect, 0.0, BLACK), line] {
                    let mut sheet = sheet(scale);
                    put(&mut sheet, shape);
                    let seen = dark(&sheet.pixels().unwrap());
                    assert_eq!(seen.len(), wide, "at {x}, {scale} pixels a unit: {seen:?}");
                    assert!(seen.iter().all(|(_, red)| *red == 0), "{seen:?}");
                }
            }
        }
    }

    /// The pixels of a sheet as another program makes them of its text.
    fn read(sheet: &Sheet, size: [u32; 2]) -> Pixmap {
        let (options, resolvers) = (usvg::Options::default(), usvg::Resolvers::default());
        let tree = usvg::Tree::from_data(sheet.svg().as_bytes(), &options, &resolvers).unwrap();
        let mut map = Pixmap::new(size[0], size[1]).unwrap();
        let by = Transform::from_scale(
            size[0] as f32 / tree.size().width(),
            size[1] as f32 / tree.size().height(),
        );
        resvg::render(&tree, by, &mut map.as_mut());
        map
    }

    #[test]
    fn an_image_under_everything_is_the_same_in_the_pixels_and_in_the_text() {
        let mut sheet = sheet(2.0);
        sheet.ground = Some(Color32::from_rgb(20, 60, 90));
        let of = |i: usize| (i * 7919 % 251) as u8;
        let pixels = (0..120 * 60).map(|i| Color32::from_rgb(of(i), of(i + 5), of(i / 120)));
        let image = Arc::new(ColorImage::new([120, 60], pixels.collect()));
        let rect = Rect::from_min_size(pos2(10.0, 5.0), vec2(60.0, 30.0));
        sheet.push(What::Image(rect, image.clone(), 1.0), None);
        put(&mut sheet, Shape::rect_filled(rect.shrink(8.0), 0.0, BLACK));
        let (map, other) = (sheet.pixels().unwrap(), read(&sheet, [200, 100]));
        for (i, (a, b)) in map.data().iter().zip(other.data()).enumerate() {
            assert!(a.abs_diff(*b) <= 1, "{a} {b} at {} {}", i / 4 % 200, i / 800);
        }
        // Each of its own is one of the picture's, and what is beside it is the ground.
        let at = |x, y| map.pixel(x, y).map(|p| [p.red(), p.green(), p.blue()]).unwrap();
        let first = image.pixels[0];
        assert_eq!((at(19, 10), at(20, 10)), ([20, 60, 90], [first.r(), first.g(), first.b()]));
        assert_eq!(at(80, 40), [0, 0, 0]);
    }

    #[test]
    fn every_pixel_of_a_large_image_counts_in_a_small_picture() {
        let mut sheet = sheet(8.0);
        // Every fourth column is white: all of it is a grey, however it is made smaller.
        let ink = |i: usize| if (i % 800).is_multiple_of(4) { Color32::WHITE } else { BLACK };
        let image = ColorImage::new([800, 400], (0..800 * 400).map(ink).collect());
        sheet.push(What::Image(sheet.rect(), Arc::new(image), 1.0), None);
        let map = sheet.pixels_at([200, 100]).unwrap();
        assert!(map.pixels().iter().all(|p| p.red().abs_diff(64) <= 1), "{:?}", map.pixels()[0]);
    }

    #[test]
    fn nothing_is_seen_between_the_colours_of_a_bar() {
        let mut sheet = sheet(1.0);
        let one = |i: usize| {
            let rect = Rect::from_min_size(pos2(40.0, 5.0 + 0.7 * i as f32), vec2(20.0, 0.7));
            let shape = Shape::rect_filled(rect, 0.0, BLACK);
            ClippedShape {
                clip_rect: Rect::EVERYTHING,
                shape,
                transform_after_tessellation: Default::default(),
            }
        };
        sheet.take((0..50).map(one).collect(), &mut Fonts::default());
        assert_eq!(sheet.drawn.len(), 50);
        // As a preview has it, or another program: its pixels are not those it was made for.
        let map = sheet.pixels_at([154, 77]).unwrap();
        let column: Vec<u8> = (10..60).map(|y| map.pixel(77, y).unwrap().red()).collect();
        assert!(column.iter().all(|red| *red == 0), "{column:?}");
        // It is as long as it was.
        assert_eq!([6, 63].map(|y| map.pixel(77, y).unwrap().red()), [255, 255]);
    }

    #[test]
    fn what_is_around_a_name_is_one_line_along_its_letters() {
        let ctx = egui::Context::default();
        ctx.set_fonts(carbon::fonts());
        ctx.run_ui(egui::RawInput::default(), |_| {}).drop_without_applying_deltas();
        let around: Vec<Vec2> =
            (0..8).map(|i| Vec2::angled(i as f32 * std::f32::consts::TAU / 8.0) * 1.5).collect();
        let mut drawn = Vec::new();
        for halo in [true, false] {
            let output = ctx.run_ui(egui::RawInput::default(), |ui| {
                let p = ui.painter().with_clip_rect(Rect::EVERYTHING);
                let galley = p.layout_no_wrap("Bremen".into(), carbon::sans(24.0), BLACK);
                let copy = |by: &Vec2| {
                    let text = TextShape::new(pos2(10.0, 5.0) + *by, galley.clone(), BLACK);
                    Shape::Text(text.with_override_text_color(BLACK))
                };
                let all: Vec<Shape> = around.iter().map(copy).collect();
                match halo {
                    true => _ = p.add(Shape::Vec(all)),
                    false => p.extend(all),
                }
            });
            let mut sheet = sheet(4.0);
            sheet.take(output.shapes.clone(), &mut Fonts::default());
            output.drop_without_applying_deltas();
            let lines = sheet.drawn.iter().filter(|d| matches!(d.what, What::Line(..))).count();
            drawn.push((sheet.drawn.len(), lines, sheet.pixels().unwrap()));
        }
        let [(one, lines, halo), (many, none, copies)] = &drawn[..] else { panic!() };
        assert_eq!((*one, *lines, *many, *none), (1, 1, 8, 0));
        // It covers what the copies do beside the letters; in the middle of one is the letter.
        let dark = |map: &Pixmap| map.pixels().iter().map(|p| p.red() < 128).collect::<Vec<_>>();
        let (a, b) = (dark(halo), dark(copies));
        let missing = a.iter().zip(&b).filter(|(a, b)| **b && !**a).count();
        let more = a.iter().zip(&b).filter(|(a, b)| **a && !**b).count();
        let all = b.iter().filter(|b| **b).count();
        assert!(missing * 25 < all && more * 10 < all, "{missing} and {more} of {all}");
    }

    #[test]
    fn a_text_is_outlines_as_wide_as_the_painter_sets_it() {
        let ctx = egui::Context::default();
        ctx.set_fonts(carbon::fonts());
        ctx.run_ui(egui::RawInput::default(), |_| {}).drop_without_applying_deltas();
        let text = "Speed Wm 0123 [km/h]";
        let font = carbon::sans(24.0);
        let mut width = 0.0;
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let p = ui.painter();
            let galley = p.layout_no_wrap(text.to_owned(), font.clone(), BLACK);
            width = galley.size().x;
            p.with_clip_rect(Rect::EVERYTHING).galley(pos2(10.0, 5.0), galley, BLACK);
        });
        let mut sheet = Sheet::new([800, 50], 1.0, Extent::Pixels);
        sheet.take(output.shapes.clone(), &mut Fonts::default());
        output.drop_without_applying_deltas();
        let [Drawn { what: What::Fill(path, ink), .. }] = &sheet.drawn[..] else {
            panic!("{:?}", sheet.drawn)
        };
        assert_eq!(*ink, Paint::One(Ink { rgb: [0; 3], alpha: 1.0 }));
        let reach = of_skia(path.bounds());
        assert!((reach.left() - 10.0).abs() < 3.0, "{reach:?}");
        assert!((reach.width() - width).abs() < 4.0, "{reach:?}, set {width} wide");
        assert!(!sheet.svg().contains("<text"));
    }

    #[test]
    fn an_svg_is_one_whatever_its_title_is() {
        let mut sheet = sheet(1.5);
        sheet.title = "a < b && \"c\"\u{1} ü".to_owned();
        put(&mut sheet, Shape::circle_filled(pos2(50.0, 25.0), 10.0, BLACK));
        let tree =
            usvg::Tree::from_str(&sheet.svg(), &Default::default(), &Default::default()).unwrap();
        assert_eq!((tree.size().width(), tree.size().height()), (150.0, 75.0));
    }

    #[test]
    fn files_say_how_large_they_are_on_paper() {
        let mut sheet = sheet(1.0);
        sheet.ground = None;
        put(&mut sheet, Shape::circle_filled(pos2(50.0, 25.0), 10.0, BLACK));
        let map = sheet.pixels().unwrap();
        let file = png(&map, Extent::Dpi(300.0)).unwrap();
        let reader = png::Decoder::new(std::io::Cursor::new(&file)).read_info().unwrap();
        assert_eq!(reader.info().pixel_dims.map(|d| (d.xppu, d.yppu)), Some((11811, 11811)));
        // What is clear stays so in a PNG, and is white in a JPEG.
        let png = image::load_from_memory(&file).unwrap().to_rgba8();
        assert_eq!((png.get_pixel(0, 0)[3], png.get_pixel(50, 25)[3]), (0, 255));
        let file = jpeg(&map, Extent::Dpi(300.0)).unwrap();
        assert_eq!(file[13..18], [1, 1, 44, 1, 44], "300 dots an inch");
        let jpeg = image::load_from_memory(&file).unwrap().to_rgb8();
        assert!(jpeg.get_pixel(0, 0)[0] > 250 && jpeg.get_pixel(50, 25)[0] < 5);
    }

    #[test]
    fn a_line_can_have_a_colour_for_every_height() {
        let of = |_: Rect, at: Pos2| match at.y < 25.0 {
            true => Color32::RED,
            false => Color32::BLUE,
        };
        let stroke = PathStroke::new_uv(4.0, of);
        let line = Shape::line(vec![pos2(20.0, 0.0), pos2(20.0, 50.0)], stroke.clone());
        // Bars are in the colours of what is after them.
        let rect = Rect::from_min_max(pos2(60.0, 0.0), pos2(64.0, 50.0));
        let bars = Shape::Vec(vec![bar(rect, BLACK), in_the_colours(stroke)]);
        let mut sheet = sheet(2.0);
        put(&mut sheet, line);
        put(&mut sheet, bars);
        let svg = sheet.svg();
        assert_eq!(svg.matches("<linearGradient").count(), 1, "one for both: {svg}");
        let map = sheet.pixels().unwrap();
        for x in [40, 124] {
            let at = |y| map.pixel(x, y).map(|p| [p.red(), p.green(), p.blue()]).unwrap();
            assert_eq!([at(4), at(96)], [[255, 0, 0], [0, 0, 255]], "at {x}");
        }
    }

    #[test]
    fn a_picture_too_large_is_refused() {
        let sheet = Sheet::new([20_000, 20_000], 1.0, Extent::Pixels);
        assert!(sheet.pixels().unwrap_err().contains("too large"));
    }

    #[test]
    fn bytes_are_written_in_base64() {
        let written = ["", "f", "fo", "foo", "foob"].map(|s| base64(s.as_bytes()));
        assert_eq!(written, ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg=="]);
    }
}
