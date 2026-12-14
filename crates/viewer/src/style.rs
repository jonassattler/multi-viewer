//! How one plotted series is drawn, as its Plot Options set it: whether its samples are
//! marked and with what, and whether its line runs straight from sample to sample or holds
//! each value until the next as a staircase.
//!
//! The marks are painted here, over the figure, rather than by plotcore: plotcore marks every
//! point of a line, and a staircase's line has a corner between every two samples that is
//! not one.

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
            Marks::Auto => "Auto",
            Marks::On => "On",
            Marks::Off => "Off",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Marks::Auto => {
                "Mark the samples once you zoom in far enough that they stand apart, \
                 about 8 px or more from one another"
            }
            Marks::On => "Mark every sample shown, unless they are too many to tell apart",
            Marks::Off => "Never mark the samples",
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
            MarkShape::Circle => "Circle",
            MarkShape::Square => "Square",
            MarkShape::Diamond => "Diamond",
            MarkShape::Cross => "Cross",
            MarkShape::Plus => "Plus",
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

    /// Integers and booleans are states and counts, which hold until they change.
    pub fn default_for(dtype: DType) -> Interp {
        if dtype.is_integer() || dtype == DType::Bool {
            Interp::Staircase
        } else {
            Interp::Straight
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Interp::Straight => "Straight",
            Interp::Staircase => "Staircase",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Interp::Straight => "A straight line from each sample to the next",
            Interp::Staircase => {
                "Each value held from its sample until the next sample, then a step"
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
    /// A series' style until its options are changed: by its type.
    pub fn default_for(dtype: DType) -> LineStyle {
        LineStyle { marks: Marks::Auto, shape: MarkShape::Circle, line: Interp::default_for(dtype) }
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

/// One mark at `centre`.
pub fn paint_mark(painter: &Painter, centre: Pos2, shape: MarkShape, r: f32, ink: Color32) {
    let bar = Stroke::new(1.5, ink);
    // A square and a diamond of the circle's area.
    let side = r * (std::f32::consts::PI.sqrt() / 2.0);
    match shape {
        MarkShape::Circle => {
            painter.circle_filled(centre, r, ink);
        }
        MarkShape::Square => {
            painter.rect_filled(Rect::from_center_size(centre, Vec2::splat(2.0 * side)), 0.0, ink);
        }
        MarkShape::Diamond => {
            let reach = side * std::f32::consts::SQRT_2;
            let corners = vec![
                centre + Vec2::new(0.0, -reach),
                centre + Vec2::new(reach, 0.0),
                centre + Vec2::new(0.0, reach),
                centre + Vec2::new(-reach, 0.0),
            ];
            painter.add(Shape::convex_polygon(corners, ink, Stroke::NONE));
        }
        MarkShape::Plus => {
            let r = r + 0.5;
            painter.line_segment([centre - Vec2::new(r, 0.0), centre + Vec2::new(r, 0.0)], bar);
            painter.line_segment([centre - Vec2::new(0.0, r), centre + Vec2::new(0.0, r)], bar);
        }
        MarkShape::Cross => {
            painter.line_segment([centre - Vec2::splat(r), centre + Vec2::splat(r)], bar);
            painter.line_segment([centre + Vec2::new(-r, r), centre + Vec2::new(r, -r)], bar);
        }
    }
}

// --- the menu -------------------------------------------------------------------------------

/// The options of one plot, as a menu shows them:
///
/// ```text
/// Mark   (•) Auto  ( ) On  ( ) Off
/// Mark type                    Circle ▸
/// ----------------------------------------
/// Line   (•) Straight  ( ) Staircase
/// ```
///
/// The style changed, if it was.
pub fn options_menu(ui: &mut Ui, style: LineStyle, dtype: Option<DType>) -> Option<LineStyle> {
    let mut s = style;
    ui.spacing_mut().button_padding = Vec2::new(12.0, 4.0);
    let grid_id = ui.next_auto_id();
    crate::carbon::in_menu(ui, |ui| {
        egui::Grid::new(grid_id).num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
            ui.label(crate::carbon::key(ui, "Mark"));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                for m in Marks::ALL {
                    crate::carbon::radio_value(ui, &mut s.marks, m, m.label())
                        .on_hover_text(m.hint());
                }
            });
            ui.end_row();
        })
    });
    ui.menu_button(format!("Mark type: {}", s.shape.label()), |ui| {
        for shape in MarkShape::ALL {
            crate::carbon::in_menu(ui, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), egui::Sense::hover());
                    let ink = ui.visuals().text_color();
                    paint_mark(ui.painter(), rect.center(), shape, 4.0, ink);
                    crate::carbon::radio_value(ui, &mut s.shape, shape, shape.label());
                })
            });
        }
    });
    ui.separator();
    let grid_id = ui.next_auto_id();
    crate::carbon::in_menu(ui, |ui| {
        egui::Grid::new(grid_id).num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
            let usual = dtype.map(Interp::default_for);
            ui.label(crate::carbon::key(ui, "Line")).on_hover_text(
                "Decimal numbers are drawn straight by default, integers and booleans as a \
             staircase",
            );
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                for l in Interp::ALL {
                    let text = if usual == Some(l) {
                        format!("{} (default)", l.label())
                    } else {
                        l.label().to_owned()
                    };
                    crate::carbon::radio_value(ui, &mut s.line, l, text).on_hover_text(l.hint());
                }
            });
            ui.end_row();
        })
    });
    (s != style).then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integers_are_staircases_and_decimals_straight() {
        assert_eq!(Interp::default_for(DType::I16), Interp::Staircase);
        assert_eq!(Interp::default_for(DType::U64), Interp::Staircase);
        assert_eq!(Interp::default_for(DType::Bool), Interp::Staircase);
        assert_eq!(Interp::default_for(DType::F32), Interp::Straight);
        assert_eq!(Interp::default_for(DType::F64), Interp::Straight);
        let s = LineStyle::default_for(DType::F64);
        assert_eq!((s.marks, s.shape), (Marks::Auto, MarkShape::Circle));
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
