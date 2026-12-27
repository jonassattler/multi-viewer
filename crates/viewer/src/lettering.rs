//! A large text as a picture of its own: its letters' outlines, filled once at the size and the
//! angle they are seen at, so that their edges are as smooth as the screen's pixels let them be.
//!
//! egui keeps letters as small pictures and puts those on the screen. That is right for text to
//! read, but not for letters as tall as a hand and turned: what is turned, or made larger, is
//! the picture, whose edges were smoothed for another place.

use std::sync::Arc;

use egui::{vec2, ColorImage, FontFamily, Rect, Vec2};
use resvg::tiny_skia::{FillRule, Paint, Path, PathBuilder, Pixmap, Transform};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, GlyphId, MetadataProvider};

/// A font to take letters from: its outlines, and what says where they go.
pub struct Face {
    bytes: Arc<dyn AsRef<[u8]> + Send + Sync>,
    shaper: harfrust::Font,
}

impl Face {
    /// Those of a family, the first first.
    pub fn all(family: &FontFamily) -> Vec<Face> {
        let shaper = |bytes: &Arc<_>| harfrust::Font::new(Arc::clone(bytes), 0);
        let faces = crate::carbon::faces(family).into_iter();
        faces.filter_map(|bytes| Some(Face { shaper: shaper(&bytes)?, bytes })).collect()
    }
}

/// A text as outlines, in units of its font's size, x to the right and y down: it begins at 0,
/// and half its capitals' height is above 0 and half below, so that 0 is the middle of the line.
pub struct Lettering {
    path: Path,
    /// How wide the line is, and how high: from the top of its highest letters to the bottom of
    /// its lowest, whether it has such or not.
    pub size: Vec2,
    /// How far under 0 the line is that its letters stand on.
    pub baseline: f32,
}

/// Takes outlines to where their letter is.
struct Pen<'a> {
    to: &'a mut PathBuilder,
    scale: f32,
    x: f32,
    y: f32,
}

impl Pen<'_> {
    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        // In a font y is up.
        (self.x + x * self.scale, self.y - y * self.scale)
    }
}

impl OutlinePen for Pen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        self.to.move_to(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        self.to.line_to(x, y);
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let ((cx, cy), (x, y)) = (self.at(cx, cy), self.at(x, y));
        self.to.quad_to(cx, cy, x, y);
    }

    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let ((ax, ay), (bx, by), (x, y)) = (self.at(ax, ay), self.at(bx, by), self.at(x, y));
        self.to.cubic_to(ax, ay, bx, by, x, y);
    }

    fn close(&mut self) {
        self.to.close();
    }
}

/// `text` in the first of `fonts`, what that has no letters for in the next that has. None if
/// there is nothing in it to draw.
pub fn letters(text: &str, faces: &[Face]) -> Option<Lettering> {
    let fonts = faces.iter().map(|face| FontRef::from_index((*face.bytes).as_ref(), 0));
    let fonts: Vec<FontRef<'_>> = fonts.collect::<Result<_, _>>().ok()?;
    let first = fonts.first()?;
    let of = |c: char| fonts.iter().position(|f| f.charmap().map(c).is_some()).unwrap_or(0);

    let (size, whole) = (Size::unscaled(), LocationRef::default());
    let units = |f: &FontRef<'_>| f.metrics(size, whole);
    let line = units(first);
    let em = f32::from(line.units_per_em.max(1));
    let base = line.cap_height.unwrap_or(line.ascent) / em / 2.0;

    let mut path = PathBuilder::new();
    let mut x = 0.0;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        // As much as is in one font, which is asked for where its letters go.
        let at = of(c);
        let end = rest.char_indices().find(|(_, c)| of(*c) != at).map_or(rest.len(), |(i, _)| i);
        let (run, after) = rest.split_at(end);
        rest = after;
        let font = &fonts[at];
        let scale = 1.0 / f32::from(units(font).units_per_em.max(1));
        let mut shaped = harfrust::Buffer::new();
        shaped.push_str(run);
        shaped.guess_segment_properties();
        let shaper = harfrust::ShaperFont::new(&faces[at].shaper);
        harfrust::shape(&shaper, &mut shaped, harfrust::ShapeOptions::new()).ok()?;
        let outlines = font.outline_glyphs();
        for (glyph, at) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
            let mut pen = Pen {
                to: &mut path,
                scale,
                x: x + at.x_offset as f32 * scale,
                y: base - at.y_offset as f32 * scale,
            };
            if let Some(outline) = outlines.get(GlyphId::new(glyph.glyph_id)) {
                // A letter whose outline is broken is left out.
                let _ = outline.draw(DrawSettings::unhinted(size, whole), &mut pen);
            }
            x += at.x_advance as f32 * scale;
        }
    }
    let height = (line.ascent - line.descent) / em;
    Some(Lettering { path: path.finish()?, size: vec2(x, height), baseline: base })
}

impl Lettering {
    /// Its outlines `size` large, the line they stand on beginning at `at` and turned by `angle`
    /// about `pivot`.
    pub fn outlines(
        &self,
        size: f32,
        at: egui::Pos2,
        angle: f32,
        pivot: egui::Pos2,
    ) -> Option<Path> {
        let placed = Transform::from_translate(0.0, -self.baseline)
            .post_scale(size, size)
            .post_translate(at.x - pivot.x, at.y - pivot.y);
        self.path.clone().transform(turned(placed, angle).post_translate(pivot.x, pivot.y))
    }

    /// It drawn `scale` large and turned by `angle` about its middle, which is at `centre`.
    pub fn across(&self, scale: f32, angle: f32, centre: Vec2) -> Option<Path> {
        let placed = turned(Transform::from_translate(-self.size.x / 2.0, 0.0), angle)
            .post_scale(scale, scale)
            .post_translate(centre.x, centre.y);
        self.path.clone().transform(placed)
    }

    /// It drawn `scale` pixels large and turned by `angle` about its middle, which is at `centre`
    /// of a picture of `size` pixels: what of that has something in it, white where the letters
    /// are, and where that is.
    pub fn draw(&self, scale: f32, angle: f32, centre: Vec2, size: Vec2) -> (ColorImage, Rect) {
        let nothing = || (ColorImage::default(), Rect::NOTHING);
        let Some(path) = self.across(scale, angle, centre) else { return nothing() };
        let of = path.bounds();
        let whole = Rect::from_min_size(egui::Pos2::ZERO, size);
        let (min, max) = (egui::pos2(of.left(), of.top()), egui::pos2(of.right(), of.bottom()));
        let part = Rect::from_min_max(min.floor(), max.ceil()).intersect(whole);
        if !part.is_positive() {
            return nothing();
        }
        let Some(mut map) = Pixmap::new(part.width() as u32, part.height() as u32) else {
            return nothing();
        };
        let mut paint = Paint { anti_alias: true, ..Paint::default() };
        paint.set_color_rgba8(255, 255, 255, 255);
        let to = Transform::from_translate(-part.left(), -part.top());
        map.fill_path(&path, &paint, FillRule::Winding, to, None);
        let size = [map.width() as usize, map.height() as usize];
        (ColorImage::from_rgba_premultiplied(size, map.data()), part)
    }
}

/// `placed`, then turned by `angle` about 0.
fn turned(placed: Transform, angle: f32) -> Transform {
    let (sin, cos) = angle.sin_cos();
    placed.post_concat(Transform::from_row(cos, sin, -sin, cos, 0.0, 0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plex(text: &str) -> Option<Lettering> {
        letters(text, &Face::all(&crate::carbon::semibold(1.0).family))
    }

    #[test]
    fn a_text_is_as_wide_as_its_letters_and_its_capitals_are_in_the_middle() {
        let (one, two) = (plex("H").unwrap(), plex("HH").unwrap());
        assert!((two.size.x - 2.0 * one.size.x).abs() < 1e-3);
        let of = one.path.bounds();
        assert!((of.top() + of.bottom()).abs() < 1e-3, "{of:?}");
        assert!(of.left() > 0.0 && of.right() < one.size.x && of.height() < one.size.y);
        // Letters that are moved closer to one another are here too.
        let (a, v) = (plex("A").unwrap().size.x, plex("V").unwrap().size.x);
        assert!(plex("AV").unwrap().size.x < a + v - 0.01);
        assert!(plex("").is_none() && plex("  ").is_none());
        // What Plex has no letter for is in one of the fonts behind it.
        assert!(plex("\u{2714}").is_some());
    }

    #[test]
    fn its_edges_are_smooth_whatever_the_angle() {
        let l = plex("I").unwrap();
        for angle in [0.0, -0.3, -0.7] {
            let (image, rect) = l.draw(200.0, angle, vec2(150.0, 150.0), vec2(300.0, 300.0));
            assert_eq!(image.resolution(), [rect.width() as usize, rect.height() as usize]);
            assert!((rect.center() - egui::pos2(150.0, 150.0)).length() < 2.0, "{rect:?}");
            let full = image.pixels().iter().filter(|p| p.a() == 255).count();
            let between = image.pixels().iter().filter(|p| (1..255).contains(&p.a())).count();
            assert!(full > 1000 && between > 100, "{angle}: {full} full, {between} between");
            // More than a few shades of it: along an edge that is not quite upright it runs
            // through all of them.
            let shades: std::collections::BTreeSet<u8> =
                image.pixels().iter().map(|p| p.a()).collect();
            assert!(angle == 0.0 || shades.len() > 12, "{angle}: {shades:?}");
        }
    }

    #[test]
    fn it_is_cut_to_the_picture() {
        let l = plex("CONFIDENTIAL").unwrap();
        let size = vec2(100.0, 60.0);
        let (image, rect) = l.draw(400.0, -0.5, size / 2.0, size);
        assert_eq!((image.resolution(), rect.size()), ([100, 60], size));
        assert!(!l.draw(10.0, 0.0, vec2(-900.0, 0.0), size).1.is_positive());
    }
}
