//! What the plots say of the samples under the pointer: the cursor and its readouts.
//!
//! The plot under the pointer has plotcore's crosshair on the sample nearest to the pointer,
//! and says what it is in its top left corner; a group drawn in one figure says it of every
//! series it draws, each beside its colour. With Multi Cursor on, the other plots have a
//! cursor at the pointer's time too: the sample of each of their series nearest to that time
//! is marked, and its value stands beside it. Values whose boxes would meet are one box, a
//! line for each.
//!
//! A time is said once, in the corner of the plot under the pointer. Another value says its
//! own only where that is another time to the eye, a pixel or more away from it.
//!
//! The boxes are Carbon's inverse: white on the dark theme, black on the light one.

use egui::{pos2, vec2, Color32, CornerRadius, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};

use crate::carbon::{self, Tokens};

/// A line of a readout: what it says, beside the colour of the series it says it of.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub colour: Option<Color32>,
    pub text: String,
}

/// A value beside its sample: the sample in window coordinates, and what is said of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub at: Pos2,
    pub line: Line,
}

/// A readout as drawn: its box and its lines. Kept from the last frame, for the tests.
#[derive(Clone, Debug, PartialEq)]
pub struct Readout {
    pub rect: Rect,
    pub lines: Vec<Line>,
}

/// Around what a box says, at its sides and above and below it.
const PAD: Vec2 = vec2(8.0, 4.0);
/// A line's height: Carbon's for 12 px text.
const LINE_H: f32 = 16.0;
/// A series' colour left of its line -- as Carbon's chart tooltips have it -- and the room
/// after it.
const SWATCH: Vec2 = vec2(4.0, 12.0);
const SWATCH_GAP: f32 = 6.0;
/// From a sample to its box, past the ring around it.
const REACH: f32 = 10.0;
/// Boxes closer than this are one.
const APART: f32 = 2.0;
/// From the pane's corner to the box in it.
const CORNER: f32 = 8.0;

/// How wide a line is besides its text.
fn beside(line: &Line) -> f32 {
    if line.colour.is_some() {
        SWATCH.x + SWATCH_GAP
    } else {
        0.0
    }
}

fn galley(p: &Painter, text: &str, ink: Color32) -> std::sync::Arc<egui::Galley> {
    p.layout_no_wrap(text.to_owned(), carbon::mono(carbon::LABEL), ink)
}

/// The size of the box `lines` are said in.
fn size_of(p: &Painter, lines: &[Line]) -> Vec2 {
    let width = lines
        .iter()
        .map(|l| beside(l) + galley(p, &l.text, Color32::WHITE).size().x)
        .fold(0.0, f32::max);
    vec2(width.ceil(), LINE_H * lines.len() as f32) + 2.0 * PAD
}

/// A box with its lines.
fn paint_box(p: &Painter, t: &Tokens, rect: Rect, lines: &[Line]) {
    let (ground, ink) = inverse(t);
    p.rect_filled(rect, CornerRadius::ZERO, ground);
    for (i, line) in lines.iter().enumerate() {
        let y = rect.top() + PAD.y + LINE_H * (i as f32 + 0.5);
        let x = rect.left() + PAD.x;
        if let Some(c) = line.colour {
            let r = Rect::from_min_size(pos2(x, y - SWATCH.y / 2.0), SWATCH);
            // An edge, or a colour made for the other ground is lost on this one.
            let edge = Stroke::new(1.0, ink.gamma_multiply(0.5));
            p.rect(r.expand(1.0), CornerRadius::ZERO, c, edge, StrokeKind::Inside);
        }
        let g = galley(p, &line.text, ink);
        carbon::paint_centred(p, x + beside(line), y, g, 0.0, ink);
    }
}

/// The ground of a readout and what is written on it: the inverse of the theme's.
pub fn inverse(t: &Tokens) -> (Color32, Color32) {
    (t.layer_selected_inverse, t.text_inverse)
}

/// The readout in the corner of the pane under the pointer.
pub fn corner(p: &Painter, t: &Tokens, pane: Rect, lines: Vec<Line>) -> Option<Readout> {
    if lines.is_empty() {
        return None;
    }
    let rect = Rect::from_min_size(pane.min + Vec2::splat(CORNER), size_of(p, &lines));
    paint_box(p, t, rect, &lines);
    Some(Readout { rect, lines })
}

/// The cursor of a plot the pointer is not on: a line at the pointer's time, `x`, a ring
/// around each sample, and their values beside them.
pub fn beside_samples(
    p: &Painter,
    t: &Tokens,
    pane: Rect,
    x: f32,
    rule: Color32,
    mut notes: Vec<Note>,
) -> Vec<Readout> {
    let ppp = p.pixels_per_point();
    p.vline((x * ppp).floor() / ppp + 0.5 / ppp, pane.y_range(), Stroke::new(1.0, rule));
    notes.sort_by(|a, b| a.at.y.total_cmp(&b.at.y));
    for n in &notes {
        let ink = n.line.colour.unwrap_or(t.icon_primary);
        p.circle(n.at, 3.5, ink, Stroke::new(1.5, t.icon_primary));
    }
    let sizes = |members: &[usize]| {
        let lines: Vec<Line> = members.iter().map(|&i| notes[i].line.clone()).collect();
        size_of(p, &lines)
    };
    let at: Vec<Pos2> = notes.iter().map(|n| n.at).collect();
    let boxes = place(&at, pane, sizes);
    boxes
        .into_iter()
        .map(|(members, rect)| {
            let lines: Vec<Line> = members.iter().map(|&i| notes[i].line.clone()).collect();
            paint_box(p, t, rect, &lines);
            Readout { rect, lines }
        })
        .collect()
}

/// Boxes for what stands at `at`, from top to bottom, each inside `pane` beside what it is of:
/// which of `at` is in which, and where it is. `size` is that of the box of some of them. Two
/// that would meet are one, until none do.
pub fn place(at: &[Pos2], pane: Rect, size: impl Fn(&[usize]) -> Vec2) -> Vec<(Vec<usize>, Rect)> {
    let boxed = |members: Vec<usize>| {
        let size = size(&members);
        let xs = || members.iter().map(|&i| at[i].x);
        let (left, right) =
            (xs().fold(f32::INFINITY, f32::min), xs().fold(f32::NEG_INFINITY, f32::max));
        let y = members.iter().map(|&i| at[i].y).sum::<f32>() / members.len() as f32;
        // Right of the samples, or left of them where the pane ends.
        let x = if right + REACH + size.x <= pane.right() {
            right + REACH
        } else {
            left - REACH - size.x
        };
        let within = |v: f32, lo: f32, hi: f32| v.min(hi).max(lo);
        let min = pos2(
            within(x, pane.left(), pane.right() - size.x),
            within(y - size.y / 2.0, pane.top(), pane.bottom() - size.y),
        );
        (members, Rect::from_min_size(min, size))
    };
    let mut boxes: Vec<(Vec<usize>, Rect)> = (0..at.len()).map(|i| boxed(vec![i])).collect();
    while let Some((i, j)) = meeting(&boxes) {
        let (other, _) = boxes.remove(j);
        let (mut members, _) = boxes.remove(i);
        members.extend(other);
        members.sort_unstable();
        boxes.insert(i, boxed(members));
    }
    boxes
}

/// The first two boxes that meet.
fn meeting(boxes: &[(Vec<usize>, Rect)]) -> Option<(usize, usize)> {
    (0..boxes.len()).find_map(|i| {
        let reach = boxes[i].1.expand(APART);
        (i + 1..boxes.len()).find(|&j| reach.intersects(boxes[j].1)).map(|j| (i, j))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANE: Rect = Rect { min: pos2(100.0, 50.0), max: pos2(500.0, 250.0) };

    fn size(members: &[usize]) -> Vec2 {
        vec2(80.0, 8.0 + 16.0 * members.len() as f32)
    }

    fn placed(at: &[Pos2]) -> Vec<(Vec<usize>, Rect)> {
        let boxes = place(at, PANE, size);
        let mut seen: Vec<usize> = boxes.iter().flat_map(|(m, _)| m.clone()).collect();
        seen.sort_unstable();
        assert_eq!(seen, (0..at.len()).collect::<Vec<_>>(), "each is said once");
        for (i, (members, r)) in boxes.iter().enumerate() {
            assert!((r.size() - size(members)).length() < 1e-3, "{r:?}");
            assert!(PANE.contains_rect(*r), "{r:?}");
            for (_, other) in &boxes[i + 1..] {
                assert!(!r.intersects(*other), "{r:?} {other:?}");
            }
        }
        boxes
    }

    #[test]
    fn a_box_stands_beside_its_sample() {
        let boxes = placed(&[pos2(200.0, 150.0)]);
        let r = boxes[0].1;
        assert_eq!((r.left(), r.center().y), (210.0, 150.0));
        // Left of it where there is no room at its right.
        assert_eq!(placed(&[pos2(480.0, 150.0)])[0].1.right(), 470.0);
        // In the pane, though the sample is at its very top, or past it.
        assert_eq!(placed(&[pos2(200.0, 50.0)])[0].1.top(), 50.0);
        assert_eq!(placed(&[pos2(200.0, 900.0)])[0].1.bottom(), 250.0);
        assert!(placed(&[]).is_empty());
    }

    #[test]
    fn samples_close_together_are_said_in_one_box() {
        let boxes = placed(&[pos2(200.0, 100.0), pos2(200.0, 105.0), pos2(200.0, 200.0)]);
        assert_eq!(boxes.len(), 2);
        assert_eq!(boxes[0].0, [0, 1]);
        assert_eq!(boxes[1].0, [2]);
        // One box grows into the next, which joins it.
        let chain = placed(&[pos2(200.0, 100.0), pos2(200.0, 110.0), pos2(200.0, 134.0)]);
        assert_eq!(chain.len(), 1, "{chain:?}");
        assert_eq!(chain[0].0, [0, 1, 2], "from top to bottom");
        // All of them at the pane's edge.
        assert_eq!(placed(&[pos2(490.0, 55.0); 5]).len(), 1);
    }

    #[test]
    fn samples_far_apart_are_not() {
        assert_eq!(placed(&[pos2(200.0, 80.0), pos2(200.0, 150.0), pos2(200.0, 220.0)]).len(), 3);
        // As high, but apart in time.
        assert_eq!(placed(&[pos2(150.0, 150.0), pos2(300.0, 150.0)]).len(), 2);
    }
}
