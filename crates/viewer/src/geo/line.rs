//! The line of a path as it is drawn: the places where it bends, and no more of them than can be
//! seen, each with its time. What the plots show of it is cut from that by those times, so that it
//! need not be made again for as long as their window moves.

use std::ops::Range;

use egui::Pos2;
use tsmodel::{Drawn, Track};

/// A line is nowhere farther than so many points from the path it is of.
const FLAT: f64 = 0.05;
/// The same of what is around what is highlighted, which is wider than the path that it is over.
const FLAT_AROUND: f64 = 0.15;
/// Where it is broken.
const NOWHERE: [f64; 2] = [f64::NAN; 2];

/// A line from place to place on a map, broken where one is not a number.
#[derive(Default)]
pub struct Line {
    pub at: Vec<[f64; 2]>,
    /// When it was at each; where it is broken, when it was at the one before.
    time: Vec<f64>,
    /// As far as it is there, `[x0, x1, y0, y1]`, in what the places of the path are given in.
    pub area: [f64; 4],
}

/// Where the places of a path are on a map, and how large it is there.
pub struct OnMap<F> {
    /// How many points of the screen what a place is given in is long, at the most: across and up.
    pub scale: [f64; 2],
    pub place: F,
}

impl Line {
    /// That of a path as far as it is in `area`, `[x0, x1, y0, y1]`, where what is closer than
    /// `fine`, a distance, cannot be told apart.
    pub fn new(
        track: &Track,
        area: [f64; 4],
        fine: f64,
        map: &OnMap<impl Fn([f64; 2]) -> [f64; 2] + Sync>,
    ) -> Line {
        let drawn = track.timed(track.times(), area, fine);
        // One place more than its part is in each: they begin where the ones before them end.
        let ends = ends(&drawn.time);
        let parts: Vec<Range<usize>> =
            ends.windows(2).map(|w| w[0]..(w[1] + 1).min(drawn.time.len())).collect();
        let mut lines =
            tsmodel::parallel_map(&parts, |part| Line::of(&drawn, part.clone(), map)).into_iter();
        let mut line = lines.next().unwrap_or_default();
        for next in lines {
            line.at.extend_from_slice(&next.at[1..]);
            line.time.extend_from_slice(&next.time[1..]);
        }
        line.area = area;
        line
    }

    /// That of some of the places that a path is drawn with.
    fn of(drawn: &Drawn, those: Range<usize>, map: &OnMap<impl Fn([f64; 2]) -> [f64; 2]>) -> Line {
        let mut line = Line::default();
        // Which stay is found by where they would be on a map that is as large everywhere as it is
        // where it is the largest: to have each of them on the map as it is takes far longer.
        let mut bends = Bends::new();
        let [sx, sy] = map.scale;
        for i in those {
            let (x, y, time) = (drawn.x[i], drawn.y[i], drawn.time[i]);
            if time.is_nan() {
                if let Some(at) = bends.end() {
                    line.put((map.place)([at.x / sx, at.y / sy]), at.time);
                }
                if let Some(&last) = line.time.last() {
                    line.put(NOWHERE, last);
                }
            } else if let Some(at) = bends.to(Passed { x: x * sx, y: y * sy, time }) {
                line.put((map.place)([at.x / sx, at.y / sy]), at.time);
            }
        }
        if let Some(at) = bends.end() {
            line.put((map.place)([at.x / sx, at.y / sy]), at.time);
        }
        line
    }

    fn put(&mut self, at: [f64; 2], time: f64) {
        self.at.push(at);
        self.time.push(time);
    }

    /// When it was at each of its places; where it is broken, when it was at the one before.
    pub fn times(&self) -> &[f64] {
        &self.time
    }

    /// Which of its places are between two times: from the first of them to the one after the last.
    pub fn places(&self, [a, b]: [f64; 2]) -> (usize, usize) {
        let from = self.time.partition_point(|&t| t < a);
        (from, self.time.partition_point(|&t| t <= b).max(from))
    }

    /// Whether it goes on from the place before the `i`th to that.
    pub fn goes(&self, i: usize) -> bool {
        let is = |i: usize| self.at.get(i).is_some_and(|at| !at[0].is_nan());
        i > 0 && is(i - 1) && is(i)
    }

    /// What of it is between two times. It begins and ends right there: `place` is where it was
    /// at a time.
    pub fn between(
        &self,
        [a, b]: [f64; 2],
        place: impl Fn(f64) -> Option<[f64; 2]>,
    ) -> Vec<[f64; 2]> {
        self.timed_between([a, b], place).into_iter().map(|(at, _)| at).collect()
    }

    /// The same, each place with its time.
    pub fn timed_between(
        &self,
        [a, b]: [f64; 2],
        place: impl Fn(f64) -> Option<[f64; 2]>,
    ) -> Vec<([f64; 2], f64)> {
        if a.is_nan() || b.is_nan() || a > b {
            return Vec::new();
        }
        let (from, to) = self.places([a, b]);
        let there = |t: f64| Some((place(t)?, t));
        let start = self.goes(from).then_some(a).and_then(there);
        let end = self.goes(to).then_some(b).and_then(there);
        let between = self.at[from..to].iter().copied().zip(self.time[from..to].iter().copied());
        start.into_iter().chain(between).chain(end).collect()
    }
}

/// No more of the places that what is around a line goes through on the screen than can be seen
/// there. Where a position is noise about as large as [`FLAT`] the line has nearly all of them.
pub(super) fn thinned(run: &[Pos2]) -> Vec<Pos2> {
    let mut bends = Bends::new();
    let by = FLAT_AROUND / FLAT;
    let point = |at: Passed| Pos2::new((at.x * by) as f32, (at.y * by) as f32);
    let passed = |at: &Pos2| Passed { x: f64::from(at.x) / by, y: f64::from(at.y) / by, time: 0.0 };
    let mut out: Vec<Pos2> = run.iter().filter_map(|at| bends.to(passed(at))).map(point).collect();
    out.extend(bends.end().map(point));
    out
}

/// Where so many places are cut into parts, for each to be made on a thread of its own: at places
/// that the path goes on through. Few of them are one part.
fn ends(time: &[f64]) -> Vec<usize> {
    /// As many as one thread is done with in about a millisecond.
    const PART: usize = 40_000;
    let n = time.len();
    let parts = (n / PART).clamp(1, tsmodel::reader_threads());
    let goes = |i: &usize| !time[*i - 1].is_nan() && !time[*i].is_nan();
    let cut = |k: usize| (k * (n / parts)..n).find(goes);
    let mut ends: Vec<usize> = std::iter::once(0).chain((1..parts).filter_map(cut)).collect();
    ends.push(n);
    ends.dedup();
    ends
}

/// A place a path came by, in points, and when.
#[derive(Clone, Copy)]
struct Passed {
    x: f64,
    y: f64,
    time: f64,
}

/// What leaves out of a line the places that are on it anyway: those between two others that are
/// no farther than [`FLAT`] from the straight line from one of these to the other.
struct Bends {
    /// The last place that stays, the last there was, and how far any was from the first of them.
    from: Option<Passed>,
    last: Option<Passed>,
    far: f64,
    /// The straight lines from the first that are near enough to all since: those between two.
    between: Option<[[f64; 2]; 2]>,
}

impl Bends {
    fn new() -> Bends {
        Bends { from: None, last: None, far: 0.0, between: None }
    }

    /// The next place. The one before, or the first, if that has to stay.
    fn to(&mut self, at: Passed) -> Option<Passed> {
        let Some(from) = self.from else {
            self.from = Some(at);
            return Some(at);
        };
        if self.reaches(from, at) {
            self.last = Some(at);
            return None;
        }
        // The first after one that stays is never out of reach of it: there is a last one.
        let last = self.last?;
        *self = Bends { from: Some(last), ..Bends::new() };
        self.reaches(last, at);
        self.last = Some(at);
        Some(last)
    }

    /// Whether the line can go straight to a place. If so it is one of those it has to be near.
    fn reaches(&mut self, from: Passed, at: Passed) -> bool {
        let [x, y] = [at.x - from.x, at.y - from.y];
        let far = x.hypot(y);
        // It has turned back: there is an end of it that would be missing.
        if far < self.far - FLAT {
            return false;
        }
        if far > FLAT {
            let cross = |a: [f64; 2], b: [f64; 2]| a[0] * b[1] - a[1] * b[0];
            if self.between.is_some_and(|[a, b]| cross(a, [x, y]) < 0.0 || cross([x, y], b) < 0.0) {
                return false;
            }
            // From where it begins, the two lines past the place that are as far from it as that.
            let sin = FLAT / far;
            let cos = (1.0 - sin * sin).sqrt();
            let [a, b] =
                [[x * cos + y * sin, y * cos - x * sin], [x * cos - y * sin, y * cos + x * sin]];
            self.between = Some(match self.between {
                Some([c, d]) => {
                    [if cross(c, a) > 0.0 { a } else { c }, if cross(b, d) > 0.0 { b } else { d }]
                }
                None => [a, b],
            });
        }
        self.far = self.far.max(far);
        true
    }

    /// The line ends, or is broken: the last place, if it is not one that stays already.
    fn end(&mut self) -> Option<Passed> {
        std::mem::replace(self, Bends::new()).last
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [f64; 4] = [f64::MIN, f64::MAX, f64::MIN, f64::MAX];

    fn track(places: impl IntoIterator<Item = [f64; 2]>) -> Track {
        let places = places.into_iter().enumerate().map(|(i, [x, y])| (i as f64, x, y));
        Track::new(places, |_| [1.0, 1.0]).unwrap()
    }

    fn line(track: &Track) -> Line {
        Line::new(track, ALL, 0.0, &OnMap { scale: [1.0; 2], place: |at| at })
    }

    /// How far a place is from a line.
    fn off(line: &[[f64; 2]], at: [f64; 2]) -> f64 {
        let one = |w: &[[f64; 2]]| {
            let [d, to] =
                [[w[1][0] - w[0][0], w[1][1] - w[0][1]], [at[0] - w[0][0], at[1] - w[0][1]]];
            let long = d[0] * d[0] + d[1] * d[1];
            let part = if long > 0.0 { (to[0] * d[0] + to[1] * d[1]) / long } else { 0.0 };
            let part = part.clamp(0.0, 1.0);
            (to[0] - d[0] * part).hypot(to[1] - d[1] * part)
        };
        line.windows(2).map(one).filter(|off| !off.is_nan()).fold(f64::INFINITY, f64::min)
    }

    #[test]
    fn a_straight_line_is_its_two_ends() {
        let straight = line(&track((0..1000).map(|i| [f64::from(i), f64::from(i) * 0.5])));
        assert_eq!(straight.at, [[0.0, 0.0], [999.0, 499.5]]);
        let corner = track((0..200).map(|i| [f64::from(i.min(100)), f64::from((i - 100).max(0))]));
        assert_eq!(line(&corner).at, [[0.0, 0.0], [100.0, 0.0], [100.0, 99.0]]);
    }

    #[test]
    fn where_it_turns_back_it_has_gone_all_the_way() {
        let there = (0..=100).chain((50..100).rev()).chain(51..=80);
        let line = line(&track(there.map(|x| [f64::from(x), 0.0])));
        assert_eq!(line.at, [[0.0, 0.0], [100.0, 0.0], [50.0, 0.0], [80.0, 0.0]]);
    }

    #[test]
    fn it_is_as_near_to_the_path_as_can_be_seen_and_has_far_fewer_places() {
        // A round that gets ever smaller, with something on it that shakes.
        let at = |i: usize| {
            let (a, r) = (i as f64 * 0.004, 300.0 / (1.0 + i as f64 * 4e-4));
            [r * a.cos() + 0.02 * (i as f64 * 1.7).sin(), r * a.sin()]
        };
        let track = track((0..20_000).map(at));
        let line = line(&track);
        assert!(line.at.len() < 2000, "{}", line.at.len());
        let most = (0..20_000).step_by(7).map(|i| off(&line.at, at(i))).fold(0.0, f64::max);
        assert!(most <= FLAT * 1.001, "{most}");
        assert_eq!((line.at[0], line.at[line.at.len() - 1]), (at(0), at(19_999)));
    }

    #[test]
    fn what_is_around_a_line_that_shakes_has_far_fewer_places_and_is_as_near_as_can_be_seen() {
        // As much as a line is not to be off itself, so that it has to have most of it.
        let at = |i: usize| {
            let shakes = 0.07 * ((i * 7919) % 101) as f64 / 101.0;
            [i as f64 * 0.2, 40.0 * (i as f64 * 0.002).sin() + shakes]
        };
        let line = line(&track((0..10_000).map(at)));
        let run: Vec<Pos2> =
            line.at.iter().map(|at| Pos2::new(at[0] as f32, at[1] as f32)).collect();
        let few = thinned(&run);
        assert!(few.len() * 4 < run.len(), "{} of {}", few.len(), run.len());
        assert_eq!((few[0], few[few.len() - 1]), (run[0], run[run.len() - 1]));
        let few: Vec<_> = few.iter().map(|at| [f64::from(at.x), f64::from(at.y)]).collect();
        let most = line.at.iter().step_by(3).map(|&at| off(&few, at)).fold(0.0, f64::max);
        assert!(most <= FLAT_AROUND * 1.01, "{most}");
        assert!(thinned(&[]).is_empty() && thinned(&run[..1]).len() == 1);
    }

    #[test]
    fn it_is_as_near_to_the_path_on_a_map_that_is_not_as_large_everywhere() {
        // Of the north of Norway, a point of which is a third of a kilometre there.
        let per = 40_000_000.0 / 111.0;
        let at = |i: usize| {
            let a = i as f64 * 0.001;
            [20.0 + a.sin() * (1.0 + a / 30.0), 69.0 + 0.8 * a.cos()]
        };
        let track = track((0..30_000).map(at));
        let scale = [per / 360.0, per / 360.0 / 69.8f64.to_radians().cos()];
        let line = Line::new(&track, ALL, 0.0, &OnMap { scale, place: basemap::world });
        let points: Vec<_> = line.at.iter().map(|at| at.map(|v| v * per)).collect();
        let most = (0..30_000).map(|i| off(&points, basemap::world(at(i)).map(|v| v * per)));
        let most = most.fold(0.0, f64::max);
        assert!(most <= FLAT * 1.02 && line.at.len() < 9000, "{most} {}", line.at.len());
    }

    #[test]
    fn what_is_between_two_times_begins_and_ends_right_there() {
        let nobody = [f64::NAN; 2];
        // 10 to the east, a gap, and from 20 on to the north.
        let east = (0..=10).map(|i| [f64::from(i), 0.0]);
        let north = (0..=10).map(|i| [20.0, f64::from(i)]);
        let track = track(east.chain([nobody; 9]).chain(north));
        let line = line(&track);
        let between = |a: f64, b: f64| line.between([a, b], |t| track.at(t));
        let same = |a: &[[f64; 2]], b: &[[f64; 2]]| format!("{a:?}") == format!("{b:?}");
        assert!(same(&between(0.0, 30.0), &line.at) && same(&between(-9.0, 99.0), &line.at));
        assert_eq!(line.at.iter().filter(|at| at[0].is_nan()).count(), 1);
        assert_eq!(between(2.5, 7.5), [[2.5, 0.0], [7.5, 0.0]]);
        assert_eq!(between(-5.0, 3.5), [[0.0, 0.0], [3.5, 0.0]]);
        assert_eq!(between(25.0, 99.0), [[20.0, 5.0], [20.0, 10.0]]);
        let over = [[8.0, 0.0], [10.0, 0.0], nobody, [20.0, 0.0], [20.0, 2.0]];
        assert!(same(&between(8.0, 22.0), &over), "{:?}", between(8.0, 22.0));
        assert!(between(12.0, 18.0).is_empty() && between(31.0, 40.0).is_empty());
        assert!(between(-3.0, -1.0).is_empty() && between(7.0, 3.0).is_empty());
    }

    #[test]
    fn each_piece_of_it_has_both_ends_and_little_of_what_stood_still() {
        let nobody = [f64::NAN; 2];
        let still = |x: f64, n: usize| std::iter::repeat_n([x, 0.0], n);
        let places = still(10.0, 3).chain(still(10.1, 2)).chain([nobody; 9]);
        let line = line(&track(places.chain(still(10.1, 2)).chain(still(11.0, 2))));
        let is = [[10.0, 0.0], [10.1, 0.0], nobody, [10.1, 0.0], [11.0, 0.0]];
        assert_eq!(format!("{:?}", line.at), format!("{is:?}"));
    }

    #[test]
    fn where_it_stood_it_is_there_for_as_long() {
        // To 10, there for 100, and on.
        let at = |i: i32| [f64::from(i.min(10) + (i - 110).max(0)), 0.0];
        let track = track((0..=120).map(at));
        let line = line(&track);
        let between = |a: f64, b: f64| line.between([a, b], |t| track.at(t));
        assert_eq!(between(5.0, 60.0), [[5.0, 0.0], [10.0, 0.0]]);
        assert_eq!(between(20.0, 60.0), [[10.0, 0.0], [10.0, 0.0]]);
        assert_eq!(between(60.0, 112.0), [[10.0, 0.0], [12.0, 0.0]]);
    }
}
