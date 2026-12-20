//! What the plots say of the samples under the pointer: the cursors, and their readouts.
//!
//! The plot under the pointer has plotcore's crosshair on the sample nearest to the pointer, and
//! says what it is beside it. With Multi Cursor on every plot has such a crosshair, on the sample
//! nearest in time to that one, and says what every series in it is at there: those the
//! crosshair is not on are marked, their values beside them. Values whose boxes would meet are
//! one box, a line for each.
//!
//! A box is where it hides the least: not under the pointer, not over a sample that is marked,
//! and off the lines of the crosshair if it can be.
//!
//! The time is said where the crosshair meets the x axis, and nowhere else.
//!
//! The boxes are Carbon's inverse: white on the dark theme, black on the light one.

use egui::{pos2, vec2, Color32, CornerRadius, Painter, Pos2, Rangef, Rect, Stroke, Vec2};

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
/// A series' colour left of its line, the circle its plot's name has it in, and the room after
/// it.
pub const SWATCH: f32 = 4.0;
const SWATCH_GAP: f32 = 6.0;
/// From a sample to its box, past the ring around it.
const REACH: f32 = 10.0;
/// Boxes closer than this are one.
const APART: f32 = 2.0;
/// From the x axis to the time on it, and what is around that: as high as the axis' numbers,
/// which it covers.
const TIME_DROP: f32 = 3.0;
const TIME_PAD: Vec2 = vec2(6.0, 1.0);
/// The ring of a crosshair and its line, as plotcore draws them.
const RING: f32 = 2.0;
const RING_LINE: f32 = 2.0;

/// How wide a line is besides its text.
fn beside(line: &Line) -> f32 {
    if line.colour.is_some() {
        2.0 * SWATCH + SWATCH_GAP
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
            // An edge, or a colour made for the other ground is lost on this one.
            let edge = Stroke::new(1.0, ink.gamma_multiply(0.5));
            p.circle(pos2(x + SWATCH, y), SWATCH, c, edge);
        }
        let g = galley(p, &line.text, ink);
        carbon::paint_centred(p, x + beside(line), y, g, 0.0, ink);
    }
}

/// The ground of a readout and what is written on it: the inverse of the theme's.
pub fn inverse(t: &Tokens) -> (Color32, Color32) {
    (t.layer_selected_inverse, t.text_inverse)
}

/// The times where these crosshairs meet the x axis, the foot of `pane`, each given by its x and
/// what its time is called: in boxes under it, inside `figure`, beside each other and in their
/// order. Where two are at the same time, it is said once.
pub fn times(
    p: &Painter,
    t: &Tokens,
    pane: Rect,
    figure: Rect,
    at: &[(f32, String)],
) -> Vec<Readout> {
    let (ground, ink) = inverse(t);
    let same = |a: usize, b: usize| at[a].1 == at[b].1 && (at[a].0 - at[b].0).abs() < 0.5;
    let mut order: Vec<usize> = (0..at.len()).collect();
    order.sort_by(|&a, &b| at[a].0.total_cmp(&at[b].0));
    order.dedup_by(|b, a| same(*a, *b));
    let galleys: Vec<_> = order.iter().map(|&i| galley(p, &at[i].1, ink)).collect();
    let width = |i: usize| galleys[i].size().x.ceil() + 2.0 * TIME_PAD.x;
    let wanted: Vec<_> = order.iter().enumerate().map(|(k, &i)| (at[i].0, width(k))).collect();
    let lefts = side_by_side(&wanted, figure.x_range());
    let rect = |k: usize| {
        let size = vec2(wanted[k].1, LINE_H + 2.0 * TIME_PAD.y);
        Rect::from_min_size(pos2(lefts[k].round(), pane.bottom() + TIME_DROP), size)
    };
    for (k, g) in galleys.into_iter().enumerate() {
        let rect = rect(k);
        p.rect_filled(rect, CornerRadius::ZERO, ground);
        carbon::paint_centred(p, rect.left() + TIME_PAD.x, rect.center().y, g, 0.0, ink);
    }
    let said = |i: usize| order.iter().position(|&o| same(o, i)).unwrap_or(0);
    let readout = |(i, (_, text)): (usize, &(f32, String))| Readout {
        rect: rect(said(i)),
        lines: vec![Line { colour: None, text: text.clone() }],
    };
    at.iter().enumerate().map(readout).collect()
}

/// How large the box of something that is said in those colours is.
pub fn tag_size(p: &Painter, text: &str) -> Vec2 {
    let wide = galley(p, text, Color32::WHITE).size().x.ceil();
    vec2(wide + 2.0 * TIME_PAD.x, LINE_H + 2.0 * TIME_PAD.y)
}

/// Say something in a box like that of a time, which is `rect`.
pub fn tag(p: &Painter, t: &Tokens, rect: Rect, text: &str) {
    let (ground, ink) = inverse(t);
    p.rect_filled(rect, CornerRadius::ZERO, ground);
    let g = galley(p, text, ink);
    carbon::paint_centred(p, rect.left() + TIME_PAD.x, rect.center().y, g, 0.0, ink);
}

/// The left edges of boxes wanted around these places, each with its width, from left to right:
/// off each other and inside of `span`, as long as there is room for that.
fn side_by_side(wanted: &[(f32, f32)], span: Rangef) -> Vec<f32> {
    const GAP: f32 = 1.0;
    let inside = |x: f32, w: f32| (x - w / 2.0).min(span.max - w).max(span.min);
    let mut lefts: Vec<f32> = wanted.iter().map(|&(x, w)| inside(x, w)).collect();
    for i in 1..lefts.len() {
        lefts[i] = lefts[i].max(lefts[i - 1] + wanted[i - 1].1 + GAP);
    }
    // Back from the right end, where that moved them out of it.
    let mut end = span.max;
    for (left, &(_, w)) in lefts.iter_mut().zip(wanted).rev() {
        *left = left.min(end - w).max(span.min);
        end = *left - GAP;
    }
    lefts
}

/// Those of a plot whose x axis has no numbers: inside of `pane`, at its foot. The boxes of the
/// samples are to be above them.
pub fn times_inside(p: &Painter, t: &Tokens, pane: Rect, at: &[(f32, String)]) -> Vec<Readout> {
    times(p, t, above_time(pane), pane, at)
}

/// What is left of a pane over the time at its foot.
pub fn above_time(pane: Rect) -> Rect {
    pane.with_max_y(pane.bottom() - LINE_H - 2.0 * (TIME_PAD.y + TIME_DROP))
}

/// The colours plotcore draws a crosshair in: of its lines, and of the ring on the sample.
#[derive(Clone, Copy, Debug)]
pub struct Hairs {
    pub lines: Color32,
    pub ring: Color32,
}

/// A crosshair on `at`, as plotcore draws the one under the pointer.
pub fn crosshair(p: &Painter, pane: Rect, at: Pos2, hairs: Hairs) {
    let ppp = p.pixels_per_point();
    let whole = |v: f32| (v * ppp).floor() / ppp + 0.5 / ppp;
    let stroke = Stroke::new(1.0, hairs.lines);
    p.hline(pane.x_range(), whole(at.y), stroke);
    p.vline(whole(at.x), pane.y_range(), stroke);
    p.circle_stroke(at, RING, Stroke::new(RING_LINE, hairs.ring));
}

/// What the samples of a plot are at, each said beside it, the crosshair on the one at `cross`.
/// Where the `pointer` is, if it is on this plot, and the boxes other cursors have there.
pub fn beside_samples(
    p: &Painter,
    t: &Tokens,
    pane: Rect,
    cross: usize,
    pointer: Option<Pos2>,
    others: &[Rect],
    notes: &[Note],
) -> Vec<Readout> {
    for (_, n) in notes.iter().enumerate().filter(|(i, _)| *i != cross) {
        let ink = n.line.colour.unwrap_or(t.icon_primary);
        p.circle(n.at, 3.5, ink, Stroke::new(1.5, t.icon_primary));
    }
    // From top to bottom, as they are in a box.
    let mut order: Vec<usize> = (0..notes.len()).collect();
    order.sort_by(|&a, &b| notes[a].at.y.total_cmp(&notes[b].at.y));
    let said = |members: &[usize]| -> Vec<Line> {
        members.iter().map(|&i| notes[order[i]].line.clone()).collect()
    };
    let at: Vec<Pos2> = order.iter().map(|&i| notes[i].at).collect();
    let dodge = Dodge { pointer, cross: notes.get(cross).map(|n| n.at), others };
    place(&at, pane, dodge, |members| size_of(p, &said(members)))
        .into_iter()
        .map(|(members, rect)| {
            let lines = said(&members);
            paint_box(p, t, rect, &lines);
            Readout { rect, lines }
        })
        .collect()
}

/// What boxes stay off besides the samples: the pointer, the lines of the crosshair, and the
/// boxes of other cursors.
#[derive(Clone, Copy, Debug, Default)]
pub struct Dodge<'a> {
    pub pointer: Option<Pos2>,
    pub cross: Option<Pos2>,
    pub others: &'a [Rect],
}

impl Dodge<'_> {
    /// The pointer's arrow, which hangs down to the right from where it points.
    fn arrow(&self) -> Option<Rect> {
        self.pointer.map(|p| Rect::from_min_max(p - vec2(4.0, 4.0), p + vec2(16.0, 22.0)))
    }

    /// How bad it is to have a box at `rect`: under the pointer it cannot be read, over a sample
    /// it hides what it is about, and over a line of the crosshair it only looks worse.
    fn cost(&self, rect: Rect, samples: &[Pos2]) -> f32 {
        let pointer = self.arrow().is_some_and(|a| a.intersects(rect));
        let over = samples.iter().filter(|&&s| rect.expand(RING + 2.0).contains(s)).count();
        let lines = self.cross.map_or(0, |c| {
            usize::from(rect.x_range().contains(c.x)) + usize::from(rect.y_range().contains(c.y))
        });
        let others = self.others.iter().filter(|o| o.expand(APART).intersects(rect)).count();
        1000.0 * f32::from(u8::from(pointer))
            + 200.0 * others as f32
            + 100.0 * over as f32
            + 10.0 * lines as f32
    }
}

/// Boxes for what stands at `at`, from top to bottom, each inside `pane` beside what it is of:
/// which of `at` is in which, and where it is. `size` is that of the box of some of them. Samples
/// so close that boxes right beside them would meet are said in one box; so are two for which
/// there is no room apart.
pub fn place(
    at: &[Pos2],
    pane: Rect,
    dodge: Dodge<'_>,
    size: impl Fn(&[usize]) -> Vec2,
) -> Vec<(Vec<usize>, Rect)> {
    let within = |p: Pos2, size: Vec2| {
        let x = p.x.min(pane.right() - size.x).max(pane.left());
        let y = p.y.min(pane.bottom() - size.y).max(pane.top());
        Rect::from_min_size(pos2(x, y), size)
    };
    let around =
        |members: &[usize]| Rect::from_points(&members.iter().map(|&i| at[i]).collect::<Vec<_>>());
    let mean =
        |members: &[usize]| members.iter().map(|&i| at[i].y).sum::<f32>() / members.len() as f32;
    let one = |boxes: &mut Vec<(Vec<usize>, Rect)>, (i, j): (usize, usize)| {
        let (other, _) = boxes.remove(j);
        let members = &mut boxes[i].0;
        members.extend(other);
        members.sort_unstable();
    };

    // Those close together: boxes right beside them, right of them or where the pane ends left.
    let beside = |members: &[usize]| {
        let (size, of) = (size(members), around(members));
        let right = of.right() + REACH;
        let x = if right + size.x <= pane.right() { right } else { of.left() - REACH - size.x };
        within(pos2(x, mean(members) - size.y / 2.0), size)
    };
    let mut boxes: Vec<_> = (0..at.len()).map(|i| (vec![i], beside(&[i]))).collect();
    while let Some(pair) = meeting(&boxes) {
        one(&mut boxes, pair);
        boxes[pair.0].1 = beside(&boxes[pair.0].0);
    }

    // Then each where it hides the least, the ones before it among what it is not to hide.
    loop {
        for i in 0..boxes.len() {
            let (before, rest) = boxes.split_at_mut(i);
            let (members, rect) = &mut rest[0];
            let size = size(members);
            let of = around(members);
            let (right, left) = (of.right() + REACH, of.left() - REACH - size.x);
            let (above, below) = (of.top() - REACH - size.y, of.bottom() + REACH);
            let level = mean(members) - size.y / 2.0;
            // In the order they are taken in, all else being equal: the quarters a crosshair
            // leaves around its sample, then right beside it, over its line, then past the
            // pointer.
            let mut places = vec![
                pos2(right, above),
                pos2(right, below),
                pos2(left, above),
                pos2(left, below),
                pos2(right, level),
                pos2(left, level),
            ];
            if let Some(arrow) = dodge.arrow().map(|a| a.expand(APART)) {
                places.extend([
                    pos2(right, arrow.bottom()),
                    pos2(right, arrow.top() - size.y),
                    pos2(arrow.right(), level),
                    pos2(arrow.left() - size.x, level),
                ]);
            }
            let judged = places.into_iter().map(|p| {
                let rect = within(p, size);
                // Moved to be in the pane it is not quite beside its sample any more.
                let moved = if (rect.min - p).length() > 0.5 { 20.0 } else { 0.0 };
                let met = before.iter().any(|(_, r)| r.expand(APART).intersects(rect));
                let met = if met { 500.0 } else { 0.0 };
                (rect, met + moved + dodge.cost(rect, at))
            });
            let best = judged.reduce(|a, b| if b.1 < a.1 { b } else { a });
            *rect = best.map_or(*rect, |(r, _)| r);
        }
        let Some(pair) = meeting(&boxes) else { return boxes };
        one(&mut boxes, pair);
    }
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
        dodging(at, Dodge::default())
    }

    fn dodging(at: &[Pos2], dodge: Dodge<'_>) -> Vec<(Vec<usize>, Rect)> {
        let boxes = place(at, PANE, dodge, size);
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
        assert_eq!((r.left(), r.bottom()), (210.0, 140.0));
        // Left of it where there is no room at its right.
        assert_eq!(placed(&[pos2(480.0, 150.0)])[0].1.right(), 470.0);
        // Below it where there is none above, and in the pane though the sample is past it.
        assert_eq!(placed(&[pos2(200.0, 50.0)])[0].1.top(), 60.0);
        assert_eq!(placed(&[pos2(200.0, 900.0)])[0].1.bottom(), 250.0);
        assert!(placed(&[]).is_empty());
    }

    #[test]
    fn times_are_beside_each_other_in_their_order() {
        let at = |xs: &[f32]| {
            let wanted: Vec<_> = xs.iter().map(|&x| (x, 40.0)).collect();
            side_by_side(&wanted, Rangef::new(0.0, 200.0))
        };
        assert_eq!(at(&[]), [0.0; 0]);
        assert_eq!(at(&[50.0, 120.0]), [30.0, 100.0]);
        assert_eq!(at(&[50.0, 60.0]), [30.0, 71.0]);
        // Never out of the figure.
        assert_eq!(at(&[5.0, 10.0]), [0.0, 41.0]);
        assert_eq!(at(&[185.0, 195.0]), [119.0, 160.0]);
        // More than there is room for are still in it.
        let many = at(&[20.0, 60.0, 100.0, 140.0, 160.0, 180.0]);
        assert!(many.iter().all(|&x| (0.0..=160.0).contains(&x)), "{many:?}");
        assert!(many.is_sorted(), "{many:?}");
    }

    #[test]
    fn a_box_stays_off_those_of_other_cursors() {
        let at = [pos2(200.0, 150.0)];
        let first = placed(&at)[0].1;
        let others = [first];
        let second = dodging(&at, Dodge { others: &others, ..Dodge::default() })[0].1;
        assert!(!second.intersects(first), "{first:?} {second:?}");
    }

    #[test]
    fn a_box_dodges_the_pointer_the_crosshair_and_the_samples() {
        // Wherever the pointer is around a sample, and wherever in the pane that is.
        for (x, y) in [(300.0, 150.0), (104.0, 54.0), (496.0, 246.0), (104.0, 246.0), (496.0, 54.0)]
        {
            let at = pos2(x, y);
            for (dx, dy) in [(0.0, 0.0), (20.0, -20.0), (20.0, 20.0), (-20.0, -20.0), (-20.0, 20.0)]
            {
                let pointer = (at + vec2(dx, dy)).clamp(PANE.min, PANE.max);
                let dodge = Dodge { pointer: Some(pointer), cross: Some(at), others: &[] };
                let r = dodging(&[at], dodge)[0].1;
                assert!(!dodge.arrow().unwrap().intersects(r), "{at:?} {pointer:?}: {r:?}");
                assert!(!r.expand(RING).contains(at), "{at:?} {pointer:?}: {r:?}");
                if at == pos2(300.0, 150.0) {
                    assert!(!r.x_range().contains(x) && !r.y_range().contains(y), "{r:?}");
                }
            }
        }
        // Another sample's box is off the crosshair's line too: it goes below its sample.
        let at = [pos2(200.0, 120.0), pos2(200.0, 150.0)];
        let boxes = dodging(&at, Dodge { pointer: None, cross: Some(at[0]), others: &[] });
        assert!(boxes.iter().all(|(_, r)| !r.y_range().contains(120.0)), "{boxes:?}");
        assert_eq!(boxes.len(), 2);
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
