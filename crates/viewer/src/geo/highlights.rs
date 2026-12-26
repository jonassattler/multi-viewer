//! Highlights on a map ([`crate::highlights`]): a point is a ring on the path its series was
//! recorded on, a moment a short bar across that, and a stretch of time is around the path for as
//! long as it lasted. They are over every path, and faint where the plots do not show that time.
//! Those attached to time are on every path.
//!
//! Each has its label beside it, away from the way the path goes there, and off every other. One
//! that finds no room for it has none, and says what it is under the pointer.

use std::borrow::Cow;
use std::collections::HashSet;

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2};
use tsmodel::{Stay, Track};

use super::bands::{parts, right_of_line, Bands, Ground, CASING, FAINT};
use super::line::Line;
use super::map::{self, Shown, BRIGHT_W};
use super::PathKey;
use crate::carbon::{self, Mark};
use crate::files::FileId;
use crate::highlights;
use crate::post::Span;

/// How wide what is around a stretch of a path is.
const AROUND: f32 = BRIGHT_W + 2.0 * (CASING + 3.0);
/// The ring of a point, how far a bar goes to either side of the path, or past the series that are
/// beside that, and how wide both are.
const RING: f32 = 5.5;
const BAR: f32 = 7.0;
const PAST: f32 = 4.0;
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

/// From when to when what is highlighted of a path was, but for what is only a moment, and in what
/// colour it is on a dark ground or on a light one.
pub(super) fn spans(s: &Shown, dark: bool) -> impl Iterator<Item = ([f64; 2], Color32)> + '_ {
    let of = move |group: &'_ highlights::Group| {
        let one = |(_, h, span)| (span, group.look(h, dark).ink);
        group.each().map(one).collect::<Vec<_>>()
    };
    s.groups.iter().flat_map(of).filter_map(|(span, ink)| match span {
        Span::From(a, b) => Some(([a, b], ink)),
        Span::At(_) => None,
    })
}

/// What is around the stretches of all paths, over everything there is on the map: where one was
/// under a path that comes by later nobody would see it. Those of paths with series beside them are
/// around these as well. `place` is where on the screen something on the map is, and `to_map` where
/// on that a place is.
pub(super) fn paint_stretches(
    p: &Painter,
    shown: &[Shown],
    lines: &[&Line],
    bands: &mut Bands,
    ground: &Ground,
    place: impl Fn([f64; 2]) -> Pos2,
    to_map: impl Fn([f64; 2]) -> [f64; 2],
) {
    let alone = || shown.iter().zip(lines).filter(|(s, _)| !s.is_banded());
    // First where the plots do not show it.
    for now in [false, true] {
        // The path keeps something of the ground around it: it can have the same colour.
        let edge = if now { ground.colour } else { ground.pale };
        let edge = Stroke::new((BRIGHT_W + 2.0 * CASING) * ground.wider, edge);
        for (s, line) in alone() {
            let own = match now {
                true => Stroke::new(BRIGHT_W * ground.wider, s.colour),
                false => map::faint(s, ground.pale, ground.wider),
            };
            let all = spans(s, ground.dark)
                .flat_map(|(span, ink)| parts(span, s.window).map(move |part| (part, ink)));
            for ((times, _, shows), ink) in all {
                if shows != now {
                    continue;
                }
                let around = Stroke::new(AROUND * ground.wider, ground.highlight_where(ink, now));
                let there = line.between(times, |t| s.track.at(t).map(&to_map));
                let runs = there.split(|at| at[0].is_nan()).filter(|run| run.len() > 1);
                let runs: Vec<Vec<Pos2>> =
                    runs.map(|run| run.iter().map(|at| place(*at)).collect()).collect();
                for stroke in [around, edge, own] {
                    let mut line = runs.iter().map(|at| Shape::line(at.clone(), stroke)).collect();
                    basemap::round_off(&mut line, stroke);
                    p.extend(line);
                }
            }
        }
    }
    bands.frame(p, shown, ground, place, to_map);
}

/// Mark them all, and label those there is room for. The paths are so many times as wide as on
/// the screen, the series beside them on the `left` of them or not, and `at` is where one was at a
/// time, at a place of it.
pub(super) fn paint(
    p: &Painter,
    dark: bool,
    pane: Rect,
    shown: &[Shown],
    (wider, left): (f32, bool),
    at: impl Fn(&PathKey, [f64; 2], f64) -> Option<Pos2>,
) -> Vec<Drawn> {
    let t = carbon::tokens(dark);
    let mut out: Vec<Drawn> = Vec::new();
    // Which way the path goes at each, what its label says, and what it is drawn in.
    let mut says: Vec<(Vec2, Cow<str>, Mark)> = Vec::new();
    // Of those that are at one place only the first can be seen.
    let mut had = HashSet::new();
    for s in shown {
        // To the left and to the right of the way it goes.
        let reach = match (s.bands.len(), [PAST + 1.0, right_of_line(s.bands.len()) * wider + PAST])
        {
            (0, _) => [BAR; 2],
            (_, [line, bands]) if left => [bands, line],
            (_, reach) => reach,
        };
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
            let look = group.look(h, dark);
            let ink = match (s.window[0]..=s.window[1]).contains(&time) {
                true => look.ink,
                false => t.background.lerp_to_gamma(look.ink, FAINT),
            };
            if !stretch {
                if h.y.is_some() {
                    p.circle(at, RING, t.background, Stroke::new(WIDE, ink));
                    p.circle_filled(at, 2.0, s.colour);
                } else {
                    let left = way.rot90();
                    let ends =
                        |more: f32| [at + left * (reach[0] + more), at - left * (reach[1] + more)];
                    p.line_segment(ends(CASING), Stroke::new(WIDE + 2.0 * CASING, t.background));
                    p.line_segment(ends(0.0), Stroke::new(WIDE, ink));
                }
            }
            out.push(Drawn { path: s.key.clone(), of, at, label: None });
            says.push((way, Cow::Owned(group.label(&highlights::short(h)).into_owned()), look));
        }
    }
    let mut taken: Vec<Rect> = Vec::new();
    let marks: Vec<Pos2> = out.iter().map(|d| d.at).collect();
    for (i, (d, (way, says, look))) in out.iter_mut().zip(says).enumerate() {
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
            highlights::paint_tag(p, look, rect, says);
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
