//! Where ribbons go on the screen that go along one another, or along themselves once more: a road
//! that is driven there and back, or a lap after the other.
//!
//! No receiver says twice that it is at quite the same place. Two times along a road are a few metres
//! apart, now more and now less, and now to one side and now to the other. Were each place looked at
//! by itself, some of a road would be one line and some of it two, as if something had happened there.
//! So it is asked once, for all that is on the map: is most of what goes along something else so near
//! to it that the two are over one another?
//!
//! - If so, all of it is drawn together, and that is taken generously: what is a good deal farther
//!   apart than that is still the same road.
//! - If not, nothing is moved at all, and everything is where it was recorded.
//!
//! So it is the one or the other wherever one looks, and changes as the map is zoomed. What is drawn
//! together has its place as on a printed map:
//!
//! - There and back share one line, with the bands of the one on its right side and those of the
//!   other on its left.
//! - The same way once more is right on top of the last time: of a lap there is all to be seen, or
//!   nothing. That of another path is to the right of it, for the two to be compared.
//!
//! It is always the later one that moves.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::ops::Range;

use egui::{Pos2, Vec2};

/// Two that are nearer than one of them is wide are taken for one road. Up to so many times that they
/// are drawn as one where that is done at all, and from the second on they are not; in between it is
/// the less the farther they are apart, for a road that forks to do so without a jump.
const FULL: f32 = 2.0;
const FREE: f32 = 3.0;
/// Where things are drawn together there is a little less needed for it to stay so: it does not go to
/// and fro at one place of the zoom.
const STAYS: f32 = 0.7;
/// Two ways go along one another if there is less than about 15° between them on the whole. Where
/// they do for most of a stretch it may be 30° for some of it.
const ALONG: f32 = 0.965;
const NEARLY: f32 = 0.866;
const MOSTLY: f32 = 0.6;
/// What crosses another one at a slant is as long near to it as farther off. A road is mostly near.
const CROSSES: f32 = 0.45;
/// So many steps are looked at in each square, the last ones: with more than that all of it is full
/// of lines, and nobody sees which of them is where.
const MANY: usize = 48;

/// A ribbon as it was recorded: where its steps begin and end on the screen, broken where one is not
/// a number, and how much there is to the right of its line.
pub struct Ribbon {
    pub at: Vec<Pos2>,
    pub wide: f32,
}

/// What all ribbons have in common: how far to the left of the way its line goes, and what is to be
/// between two of them.
#[derive(Clone, Copy)]
pub struct Look {
    pub line: f32,
    pub apart: f32,
}

/// By how much each place of each ribbon is to be moved for those that go along one another to be
/// drawn together; None where everything is to stay where it is. `was` is whether they were drawn
/// together until now.
pub fn together(ribbons: &[Ribbon], look: Look, was: bool) -> Option<Vec<Vec<Vec2>>> {
    let ways: Vec<Way> = ribbons.iter().map(|ribbon| Way::new(ribbon, look)).collect();
    let mut beside = beside(&ways, look);
    let mut stretches: Vec<Vec<Range<usize>>> = Vec::new();
    // How much of all there is goes along something right beside it, and how much a little off it.
    let (mut near, mut off) = (0.0, 0.0);
    for (way, beside) in ways.iter().zip(&mut beside) {
        let those = stretches_of(way, beside);
        near += those.iter().map(|stretch| stretch.near).sum::<f32>();
        off += those.iter().map(|stretch| stretch.off).sum::<f32>();
        stretches.push(those.into_iter().map(|stretch| stretch.places).collect());
    }
    let enough = if was { STAYS * off } else { off };
    if near == 0.0 || near < enough {
        return None;
    }
    let mut moved: Vec<Vec<Vec2>> = Vec::new();
    for (i, way) in ways.iter().enumerate() {
        let by = put(&ways, &moved, i, &beside[i], &stretches[i], look);
        debug_assert_eq!(by.len(), way.at.len());
        moved.push(by);
    }
    Some(moved)
}

/// A ribbon, with how far along it each of its places is, and which way it goes there on the whole.
struct Way<'a> {
    at: &'a [Pos2],
    along: Vec<f32>,
    goes: Vec<Vec2>,
    wide: f32,
    /// How wide it is with its line and what is to be between it and another one.
    needs: f32,
}

impl Way<'_> {
    fn new(ribbon: &Ribbon, look: Look) -> Way<'_> {
        let (at, wide) = (&ribbon.at[..], ribbon.wide);
        let needs = wide + 2.0 * look.line + look.apart;
        let n = at.len();
        let mut along = vec![0.0; n];
        for i in 1..n {
            let far = at[i - 1].distance(at[i]);
            // What comes after a break has nothing to do with what was before it.
            along[i] = along[i - 1] + if far.is_nan() { 8.0 * needs } else { far };
        }
        // Over less than that it would go where the noise of the receiver does.
        let whole = 2.0 * needs;
        let goes = |i: usize| {
            let near = |k: &usize| (along[*k] - along[i]).abs() <= whole && !at[*k].any_nan();
            let from = (0..i).rev().take_while(near).last().unwrap_or(i);
            let to = (i + 1..n).take_while(near).last().unwrap_or(i);
            (at[to] - at[from]).normalized()
        };
        let goes = (0..n).map(goes).collect();
        Way { at, along, goes, wide, needs }
    }

    /// It gets to where it is to be over so much of its way, to either side.
    fn eases(&self) -> f32 {
        FULL * self.needs
    }

    /// It is still beside the same one where there was none for so long.
    fn pauses(&self) -> f32 {
        self.needs
    }

    /// Whether it has come by once more, and is not only in a bend or where it turned round, so far
    /// along from where it is so near to itself. All that is that far behind has its place by then.
    fn is_back(&self, along: f32, far: f32) -> bool {
        along > (4.0 * far + 2.0 * self.wide).max(2.0 * self.eases() + self.pauses())
    }
}

/// A step of a way: which, where that ends in its places, and where it is.
#[derive(Clone, Copy)]
struct Step {
    of: usize,
    to: usize,
    ends: [Pos2; 2],
    /// How far from its end something beside it is at the most, squared.
    reach: f32,
}

/// The one that a place of a way goes along: a step of it, and how far into that; how far off it is;
/// and whether both go the same way.
#[derive(Clone, Copy, Debug)]
struct Beside {
    of: usize,
    to: usize,
    part: f32,
    off: f32,
    /// To the right of the other one, by the way that goes, as far as `off`.
    right: bool,
    same_way: bool,
    /// They go the same way as exactly as two on a road do.
    along: bool,
    /// The two are over one another if they are nearer than this, or taken for one road.
    needs: f32,
}

/// Tells squares apart, of which there are nine to ask for each place: all that a hash that nobody
/// can guess is good for is not needed here, and takes longer than everything else.
#[derive(Default)]
struct Quick(u64);

impl Hasher for Quick {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|&byte| self.write_i32(i32::from(byte)));
    }

    fn write_i32(&mut self, n: i32) {
        self.0 = (self.0.rotate_left(5) ^ u64::from(n as u32)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

/// What each place of each way goes along, of what there was before it.
fn beside(ways: &[Way], look: Look) -> Vec<Vec<Option<Beside>>> {
    let size = ways.iter().map(|way| FREE * way.needs).fold(1.0, f32::max);
    let square = |at: Pos2| ((at.x / size).floor() as i32, (at.y / size).floor() as i32);
    let mut squares: HashMap<(i32, i32), Vec<Step>, BuildHasherDefault<Quick>> = HashMap::default();
    let mut out = Vec::new();
    for (of, way) in ways.iter().enumerate() {
        let mut those = vec![None; way.at.len()];
        for i in 0..way.at.len() {
            if way.at[i].any_nan() {
                continue;
            }
            let (x, y) = square(way.at[i]);
            let around = (-1..=1).flat_map(|i| (-1..=1).map(move |j| (x + i, y + j)));
            let steps = around.filter_map(|square| squares.get(&square)).flatten();
            let mut best: Option<Beside> = None;
            for step in steps {
                // Most of what is in these squares is farther off than what is asked for.
                if way.at[i].distance_sq(step.ends[1]) > step.reach {
                    continue;
                }
                let Some(is) = goes_along(ways, (of, i), step, look) else { continue };
                // Beside another path that goes the same way, the last one of them: that is where
                // there is room. Else whatever is the nearest.
                let rank = |b: &Beside| if b.same_way && b.of != of { b.of + 1 } else { 0 };
                let better = best.is_none_or(|b| {
                    (rank(&is), -is.off).partial_cmp(&(rank(&b), -b.off))
                        == Some(std::cmp::Ordering::Greater)
                });
                if better {
                    best = Some(is);
                }
            }
            those[i] = best;
            if i == 0 || way.at[i - 1].any_nan() {
                continue;
            }
            // A step is not longer than some points, but where there are too many of them.
            let ends = [way.at[i - 1], way.at[i]];
            let long = ends[0].distance(ends[1]);
            let reach = (size + long) * (size + long);
            let parts = (long / size).ceil().clamp(1.0, 64.0) as usize;
            for part in 0..parts {
                let middle = ends[0].lerp(ends[1], (part as f32 + 0.5) / parts as f32);
                let those = squares.entry(square(middle)).or_default();
                if those.len() == MANY {
                    those.remove(0);
                }
                those.push(Step { of, to: i, ends, reach });
            }
        }
        out.push(those);
    }
    out
}

/// Whether a place, the `i`th of a way, goes along a step, and how.
fn goes_along(ways: &[Way], (of, i): (usize, usize), step: &Step, look: Look) -> Option<Beside> {
    let (way, other) = (&ways[of], &ways[step.of]);
    let dot = way.goes[i].dot(other.goes[step.to]);
    if dot.abs() < NEARLY {
        return None;
    }
    let ([from, to], at) = (step.ends, way.at[i]);
    let (long, since) = (to - from, at - from);
    let length = long.length();
    if length < 1e-3 {
        return None;
    }
    let part = (since.dot(long) / (length * length)).clamp(0.0, 1.0);
    let off = at.distance(from + long * part);
    let right = (long.x * since.y - long.y * since.x) / length;
    // Past an end of the other one it is not beside that.
    if off > right.abs() + 2.0 * look.apart {
        return None;
    }
    let needs = (way.needs + other.needs) / 2.0;
    let own = step.of == of && !way.is_back(way.along[i] - other.along[step.to], off);
    if own || off >= FREE * needs {
        return None;
    }
    // With the bands of both between their lines there is more to be over one another.
    let faces = dot < 0.0 && right > 0.0;
    let needs = if faces { way.wide + other.wide + look.apart } else { needs };
    Some(Beside {
        of: step.of,
        to: step.to,
        part,
        off,
        right: right > 0.0,
        same_way: dot > 0.0,
        along: dot.abs() > ALONG,
        needs,
    })
}

/// Some of a way that goes along another one from its first place to its last, but for pauses.
struct Stretch {
    places: Range<usize>,
    /// How much of it is right beside the other one, and how much is a little off it.
    near: f32,
    off: f32,
}

/// Those of a way: not where it only crosses something, nor where it is beside something for so
/// far off that this is another road.
fn stretches_of(way: &Way, beside: &mut [Option<Beside>]) -> Vec<Stretch> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < beside.len() {
        let Some(first) = beside[i] else {
            i += 1;
            continue;
        };
        let start = i;
        let (mut near, mut off, mut along) = (0.0, 0.0, 0.0);
        let (mut last, mut end) = (first, i + 1);
        // One that shares its line with another for a moment is beside it all the same.
        let alike = |b: &Beside| (b.of, b.same_way) == (first.of, first.same_way);
        while let Some(k) = (end..beside.len())
            .take_while(|&k| way.along[k] - way.along[end - 1] <= way.pauses())
            .find(|&k| beside[k].as_ref().is_some_and(alike))
        {
            let Some(is) = beside[k] else { break };
            beside[end..k].fill(None);
            let long = way.along[k] - way.along[end - 1];
            *(if is.off < is.needs { &mut near } else { &mut off }) += long;
            along += if is.along { long } else { 0.0 };
            (last, end) = (is, k + 1);
        }
        let all = near + off;
        // It was at the one side of it before, and is at the other after.
        let sides = first.right != last.right && first.off.min(last.off) > way.needs;
        let crosses = sides && near < CROSSES * all;
        let far = beside[start..end].iter().flatten().filter(|b| b.off > FULL * way.needs).count();
        let elsewhere = 2 * far > end - start;
        if all > 0.0 && along >= MOSTLY * all && !crosses && !elsewhere {
            out.push(Stretch { places: start..end, near, off });
        }
        i = end;
    }
    out
}

/// What each place of a way is to be moved by to be together with what it goes along, those before it
/// having been `moved`.
fn put(
    ways: &[Way],
    moved: &[Vec<Vec2>],
    of: usize,
    beside: &[Option<Beside>],
    stretches: &[Range<usize>],
    look: Look,
) -> Vec<Vec2> {
    let way = &ways[of];
    let (n, along, eases) = (way.at.len(), &way.along, way.eases());
    let mut wanted = vec![Vec2::ZERO; n];
    let mut own = vec![Vec2::ZERO; n];
    let mut once: Vec<Vec2> = Vec::with_capacity(n);
    let mut placed = 0;
    let mut each = stretches.iter().cloned().flatten().peekable();
    for i in 0..=n {
        // Those that all is known around have their place then, and what comes by later can be put
        // beside them.
        while placed < n && (i == n || along[placed] + 2.0 * eases < along[i]) {
            while once.len() < n && along[once.len()] <= along[placed] + eases {
                once.push(eased(|k| wanted[k], along, once.len(), eases));
            }
            // What that takes off where they bend is given back in the same way.
            let rest = eased(|k| wanted[k] - once[k], along, placed, 0.999 * eases);
            own[placed] = once[placed] + rest;
            placed += 1;
        }
        if each.next_if_eq(&i).is_none() {
            continue;
        }
        let place = |of_other: usize, k: usize| {
            let by = if of_other == of { own[k] } else { moved[of_other][k] };
            ways[of_other].at[k] + by
        };
        let to_be = |i: usize, b: &Beside| {
            let [from, to] = [b.to - 1, b.to].map(|k| place(b.of, k));
            let long = to - from;
            let mut foot = from + long * b.part;
            if b.same_way && b.of != of {
                let right = Vec2::new(-long.y, long.x).normalized();
                foot += right * (ways[b.of].wide + look.line + look.apart);
            }
            let much = (FREE - b.off / way.needs.max(1e-3)) / (FREE - FULL);
            (foot - way.at[i]) * much.clamp(0.0, 1.0)
        };
        wanted[i] = match &beside[i] {
            Some(b) => to_be(i, b),
            // In a pause it goes from where it was to where it will be.
            None => {
                let next = (i + 1..n).find_map(|k| Some((k, beside[k].as_ref()?)));
                let last = i.saturating_sub(1);
                let (k, b) = next.expect("a stretch ends beside something");
                let part = (along[i] - along[last]) / (along[k] - along[last]).max(1e-3);
                wanted[last] + (to_be(k, b) - wanted[last]) * part
            }
        };
    }
    own
}

/// What those around a place of a way are to be moved by, on the whole, the nearer ones the more.
fn eased(by: impl Fn(usize) -> Vec2, along: &[f32], i: usize, over: f32) -> Vec2 {
    let near = |k: usize| 1.0 - (along[k] - along[i]).abs() / over;
    let before = (0..i).rev().map(|k| (k, near(k))).take_while(|(_, near)| *near > 0.0);
    let after = (i..along.len()).map(|k| (k, near(k))).take_while(|(_, near)| *near > 0.0);
    let (sum, all) = before
        .chain(after)
        .fold((Vec2::ZERO, 0.0), |(sum, all), (k, near)| (sum + by(k) * near, all + near));
    sum / all
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: f32 = 6.0;
    const LOOK: Look = Look { line: 1.0, apart: 2.5 };
    /// What one of them needs: see [`Way::needs`].
    const NEEDS: f32 = WIDE + 2.0 + 2.5;

    /// Steps of 3 points to the right, or back, so far down as `y` has it.
    fn line(back: bool, y: impl Fn(f32) -> f32) -> Vec<Pos2> {
        let there = (0..400).map(|i| i as f32 * 3.0).map(|x| Pos2::new(x, y(x)));
        if back {
            there.rev().collect()
        } else {
            there.collect()
        }
    }

    /// Where these are drawn, one path after the other; None if they stay where they are.
    fn drawn(paths: &[Vec<Pos2>], was: bool) -> Option<Vec<Vec<Pos2>>> {
        let of = |at: &Vec<Pos2>| Ribbon { at: at.clone(), wide: WIDE };
        let ribbons: Vec<Ribbon> = paths.iter().map(of).collect();
        let moved = together(&ribbons, LOOK, was)?;
        let to = |at: &[Pos2], by: Vec<Vec2>| at.iter().zip(by).map(|(a, b)| *a + b).collect();
        Some(paths.iter().zip(moved).map(|(at, by)| to(at, by)).collect())
    }

    /// How far down one is, but for its ends.
    fn middle(at: &[Pos2]) -> Vec<f32> {
        at.iter().filter(|at| (100.0..1100.0).contains(&at.x)).map(|at| at.y).collect()
    }

    /// There, and back so far from that: one path, that turns round at its end.
    fn there_and_back(apart: impl Fn(f32) -> f32) -> Vec<Pos2> {
        let mut way = line(false, |_| 0.0);
        way.extend(line(true, apart));
        way
    }

    /// What a receiver is off by: some points, slowly to and fro.
    fn noise(x: f32) -> f32 {
        0.6 * (x / 90.0).sin() + 0.4 * (x / 37.0).cos()
    }

    #[test]
    fn there_and_back_share_a_line_whatever_side_they_are_at() {
        for apart in [-6.0, 0.0, 6.0] {
            let way = there_and_back(|x| apart + 3.0 * noise(x));
            let is = &drawn(std::slice::from_ref(&way), false).expect("one road")[0];
            // But for where it turns round, from where on the two are one line.
            assert_eq!(is[..380], way[..380], "the way there stays");
            for y in middle(&is[400..]) {
                assert!(y.abs() < 0.5, "{y} of {apart}");
            }
        }
    }

    #[test]
    fn a_road_is_all_one_line_or_all_of_it_is_two() {
        // From 2 to 15 metres apart, most at its beginning and at its end, looked at from ever
        // nearer: a metre is so many points.
        let apart = |x: f32| 8.5 + 6.5 * (x / 1200.0 * std::f32::consts::TAU).cos();
        let mut were = Vec::new();
        for i in 0..60 {
            let per = 0.1 * 1.08f32.powi(i);
            let way = there_and_back(|x| -apart(x) * per);
            let Some(is) = drawn(std::slice::from_ref(&way), false) else {
                were.push(false);
                continue;
            };
            were.push(true);
            let most =
                middle(&is[0][400..]).into_iter().fold(0.0, |most: f32, y| most.max(y.abs()));
            assert!(most < 1.0, "{most} off where a metre is {per} points");
        }
        // From far off it is one, from near by two, and it changes once.
        assert!(were[0] && !were[59]);
        assert_eq!(were.windows(2).filter(|w| w[0] != w[1]).count(), 1, "{were:?}");
    }

    #[test]
    fn it_does_not_go_to_and_fro_at_one_place_of_the_zoom() {
        // A little more of it off than near: as it was, whichever that is.
        let way = there_and_back(|x| if x < 540.0 { 5.0 } else { -14.0 });
        assert!(drawn(std::slice::from_ref(&way), false).is_none());
        assert!(drawn(std::slice::from_ref(&way), true).is_some());
        let way = there_and_back(|_| -14.0);
        assert!(drawn(&[way], true).is_none());
    }

    #[test]
    fn a_lap_is_right_on_the_last_one() {
        // Around and around, each lap a little off, and then past there.
        let lap = |i: i32| {
            let a = i as f32 * 0.03;
            let r = 100.0 + 3.0 * (a / 6.4).sin() + (a * 1.7).sin();
            Pos2::new(r * a.cos(), r * a.sin())
        };
        let laps: Vec<Pos2> = (0..840).map(lap).collect();
        let is = &drawn(&[laps], false).expect("one road")[0];
        let far = |at: &Pos2| at.to_vec2().length();
        let round = std::f32::consts::TAU / 0.03;
        for (i, at) in is.iter().enumerate().skip(240).take(560) {
            let first = &is[(i as f32 % round) as usize];
            assert!((far(at) - far(first)).abs() < 1.0, "{i}: {} {}", far(at), far(first));
        }
    }

    #[test]
    fn another_path_is_to_the_right_of_the_one_before_it() {
        // Three on one road, there and back, now to the one side of one another and now to the
        // other: beside the way there of the first is that of the next, and so it is on the way back.
        let paths = [0.0, 1.0, -1.0].map(|by| {
            let mut way = line(false, |x| by * 3.0 * noise(x));
            way.extend(line(true, |x| -2.0 + by * 2.0 * noise(x + 200.0)));
            way
        });
        let is = drawn(&paths, false).expect("one road");
        let beside = WIDE + LOOK.line + LOOK.apart;
        for (n, way) in is.iter().enumerate() {
            let to_be = n as f32 * beside;
            for y in middle(&way[..400]) {
                assert!((y - to_be).abs() < 0.7, "{n}: {y} there");
            }
            for y in middle(&way[400..]) {
                assert!((y + to_be).abs() < 0.7, "{n}: {y} back");
            }
        }
    }

    #[test]
    fn what_goes_across_or_is_only_a_bend_stays_where_it_is() {
        let across = |i: i32| Pos2::new(300.0, i as f32 * 3.0);
        let across: Vec<Pos2> = (-60..60).map(across).collect();
        assert!(drawn(&[line(false, |_| 0.0), across], true).is_none());
        // Nor is it pulled along where it crosses at a slant.
        for slope in [0.4, -0.3, 0.2] {
            let slant = line(slope < 0.0, |x| (x - 600.0) * slope);
            assert!(drawn(&[line(false, |_| 0.0), slant], true).is_none(), "{slope}");
        }
        // Roundabouts, whose other side is near.
        for r in [5.0, 9.0, 12.0, 14.0, 20.0] {
            let step = 3.0 / r;
            let n = (std::f32::consts::TAU / step) as i32;
            let around = |i: i32| Vec2::angled(i as f32 * step) * r;
            let around: Vec<Pos2> = (0..n).map(|i| Pos2::ZERO + around(i)).collect();
            assert!(drawn(&[around], true).is_none(), "{r}");
        }
    }

    #[test]
    fn another_road_that_is_farther_off_is_left_alone() {
        // The way back is on the road itself, and another path is on one that goes along it.
        let way = there_and_back(|x| -3.0 + noise(x));
        let other = line(false, |x| 2.5 * NEEDS + 2.0 * noise(x));
        let is = drawn(&[way, other.clone()], false).expect("one road there and back");
        assert_eq!(is[1], other);
        assert!(middle(&is[0][400..]).iter().all(|y| y.abs() < 0.5));
    }

    #[test]
    fn it_gets_there_little_by_little() {
        // Back, from far off to right beside it and away again: two roads that meet for a while.
        let meet = |x: f32| -4.0 - ((x - 600.0) / 60.0).powi(2);
        let way = there_and_back(meet);
        let is = &drawn(std::slice::from_ref(&way), true).expect("one road")[0];
        let on = is[400..].iter().filter(|at| (at.x - 600.0).abs() < 150.0);
        assert!(on.clone().count() > 90 && on.clone().all(|at| at.y.abs() < 0.7));
        for i in 402..is.len() {
            let (is, was) = (is[i] - is[i - 1], way[i] - way[i - 1]);
            assert!(is.dot(was) > 0.0 && (is - was).length() < 1.5 * was.length(), "{i}: {is:?}");
        }
        // Far from there it is where it was.
        let away = |i: &usize| (way[*i].x - 600.0).abs() > 450.0;
        assert!((400..800).filter(away).all(|i| is[i].distance(way[i]) < 0.1));
        // A break in it changes nothing.
        let mut broken = there_and_back(|_| -5.0);
        broken[600] = Pos2::new(f32::NAN, f32::NAN);
        let is = &drawn(&[broken], false).expect("one road")[0];
        let but = middle(&is[400..]).into_iter().filter(|y| !y.is_nan());
        assert!(but.clone().count() > 300 && but.into_iter().all(|y| y.abs() < 1e-3));
    }

    #[test]
    fn where_it_is_not_seen_for_a_moment_which_way_it_goes_it_stays_on_the_line() {
        // A kink in the way back, as a receiver has it under a bridge.
        let kink = |x: f32| -4.0 - 12.0 * (-((x - 600.0) / 9.0).powi(2)).exp();
        let is = &drawn(&[there_and_back(kink)], false).expect("one road")[0];
        let on = middle(&is[400..]);
        assert!(on.iter().all(|y| y.abs() < 4.0), "{on:?}");
    }
}
