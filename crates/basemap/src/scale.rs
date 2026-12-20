//! What is written on a map: how long something on it is, and where it is.

use egui::{Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Stroke, Vec2};

use crate::camera::View;
use crate::globe::EARTH;

/// How what is written on the map looks.
#[derive(Clone, Debug)]
pub struct Look {
    pub ink: Color32,
    /// What is under it, for it to be read on any map.
    pub ground: Color32,
    pub font: FontId,
}

/// A round length, and how long it is on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScaleBar {
    pub metres: f64,
    pub points: f32,
}

impl ScaleBar {
    /// The longest of 1, 2, 5, 10, … that is no longer than `most` points.
    pub fn new(metres_per_point: f64, most: f32) -> ScaleBar {
        let room = (metres_per_point * f64::from(most)).max(f64::MIN_POSITIVE);
        let ten = 10f64.powf(room.log10().floor());
        let metres = [5.0, 2.0].map(|n| n * ten).into_iter().find(|&m| m <= room).unwrap_or(ten);
        ScaleBar { metres, points: (metres / metres_per_point) as f32 }
    }

    pub fn label(&self) -> String {
        let (per, unit) = match self.metres {
            m if m >= 999.5 => (1e-3, "km"),
            m if m >= 0.995 => (1.0, "m"),
            m if m >= 0.00995 => (1e2, "cm"),
            _ => (1e3, "mm"),
        };
        // Powers of ten are not all what they are written.
        let value = (self.metres * per * 1e6).round() / 1e6;
        format!("{value} {unit}")
    }
}

/// A place as it is written, with as many digits as tell it from one `metres` away.
pub fn coordinates([lon, lat]: [f64; 2], metres: f64) -> String {
    let apart = metres / EARTH.to_radians();
    let places = if apart > 0.0 { (-apart.log10()).ceil().clamp(0.0, 8.0) as usize } else { 8 };
    let written = |v: f64, [more, less]: [&str; 2]| {
        format!("{:.places$}° {}", v.abs(), if v < 0.0 { less } else { more })
    };
    format!("{}, {}", written(lat, ["N", "S"]), written(lon, ["E", "W"]))
}

/// A corner of the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corner {
    NorthWest,
    SouthWest,
    SouthEast,
}

const INSET: f32 = 8.0;
const PAD: Vec2 = Vec2::new(6.0, 3.0);

/// A ground of this size in a corner.
fn plate(p: &Painter, room: Rect, look: &Look, corner: Corner, size: Vec2) -> Rect {
    let size = size + 2.0 * PAD;
    let left = match corner {
        Corner::NorthWest | Corner::SouthWest => room.left(),
        Corner::SouthEast => room.right() - size.x,
    };
    let top = match corner {
        Corner::NorthWest => room.top(),
        Corner::SouthWest | Corner::SouthEast => room.bottom() - size.y,
    };
    let rect = Rect::from_min_size(Pos2::new(left, top).round(), size);
    p.rect_filled(rect, CornerRadius::ZERO, look.ground);
    rect
}

/// Some text in a corner of the map, in lines that are no longer than two thirds of it. Where
/// that is. With another note in that corner already, it is beside that, farther from the edge.
pub fn paint_note(
    p: &Painter,
    view: &View,
    look: &Look,
    (corner, other): (Corner, Option<Rect>),
    text: &str,
) -> Rect {
    let most = (view.rect().width() * 2.0 / 3.0 - 2.0 * PAD.x).max(40.0);
    let galley = p.layout(text.to_owned(), look.font.clone(), look.ink, most);
    let room = view.rect().shrink(INSET);
    let room = match (corner, other) {
        (_, None) => room,
        (Corner::NorthWest, Some(other)) => room.with_min_y(other.bottom()),
        (Corner::SouthWest | Corner::SouthEast, Some(other)) => room.with_max_y(other.top()),
    };
    let rect = plate(p, room, look, corner, galley.size());
    p.galley(rect.min + PAD, galley, look.ink);
    rect
}

/// How long a round length is in the middle of the map, in a corner of it. Where that is, and
/// the length.
pub fn paint_scale(p: &Painter, view: &View, look: &Look, corner: Corner) -> (Rect, ScaleBar) {
    const MOST: f32 = 120.0;
    const TICK: f32 = 4.0;
    let [.., lat] = view.under(view.rect().center());
    let most = MOST.min(view.rect().width() / 3.0);
    let bar = ScaleBar::new(view.metres_per_point(lat), most);
    let galley = p.layout_no_wrap(bar.label(), look.font.clone(), look.ink);
    let text = galley.size();
    let size = Vec2::new(text.x.max(bar.points), text.y + TICK + 2.0);
    let rect = plate(p, view.rect().shrink(INSET), look, corner, size);
    let inner = rect.shrink2(PAD);
    let (x0, x1) = (inner.left(), inner.left() + bar.points);
    let at = Pos2::new((x0 + x1) / 2.0, inner.top());
    p.galley(Align2::CENTER_TOP.anchor_size(at, text).min.max(inner.min), galley, look.ink);
    let (top, bottom) = (inner.bottom() - TICK, inner.bottom() - 0.5);
    let ends = [(x0 + 0.5, top), (x0 + 0.5, bottom), (x1 - 0.5, bottom), (x1 - 0.5, top)];
    p.line(ends.map(|(x, y)| Pos2::new(x, y)).to_vec(), Stroke::new(1.0, look.ink));
    (rect, bar)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scale_is_round_and_as_long_as_it_says() {
        let of = |per: f64| {
            let bar = ScaleBar::new(per, 120.0);
            assert!(bar.points <= 120.01 && bar.points > 120.0 / 2.6, "{per}: {bar:?}");
            assert!((f64::from(bar.points) * per / bar.metres - 1.0).abs() < 1e-6);
            bar.label()
        };
        assert_eq!(of(1.0), "100 m");
        assert_eq!(of(2.0), "200 m");
        assert_eq!(of(4.9), "500 m");
        assert_eq!(of(8.4), "1 km");
        assert_eq!(of(50_000.0), "5000 km");
        assert_eq!(of(0.005), "50 cm");
        assert_eq!(of(0.01), "1 m");
        assert_eq!(of(0.000_05), "5 mm");
    }

    #[test]
    fn a_place_has_as_many_digits_as_it_can_be_told_by() {
        let munich = [11.575_512, 48.137_428];
        // The fifth is a little more than a metre.
        assert_eq!(coordinates(munich, 2.0), "48.13743° N, 11.57551° E");
        assert_eq!(coordinates(munich, 1.0), "48.137428° N, 11.575512° E");
        assert_eq!(coordinates(munich, 500.0), "48.137° N, 11.576° E");
        assert_eq!(coordinates(munich, 200_000.0), "48° N, 12° E");
        assert_eq!(coordinates([-70.5, -33.25], 1000.0), "33.250° S, 70.500° W");
        assert_eq!(coordinates([0.0, 0.0], 0.0), "0.00000000° N, 0.00000000° E");
    }
}
