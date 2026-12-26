//! Roads that were driven more than once: there and back, lap after lap, or by two paths.
//!
//! No receiver says twice that it is at quite the same place. Two times along a road are some metres
//! apart, now more and now less, and seen from far off they are a line that is wider in one place
//! than in the next. There they are drawn as one line, that of the first time.
//!
//! But a line on a map says where something was. If it goes anywhere as the map is zoomed, nobody
//! can trust any of it. So the zoom has no say in what is moved, and where to:
//!
//! - What is one road is found out once, on the ground: ways that go along one another for a while,
//!   no farther apart than two receivers are off and a road is wide.
//! - So is by how much each place is to be moved for the two to be one line, which is never more
//!   than they are apart.
//! - All of it is moved, or nothing is: nothing where that could be seen, all of it once it is no
//!   more than [`UNSEEN`] points, and in between all of it by the same share, so that there is no
//!   zoom at which a line jumps.
//!
//! No line is ever farther than those few points from where it was recorded, whatever the zoom is,
//! and however many series are beside it.
//!
//! The roads also say on which side of its way the series of a path are the least in the way of one
//! another. Where one drives on the right it is the right side: there and back have theirs on the
//! outer sides of the road then. Who goes on the left has them on the inner sides like that, one
//! over the other where the map is near, and each on the other side of the one line where it is not.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::ops::Range;

/// Two ways along one road are no farther apart than so many metres.
pub const ROAD: f64 = 20.0;
/// Where nobody says what a path is given in, it is such a part of how far all of them reach.
pub const PART: f64 = 1.0 / 250.0;
/// How many points a line can be off without anybody seeing it: hardly more than it is wide.
pub const UNSEEN: f64 = 3.0;

/// The places of a way are so far from one another, in parts of how wide a road is.
pub const STEP: f64 = 0.25;
/// More places than this are not looked at: those there are are farther apart then.
pub const MANY: usize = 60_000;

/// Two ways go along one another if there is less than about 25° between them on the whole.
const ALONG: f64 = 0.9;
/// A way comes by a place again only after so many times as much as a road is wide. What is nearer
/// is a bend, or where it turned round.
const AGAIN: f64 = 3.0;
/// Two ways that go along one another for less than that do so by chance.
const WHILE: f64 = 3.0;
/// What goes across another way at a slant is as long far from it as near to it. Along a road this
/// much of it is near.
const NEAR: f64 = 0.7;
/// So much of all that goes along something is as near to it as that is said to be: what is left
/// is where a road forks, and where a receiver was lost for a moment.
const USUAL: f64 = 0.9;
/// So many times as much has to speak for the left side as for the right one.
const CLEARLY: f64 = 2.0;
/// So many steps are looked at in each square, the last ones: with more than that all of it is full
/// of lines, and nobody sees which of them is where.
const MOST: usize = 48;

/// A path in steps on the map, broken where a place is not a number, with when it was at each.
pub struct Way {
    pub at: Vec<[f64; 2]>,
    pub time: Vec<f64>,
    /// How wide a road is at the most, as the map has it there.
    pub road: f64,
}

/// By how much each of some ways is to be moved on the map for a road that was driven more than
/// once to be one line.
#[derive(Default)]
pub struct Roads {
    moved: Vec<Moved>,
    /// How far apart the ways along one road are: by no more than that is anything moved.
    apart: f64,
    /// How much there is between there and back, right of the way there and left of it, on a map
    /// whose y goes down.
    sides: [f64; 2],
}

/// That of a way: at some times, ascending ones.
struct Moved {
    time: Vec<f64>,
    by: Vec<[f64; 2]>,
}

impl Roads {
    pub fn new(ways: &[Way]) -> Roads {
        let walks: Vec<Walk> = ways.iter().map(Walk::new).collect();
        let mut links = links(&walks);
        let roads: Vec<Vec<Range<usize>>> =
            walks.iter().zip(&mut links).map(|(walk, links)| stretches(walk, links)).collect();
        let parts = || {
            let of = walks.iter().zip(&roads).enumerate();
            of.flat_map(|(n, (walk, roads))| roads.iter().map(move |road| (n, walk, road)))
        };
        let mut sides = [0.0; 2];
        for (n, walk, road) in parts() {
            for i in road.clone().skip(1) {
                let Some(link) = links[n][i] else { continue };
                let long = walk.along[i] - walk.along[i - 1];
                sides[usize::from(link.facing < 0.0)] += link.facing.abs() * long;
            }
        }
        // How far apart ways on one road are: how far each is from the first of them. One that is
        // half as far from another as a road is wide has a road of its own, for who goes along it.
        let first = to_first(
            &walks,
            &links,
            |by, road| {
                if length(by) > road / 2.0 {
                    [0.0; 2]
                } else {
                    by
                }
            },
        );
        let mut all = Vec::new();
        for (n, walk, road) in parts() {
            let long = |i: usize| walk.along[i] - walk.along[i - 1];
            let far = |i: usize| Some((length(first[n][i]?), long(i)));
            all.extend(road.clone().skip(1).filter_map(far));
        }
        let apart = usual(all);
        // Then each goes to where that is drawn which it goes along.
        let mut by = to_first(&walks, &links, |by, _| kept(by, apart));
        for (n, walk, road) in parts() {
            bridge(&walk.along[road.clone()], &mut by[n][road.clone()]);
        }
        let moved = walks.iter().zip(by).map(|(walk, by)| {
            let by: Vec<[f64; 2]> =
                by.into_iter().map(|by| by.map_or([0.0; 2], |by| kept(by, apart))).collect();
            let there = |i: &usize| !walk.way.time[*i].is_nan();
            let places = || (0..by.len()).filter(there);
            Moved {
                time: places().map(|i| walk.way.time[i]).collect(),
                by: places().map(|i| walk.eased(&by, i)).collect(),
            }
        });
        Roads { moved: moved.collect(), apart, sides }
    }

    /// Whether the series beside the paths are to be on the left of the way these went, and not on
    /// the right. `up` is whether the y of the map goes up.
    pub fn left(&self, up: bool) -> bool {
        let [right, left] = self.sides;
        let [inner, outer] = if up { [left, right] } else { [right, left] };
        inner > CLEARLY * outer
    }

    /// Which share of that is done where what the map is given in is `per` points long: none of it
    /// where it could be seen, and all of it from where on nobody can. `wider` is as how many times
    /// as large as on the screen everything is.
    pub fn share(&self, per: f64, wider: f64) -> f64 {
        if self.apart <= 0.0 {
            return 0.0;
        }
        (2.0 - self.apart * per / (UNSEEN * wider)).clamp(0.0, 1.0)
    }

    /// By how much the `n`th way is to be moved on the map at a time, if all of it is done.
    pub fn moved(&self, n: usize, time: f64) -> [f64; 2] {
        let Some(Moved { time: times, by }) = self.moved.get(n) else { return [0.0; 2] };
        let after = times.partition_point(|&t| t <= time);
        let Some(i) = after.checked_sub(1) else { return [0.0; 2] };
        let Some(&next) = times.get(after) else { return by[i] };
        between(by[i], by[after], (time - times[i]) / (next - times[i]))
    }
}

/// A way, with how far along it each of its places is, and which way it goes there on the whole.
struct Walk<'a> {
    way: &'a Way,
    along: Vec<f64>,
    goes: Vec<[f64; 2]>,
}

impl Walk<'_> {
    fn new(way: &Way) -> Walk<'_> {
        let (at, road) = (&way.at, way.road);
        let n = at.len();
        let mut along = vec![0.0; n];
        for i in 1..n {
            let far = length(from_to(at[i - 1], at[i]));
            // What comes after a break has nothing to do with what was before it.
            along[i] = along[i - 1] + if far.is_nan() { 2.0 * AGAIN * road } else { far };
        }
        let goes = |i: usize| {
            // Over less than that it would go where the noise of the receiver does. The places next
            // to it are asked in any case.
            let near = |k: &usize| {
                !at[*k][0].is_nan() && (k.abs_diff(i) == 1 || (along[*k] - along[i]).abs() <= road)
            };
            let from = (0..i).rev().take_while(near).last().unwrap_or(i);
            let to = (i + 1..n).take_while(near).last().unwrap_or(i);
            let way = from_to(at[from], at[to]);
            let far = length(way);
            way.map(|v| if far > 0.0 { v / far } else { 0.0 })
        };
        let goes = (0..n).map(goes).collect();
        Walk { way, along, goes }
    }

    /// What those around a place are moved by, on the whole, the nearer ones the more: where a road
    /// begins and ends it gets there little by little.
    fn eased(&self, by: &[[f64; 2]], i: usize) -> [f64; 2] {
        let near = |k: usize| 1.0 - (self.along[k] - self.along[i]).abs() / self.way.road;
        let before = (0..i).rev().map(|k| (k, near(k))).take_while(|(_, near)| *near > 0.0);
        let after = (i..by.len()).map(|k| (k, near(k))).take_while(|(_, near)| *near > 0.0);
        let (sum, all) = before.chain(after).fold(([0.0; 2], 0.0), |([x, y], all), (k, near)| {
            ([x + by[k][0] * near, y + by[k][1] * near], all + near)
        });
        sum.map(|v| v / all)
    }
}

/// A step of a way: which, where that ends in its places, and where it is.
#[derive(Clone, Copy)]
struct Step {
    of: usize,
    to: usize,
    ends: [[f64; 2]; 2],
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
        bytes.iter().for_each(|&byte| self.write_i64(i64::from(byte)));
    }

    fn write_i64(&mut self, n: i64) {
        self.0 = (self.0.rotate_left(5) ^ n as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

/// What a place of a way is the nearest to, of all that came along there before.
#[derive(Clone, Copy)]
struct Link {
    /// The way, the place that the step ends at, and in which part of that step it is.
    of: usize,
    to: usize,
    part: f64,
    /// From the place to there.
    by: [f64; 2],
    /// How far it is to the right of that, if it goes the other way.
    facing: f64,
}

/// Of each place of each way what it goes along, None where that is nothing that was there before.
fn links(walks: &[Walk]) -> Vec<Vec<Option<Link>>> {
    let size = walks.iter().map(|walk| walk.way.road).fold(f64::MIN_POSITIVE, f64::max);
    let square = |[x, y]: [f64; 2]| ((x / size).floor() as i64, (y / size).floor() as i64);
    let mut squares: HashMap<(i64, i64), Vec<Step>, BuildHasherDefault<Quick>> = HashMap::default();
    let mut out = Vec::new();
    for (of, walk) in walks.iter().enumerate() {
        let at = &walk.way.at;
        let mut links = vec![None; at.len()];
        for i in 0..at.len() {
            if at[i][0].is_nan() {
                continue;
            }
            let (x, y) = square(at[i]);
            let around = (-1..=1).flat_map(|i| (-1..=1).map(move |j| (x + i, y + j)));
            let steps = around.filter_map(|square| squares.get(&square)).flatten();
            let nearest = steps
                .filter_map(|step| Some((step, goes_along(walks, (of, i), step)?)))
                .min_by(|(_, (a, _)), (_, (b, _))| a.total_cmp(b));
            links[i] = nearest.map(|(step, (_, part))| {
                let by = from_to(at[i], between(step.ends[0], step.ends[1], part));
                let goes = walks[step.of].goes[step.to];
                let facing = match dot(walk.goes[i], goes) < 0.0 {
                    true => right(goes, by.map(|v| -v)),
                    false => 0.0,
                };
                Link { of: step.of, to: step.to, part, by, facing }
            });
            if i == 0 || at[i - 1][0].is_nan() {
                continue;
            }
            let ends = [at[i - 1], at[i]];
            let parts = (length(from_to(ends[0], ends[1])) / size).ceil().clamp(1.0, 64.0) as usize;
            for part in 0..parts {
                let middle = between(ends[0], ends[1], (part as f64 + 0.5) / parts as f64);
                let those = squares.entry(square(middle)).or_default();
                if those.len() == MOST {
                    those.remove(0);
                }
                those.push(Step { of, to: i, ends });
            }
        }
        out.push(links);
    }
    out
}

/// From each place of each way to where that is drawn which it goes along. That one may itself be
/// drawn where another is, and in the end all are where the first of them was: `kept` is what is
/// done of that, on a road so wide. What is too far from another to be drawn there stays where it
/// is, and so does what goes along it: each side of a hairpin is a road of its own, for all laps.
fn to_first(
    walks: &[Walk],
    links: &[Vec<Option<Link>>],
    kept: impl Fn([f64; 2], f64) -> [f64; 2],
) -> Vec<Vec<Option<[f64; 2]>>> {
    let mut out: Vec<Vec<Option<[f64; 2]>>> = Vec::new();
    for (walk, links) in walks.iter().zip(links) {
        out.push(vec![None; links.len()]);
        for (i, link) in links.iter().enumerate() {
            let Some(link) = link else { continue };
            let [a, b] = [link.to - 1, link.to]
                .map(|k| out[link.of][k].map_or([0.0; 2], |by| kept(by, walk.way.road)));
            let ([x, y], [dx, dy]) = (link.by, between(a, b, link.part));
            let by = [x + dx, y + dy];
            let last = out.len() - 1;
            out[last][i] = Some(by).filter(|by| length(*by) < walk.way.road);
        }
    }
    out
}

/// How far a place, the `i`th of a way, is from a step that it goes along, and in which part of
/// that it is the nearest. None if it does not go along it.
fn goes_along(walks: &[Walk], (of, i): (usize, usize), step: &Step) -> Option<(f64, f64)> {
    let (walk, other) = (&walks[of], &walks[step.of]);
    let (at, road) = (walk.way.at[i], walk.way.road);
    if step.of == of && walk.along[i] - walk.along[step.to] < AGAIN * road {
        return None;
    }
    let (long, since) = (from_to(step.ends[0], step.ends[1]), from_to(step.ends[0], at));
    let square = dot(long, long);
    if square <= 0.0 || dot(walk.goes[i], other.goes[step.to]).abs() < ALONG {
        return None;
    }
    let on = dot(since, long) / square;
    let part = on.clamp(0.0, 1.0);
    let off = length(from_to(between(step.ends[0], step.ends[1], part), at));
    // Past an end of the other one it is not beside that, but for the corner between two steps.
    let past = (on - part).abs() * square.sqrt();
    (off < road && past < STEP * road).then_some((off, part))
}

/// Those of a way that are along a road which was driven before. What is along something for but a
/// moment, or only goes across it, is not: it stays where it is.
fn stretches(walk: &Walk, links: &mut [Option<Link>]) -> Vec<Range<usize>> {
    let (along, road) = (&walk.along, walk.way.road);
    let mut out = Vec::new();
    let mut i = 0;
    while i < links.len() {
        if links[i].is_none() {
            i += 1;
            continue;
        }
        let (start, mut end) = (i, i + 1);
        while let Some(next) = (end..links.len())
            .take_while(|&k| along[k] - along[end - 1] <= road)
            .find(|&k| links[k].is_some())
        {
            end = next + 1;
        }
        i = end;
        // To which side of it the other one is, where it begins and where it ends.
        let [first, last] =
            [start, end - 1].map(|i| links[i].map_or(0.0, |link| right(walk.goes[i], link.by)));
        let sides = first * last < 0.0 && first.abs().min(last.abs()) > road / 2.0;
        let those = || links[start..end].iter().flatten();
        let near = those().filter(|link| length(link.by) < road / 2.0).count() as f64;
        let across = sides && near < NEAR * those().count() as f64;
        if along[end - 1] - along[start] < WHILE * road || across {
            links[start..end].fill(None);
        } else {
            out.push(start..end);
        }
    }
    out
}

/// Where it was not seen for a moment along what a way goes, it goes from where it was to where it
/// will be. Both ends of a stretch are known.
fn bridge(along: &[f64], by: &mut [Option<[f64; 2]>]) {
    let mut last = 0;
    for i in 1..by.len() {
        let Some(to) = by[i] else { continue };
        let from = by[last].unwrap_or(to);
        for k in last + 1..i {
            let part = (along[k] - along[last]) / (along[i] - along[last]);
            by[k] = Some(between(from, to, part));
        }
        last = i;
    }
}

/// How far apart ways along one road usually are, of how far they are and for how long: but for a
/// few, no more than that.
fn usual(mut all: Vec<(f64, f64)>) -> f64 {
    all.sort_by(|(a, _), (b, _)| a.total_cmp(b));
    let most = USUAL * all.iter().map(|(_, long)| long).sum::<f64>();
    let mut sum = 0.0;
    let those = all.iter().take_while(|(_, long)| {
        let is = sum <= most;
        sum += long;
        is
    });
    those.last().map_or(0.0, |(off, _)| *off)
}

/// What is kept of a way that something would be moved: all of it if it is no longer than ways along
/// a road are apart, and the less the longer it is, down to nothing. It is never longer than that.
fn kept(by: [f64; 2], apart: f64) -> [f64; 2] {
    let far = length(by);
    let much = if far > apart { (2.0 - far / apart).max(0.0) } else { 1.0 };
    by.map(|v| v * much)
}

fn from_to([x0, y0]: [f64; 2], [x1, y1]: [f64; 2]) -> [f64; 2] {
    [x1 - x0, y1 - y0]
}

fn between([x0, y0]: [f64; 2], [x1, y1]: [f64; 2], part: f64) -> [f64; 2] {
    [x0 + (x1 - x0) * part, y0 + (y1 - y0) * part]
}

fn length([x, y]: [f64; 2]) -> f64 {
    x.hypot(y)
}

fn dot(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

/// How far something is to the right of a way that `goes` there on a map whose y goes down, or to
/// the left of it on one whose y goes up.
fn right(goes: [f64; 2], to: [f64; 2]) -> f64 {
    goes[0] * to[1] - goes[1] * to[0]
}

#[cfg(test)]
mod tests {
    use super::*;

    const METRES: f64 = ROAD * STEP;

    /// A way of places in metres in steps of 5, a second each.
    fn way(at: impl IntoIterator<Item = [f64; 2]>) -> Way {
        let at: Vec<[f64; 2]> = at.into_iter().collect();
        let time = at.iter().enumerate();
        let time = time.map(|(i, at)| if at[0].is_nan() { f64::NAN } else { i as f64 });
        Way { time: time.collect(), at, road: ROAD }
    }

    /// To the east for `long`, so far down as `y` has it, or the same back.
    fn line(long: f64, back: bool, y: impl Fn(f64) -> f64) -> Vec<[f64; 2]> {
        let n = (long / METRES) as i32;
        let there = (0..=n).map(|i| f64::from(i) * METRES).map(|x| [x, y(x)]);
        match back {
            true => there.rev().collect(),
            false => there.collect(),
        }
    }

    /// On from where a way is, straight to each of these.
    fn on(way: &mut Vec<[f64; 2]>, to: &[[f64; 2]]) {
        for &to in to {
            let from = way[way.len() - 1];
            let n = (length(from_to(from, to)) / METRES).ceil();
            way.extend((1..=n as i32).map(|i| between(from, to, f64::from(i) / n)));
        }
    }

    /// What a receiver is off by: some metres, slowly to and fro.
    fn noise(x: f64) -> f64 {
        2.0 * (x / 90.0).sin() + 1.5 * (x / 37.0).cos()
    }

    /// Where all places of some ways are once all of it is done.
    fn drawn(ways: &[Way]) -> (Roads, Vec<Vec<[f64; 2]>>) {
        let roads = Roads::new(ways);
        let to = |(n, way): (usize, &Way)| {
            let each = way.at.iter().zip(&way.time);
            each.map(|(at, time)| {
                let by = if time.is_nan() { [0.0; 2] } else { roads.moved(n, *time) };
                [at[0] + by[0], at[1] + by[1]]
            })
            .collect()
        };
        let all = ways.iter().enumerate().map(to).collect();
        (roads, all)
    }

    /// How far a place is from a way.
    fn off(at: [f64; 2], way: &[[f64; 2]]) -> f64 {
        let near = |w: &[[f64; 2]]| {
            let (long, since) = (from_to(w[0], w[1]), from_to(w[0], at));
            let part = (dot(since, long) / dot(long, long).max(1e-9)).clamp(0.0, 1.0);
            length(from_to(between(w[0], w[1], part), at))
        };
        way.windows(2).map(near).fold(f64::INFINITY, f64::min)
    }

    /// Out of a village along its road, around a field and back along the road, on the other side
    /// of it. How many places of it are on the road at first, and which is the first that is again.
    fn run() -> (Vec<[f64; 2]>, usize, usize) {
        let mut way = line(600.0, false, |x| 30.0 * (x / 80.0).sin());
        let there = way.len();
        let fork = way[there - 1];
        let by = |x: f64, y: f64| [fork[0] + x, fork[1] + y];
        // To the south at first, and back from the east: it forks at a right angle.
        on(&mut way, &[by(0.0, 60.0), by(300.0, 400.0), by(700.0, 0.0), by(400.0, 0.0), fork]);
        let again = way.len();
        way.extend(line(600.0, true, |x| 30.0 * (x / 80.0).sin() + 5.5 + 0.9 * noise(x)));
        (way, there, again)
    }

    #[test]
    fn there_and_back_are_one_line_whatever_side_they_are_at() {
        for apart in [-9.0, -2.0, 0.0, 5.0, 12.0] {
            let mut at = line(1200.0, false, |_| 0.0);
            let there = at.len();
            at.extend(line(1200.0, true, |x| apart + 0.4 * noise(x)));
            let (roads, is) = drawn(&[way(at.clone())]);
            assert_eq!(is[0][..there], at[..there], "the way there stays");
            // But for where it turns round, from where on the two are one line.
            for at in is[0][there..].iter().filter(|at| at[0] < 1100.0) {
                assert!(at[1].abs() < 0.6, "{at:?} of {apart}");
            }
            assert!((roads.apart - apart.abs()).abs() < 1.5, "{} of {apart}", roads.apart);
        }
    }

    #[test]
    fn no_line_goes_anywhere_that_could_be_seen_whatever_the_zoom_is() {
        let (at, ..) = run();
        let path = way(at.clone());
        let roads = Roads::new(std::slice::from_ref(&path));
        for wider in [1.0, 2.5] {
            // From 5 cm a point to a kilometre.
            let shares: Vec<f64> = (0..2000)
                .map(|i| {
                    let per = 20.0 * 0.995f64.powi(i);
                    let share = roads.share(per, wider);
                    for (at, time) in at.iter().zip(&path.time) {
                        let by = length(roads.moved(0, *time)) * share;
                        assert!(by * per <= UNSEEN * wider * 1.001, "{at:?} at {per} a metre");
                        // Nor by more than the two ways are apart at the most.
                        assert!(by <= 5.5 + 0.9 * 3.5, "{at:?}: {by} metres");
                    }
                    share
                })
                .collect();
            // Nothing from near by, all of it from far off, and nowhere is there a jump.
            assert!(shares[0] == 0.0 && shares[1999] == 1.0);
            assert!(shares.windows(2).all(|w| w[0] <= w[1] && w[1] - w[0] < 0.01));
        }
    }

    #[test]
    fn where_a_road_forks_each_goes_its_own_way() {
        let (at, there, again) = run();
        let (_, is) = drawn(&[way(at.clone())]);
        let moved = |i: usize| length(from_to(at[i], is[0][i]));
        // What was there first is where it was, and so is the way around the field until it is
        // about to be on the road once more.
        assert!((0..there).all(|i| moved(i) == 0.0));
        for i in there..again {
            if off(at[i], &at[..there]) > ROAD {
                assert!(moved(i) < 0.5, "{:?} by {}", at[i], moved(i));
            }
        }
        // On the road the two are one line, but for where it comes to it.
        for (i, place) in is[0].iter().enumerate().skip(again + 6) {
            assert!(off(*place, &at[..there]) < 0.5, "{i}: {place:?}");
        }
        // Two that part at a slant do so where they did.
        for slope in [0.1, 0.3, 1.0] {
            let one = line(1500.0, false, |_| 0.0);
            let other = line(1500.0, false, |x| 3.0 + (x - 800.0).max(0.0) * slope);
            let (roads, is) = drawn(&[way(one), way(other.clone())]);
            assert!((3.0..12.0).contains(&roads.apart), "{} at {slope}", roads.apart);
            for (is, was) in is[1].iter().zip(&other) {
                let by = length(from_to(*is, *was));
                let most = if was[1] < 2.0 * ROAD { roads.apart * 1.001 } else { 0.0 };
                assert!(by <= most, "{was:?} by {by} at {slope}");
            }
        }
    }

    #[test]
    fn a_lap_is_right_on_the_first_one_and_so_is_another_path() {
        // Around and around, each lap a little off.
        let lap = |i: i32| {
            let a = f64::from(i) * METRES / 150.0;
            let r = 150.0 + 3.0 * (a / 6.4).sin() + (a * 1.7).sin();
            [r * a.cos(), r * a.sin()]
        };
        let round = (std::f64::consts::TAU * 150.0 / METRES) as usize;
        let laps: Vec<[f64; 2]> = (0..840).map(lap).collect();
        let other = (0..190).rev().map(|i| lap(i).map(|v| v * 1.03));
        let (_, is) = drawn(&[way(laps.clone()), way(other)]);
        for at in is[0].iter().skip(round + 8).chain(&is[1][8..180]) {
            assert!(off(*at, &laps[..round + 2]) < 1.0, "{at:?}");
        }
    }

    /// So many laps of a course, each of them some metres off where the first one was.
    fn laps(corners: &[[f64; 2]], n: usize) -> (Vec<[f64; 2]>, usize) {
        let mut one = vec![corners[0]];
        on(&mut one, &corners[1..]);
        on(&mut one, &corners[..1]);
        one.pop();
        let place = |i: usize| {
            let (lap, k) = (i / one.len(), i % one.len());
            let far = i as f64 * METRES;
            let by = if lap == 0 { [0.0; 2] } else { [far, far + 777.0].map(|x| 0.7 * noise(x)) };
            [one[k][0] + by[0], one[k][1] + by[1]]
        };
        ((0..n * one.len()).map(place).collect(), one.len())
    }

    /// How far the places of all laps but the first are from that, where that was about when they
    /// were there: as they were recorded, and as they are drawn. Not where the laps begin.
    fn from_first(at: &[[f64; 2]], is: &[[f64; 2]], round: usize) -> Vec<([f64; 2], f64, f64)> {
        let those = (round..at.len()).filter(|i| (15..round - 15).contains(&(i % round)));
        those
            .map(|i| {
                let near = i % round - 12..i % round + 13;
                (at[i], off(at[i], &at[near.clone()]), off(is[i], &is[near]))
            })
            .collect()
    }

    /// All of it, but for a few places at the corners, and none is farther off than it was.
    fn assert_one_line(mut those: Vec<([f64; 2], f64, f64)>) {
        those.sort_by(|(.., a), (.., b)| b.total_cmp(a));
        for (at, was, is) in &those {
            assert!(*is < 2.0 && *is < was + 0.5, "{at:?}: {was} and now {is}");
        }
        let (at, _, is) = those[those.len() / 100];
        assert!(is < 0.7, "{at:?}: {is}");
    }

    #[test]
    fn laps_are_one_line_on_either_side_of_a_hairpin() {
        // Its sides are nearer to one another than a road can be wide, and farther than laps are.
        for apart in [12.0, 16.0, 19.0] {
            let corners = [
                [0.0, 0.0],
                [600.0, 0.0],
                [600.0, apart],
                [300.0, apart],
                [100.0, 150.0],
                [-150.0, 150.0],
                [-150.0, 0.0],
            ];
            let (at, round) = laps(&corners, 8);
            let (roads, is) = drawn(&[way(at.clone())]);
            assert!(roads.apart < 5.0, "{} at {apart}", roads.apart);
            assert_one_line(from_first(&at, &is[0], round));
        }
    }

    #[test]
    fn a_street_that_is_run_up_and_down_is_one_line() {
        // Always on the right side of it, so that there are some metres between up and down.
        let mut at = Vec::new();
        for n in 0..10 {
            let y = |x: f64| [1.0, 8.0][n % 2] + 0.4 * noise(x + 300.0 * n as f64);
            at.extend(line(600.0, n % 2 == 1, y));
        }
        let (roads, is) = drawn(&[way(at.clone())]);
        assert!((6.0..10.0).contains(&roads.apart), "{}", roads.apart);
        let there = at.len() / 10;
        let those = is[0][there..].iter().filter(|at| (60.0..540.0).contains(&at[0]));
        let mut left: Vec<f64> = those.map(|at| off(*at, &is[0][..there])).collect();
        left.sort_by(f64::total_cmp);
        // Where the two are farther from one another than they mostly are, a little is left.
        let [most, all] = [left.len() * 8 / 10, left.len() - 1].map(|i| left[i]);
        assert!(most < 0.7 && all < 2.0, "{most} {all}");
    }

    #[test]
    fn laps_are_one_line_where_they_go_across_another_road() {
        for slope in [0.2, 0.4, 2.0] {
            let corners = [[0.0, 0.0], [900.0, 0.0], [900.0, 700.0], [0.0, 700.0]];
            let (at, round) = laps(&corners, 8);
            let older = line(900.0, false, |x| (x - 450.0) * slope);
            let (_, is) = drawn(&[way(older), way(at.clone())]);
            assert_one_line(from_first(&at, &is[1], round));
        }
    }

    #[test]
    fn what_goes_across_or_is_only_a_bend_stays_where_it_is() {
        let stays = |ways: &[Way]| {
            let roads = Roads::new(ways);
            let still = |(n, way): (usize, &Way)| {
                way.time.iter().all(|time| roads.moved(n, *time) == [0.0; 2])
            };
            ways.iter().enumerate().all(still) && roads.share(1e-9, 1.0) == 0.0
        };
        let road = || way(line(1200.0, false, |_| 0.0));
        let across = (-60..60).map(|i| [300.0, f64::from(i) * METRES]);
        assert!(stays(&[road(), way(across)]));
        for slope in [0.4, -0.3, 0.2, 0.12] {
            let slant = line(1200.0, slope < 0.0, |x| (x - 600.0) * slope);
            assert!(stays(&[road(), way(slant)]), "{slope}");
        }
        // Roundabouts, whose other side is near, and a road that goes along it.
        for r in [6.0, 9.0, 12.0, 20.0, 40.0] {
            let n = (std::f64::consts::TAU * r / METRES) as i32;
            let around = |i: i32| f64::from(i) * METRES / r;
            let around = (0..n).map(|i| [r * around(i).cos(), r * around(i).sin()]);
            assert!(stays(&[way(around)]), "{r}");
        }
        assert!(stays(&[road(), way(line(1200.0, true, |x| 25.0 + noise(x)))]));
        assert!(stays(&[]) && stays(&[way([])]) && stays(&[way([[1.0, 1.0]; 40])]));
    }

    #[test]
    fn it_gets_there_little_by_little_and_over_what_is_missing() {
        // Back, from far off to right beside it and away again: two roads that meet for a while.
        let mut at = line(2000.0, false, |_| 0.0);
        let there = at.len();
        at.extend(line(2000.0, true, |x| 4.0 + ((x - 1000.0) / 60.0).powi(2)));
        let (_, is) = drawn(&[way(at.clone())]);
        for i in there + 1..at.len() {
            let ([is_x, is_y], [x, y]) =
                (from_to(is[0][i - 1], is[0][i]), from_to(at[i - 1], at[i]));
            // It never goes back, nor straight across.
            assert!((is_x - x).hypot(is_y - y) < 0.9 * METRES, "{i}: {:?}", is[0][i]);
        }
        // Lost for a moment, as under a bridge, and off by more than a road there.
        let kink = |x: f64| 4.0 + 30.0 * (-((x - 600.0) / 12.0).powi(2)).exp();
        let mut at = line(1200.0, false, |_| 0.0);
        at.extend(line(1200.0, true, kink));
        let broken = at.len() - 60;
        at[broken] = [f64::NAN; 2];
        let (roads, is) = drawn(&[way(at)]);
        assert!((3.9..5.0).contains(&roads.apart), "{}", roads.apart);
        for at in is[0][there / 2 + 80..].iter().filter(|at| (at[0] - 600.0).abs() > 60.0) {
            assert!(at[1].abs() < 0.3 || at[0] > 1100.0, "{at:?}");
        }
    }

    #[test]
    fn the_series_are_on_the_outer_sides_of_the_road() {
        let there_and_back = |apart: f64| {
            let mut at = line(1200.0, false, |_| 0.0);
            at.extend(line(1200.0, true, |x| apart + noise(x)));
            Roads::new(&[way(at)])
        };
        // To the east, and back south of that: it kept to the left, where y goes down.
        let left = there_and_back(6.0);
        assert!(left.left(false) && !left.left(true));
        let right = there_and_back(-6.0);
        assert!(!right.left(false) && right.left(true));
        // Where nobody can say, and where there is no way back, it is the right one.
        let neither = there_and_back(0.0);
        assert!(!neither.left(false) && !neither.left(true));
        let twice = [0.0, 5.0].map(|y| way(line(1200.0, false, |_| y)));
        assert!(!Roads::new(&twice).left(false) && !Roads::new(&twice).left(true));
    }
}
