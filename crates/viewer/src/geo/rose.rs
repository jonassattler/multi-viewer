//! The wind rose on the map of the Earth: where north is on it, and what turns it. The letter of a
//! direction that is clicked is up from then on, and the wheel over it turns the map about its
//! middle.

use egui::{Align2, Color32, Id, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};

use basemap::Turn;

use crate::carbon::{self, Hint};

/// How wide it is, and how far from the corner of the map.
pub(super) const SIDE: f32 = 84.0;
pub(super) const INSET: f32 = 8.0;
/// How far its letters are from its middle, and how large what can be clicked around each is.
const LETTERS: f32 = 29.0;
const LETTER: f32 = 22.0;
/// How far the points of the star go, to north and south and to the sides, and where they meet.
const LONG: f32 = 17.0;
const SHORT: f32 = 11.0;
const WAIST: f32 = 4.5;

/// The directions, by how far clockwise from north they are.
const DIRECTIONS: [(&str, f32, &str); 4] =
    [("N", 0.0, "north"), ("E", 90.0, "east"), ("S", 180.0, "south"), ("W", 270.0, "west")];

/// Where it was drawn, and its letters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geom {
    pub rect: Rect,
    pub letters: [(&'static str, Rect); 4],
}

/// Whether a map this large has room for it.
pub(super) fn fits(size: Vec2) -> bool {
    size.x >= 2.5 * SIDE && size.y >= 1.8 * SIDE
}

/// Draw it in the upper right corner of the map in `pane`, which is turned so far; and how far it
/// is to be turned, if a letter was clicked. Nothing on a map with no room for it.
pub(super) fn show(
    ui: &mut Ui,
    p: &Painter,
    pane: Rect,
    turn: Turn,
) -> Option<(Geom, Option<Turn>)> {
    let t = carbon::of(ui);
    let rect = dial(p, t, pane, turn)?;
    let mut clicked = None;
    let letters = DIRECTIONS.map(|(letter, degrees, name)| {
        let at = rect.center() + way(turn, degrees) * LETTERS;
        let rect = Rect::from_center_size(at, Vec2::splat(LETTER));
        let says = format!("Turn the map so that {name} is up; the wheel turns it bit by bit");
        let response = ui.interact(rect, Id::unique(("wind rose", letter)), Sense::click());
        if response.clicked() {
            clicked = Some(Turn::degrees(-f64::from(degrees)));
        }
        if response.hovered() {
            p.circle_filled(at, LETTER / 2.0, t.layer_hover_01);
        }
        if response.has_focus() {
            p.circle_stroke(at, LETTER / 2.0, Stroke::new(2.0, t.focus));
        }
        let ink =
            if response.hovered() || letter == "N" { t.text_primary } else { t.text_secondary };
        p.text(at, Align2::CENTER_CENTER, letter, carbon::semibold(carbon::LABEL), ink);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &says));
        response.on_hover_cursor(egui::CursorIcon::PointingHand).hint(says);
        (letter, rect)
    });
    Some((Geom { rect, letters }, clicked))
}

/// Draw it for a picture, which nobody can click on. Where it is, if there is room for it.
pub(super) fn draw(p: &Painter, t: &carbon::Tokens, pane: Rect, turn: Turn) -> Option<Rect> {
    let rect = dial(p, t, pane, turn)?;
    for (letter, degrees, _) in DIRECTIONS {
        let at = rect.center() + way(turn, degrees) * LETTERS;
        let ink = if letter == "N" { t.text_primary } else { t.text_secondary };
        p.text(at, Align2::CENTER_CENTER, letter, carbon::semibold(carbon::LABEL), ink);
    }
    Some(rect)
}

/// A direction, so far clockwise from north, as it is on a map that is turned.
fn way(turn: Turn, degrees: f32) -> Vec2 {
    let (sin, cos) = (turn.in_degrees() as f32 + degrees).to_radians().sin_cos();
    Vec2::new(sin, -cos)
}

/// All of it but its letters.
fn dial(p: &Painter, t: &carbon::Tokens, pane: Rect, turn: Turn) -> Option<Rect> {
    if !fits(pane.size()) {
        return None;
    }
    let corner = pane.right_top() + Vec2::new(-INSET - SIDE, INSET);
    let rect = Rect::from_min_size(corner.round(), Vec2::splat(SIDE));
    let middle = rect.center();
    let line = Stroke::new(1.0, t.border_strong_01);
    p.circle(middle, SIDE / 2.0 - 0.5, t.background.gamma_multiply(0.85), line);
    // A stroke every 15°, longer for the directions with a letter.
    for i in 0..24u8 {
        let way = way(turn, f32::from(i) * 15.0);
        let long = if i % 6 == 0 { 5.0 } else { 3.0 };
        let ends = [SIDE / 2.0 - 1.0, SIDE / 2.0 - 1.0 - long].map(|far| middle + way * far);
        p.line_segment(ends, line);
    }
    let to = |degrees| way(turn, degrees);
    star(p, middle, to, [t.interactive, t.icon_secondary], t.background);
    Some(rect)
}

/// The star in its middle, each of its points half in its colour and half empty: north in the
/// first of `inks`, the others in the second.
fn star(p: &Painter, middle: Pos2, to: impl Fn(f32) -> Vec2, inks: [Color32; 2], empty: Color32) {
    for (letter, degrees, _) in DIRECTIONS {
        let (far, ink) = match letter {
            "N" => (LONG, inks[0]),
            "S" => (LONG, inks[1]),
            _ => (SHORT, inks[1]),
        };
        let tip = middle + to(degrees) * far;
        for (side, fill) in [(45.0, ink), (-45.0, empty)] {
            let waist = middle + to(degrees + side) * WAIST;
            p.add(Shape::convex_polygon(vec![middle, tip, waist], fill, Stroke::new(1.0, ink)));
        }
    }
}
