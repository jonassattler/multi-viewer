//! A sheet as a PDF of one page, as large as the picture.

use std::collections::HashMap;
use std::io::Write as _;

use egui::{ColorImage, Rect};
use pdf_writer::types::{ColorSpaceOperand, FunctionShadingType, LineJoinStyle};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Ref, TextStr};
use resvg::tiny_skia::{Path, PathSegment, Point};

use super::sheet::{Drawn, Extent, Heights, Ink, Paint, Sheet, What};

fn deflated(bytes: &[u8]) -> Vec<u8> {
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    // Into memory it can always be written.
    let _ = z.write_all(bytes);
    z.finish().unwrap_or_default()
}

/// The names of what is drawn with in the page's content, in the order they are first used.
#[derive(Default)]
struct Names<'a> {
    /// How much of a colour there is, in thousandths.
    alphas: Vec<u16>,
    by_alpha: HashMap<u16, usize>,
    /// What goes over from one colour into another.
    ramps: Vec<&'a Heights>,
}

impl<'a> Names<'a> {
    fn ramp(&mut self, of: &'a Heights) -> String {
        let n = self.ramps.iter().position(|one| *one == of).unwrap_or_else(|| {
            self.ramps.push(of);
            self.ramps.len() - 1
        });
        format!("p{n}")
    }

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
fn content<'a>(
    sheet: &'a Sheet,
    names: &mut Names<'a>,
    points: f32,
) -> (Content, Vec<&'a ColorImage>) {
    let mut c = Content::new();
    let mut images = Vec::new();
    let whole = sheet.rect();
    // A page begins at its foot, and is measured in points.
    c.transform([points, 0.0, 0.0, -points, 0.0, whole.height() * points]);
    c.set_line_join(LineJoinStyle::RoundJoin);
    let part = |v: u8| f32::from(v) / 255.0;
    let fill = |c: &mut Content, ink: Ink, names: &mut Names<'a>| {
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
            What::Fill(path, paint) => {
                match paint {
                    Paint::One(ink) => fill(&mut c, *ink, names),
                    Paint::ByHeight(of) => {
                        c.set_parameters(Name(names.alpha(1.0).as_bytes()));
                        c.set_fill_color_space(ColorSpaceOperand::Pattern);
                        c.set_fill_pattern([], Name(names.ramp(of).as_bytes()));
                    }
                }
                along(&mut c, path);
                c.fill_nonzero();
            }
            What::Line(path, width, paint) => {
                match paint {
                    Paint::One(ink) => {
                        let [r, g, b] = ink.rgb.map(part);
                        c.set_parameters(Name(names.alpha(ink.alpha).as_bytes()));
                        c.set_stroke_rgb(r, g, b);
                    }
                    Paint::ByHeight(of) => {
                        c.set_parameters(Name(names.alpha(1.0).as_bytes()));
                        c.set_stroke_color_space(ColorSpaceOperand::Pattern);
                        c.set_stroke_pattern([], Name(names.ramp(of).as_bytes()));
                    }
                }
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
    // A page may not be longer than this. On one that would be, a unit is more than a point.
    const LONGEST: f32 = 14_400.0;
    let unit = (sheet.rect().size().max_elem() * points / LONGEST).max(1.0);
    let points = points / unit;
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
    let ramps: Vec<[Ref; 2]> = names.ramps.iter().map(|_| [id(), id()]).collect();

    let mut pdf = Pdf::new();
    pdf.catalog(catalog).pages(pages);
    pdf.pages(pages).kids([page]).count(1);
    let size = sheet.rect().size() * points;
    let mut p = pdf.page(page);
    p.parent(pages).media_box(pdf_writer::Rect::new(0.0, 0.0, size.x, size.y)).contents(stream);
    if unit > 1.0 {
        p.user_unit(unit);
    }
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
    let mut patterns = resources.patterns();
    for (n, [id, _]) in ramps.iter().enumerate() {
        patterns.pair(Name(format!("p{n}").as_bytes()), id);
    }
    patterns.finish();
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
        let [w, h] = image.resolution().map(|side| side as i32);
        let pixels = image.pixels().iter().map(|p| p.to_srgba_unmultiplied());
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
    for (of, [id, function]) in names.ramps.iter().zip(&ramps) {
        let samples: Vec<u8> = of.colours.iter().flatten().copied().collect();
        let mut f = pdf.sampled_function(*function, &samples);
        f.domain([0.0, 1.0]).range([0.0, 1.0, 0.0, 1.0, 0.0, 1.0]);
        f.size([of.colours.len() as i32]).bits_per_sample(8);
        f.finish();
        // Where it is goes by the page, and not by what the content is moved and turned by.
        let y = |y: f32| size.y - y * points;
        let mut pattern = pdf.shading_pattern(*id);
        let mut shading = pattern.function_shading();
        shading.shading_type(FunctionShadingType::Axial);
        shading.color_space().device_rgb();
        shading.coords([0.0, y(of.top), 0.0, y(of.bottom)]);
        shading.function(*function).extend([true, true]);
        shading.finish();
        pattern.finish();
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

    #[test]
    fn a_page_that_would_be_too_long_has_larger_units() {
        let file = write(&Sheet::new([20_000, 1000], 2.0, Extent::Pixels));
        let page = numbers(&file, "/MediaBox");
        assert!((page[2] - 14_400.0).abs() < 0.1 && (page[3] - 720.0).abs() < 0.1, "{page:?}");
        let text = String::from_utf8_lossy(&file);
        let unit =
            text.split_once("/UserUnit ").and_then(|(_, rest)| rest.split_whitespace().next());
        let unit: f32 = unit.and_then(|unit| unit.parse().ok()).unwrap();
        assert!((page[2] * unit - 20_000.0 * 0.75).abs() < 1.0, "{unit}");
        let usual = write(&Sheet::new([1920, 1080], 1.5, Extent::Pixels));
        assert!(!String::from_utf8_lossy(&usual).contains("/UserUnit"));
    }
}
