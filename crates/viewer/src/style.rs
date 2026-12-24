//! How one plotted series is drawn, as its Plot Options set it: whether its samples are
//! marked and with what, and whether its line runs straight from sample to sample or holds
//! each value until the next as a staircase.
//!
//! The marks are painted here, over the figure, rather than by plotcore: plotcore marks with
//! one shape a figure, and by a rule of its own for when they are too close together.

use crate::tr;
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Ui, Vec2};
use tsmodel::DType;

/// Whether a plot's samples are marked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Marks {
    /// Marked once the plot is zoomed in far enough that the marks stand apart.
    #[default]
    Auto,
    On,
    Off,
}

impl Marks {
    pub const ALL: [Marks; 3] = [Marks::Auto, Marks::On, Marks::Off];

    pub fn label(self) -> &'static str {
        match self {
            Marks::Auto => tr!("plots-marks-auto"),
            Marks::On => tr!("plots-marks-on"),
            Marks::Off => tr!("plots-marks-off"),
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Marks::Auto => {
                tr!("plots-marks-auto.hint")
            }
            Marks::On => tr!("plots-marks-on.hint"),
            Marks::Off => tr!("plots-marks-off.hint"),
        }
    }
}

/// What a sample is marked with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MarkShape {
    #[default]
    Circle,
    Square,
    Diamond,
    Cross,
    Plus,
}

impl MarkShape {
    pub const ALL: [MarkShape; 5] = [
        MarkShape::Circle,
        MarkShape::Square,
        MarkShape::Diamond,
        MarkShape::Cross,
        MarkShape::Plus,
    ];

    pub fn label(self) -> &'static str {
        match self {
            MarkShape::Circle => tr!("plots-shape-circle"),
            MarkShape::Square => tr!("plots-shape-square"),
            MarkShape::Diamond => tr!("plots-shape-diamond"),
            MarkShape::Cross => tr!("plots-shape-cross"),
            MarkShape::Plus => tr!("plots-shape-plus"),
        }
    }
}

/// How a line goes from one sample to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interp {
    /// Straight from each sample to the next.
    Straight,
    /// Each value held from its sample until the next one, then a step.
    Staircase,
}

impl Interp {
    pub const ALL: [Interp; 2] = [Interp::Straight, Interp::Staircase];

    /// Integers and booleans are states and counts, which hold until they change, and so is
    /// whatever has only a `few` values.
    pub fn default_for(dtype: DType, few: bool) -> Interp {
        if few || dtype.is_integer() || dtype == DType::Bool {
            Interp::Staircase
        } else {
            Interp::Straight
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Interp::Straight => tr!("plots-line-straight"),
            Interp::Staircase => tr!("plots-line-staircase"),
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Interp::Straight => tr!("plots-line-straight.hint"),
            Interp::Staircase => {
                tr!("plots-line-staircase.hint")
            }
        }
    }
}

/// Everything the Plot Options of one series set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineStyle {
    pub marks: Marks,
    pub shape: MarkShape,
    pub line: Interp,
}

impl LineStyle {
    /// A series' style until its options are changed: by its type, and whether it has only a `few`
    /// values.
    pub fn default_for(dtype: DType, few: bool) -> LineStyle {
        let line = Interp::default_for(dtype, few);
        LineStyle { marks: Marks::Auto, shape: MarkShape::Circle, line }
    }
}

/// What the Plot Options of a series were set to. Its line goes on as the settings have it, unless
/// it is that which was set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Styled {
    style: LineStyle,
    line: Option<Interp>,
}

impl Styled {
    /// `style` where `usual` is what it would be.
    pub fn new(style: LineStyle, usual: LineStyle) -> Styled {
        Styled { style, line: Some(style.line).filter(|line| *line != usual.line) }
    }

    pub fn over(&self, usual: LineStyle) -> LineStyle {
        LineStyle { line: self.line.unwrap_or(usual.line), ..self.style }
    }
}

// --- when to mark ---------------------------------------------------------------------------

/// Marks are painted for at most this many samples of a line: past that they are a smear.
pub const MAX_MARKS: usize = 4000;
/// Auto marks a line when its samples shown are this far apart on average, in points...
pub const AUTO_ON_PX: f32 = 8.0;
/// ...and keeps marking it until they are closer than this: zooming about the threshold does
/// not make the marks flicker.
pub const AUTO_OFF_PX: f32 = 6.0;

/// Whether `shown` samples across `width` points are marked, `was` whether they were in the
/// frame before.
///
/// Auto goes by how far apart the samples are drawn: the pane's width over the samples in
/// it. Zoomed out, a line has many samples a pixel and marks would only thicken it; zoomed
/// in until they are some 8 px apart, each sample can be seen, and marked, on its own.
pub fn marked(marks: Marks, shown: usize, width: f32, was: bool) -> bool {
    if shown == 0 || shown > MAX_MARKS {
        return false;
    }
    match marks {
        Marks::Off => false,
        Marks::On => true,
        Marks::Auto => {
            let apart = width / shown as f32;
            apart >= if was { AUTO_OFF_PX } else { AUTO_ON_PX }
        }
    }
}

/// The radius of a mark, in points.
pub const MARK_RADIUS: f32 = 3.0;

/// How large one is on a line that is so wide: it is not to be lost in that.
pub fn mark_radius(line: f32) -> f32 {
    /// Up to that wide it is as it is.
    const THIN: f32 = 1.5;
    MARK_RADIUS + (line - THIN).max(0.0) / 2.0
}

/// One mark at `centre`.
pub fn paint_mark(painter: &Painter, centre: Pos2, shape: MarkShape, r: f32, ink: Color32) {
    painter.extend(mark(centre, shape, r, ink));
}

/// What one is drawn as.
pub fn mark(centre: Pos2, shape: MarkShape, r: f32, ink: Color32) -> Vec<Shape> {
    let bar = Stroke::new(1.5, ink);
    let cross = |way: Vec2, other: Vec2| {
        [way, other].map(|v| Shape::line_segment([centre - v, centre + v], bar)).into()
    };
    // A square and a diamond of the circle's area.
    let side = r * (std::f32::consts::PI.sqrt() / 2.0);
    match shape {
        MarkShape::Circle => vec![Shape::circle_filled(centre, r, ink)],
        MarkShape::Square => {
            let square = Rect::from_center_size(centre, Vec2::splat(2.0 * side));
            vec![Shape::rect_filled(square, 0.0, ink)]
        }
        MarkShape::Diamond => {
            let reach = side * std::f32::consts::SQRT_2;
            let corners = vec![
                centre + Vec2::new(0.0, -reach),
                centre + Vec2::new(reach, 0.0),
                centre + Vec2::new(0.0, reach),
                centre + Vec2::new(-reach, 0.0),
            ];
            vec![Shape::convex_polygon(corners, ink, Stroke::NONE)]
        }
        MarkShape::Plus => cross(Vec2::new(r + 0.5, 0.0), Vec2::new(0.0, r + 0.5)),
        MarkShape::Cross => cross(Vec2::splat(r), Vec2::new(r, -r)),
    }
}

// --- the menu -------------------------------------------------------------------------------

/// The options of one plot, as a menu shows them, the choices of each one below the other as
/// Carbon's radio group has them, so that the menu is as wide as the longest and no wider:
///
/// ```text
/// Marks
/// (•) Auto  ( ) On  ( ) Off
/// Mark type: Circle       ▸
/// -------------------------
/// Line
/// (•) Straight (default)
/// ( ) Staircase
/// ```
///
/// `usual` is how it is drawn until that is changed. The style changed, if it was.
pub fn options_menu(ui: &mut Ui, style: LineStyle, usual: LineStyle) -> Option<LineStyle> {
    use crate::carbon::{self, Hint};
    let mut s = style;
    ui.spacing_mut().item_spacing.y = 0.0;
    let heading = |ui: &mut Ui, text: &str| {
        carbon::in_menu(ui, |ui| ui.label(carbon::key(ui, text)));
    };
    heading(ui, tr!("plots-marks"));
    carbon::in_menu(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            for m in Marks::ALL {
                carbon::radio_value(ui, &mut s.marks, m, m.label()).hint(m.hint());
            }
        })
    });
    carbon::submenu(ui, tr!("plots-marks-type", shape = s.shape.label()), None, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for shape in MarkShape::ALL {
            carbon::in_menu(ui, |ui| {
                ui.horizontal(|ui| {
                    carbon::radio_value(ui, &mut s.shape, shape, "");
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), egui::Sense::hover());
                    let ink = ui.visuals().text_color();
                    paint_mark(ui.painter(), rect.center(), shape, 4.0, ink);
                    let name = egui::Label::new(shape.label()).sense(egui::Sense::click());
                    if ui.add(name.extend()).clicked() {
                        s.shape = shape;
                    }
                })
            });
        }
    });
    carbon::menu_divider(ui);
    heading(ui, tr!("plots-line"));
    for l in Interp::ALL {
        let text = if usual.line == l {
            tr!("plots-line-default", line = l.label())
        } else {
            l.label().to_owned()
        };
        carbon::in_menu(ui, |ui| carbon::radio_value(ui, &mut s.line, l, text).hint(l.hint()));
    }
    (s != style).then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integers_are_staircases_and_decimals_straight() {
        assert_eq!(Interp::default_for(DType::I16, false), Interp::Staircase);
        assert_eq!(Interp::default_for(DType::U64, false), Interp::Staircase);
        assert_eq!(Interp::default_for(DType::Bool, false), Interp::Staircase);
        assert_eq!(Interp::default_for(DType::F32, false), Interp::Straight);
        assert_eq!(Interp::default_for(DType::F64, false), Interp::Straight);
        // ...unless there are only a few of them.
        assert_eq!(Interp::default_for(DType::F64, true), Interp::Staircase);
        let s = LineStyle::default_for(DType::F64, false);
        assert_eq!((s.marks, s.shape), (Marks::Auto, MarkShape::Circle));
    }

    #[test]
    fn a_line_stays_as_usual_until_it_is_set() {
        let [straight, stairs] = [false, true].map(|few| LineStyle::default_for(DType::F64, few));
        // Only its marks were set: it is a staircase once that is usual.
        let marked = Styled::new(LineStyle { marks: Marks::On, ..straight }, straight);
        assert_eq!(marked.over(stairs), LineStyle { marks: Marks::On, ..stairs });
        // It was set itself: it is that whatever is usual.
        let set = Styled::new(straight, stairs);
        assert_eq!((set.over(stairs), set.over(straight)), (straight, straight));
    }

    #[test]
    fn auto_marks_samples_that_stand_apart_and_does_not_flicker() {
        // 1000 points wide: 100 samples are 10 apart, 200 are 5.
        assert!(marked(Marks::Auto, 100, 1000.0, false));
        assert!(!marked(Marks::Auto, 200, 1000.0, false));
        // Between the thresholds it stays as it was.
        assert!(!marked(Marks::Auto, 140, 1000.0, false));
        assert!(marked(Marks::Auto, 140, 1000.0, true));
        assert!(!marked(Marks::Auto, 0, 1000.0, true));
    }

    #[test]
    fn on_and_off_are_what_they_say_within_reason() {
        assert!(marked(Marks::On, 3000, 1000.0, false));
        assert!(!marked(Marks::On, MAX_MARKS + 1, 1000.0, true));
        assert!(!marked(Marks::Off, 10, 1000.0, true));
    }
}
