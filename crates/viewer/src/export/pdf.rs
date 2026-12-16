//! A sheet as a PDF of one page, as large as the picture.

use std::collections::HashMap;
use std::io::Write as _;

use egui::{ColorImage, Rect};
use pdf_writer::types::LineJoinStyle;
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Ref, TextStr};
use resvg::tiny_skia::{Path, PathSegment, Point};

use super::sheet::{Drawn, Extent, Ink, Sheet, What};

fn deflated(bytes: &[u8]) -> Vec<u8> {
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    // Into memory it can always be written.
    let _ = z.write_all(bytes);
    z.finish().unwrap_or_default()
}

/// The names of what is drawn with in the page's content, in the order they are first used.
#[derive(Default)]
struct Names {
    /// How much of a colour there is, in thousandths.
    alphas: Vec<u16>,
    by_alpha: HashMap<u16, usize>,
}

impl Names {
    fn alpha(&mut self, alpha: f32) -> String {
        let a = (alpha.clamp(0.0, 1.0) * 1000.0).round() as u16;
        let n = *self.by_alpha.entry(a).or_insert_with(|| {
            self.alphas.push(a);
            self.alphas.len() - 1
        });
        format!("a{n}")
    }
}

fn along(c: &mut Content, path: &Path) {
    let mut at = Point::zero();
    for segment in path.segments() {
        match segment {
            PathSegment::MoveTo(p) => {
                c.move_to(p.x, p.y);
                at = p;
            }
            PathSegment::LineTo(p) => {
                c.line_to(p.x, p.y);
                at = p;
            }
            PathSegment::QuadTo(q, p) => {
                // PDF has cubic curves only: this one is the same.
                let third = |end: Point| {
                    (end.x + 2.0 / 3.0 * (q.x - end.x), end.y + 2.0 / 3.0 * (q.y - end.y))
                };
                let ((ax, ay), (bx, by)) = (third(at), third(p));
                c.cubic_to(ax, ay, bx, by, p.x, p.y);
                at = p;
            }
            PathSegment::CubicTo(a, b, p) => {
                c.cubic_to(a.x, a.y, b.x, b.y, p.x, p.y);
                at = p;
            }
            PathSegment::Close => {
                c.close_path();
            }
        }
    }
}

/// The content of the page: what is on the sheet, in its units, and the images in it.
fn content<'a>(sheet: &'a Sheet, names: &mut Names, points: f32) -> (Content, Vec<&'a ColorImage>) {
    let mut c = Content::new();
    let mut images = Vec::new();
    let whole = sheet.rect();
    // A page begins at its foot, and is measured in points.
    c.transform([points, 0.0, 0.0, -points, 0.0, whole.height() * points]);
    c.set_line_join(LineJoinStyle::RoundJoin);
    let part = |v: u8| f32::from(v) / 255.0;
    let fill = |c: &mut Content, ink: Ink, names: &mut Names| {
        let [r, g, b] = ink.rgb.map(part);
        c.set_parameters(Name(names.alpha(ink.alpha).as_bytes()));
        c.set_fill_rgb(r, g, b);
    };
    let rect = |c: &mut Content, r: Rect| {
        c.rect(r.left(), r.top(), r.width(), r.height());
    };
    if let Some(ground) = sheet.ground {
        fill(&mut c, ground.into(), names);
        rect(&mut c, whole);
        c.fill_nonzero();
    }
    let mut open = None;
    for Drawn { what, clip } in &sheet.drawn {
        if *clip != open {
            if open.is_some() {
                c.restore_state();
            }
            if let Some(r) = clip {
                c.save_state();
                rect(&mut c, *r);
                c.clip_nonzero();
                c.end_path();
            }
            open = *clip;
        }
        match what {
            What::Fill(path, ink) => {
                fill(&mut c, *ink, names);
                along(&mut c, path);
                c.fill_nonzero();
            }
            What::Line(path, width, ink) => {
                let [r, g, b] = ink.rgb.map(part);
                c.set_parameters(Name(names.alpha(ink.alpha).as_bytes()));
                c.set_stroke_rgb(r, g, b);
                c.set_line_width(*width);
                along(&mut c, path);
                c.stroke();
            }
            What::Image(r, image, alpha) => {
                c.save_state();
                c.set_parameters(Name(names.alpha(*alpha).as_bytes()));
                // An image is one unit large, its foot at 0.
                c.transform([r.width(), 0.0, 0.0, -r.height(), r.left(), r.bottom()]);
                c.x_object(Name(format!("i{}", images.len()).as_bytes()));
                c.restore_state();
                images.push(&**image);
            }
        }
    }
    if open.is_some() {
        c.restore_state();
    }
    (c, images)
}

pub fn write(sheet: &Sheet) -> Vec<u8> {
    // A pixel of a screen is a 96th of an inch, and a point a 72nd.
    let dpi = match sheet.extent {
        Extent::Pixels => 96.0,
        Extent::Dpi(dpi) => dpi,
    };
    let points = sheet.scale * 72.0 / dpi;
    let mut names = Names::default();
    let (content, images) = content(sheet, &mut names, points);

    let mut next = 0;
    let mut id = || {
        next += 1;
        Ref::new(next)
    };
    let (catalog, pages, page, info, stream) = (id(), id(), id(), id(), id());
    let alphas: Vec<Ref> = names.alphas.iter().map(|_| id()).collect();
    let pictures: Vec<[Ref; 2]> = images.iter().map(|_| [id(), id()]).collect();

    let mut pdf = Pdf::new();
    pdf.catalog(catalog).pages(pages);
    pdf.pages(pages).kids([page]).count(1);
    let size = sheet.rect().size() * points;
    let mut p = pdf.page(page);
    p.parent(pages).media_box(pdf_writer::Rect::new(0.0, 0.0, size.x, size.y)).contents(stream);
    let mut resources = p.resources();
    let mut states = resources.ext_g_states();
    for (n, id) in alphas.iter().enumerate() {
        states.pair(Name(format!("a{n}").as_bytes()), id);
    }
    states.finish();
    let mut objects = resources.x_objects();
    for (n, [id, _]) in pictures.iter().enumerate() {
        objects.pair(Name(format!("i{n}").as_bytes()), id);
    }
    objects.finish();
    resources.finish();
    p.finish();
    let mut about = pdf.document_info(info);
    if !sheet.title.is_empty() {
        about.title(TextStr(&sheet.title));
    }
    about.creator(TextStr("multi-viewer"));
    about.finish();
    for (a, id) in names.alphas.iter().zip(&alphas) {
        let alpha = f32::from(*a) / 1000.0;
        pdf.ext_graphics(*id).stroking_alpha(alpha).non_stroking_alpha(alpha);
    }
    for (image, [id, mask]) in images.iter().zip(&pictures) {
        let [w, h] = image.size.map(|side| side as i32);
        let pixels = image.pixels.iter().map(|p| p.to_srgba_unmultiplied());
        let colours: Vec<u8> = pixels.clone().flat_map(|[r, g, b, _]| [r, g, b]).collect();
        let clear: Vec<u8> = pixels.map(|[.., a]| a).collect();
        let (colours, clear) = (deflated(&colours), deflated(&clear));
        let mut of = pdf.image_xobject(*id, &colours);
        of.filter(Filter::FlateDecode);
        of.width(w).height(h).bits_per_component(8).s_mask(*mask);
        of.color_space().device_rgb();
        of.finish();
        let mut of = pdf.image_xobject(*mask, &clear);
        of.filter(Filter::FlateDecode);
        of.width(w).height(h).bits_per_component(8);
        of.color_space().device_gray();
        of.finish();
    }
    pdf.stream(stream, &deflated(&content.finish())).filter(Filter::FlateDecode);
    pdf.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::sheet::{of_rect, Extent};

    /// The numbers after `key` in a file.
    fn numbers(file: &[u8], key: &str) -> Vec<f32> {
        let text = String::from_utf8_lossy(file);
        let (_, rest) = text.split_once(key).unwrap_or_default();
        let (inside, _) = rest.split_once(']').unwrap_or_default();
        inside.split_whitespace().filter_map(|n| n.trim_matches('[').parse().ok()).collect()
    }

    #[test]
    fn a_page_is_as_large_as_the_picture() {
        let mut sheet = Sheet::new([1063, 709], 2.0, Extent::Dpi(300.0));
        let rect = egui::Rect::from_min_max(egui::pos2(1.0, 1.0), egui::pos2(9.0, 9.0));
        let half = egui::Color32::BLACK.gamma_multiply(0.5);
        sheet.push(What::Fill(of_rect(rect).unwrap(), half.into()), None);
        let file = write(&sheet);
        assert!(file.starts_with(b"%PDF-") && file.trim_ascii_end().ends_with(b"%%EOF"));
        // 90 by 60 mm, in 72nds of an inch.
        let page = numbers(&file, "/MediaBox");
        assert_eq!(page.len(), 4, "{page:?}");
        assert!((page[2] - 255.1).abs() < 0.1 && (page[3] - 170.1).abs() < 0.1, "{page:?}");
        // In pixels it is as large as a browser has it.
        sheet.extent = Extent::Pixels;
        let page = numbers(&write(&sheet), "/MediaBox");
        assert!((page[2] - 1063.0 * 0.75).abs() < 0.1, "{page:?}");
    }
}
