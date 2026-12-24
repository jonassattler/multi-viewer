//! Highlights on a map ([`crate::highlights`]): a point is a ring on the path its series was
//! recorded on, a moment a short bar across that, and a stretch of time is around the path for as
//! long as it lasted. Those attached to time are on every path.
//!
//! Each has its label beside it, away from the way the path goes there, and off every other. One
//! that finds no room for it has none, and says what it is under the pointer.

use std::borrow::Cow;
use std::collections::HashSet;

use egui::{Painter, Pos2, Rect, Shape, Stroke, Vec2};
use tsmodel::{Stay, Track};

use super::bands::{Bands, Ground, CASING};
use super::line::Line;
use super::map::{Shown, BRIGHT_W};
use super::PathKey;
use crate::carbon;
use crate::files::FileId;
use crate::highlights;
use crate::post::Span;

/// How wide what is around a stretch of a path is.
const AROUND: f32 = BRIGHT_W + 2.0 * (CASING + 3.0);
/// The ring of a point, how far a bar goes to either side of the path, and how wide both are.
const RING: f32 = 5.5;
const BAR: f32 = 7.0;
const WIDE: f32 = 2.0;
/// From the middle of a mark to its label.
const AWAY: f32 = 11.0;
/// More labels than this say nothing any more.
const MOST: usize = 120;
/// How near the pointer has to be to a mark.
const NEAR: f32 = 8.0;

/// A highlight as it was drawn: where, and its label.
#[derive(Clone, Debug)]
pub struct Drawn {
    pub path: PathKey,
    pub of: (FileId, usize),
    pub at: Pos2,
    pub label: Option<Rect>,
}

/// The stretches of a path that are highlighted, as its line has them on a map, on which `to_map`
/// says where a place is.
pub(super) fn stretches<'a>(
    s: &'a Shown,
    line: &'a Line,
    to_map: impl Fn([f64; 2]) -> [f64; 2] + 'a,
) -> impl Iterator<Item = Vec<[f64; 2]>> + 'a {
    spans(s).map(move |times| line.between(times, |t| s.track.at(t).map(&to_map)))
}

fn spans(s: &Shown) -> impl Iterator<Item = [f64; 2]> + '_ {
    s.groups.iter().flat_map(|group| group.each()).filter_map(|(.., span)| match span {
        Span::From(a, b) => Some([a, b]),
        Span::At(_) => None,
    })
}

/// How wide what is around a stretch is, so many times as wide as on the screen.
pub(super) fn width(wider: f32) -> f32 {
    AROUND * wider
}

/// What is around the stretches of the paths with series beside them, which are moved as those
/// are. It is to be under the bands, and is known once these are painted: they say how far.
pub(super) fn around_bands(
    shown: &[Shown],
    lines: &[&Line],
    bands: &Bands,
    place: impl Fn([f64; 2]) -> Pos2,
    to_map: impl Fn([f64; 2]) -> [f64; 2],
    ground: &Ground,
) -> Shape {
    let stroke = Stroke::new(width(ground.wider), ground.highlight);
    let mut out = Vec::new();
    for (s, line) in shown.iter().zip(lines).filter(|(s, _)| s.is_banded()) {
        for times in spans(s) {
            let there = line.timed_between(times, |t| s.track.at(t).map(&to_map));
            for run in there.split(|(at, _)| at[0].is_nan()).filter(|run| run.len() > 1) {
                let at = run.iter().map(|&(at, time)| place(at) + bands.moved(&s.key, time));
                let at: Vec<Pos2> = at.collect();
                let ends = [at[0], at[at.len() - 1]];
                out.push(Shape::line(at, stroke));
                out.extend(
                    ends.map(|at| Shape::circle_filled(at, stroke.width / 2.0, stroke.color)),
                );
            }
        }
    }
    Shape::Vec(out)
}

/// Mark them all, and label those there is room for. `at` is where a path was at a time, at a
/// place of it.
pub(super) fn paint(
    p: &Painter,
    dark: bool,
    pane: Rect,
    shown: &[Shown],
    at: impl Fn(&PathKey, [f64; 2], f64) -> Option<Pos2>,
) -> Vec<Drawn> {
    let t = carbon::tokens(dark);
    let mut out: Vec<Drawn> = Vec::new();
    // Which way the path goes at each, and what its label says.
    let mut says: Vec<(Vec2, Cow<str>)> = Vec::new();
    // Of those that are at one place only the first can be seen.
    let mut had = HashSet::new();
    let ink = t.post_highlight;
    for s in shown {
        let place = |time: f64| at(&s.key, s.track.at(time)?, time);
        let all = s.groups.iter().flat_map(|group| group.each().map(move |each| (group, each)));
        for (group, (of, h, span)) in all {
            let time = match span {
                Span::At(time) => Some(time),
                Span::From(a, b) => middle(&s.track, [a, b]),
            };
            let Some(at) = time.and_then(place).filter(|at| pane.contains(*at)) else { continue };
            let time = time.unwrap_or_default();
            let stretch = matches!(span, Span::From(..));
            let cell = ((at.x * 2.0) as i32, (at.y * 2.0) as i32, stretch, h.y.is_some());
            if !had.insert(cell) {
                continue;
            }
            let way = way(&s.track, time, at, place);
            if !stretch {
                if h.y.is_some() {
                    p.circle(at, RING, t.background, Stroke::new(WIDE, ink));
                    p.circle_filled(at, 2.0, s.colour);
                } else {
                    let to = way.rot90() * BAR;
                    let ends =
                        |more: f32| [at - to * (1.0 + more / BAR), at + to * (1.0 + more / BAR)];
                    p.line_segment(ends(CASING), Stroke::new(WIDE + 2.0 * CASING, t.background));
                    p.line_segment(ends(0.0), Stroke::new(WIDE, ink));
                }
            }
            out.push(Drawn { path: s.key.clone(), of, at, label: None });
            says.push((way, Cow::Owned(group.label(&highlights::short(h)).into_owned())));
        }
    }
    let mut taken: Vec<Rect> = Vec::new();
    let marks: Vec<Pos2> = out.iter().map(|d| d.at).collect();
    for (i, (d, (way, says))) in out.iter_mut().zip(says).enumerate() {
        if taken.len() == MOST {
            break;
        }
        if says.is_empty() {
            continue;
        }
        let (says, size) = highlights::tag(p, &says);
        let free = |rect: &Rect| {
            let clear = rect.expand(2.0);
            pane.contains_rect(*rect)
                && !taken.iter().any(|r| r.intersects(clear))
                && !marks.iter().enumerate().any(|(k, at)| k != i && clear.contains(*at))
        };
        if let Some(rect) = beside(d.at, way, size).into_iter().find(free) {
            highlights::paint_tag(p, dark, rect, says);
            taken.push(rect);
            d.label = Some(rect);
        }
    }
    out
}

/// The time at which half of the way of a stretch was gone; where it stood, half of the time. None
/// where the path has nothing of it.
fn middle(track: &Track, [a, b]: [f64; 2]) -> Option<f64> {
    let [first, last] = track.times();
    let (a, b) = (a.max(first), b.min(last));
    if a > b {
        return None;
    }
    let (from, to) = (track.distance_at(a), track.distance_at(b));
    let half = track.time_at((from + to) / 2.0, Stay::Reached);
    let still = to - from <= track.length() * 1e-9;
    Some(if still { (a + b) / 2.0 } else { half.clamp(a, b) })
}

/// Which way a path goes on the screen at a time: from a little before to a little after.
fn way(track: &Track, time: f64, at: Pos2, place: impl Fn(f64) -> Option<Pos2>) -> Vec2 {
    /// Seen by where it was so many points before and after.
    const ON: f32 = 8.0;
    let (far, here) = (track.length(), track.distance_at(time));
    let mut best = Vec2::ZERO;
    for k in 0..=20 {
        let on = far * 0.5f64.powi(k);
        let to = |d: f64| place(track.time_at(d.clamp(0.0, far), Stay::Reached)).unwrap_or(at);
        let goes = to(here + on) - to(here - on);
        if goes.length() < ON && best != Vec2::ZERO {
            break;
        }
        if goes != Vec2::ZERO {
            best = goes;
        }
    }
    if best == Vec2::ZERO {
        Vec2::RIGHT
    } else {
        best.normalized()
    }
}

/// Where the label of a mark can be: around it, first where the path does not go.
fn beside(at: Pos2, way: Vec2, size: Vec2) -> [Rect; 8] {
    let step = std::f32::consts::TAU / 8.0;
    // From the top on, clockwise: of two that are as good it is the upper one, and the right one.
    let mut to = [0, 1, 7, 2, 6, 3, 5, 4].map(|i| Vec2::angled(i as f32 * step - step * 2.0));
    let along = |to: &Vec2| (to.dot(way).abs() * 100.0).round() as i32;
    to.sort_by_key(along);
    to.map(|to| {
        // Its nearest side is as far away as that, not its middle.
        let half = size / 2.0;
        Rect::from_center_size((at + to * AWAY + to * half).round(), size)
    })
}

/// The one the pointer is on: on its label, or at its mark.
pub(super) fn under(drawn: &[Drawn], at: Pos2) -> Option<(FileId, usize)> {
    let label = drawn.iter().find(|d| d.label.is_some_and(|r| r.contains(at)));
    let off = |d: &&Drawn| d.at.distance(at);
    let near = || drawn.iter().filter(|d| off(d) <= NEAR).min_by(|a, b| off(a).total_cmp(&off(b)));
    label.or_else(near).map(|d| d.of)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_is_beside_the_path_and_not_on_it() {
        let (at, size) = (Pos2::new(100.0, 100.0), Vec2::new(60.0, 18.0));
        for way in [Vec2::RIGHT, Vec2::DOWN, Vec2::new(0.6, 0.8), Vec2::new(0.6, -0.8)] {
            let first = beside(at, way, size)[0];
            for k in -200..=200 {
                assert!(!first.contains(at + way * k as f32), "{way:?}: {first:?}");
            }
        }
        // Above a path that goes to the right, and at the right of one that goes down.
        assert!(beside(at, Vec2::RIGHT, size)[0].bottom() < at.y);
        assert!(beside(at, Vec2::DOWN, size)[0].left() > at.x);
    }

    #[test]
    fn a_stretch_is_labelled_where_half_of_its_way_was_gone() {
        // Slow at first, then ten times as fast, and it stands from 20 on.
        let at = |i: i32| f64::from(i.min(10) + 10 * (i.min(20) - 10).max(0));
        let track = Track::new((0..=30).map(|i| (f64::from(i), at(i), 0.0)), |_| [1.0; 2]).unwrap();
        assert_eq!(middle(&track, [0.0, 10.0]), Some(5.0));
        assert_eq!(middle(&track, [0.0, 20.0]), Some(14.5));
        assert_eq!(middle(&track, [22.0, 28.0]), Some(25.0));
        assert_eq!(middle(&track, [-50.0, 10.0]), Some(5.0));
        assert_eq!(middle(&track, [40.0, 50.0]), None);
    }
}
