//! Highlights on a map ([`crate::highlights`]): a point is a ring on the path its series was
//! recorded on, a moment a short bar across that, and a stretch of time is around the path for as
//! long as it lasted. They are over every path, and faint where the plots do not show that time.
//! Those attached to time are on every path.
//!
//! Each that is in view has its label, a stretch beside whatever part of it that is: where they go
//! is found by [`super::labels`]. Those of one result that say the same and are at one place, as
//! many peaks are once all of a drive is in view, share one, which says how many they are.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use egui::epaint::{TessellationOptions, Tessellator};
use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, Vec2};
use tsmodel::Track;

use super::bands::{parts, right_of_line, Bands, Ground, OnScreen, CASING, FAINT};
use super::labels::{self, Kept, Placed, Spot, Wanted};
use super::line::{thinned, Line};
use super::map::{self, Shown, BRIGHT_W};
use super::route::{Route, Seen};
use super::PathKey;
use crate::carbon::{self, Mark};
use crate::files::FileId;
use crate::highlights;
use crate::post::Span;
use crate::same::Same;

/// How wide what is around a stretch of a path is.
const AROUND: f32 = BRIGHT_W + 2.0 * (CASING + 3.0);
/// The ring of a point, how far a bar goes to either side of the path, or past the series that are
/// beside that, and how wide both are.
const RING: f32 = 5.5;
const BAR: f32 = 7.0;
const PAST: f32 = 4.0;
const WIDE: f32 = 2.0;
/// How near to one another those that say the same are that share a label.
const SAME: f32 = 40.0;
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

/// The longest first: one that is inside of another is over it, and not under it where nobody would
/// see that there are two.
pub(super) fn by_length(
    spans: impl Iterator<Item = ([f64; 2], Color32)>,
) -> Vec<([f64; 2], Color32)> {
    let mut all: Vec<_> = spans.collect();
    all.sort_by(|([a, b], _), ([c, d], _)| (d - c).total_cmp(&(b - a)));
    all
}

/// What is to be seen of a stretch that others are painted over: from when to when, and whether it
/// begins and ends there.
#[derive(Debug, PartialEq)]
pub(super) struct Piece {
    /// Which of them it is of.
    pub of: usize,
    pub times: [f64; 2],
    pub ends: [bool; 2],
    /// Its sides are to be seen, and not only that it ends there: that is seen inside of one that is
    /// over it as well.
    pub sides: bool,
}

/// What is to be seen of each of some stretches of a path, of which every one is painted over those
/// before it. Many can be inside of one another: all there is to paint is no longer than the path,
/// however many they are.
pub(super) fn pieces(all: &[([f64; 2], Color32)]) -> Vec<Piece> {
    let mut out = Vec::new();
    // What those are over that come later, in order, each apart from the next.
    let mut over: Vec<[f64; 2]> = Vec::new();
    for (of, &([a, b], _)) in all.iter().enumerate().rev() {
        let first = over.partition_point(|o| o[1] < a);
        let end = first + over[first..].partition_point(|o| o[0] <= b);
        let mut put = |[from, to]: [f64; 2], ends, sides| {
            out.push(Piece { of, times: [from, to], ends, sides });
        };
        if first == end {
            put([a, b], [true; 2], true);
            over.insert(first, [a, b]);
            continue;
        }
        let there = &over[first..end];
        let mut from = a;
        for &[start, stop] in there {
            if start > from {
                put([from, start], [from == a, start == b], true);
            }
            from = from.max(stop);
        }
        if from < b {
            put([from, b], [from == a, true], true);
        }
        let inside = |time: f64| there.iter().any(|o| o[0] < time && time < o[1]);
        let ends = [a, b].map(inside);
        if ends != [false; 2] {
            put([a, b], ends, false);
        }
        let all = [a.min(there[0][0]), b.max(there[there.len() - 1][1])];
        over.splice(first..end, [all]);
    }
    out.reverse();
    out
}

/// What is around the stretches of all paths, over everything there is on the map: where one was
/// under a path that comes by later nobody would see it. Those of paths with series beside them are
/// around these as well. `place` is where on the screen something on the map is, and `to_map` where
/// on that a place is.
pub(super) fn paint_stretches(
    p: &Painter,
    shown: &[Shown],
    lines: &[&Arc<Line>],
    bands: &mut Bands,
    ground: &Ground,
    place: impl Fn([f64; 2]) -> Pos2,
    to_map: impl Fn([f64; 2]) -> [f64; 2] + Copy + Send + Sync + 'static,
) {
    around_lines(p, (shown, lines), bands, ground, &place, to_map);
    bands.frame(p, shown, ground, place, to_map);
}

/// What is around the stretches of the paths without series beside them.
fn around_lines(
    p: &Painter,
    (shown, lines): (&[Shown], &[&Arc<Line>]),
    bands: &mut Bands,
    ground: &Ground,
    place: impl Fn([f64; 2]) -> Pos2,
    to_map: impl Fn([f64; 2]) -> [f64; 2] + Copy + Send + Sync + 'static,
) {
    let mut look = Stretched { ground: *ground, pixels: p.pixels_per_point(), paths: Vec::new() };
    let mut those = Vec::new();
    for (s, line) in shown.iter().zip(lines).filter(|(s, _)| !s.is_banded()) {
        let spans: Vec<_> = spans(s, ground.dark).collect();
        if !spans.is_empty() {
            look.paths.push((Same::of(line), s.colour, s.window, spans));
            those.push((s, *line));
        }
    }
    let many = those.iter().map(|(_, line)| line.at.len()).sum();
    let (kept, jobs) = bands.stretched(many);
    let Some((_, first)) = those.first() else {
        *kept = Default::default();
        return;
    };
    let [x0, x1, y0, y1] = first.area;
    let from = [[x0, y0], [x1, y0], [x0, y1]].map(to_map);
    let on = OnScreen { from, to: from.map(&place) };
    let stretches = || Stretches {
        paths: those.iter().map(|(s, line)| ((*s).clone(), (*line).clone())).collect(),
        ground: *ground,
    };
    if ground.outlines {
        p.extend(stretches().shapes(place, to_map, |run| run, basemap::round_off));
        return;
    }
    // One by one, and not with the discs that are in the texture of the fonts.
    let options = p.ctx().tessellation_options(|options| *options);
    let options = TessellationOptions { prerasterized_discs: false, ..options };
    let mut tessellator = Tessellator::new(p.pixels_per_point(), options, [1; 2], Vec::new());
    let make = move |stretches: &Stretches| {
        let mut mesh = Mesh::default();
        let place = |at| on.place(at);
        for shape in stretches.shapes(place, to_map, |run| thinned(&run), basemap::round_off_few) {
            tessellator.tessellate_shape(shape, &mut mesh);
        }
        mesh
    };
    p.extend(kept.mesh(look, on, jobs.as_ref(), stretches, make).map(Shape::Mesh));
}

/// What the stretches of the paths without series beside them are painted like: of each such path
/// its line, its colour, what the plots show of it, and from when to when they are, in what colour.
#[derive(PartialEq)]
pub(super) struct Stretched {
    ground: Ground,
    pixels: f32,
    paths: Vec<StretchedPath>,
}

type StretchedPath = (Same<Line>, Color32, [f64; 2], Vec<([f64; 2], Color32)>);

/// What that is made of, for whatever thread does.
struct Stretches {
    paths: Vec<(Shown, Arc<Line>)>,
    ground: Ground,
}

impl Stretches {
    /// All of it, the first below: `seen` leaves out what cannot be told apart of the places a
    /// line goes through, and `round_off` puts dots at its ends and where it turns.
    fn shapes(
        &self,
        place: impl Fn([f64; 2]) -> Pos2,
        to_map: impl Fn([f64; 2]) -> [f64; 2],
        seen: impl Fn(Vec<Pos2>) -> Vec<Pos2>,
        round_off: impl Fn(&mut Vec<Shape>, Stroke),
    ) -> Vec<Shape> {
        let ground = &self.ground;
        let mut shapes = Vec::new();
        // First where the plots do not show it.
        for now in [false, true] {
            // The path keeps something of the ground around it: it can have the same colour.
            let edge = if now { ground.colour } else { ground.pale };
            let edge = Stroke::new((BRIGHT_W + 2.0 * CASING) * ground.wider, edge);
            for (s, line) in &self.paths {
                let own = match now {
                    true => Stroke::new(BRIGHT_W * ground.wider, s.colour),
                    false => map::faint(s, ground.pale, ground.wider),
                };
                let all = by_length(spans(s, ground.dark));
                let all = pieces(&all).into_iter().filter(|piece| piece.sides).flat_map(|piece| {
                    let ink = all[piece.of].1;
                    parts(piece.times, s.window).map(move |part| (part, ink))
                });
                for ((times, _, shows), ink) in all {
                    if shows != now {
                        continue;
                    }
                    let around =
                        Stroke::new(AROUND * ground.wider, ground.highlight_where(ink, now));
                    let there = line.between(times, |t| s.track.at(t).map(&to_map));
                    let runs = there.split(|at| at[0].is_nan()).filter(|run| run.len() > 1);
                    let runs: Vec<Vec<Pos2>> =
                        runs.map(|run| seen(run.iter().map(|at| place(*at)).collect())).collect();
                    for stroke in [around, edge, own] {
                        let mut line =
                            runs.iter().map(|at| Shape::line(at.clone(), stroke)).collect();
                        round_off(&mut line, stroke);
                        shapes.extend(line);
                    }
                }
            }
        }
        shapes
    }
}

/// Where the labels were, by the path and the highlight they are of.
type WereAt = HashMap<(PathKey, (FileId, usize)), Kept>;

/// The labels as they were drawn last. As long as nothing about them is other than it was they are
/// not looked for again, and else each stays where it was if it can.
#[derive(Clone, Default)]
pub(super) struct Labels {
    kept: WereAt,
    found: Option<(Asked, Arc<Found>)>,
}

/// What the marks and the labels depend on.
#[derive(Clone, PartialEq)]
struct Asked {
    look: Look,
    pane: Rect,
    pixels: f32,
    avoid: Vec<Rect>,
    paths: Vec<AskedPath>,
}

/// A path in that: which, along what, in which color, what of it is seen, how many series are beside
/// it, and what is highlighted on it.
type AskedPath = (PathKey, Same<Track>, Color32, [f64; 2], usize, Vec<highlights::Group>);

/// How a map is seen that highlights are marked on.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Look {
    pub dark: bool,
    /// The paths are so many times as wide as on the screen.
    pub wider: f32,
    /// The series beside them are on the left of them.
    pub left: bool,
    /// By how much roads are moved, and what tells where the map is.
    pub moves: [Vec2; 2],
    pub view: [f64; 5],
}

/// What is highlighted, as it is on a map.
struct Found {
    marks: Vec<MarkAt>,
    labels: Vec<Said>,
    drawn: Vec<Drawn>,
}

/// The mark of a point, or of a moment if it has no value: a line across from one end to the other.
struct MarkAt {
    at: Pos2,
    across: Option<[Vec2; 2]>,
    ink: Color32,
    path: Color32,
}

/// A label where it is.
struct Said {
    says: String,
    look: Mark,
    ink: Color32,
    placed: Placed,
}

/// A label, as it is found out what all of them are.
struct Label {
    /// The highlights it is of, by their numbers in what was drawn.
    of: Vec<usize>,
    /// The path it is on, and what it says.
    on: usize,
    says: String,
    look: Mark,
    ink: Color32,
    spot: Spot,
    /// What is seen of a stretch, and from when to when it was.
    seen: Option<(Seen, [f64; 2])>,
}

impl Label {
    fn long(&self) -> f32 {
        self.seen.as_ref().map_or(0.0, |(seen, _)| seen.long)
    }
}

/// Mark them all, and label them. `lines` are the paths on the map, `on_screen` is where a place on
/// that is, and `at` where a path was at a time, at a place of it. `labels` are those that were
/// drawn last, and `avoid` is what else is on the map that they are not to be on.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint(
    p: &Painter,
    pane: Rect,
    (shown, lines): (&[Shown], &[&Arc<Line>]),
    look: Look,
    on_screen: impl Fn([f64; 2]) -> Pos2,
    at: impl Fn(&PathKey, [f64; 2], f64) -> Option<Pos2>,
    labels: &mut Labels,
    avoid: &[Rect],
) -> Vec<Drawn> {
    let path = |s: &Shown| {
        let bands = s.bands.len();
        (s.key.clone(), map::track_id(s), s.colour, s.window, bands, s.groups.clone())
    };
    let asked = Asked {
        look,
        pane,
        pixels: p.pixels_per_point(),
        avoid: avoid.to_vec(),
        paths: shown.iter().map(path).collect(),
    };
    let found = match labels.found.take().filter(|(of, _)| *of == asked) {
        Some((_, found)) => found,
        None => {
            let found = find(p, pane, (shown, lines), look, on_screen, at, &labels.kept, avoid);
            labels.kept = found.1;
            Arc::new(found.0)
        }
    };
    found.paint(p, look);
    let drawn = found.drawn.clone();
    labels.found = Some((asked, found));
    drawn
}

/// Find where all of them are, and where their labels go.
#[allow(clippy::too_many_arguments)]
fn find(
    p: &Painter,
    pane: Rect,
    (shown, lines): (&[Shown], &[&Arc<Line>]),
    Look { dark, wider, left, .. }: Look,
    on_screen: impl Fn([f64; 2]) -> Pos2,
    at: impl Fn(&PathKey, [f64; 2], f64) -> Option<Pos2>,
    kept: &WereAt,
    avoid: &[Rect],
) -> (Found, WereAt) {
    let t = carbon::tokens(dark);
    let mut out: Vec<Drawn> = Vec::new();
    let mut all: Vec<Label> = Vec::new();
    // Those that share a label, by what it says: the last of them there.
    let mut same: HashMap<(FileId, bool, String), Vec<usize>> = HashMap::new();
    // Of those that are at one place and look the same only the first can be seen.
    let mut had = HashSet::new();
    let mut marks: Vec<Rect> = avoid.to_vec();
    let mut points = Vec::new();
    let routes = shown.iter().zip(lines).map(|(s, line)| {
        let place = |time: f64| at(&s.key, s.track.at(time)?, time);
        let any = s.groups.iter().any(|group| group.each().next().is_some());
        any.then(|| Route::new((&*s.track, &**line), pane, &on_screen, place))
    });
    let routes: Vec<Option<Route<_>>> = routes.collect();
    for (on, (s, route)) in shown.iter().zip(&routes).enumerate() {
        let Some(route) = route else { continue };
        // To the left and to the right of the way it goes.
        let reach = match (s.bands.len(), [PAST + 1.0, right_of_line(s.bands.len()) * wider + PAST])
        {
            (0, _) => [BAR; 2],
            (_, [line, bands]) if left => [bands, line],
            (_, reach) => reach,
        };
        let each = s.groups.iter().flat_map(|group| group.each().map(move |each| (group, each)));
        for (group, (of, h, span)) in each {
            let (seen, spot) = match span {
                Span::At(time) => {
                    let Some(at) = route.at(time) else { continue };
                    (None, Spot { at, way: route.way(time), time })
                }
                Span::From(a, b) => {
                    let Some((seen, spot)) = route.seen([a, b]) else { continue };
                    (Some((seen, [a, b])), spot)
                }
            };
            let Spot { at, way, time } = spot;
            let look = group.look(h, dark);
            let ink = match (s.window[0]..=s.window[1]).contains(&time) {
                true => look.ink,
                false => t.background.lerp_to_gamma(look.ink, FAINT),
            };
            let stretch = seen.is_some();
            let cell = ((at.x * 2.0) as i32, (at.y * 2.0) as i32, h.y.is_some(), ink);
            if !stretch && had.insert(cell) {
                let left = way.rot90();
                let across = h.y.is_none().then_some([left * reach[0], -left * reach[1]]);
                points.push(MarkAt { at, across, ink, path: s.colour });
                marks.push(Rect::from_center_size(at, Vec2::splat(2.0 * RING)));
            }
            let n = out.len();
            out.push(Drawn { path: s.key.clone(), of, at, label: None });
            let short = highlights::short(h);
            let says = group.label(&short);
            if says.is_empty() {
                continue;
            }
            let there = same.entry((of.0, stretch, says.clone().into_owned())).or_default();
            let long = seen.as_ref().map_or(0.0, |(seen, _)| seen.long);
            let near = |l: &&usize| {
                let l = &all[**l];
                l.on == on && l.long().max(long) < SAME && l.spot.at.distance(at) < SAME
            };
            if let Some(&l) = there.iter().rev().find(near) {
                all[l].of.push(n);
                continue;
            }
            there.push(all.len());
            let says = says.into_owned();
            all.push(Label { of: vec![n], on, says, look, ink, spot, seen });
        }
    }

    let key = |l: &Label| (shown[l.on].key.clone(), out[l.of[0]].of);
    for l in all.iter_mut().filter(|l| l.of.len() > 1) {
        l.says = format!("{} ×{}", l.says, l.of.len());
    }
    let want = |l: &Label| {
        let was = kept.get(&key(l)).and_then(|kept| {
            let Some((_, [a, b])) = l.seen else { return Some((l.spot, *kept)) };
            // Beside the same moment of it, if that is still one of it and in view.
            let time = Some(kept.time).filter(|time| (a..=b).contains(time))?;
            let at = routes[l.on].as_ref()?.at(time)?;
            Some((Spot { at, time, ..l.spot }, *kept))
        });
        Wanted { size: highlights::tag(p, &l.says).1, spot: l.spot, long: l.long(), was }
    };
    let wanted: Vec<Wanted> = all.iter().map(want).collect();
    let more = |i: usize| {
        let of = all[i].seen.as_ref().zip(routes[all[i].on].as_ref());
        of.map(|((seen, _), route)| route.spots(seen)).unwrap_or_default()
    };
    let placed = labels::place(pane, &wanted, (&marks, avoid.len()), more);
    let kept = all.iter().zip(&placed).map(|(l, placed)| (key(l), placed.kept())).collect();
    for (l, placed) in all.iter().zip(&placed) {
        for n in &l.of {
            out[*n].label = Some(placed.rect);
        }
        if let [only] = l.of[..] {
            out[only].at = placed.spot.at;
        }
    }
    let said =
        |(l, placed): (Label, Placed)| Said { says: l.says, look: l.look, ink: l.ink, placed };
    let labels = all.into_iter().zip(placed).map(said).collect();
    (Found { marks: points, labels, drawn: out }, kept)
}

impl Found {
    fn paint(&self, p: &Painter, look: Look) {
        let ground = carbon::tokens(look.dark).background;
        for &MarkAt { at, across, ink, path } in &self.marks {
            let Some(across) = across else {
                p.circle(at, RING, ground, Stroke::new(WIDE, ink));
                p.circle_filled(at, 2.0, path);
                continue;
            };
            let past = across.map(|to| at + to + to.normalized() * CASING);
            p.line_segment(past, Stroke::new(WIDE + 2.0 * CASING, ground));
            p.line_segment(across.map(|to| at + to), Stroke::new(WIDE, ink));
        }
        // The lines to what is farther off are under all labels.
        for Said { ink, placed, .. } in self.labels.iter().filter(|said| said.placed.far) {
            let ends = [placed.spot.at, placed.rect.clamp(placed.spot.at)];
            p.line_segment(ends, Stroke::new(1.0 + 2.0 * CASING, ground));
            p.line_segment(ends, Stroke::new(1.0, *ink));
        }
        for Said { says, look, placed, .. } in &self.labels {
            highlights::paint_tag(p, *look, placed.rect, highlights::tag(p, says).0);
        }
    }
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
    fn of_stretches_over_one_another_all_is_painted_once_that_is_seen() {
        let all = |spans: &[[f64; 2]]| -> Vec<([f64; 2], Color32)> {
            spans.iter().map(|span| (*span, Color32::RED)).collect()
        };
        let piece = |of, times, ends, sides| Piece { of, times, ends, sides };
        let sides = |of, times, ends| piece(of, times, ends, true);
        // One inside of the other, and one that is a moment inside of both.
        let nested = all(&[[0.0, 9.0], [3.0, 6.0], [5.0, 5.0]]);
        let is = [
            sides(0, [6.0, 9.0], [false, true]),
            sides(0, [0.0, 3.0], [true, false]),
            sides(1, [5.0, 6.0], [false, true]),
            sides(1, [3.0, 5.0], [true, false]),
            sides(2, [5.0, 5.0], [true, true]),
        ];
        assert_eq!(pieces(&nested), is);
        // One that ends inside of another: that is seen there.
        let across = [
            piece(0, [0.0, 6.0], [false, true], false),
            sides(0, [0.0, 4.0], [true, false]),
            sides(1, [4.0, 8.0], [true, true]),
        ];
        assert_eq!(pieces(&all(&[[0.0, 6.0], [4.0, 8.0]])), across);
        // The same twice is there once, and two one after the other are both there.
        assert_eq!(pieces(&all(&[[1.0, 2.0]; 2])), [sides(1, [1.0, 2.0], [true, true])]);
        let after = pieces(&all(&[[0.0, 2.0], [2.0, 4.0]]));
        let whole = [true, true];
        assert_eq!(after, [sides(0, [0.0, 2.0], whole), sides(1, [2.0, 4.0], whole)]);
        // However many there are, all of it is no longer than what they are over.
        let many: Vec<[f64; 2]> = (0..500)
            .map(|i| {
                let (at, half) = (f64::from((i * 37) % 500), 400.0 / f64::from(1 + i % 60));
                [at - half, at + half]
            })
            .collect();
        let many = by_length(all(&many).into_iter());
        let long = |[a, b]: [f64; 2]| b - a;
        let there: f64 =
            pieces(&many).iter().filter(|piece| piece.sides).map(|piece| long(piece.times)).sum();
        let ends = many
            .iter()
            .fold([f64::MAX, f64::MIN], |[a, b], ([from, to], _)| [a.min(*from), b.max(*to)]);
        assert!((there - long(ends)).abs() < 1e-6, "{there} of {ends:?}");
    }
}
