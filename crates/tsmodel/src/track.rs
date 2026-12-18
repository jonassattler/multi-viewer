//! Where something was at each time: the way it took, how far along that it was, and when it was
//! there. Times say where; the other way round one place can have many times, as anything that
//! stands still has.

use std::ops::Range;

/// Samples without a position between two that have one are a gap, across which nobody knows
/// where it was, once the two are this many times as far apart as two usually are. A position in
/// every hundredth row of a table, which has rows for other things too, is no gap.
const GAP: f64 = 1.5;

/// The times of the two ends of a stay: a distance is reached at the first and left at the last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stay {
    Reached,
    Left,
}

/// Where something was, over time. What x and y are in is up to who made it; distances are in
/// what `scale` makes of them.
#[derive(Clone, Debug)]
pub struct Track {
    time: Vec<f64>,
    x: Vec<f64>,
    y: Vec<f64>,
    /// How far it has come at each sample.
    along: Vec<f64>,
    /// The samples before which there is a gap, ascending.
    gaps: Vec<usize>,
    /// What an x and a y are multiplied by to be a distance.
    scale: [f64; 2],
    bounds: [f64; 4],
    /// Fewer and fewer of the samples, for drawing: see [`Track::drawn`].
    levels: Vec<Level>,
}

/// The samples that are left when those closer than `apart` to the last one kept are left out,
/// and a box around each [`CHUNK`] of them.
#[derive(Clone, Debug)]
struct Level {
    apart: f64,
    kept: Vec<u32>,
    boxes: Vec<[f64; 4]>,
}

const CHUNK: usize = 128;

/// The box around points that has nothing in it yet.
const NOWHERE: [f64; 4] = [f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY];

fn around([x0, x1, y0, y1]: [f64; 4], x: f64, y: f64) -> [f64; 4] {
    [x0.min(x), x1.max(x), y0.min(y), y1.max(y)]
}

impl Track {
    /// The way through these samples, each a time, an x and a y; one whose x or y is not a
    /// number is one where nobody knows. `scale` is asked for what x and y are multiplied by,
    /// given the range of both, `[x0, x1, y0, y1]`. None if there is no position in them.
    pub fn new(
        samples: impl IntoIterator<Item = (f64, f64, f64)>,
        scale: impl FnOnce([f64; 4]) -> [f64; 2],
    ) -> Option<Track> {
        Track::measured(samples, scale, |[sx, sy], [x0, y0], [x1, y1]| {
            ((x1 - x0) * sx).hypot((y1 - y0) * sy)
        })
    }

    /// The same where a distance is not the same everywhere: `apart` is asked for that from each
    /// sample to the next, given what `scale` said and the x and y of both. What `scale` says is
    /// near enough then for what is to be left out in drawing.
    pub fn measured(
        samples: impl IntoIterator<Item = (f64, f64, f64)>,
        scale: impl FnOnce([f64; 4]) -> [f64; 2],
        apart: impl Fn([f64; 2], [f64; 2], [f64; 2]) -> f64,
    ) -> Option<Track> {
        let (mut time, mut x, mut y) = (Vec::new(), Vec::new(), Vec::new());
        // The samples kept that come after some without a position.
        let mut after_none: Vec<usize> = Vec::new();
        let mut none = false;
        let mut bounds = NOWHERE;
        for (t, a, b) in samples {
            if !t.is_finite() {
                continue;
            }
            if !a.is_finite() || !b.is_finite() {
                none = true;
                continue;
            }
            if std::mem::take(&mut none) && !time.is_empty() {
                after_none.push(time.len());
            }
            bounds = around(bounds, a, b);
            time.push(t);
            x.push(a);
            y.push(b);
        }
        if time.is_empty() {
            return None;
        }
        if !time.is_sorted() {
            // What is out of order is put in it; where nobody knew is not told after that.
            let mut order: Vec<usize> = (0..time.len()).collect();
            order.sort_by(|&a, &b| time[a].total_cmp(&time[b]));
            for v in [&mut time, &mut x, &mut y] {
                *v = order.iter().map(|&i| v[i]).collect();
            }
            after_none.clear();
        }
        if !after_none.is_empty() {
            let mut apart: Vec<f64> = time.windows(2).map(|w| w[1] - w[0]).collect();
            let middle = apart.len() / 2;
            let usual = *apart.select_nth_unstable_by(middle, f64::total_cmp).1;
            after_none.retain(|&i| time[i] - time[i - 1] > GAP * usual);
        }
        let scale = scale(bounds);
        let mut far = 0.0;
        let mut along = Vec::with_capacity(time.len());
        along.push(0.0);
        for i in 1..time.len() {
            far += apart(scale, [x[i - 1], y[i - 1]], [x[i], y[i]]);
            along.push(far);
        }
        let mut track =
            Track { time, x, y, along, gaps: after_none, scale, bounds, levels: Vec::new() };
        track.thin();
        Some(track)
    }

    /// How many samples have a position.
    pub fn len(&self) -> usize {
        self.time.len()
    }

    /// Never: what has no position is no track.
    pub fn is_empty(&self) -> bool {
        self.time.is_empty()
    }

    /// Its first and its last time.
    pub fn times(&self) -> [f64; 2] {
        [self.time[0], self.time[self.time.len() - 1]]
    }

    /// The range of x and of y, `[x0, x1, y0, y1]`.
    pub fn bounds(&self) -> [f64; 4] {
        self.bounds
    }

    /// How far it is from its start to its end, along the way.
    pub fn length(&self) -> f64 {
        self.along[self.along.len() - 1]
    }

    /// How many gaps there are in it.
    pub fn gaps(&self) -> usize {
        self.gaps.len()
    }

    /// The sample at or before `t`, and how much of the way to the next one `t` is.
    fn find(&self, t: f64) -> (usize, f64) {
        let after = self.time.partition_point(|&s| s <= t);
        let Some(i) = after.checked_sub(1) else { return (0, 0.0) };
        match self.time.get(after) {
            Some(&next) => (i, (t - self.time[i]) / (next - self.time[i])),
            None => (i, 0.0),
        }
    }

    /// Where it was at `t`, on the straight line between the samples around it. None before the
    /// first and after the last, and in a gap.
    pub fn at(&self, t: f64) -> Option<[f64; 2]> {
        let [first, last] = self.times();
        // A time that was shifted there and back is not to be past an end for its last bit.
        let hair = 1e-9 * (last - first).max(first.abs()).max(last.abs());
        if !(t >= first - hair && t <= last + hair) {
            return None;
        }
        let (i, part) = self.find(t);
        if part == 0.0 {
            return Some([self.x[i], self.y[i]]);
        }
        if self.gaps.binary_search(&(i + 1)).is_ok() {
            return None;
        }
        let between = |v: &[f64]| v[i] + (v[i + 1] - v[i]) * part;
        Some([between(&self.x), between(&self.y)])
    }

    /// How far it had come at `t`: nowhere before it began, all the way once it has ended. In a
    /// gap it goes on evenly, so that the way to a time never gets shorter as that gets later.
    pub fn distance_at(&self, t: f64) -> f64 {
        let (i, part) = self.find(t);
        match self.along.get(i + 1) {
            Some(next) if part > 0.0 => self.along[i] + (next - self.along[i]) * part,
            _ => self.along[i],
        }
    }

    /// When it was that far: when it got there, or when it went on from there.
    pub fn time_at(&self, far: f64, stay: Stay) -> f64 {
        let far = far.clamp(0.0, self.length());
        let i = match stay {
            Stay::Reached => self.along.partition_point(|&d| d < far),
            Stay::Left => self.along.partition_point(|&d| d <= far),
        };
        let Some(before) = i.checked_sub(1) else { return self.time[0] };
        let Some(&next) = self.along.get(i) else { return self.time[before] };
        let part = (far - self.along[before]) / (next - self.along[before]);
        self.time[before] + (self.time[i] - self.time[before]) * part
    }

    /// Thin the samples out, level by level, each from the one before.
    fn thin(&mut self) {
        let [x0, x1, y0, y1] = self.bounds;
        let across = ((x1 - x0) * self.scale[0]).hypot((y1 - y0) * self.scale[1]);
        let n = self.len();
        self.levels = vec![self.level(0.0, (0..n as u32).collect())];
        if n <= CHUNK || across <= 0.0 {
            return;
        }
        // From finer than anyone zooms to what a small picture of all of it shows.
        for step in 0..6 {
            let apart = across * 2f64.powi(2 * step - 18);
            let before = &self.levels[self.levels.len() - 1].kept;
            let mut kept: Vec<u32> = Vec::new();
            let mut gaps = self.gaps.iter().peekable();
            for (k, &i) in before.iter().enumerate() {
                let at = i as usize;
                while gaps.peek().is_some_and(|&&g| g < at) {
                    gaps.next();
                }
                let starts = gaps.peek().is_some_and(|&&g| g == at);
                let next = before.get(k + 1).map(|&j| j as usize);
                let ends = next.is_none_or(|j| {
                    let mut later = gaps.clone();
                    later.find(|&&g| g > at).is_some_and(|&g| g <= j)
                });
                let far = kept.last().is_none_or(|&j| {
                    let j = j as usize;
                    let dx = (self.x[at] - self.x[j]) * self.scale[0];
                    let dy = (self.y[at] - self.y[j]) * self.scale[1];
                    dx.hypot(dy) >= apart
                });
                if starts || ends || far {
                    kept.push(i);
                }
            }
            // One that leaves hardly anything out is not worth its room.
            if kept.len() * 10 <= before.len() * 9 {
                let level = self.level(apart, kept);
                self.levels.push(level);
            }
        }
    }

    fn level(&self, apart: f64, kept: Vec<u32>) -> Level {
        // Each box reaches to the first sample of the next: the line between them is in it.
        let boxes = (0..kept.len())
            .step_by(CHUNK)
            .map(|from| {
                let those = &kept[from..(from + CHUNK + 1).min(kept.len())];
                let point = |&i: &u32| (self.x[i as usize], self.y[i as usize]);
                those.iter().map(point).fold(NOWHERE, |b, (x, y)| around(b, x, y))
            })
            .collect();
        Level { apart, kept, boxes }
    }

    /// The way between two times as far as it is in `view`, `[x0, x1, y0, y1]`, to be drawn where
    /// what is closer than `fine`, a distance, cannot be told apart: an x and a y for each point,
    /// with NaN in both where the line is broken. It starts and ends right at the two times.
    pub fn drawn(&self, [t0, t1]: [f64; 2], view: [f64; 4], fine: f64) -> (Vec<f64>, Vec<f64>) {
        let (mut xs, mut ys) = (Vec::new(), Vec::new());
        let [first, last] = self.times();
        if t0.is_nan() || t1.is_nan() || t0 > t1 || t1 < first || t0 > last {
            return (xs, ys);
        }
        let level = self.levels.iter().rev().find(|l| l.apart <= fine).unwrap_or(&self.levels[0]);
        // The samples in those times, and the ones of the level among them.
        let inside: Range<usize> = {
            let from = self.time.partition_point(|&t| t < t0);
            from..self.time.partition_point(|&t| t <= t1).max(from)
        };
        let of_level = {
            let from = level.kept.partition_point(|&i| (i as usize) < inside.start);
            from..level.kept.partition_point(|&i| (i as usize) < inside.end).max(from)
        };
        let mut pen = Pen { xs: &mut xs, ys: &mut ys, gaps: &self.gaps, last: None };
        // A place between two samples is after the first of them; it is in no gap.
        if t0 > first {
            if let Some([x, y]) = self.at(t0) {
                pen.to(self.find(t0).0, x, y);
            }
        }
        // The samples the level leaves out at both ends are there: else the ends would jump
        // from one kept sample to the next as the times move.
        let point = |i: usize| (i, self.x[i], self.y[i]);
        let (a, b) = match of_level.is_empty() {
            true => (inside.start, inside.start),
            false => {
                let at = |k: usize| level.kept[k] as usize;
                (at(of_level.start), at(of_level.end - 1) + 1)
            }
        };
        let fill = |pen: &mut Pen<'_>, those: Range<usize>| {
            let step = (those.len() / 64).max(1);
            for i in those.clone().step_by(step).chain(those.end.checked_sub(1)) {
                if those.contains(&i) {
                    let (i, x, y) = point(i);
                    pen.to(i, x, y);
                }
            }
        };
        fill(&mut pen, inside.start..a);
        let seen =
            |b: &[f64; 4]| b[0] <= view[1] && b[1] >= view[0] && b[2] <= view[3] && b[3] >= view[2];
        let mut k = of_level.start;
        while k < of_level.end {
            let chunk = k / CHUNK;
            let end = ((chunk + 1) * CHUNK).min(of_level.end);
            if seen(&level.boxes[chunk]) {
                // With the first of the next, which the line goes on to.
                for &i in &level.kept[k..(end + 1).min(of_level.end)] {
                    let (i, x, y) = point(i as usize);
                    pen.to(i, x, y);
                }
            } else {
                pen.lift();
            }
            k = end;
        }
        fill(&mut pen, b..inside.end);
        if t1 < last {
            if let Some([x, y]) = self.at(t1) {
                pen.to(self.find(t1).0, x, y);
            }
        }
        (xs, ys)
    }
}

/// What draws a line from sample to sample, and lifts off at the gaps.
struct Pen<'a> {
    xs: &'a mut Vec<f64>,
    ys: &'a mut Vec<f64>,
    gaps: &'a [usize],
    /// The sample it is at, or after.
    last: Option<usize>,
}

impl Pen<'_> {
    fn to(&mut self, i: usize, x: f64, y: f64) {
        if let Some(last) = self.last {
            // It is there already: the first of a chunk, which the one before went on to.
            if last == i && self.xs.last() == Some(&x) && self.ys.last() == Some(&y) {
                return;
            }
            let next = self.gaps.partition_point(|&g| g <= last);
            if self.gaps.get(next).is_some_and(|&g| g <= i) {
                self.lift();
            }
        }
        self.xs.push(x);
        self.ys.push(y);
        self.last = Some(i);
    }

    fn lift(&mut self) {
        if self.last.take().is_some() {
            self.xs.push(f64::NAN);
            self.ys.push(f64::NAN);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAN: f64 = f64::NAN;
    const ALL: [f64; 4] = [f64::MIN, f64::MAX, f64::MIN, f64::MAX];

    fn track(samples: &[(f64, f64, f64)]) -> Track {
        Track::new(samples.iter().copied(), |_| [1.0, 1.0]).unwrap()
    }

    /// East for 4 m, still for 3 s, north for 3 m.
    fn stop() -> Track {
        track(&[(0., 0., 0.), (2., 4., 0.), (3., 4., 0.), (5., 4., 0.), (6., 4., 3.)])
    }

    #[test]
    fn it_is_between_its_samples_and_nowhere_past_its_ends() {
        let t = stop();
        assert_eq!(t.at(0.5), Some([1.0, 0.0]));
        assert_eq!(t.at(4.0), Some([4.0, 0.0]));
        assert_eq!(t.at(6.0), Some([4.0, 3.0]));
        assert_eq!((t.at(-0.1), t.at(6.1), t.at(NAN)), (None, None, None));
        // Shifted there and back, an end is still one.
        let end = (0.3 + 0.1) - 0.1;
        assert!(end > 0.3);
        assert_eq!(track(&[(0.0, 0., 0.), (0.3, 1., 2.)]).at(end), Some([1.0, 2.0]));
        assert_eq!((t.length(), t.times(), t.bounds()), (7.0, [0.0, 6.0], [0.0, 4.0, 0.0, 3.0]));
    }

    #[test]
    fn a_stay_has_a_first_and_a_last_time() {
        let t = stop();
        assert_eq!(t.time_at(4.0, Stay::Reached), 2.0);
        assert_eq!(t.time_at(4.0, Stay::Left), 5.0);
        assert_eq!(t.time_at(5.5, Stay::Reached), 5.5);
        assert_eq!(t.time_at(5.5, Stay::Left), 5.5);
        assert_eq!((t.distance_at(-1.0), t.distance_at(4.2), t.distance_at(99.0)), (0.0, 4.0, 7.0));
        // Past the ends, the ends.
        assert_eq!(t.time_at(-3.0, Stay::Reached), 0.0);
        assert_eq!(t.time_at(99.0, Stay::Left), 6.0);
        // What never moves is at its only distance all the time.
        let still = track(&[(1., 5., 5.), (2., 5., 5.), (3., 5., 5.)]);
        assert_eq!(still.length(), 0.0);
        assert_eq!(still.time_at(0.0, Stay::Reached), 1.0);
        assert_eq!(still.time_at(0.0, Stay::Left), 3.0);
        assert_eq!(track(&[(1., 5., 5.)]).at(1.0), Some([5.0, 5.0]));
    }

    #[test]
    fn nobody_knows_where_it_is_in_a_gap() {
        let t = track(&[(0., 0., 0.), (1., 1., 0.), (2., NAN, 0.), (3., 3., 0.), (4., 4., 0.)]);
        assert_eq!(t.gaps(), 1);
        assert_eq!((t.at(1.0), t.at(2.0), t.at(3.0)), (Some([1., 0.]), None, Some([3., 0.])));
        // But it got on meanwhile.
        assert_eq!((t.distance_at(2.0), t.length()), (2.0, 4.0));
        let (x, _) = t.drawn([0.0, 4.0], ALL, 0.0);
        assert!(x[2].is_nan() && x.len() == 5, "{x:?}");
        // One without a position first, or last, is before the start, or after the end.
        let t = track(&[(0., NAN, NAN), (1., 1., 0.), (2., 2., 0.), (3., 0., NAN)]);
        assert_eq!((t.gaps(), t.times()), (0, [1.0, 2.0]));
        assert!(Track::new([(0.0, NAN, 1.0)], |_| [1.0; 2]).is_none());
        assert!(Track::new([], |_| [1.0; 2]).is_none());
    }

    #[test]
    fn a_position_in_every_tenth_row_is_no_gap() {
        let row = |i: usize| {
            let known = i.is_multiple_of(10) && !(300..400).contains(&i);
            (i as f64 * 0.01, if known { i as f64 } else { NAN }, 0.0)
        };
        let t = Track::new((0..1000).map(row), |_| [1.0; 2]).unwrap();
        assert_eq!(t.gaps(), 1, "only where it was lost for longer");
        assert_eq!(t.at(0.05).map(|p| p[0].round()), Some(5.0));
        assert_eq!(t.at(3.5), None);
    }

    #[test]
    fn samples_out_of_order_are_put_in_it() {
        let t = track(&[(2., 2., 0.), (0., 0., 0.), (NAN, 9., 9.), (1., 1., 0.)]);
        assert_eq!((t.at(0.5), t.length()), (Some([0.5, 0.0]), 2.0));
    }

    #[test]
    fn x_and_y_are_scaled_for_distances_alone() {
        let t = Track::new([(0., 0., 10.), (1., 4., 10.)], |b| {
            assert_eq!(b, [0.0, 4.0, 10.0, 10.0]);
            [0.5, 1.0]
        });
        let t = t.unwrap();
        assert_eq!((t.length(), t.at(1.0)), (2.0, Some([4.0, 10.0])));
    }

    #[test]
    fn distances_can_be_others_elsewhere() {
        let samples = [(0., 0., 0.), (1., 1., 0.), (2., 1., 5.), (3., 2., 5.)];
        // Further to the north x is half as long.
        let apart = |_: [f64; 2], a: [f64; 2], b: [f64; 2]| {
            ((b[0] - a[0]) * if a[1] > 1.0 { 0.5 } else { 1.0 }).hypot(b[1] - a[1])
        };
        let t = Track::measured(samples, |_| [1.0, 1.0], apart).unwrap();
        assert_eq!([1.0, 2.0, 3.0].map(|at| t.distance_at(at)), [1.0, 6.0, 6.5]);
    }

    #[test]
    fn it_is_drawn_from_time_to_time() {
        let t = track(&[(0., 0., 0.), (1., 1., 0.), (2., 2., 0.), (3., 3., 0.)]);
        assert_eq!(t.drawn([0.5, 2.25], ALL, 0.0).0, [0.5, 1.0, 2.0, 2.25]);
        assert_eq!(t.drawn([1.0, 2.0], ALL, 0.0).0, [1.0, 2.0]);
        // Between two samples.
        assert_eq!(t.drawn([1.25, 1.5], ALL, 0.0).0, [1.25, 1.5]);
        assert_eq!(t.drawn([-5.0, 9.0], ALL, 0.0).0, [0.0, 1.0, 2.0, 3.0]);
        assert!(t.drawn([4.0, 9.0], ALL, 0.0).0.is_empty());
        assert!(t.drawn([-4.0, -1.0], ALL, 0.0).0.is_empty());
        assert!(t.drawn([2.0, 1.0], ALL, 0.0).0.is_empty());
    }

    /// A long way round and round, with gaps.
    fn spiral(n: usize) -> Vec<(f64, f64, f64)> {
        let point = |i: usize| {
            let a = i as f64 * 1e-3;
            let lost = (n / 2..n / 2 + 900).contains(&i);
            (i as f64 * 0.01, if lost { NAN } else { a * a.cos() }, a * a.sin())
        };
        (0..n).map(point).collect()
    }

    /// The least distance from a point to a line that is broken at NaN.
    fn off(x: f64, y: f64, xs: &[f64], ys: &[f64]) -> f64 {
        let mut least = f64::INFINITY;
        for i in 1..xs.len() {
            let (ax, ay, bx, by) = (xs[i - 1], ys[i - 1], xs[i], ys[i]);
            if ax.is_nan() || bx.is_nan() {
                continue;
            }
            let (dx, dy) = (bx - ax, by - ay);
            let l = dx * dx + dy * dy;
            let k = if l > 0.0 { ((x - ax) * dx + (y - ay) * dy) / l } else { 0.0 };
            let k = k.clamp(0.0, 1.0);
            least = least.min((ax + k * dx - x).hypot(ay + k * dy - y));
        }
        least
    }

    #[test]
    fn thinned_out_it_is_where_it_was() {
        let samples = spiral(60_000);
        let t = track(&samples);
        assert!(t.levels.len() > 2);
        let fine = t.bounds().iter().fold(0.0f64, |a, b| a.max(b.abs())) / 100.0;
        let (xs, ys) = t.drawn([0.0, 1e9], ALL, fine);
        assert!(xs.len() < 12_000, "{}", xs.len());
        assert_eq!(xs.iter().filter(|x| x.is_nan()).count(), 1, "the gap is still one");
        for &(_, x, y) in samples.iter().step_by(37).filter(|s| !s.1.is_nan()) {
            let off = off(x, y, &xs, &ys);
            assert!(off <= 2.0 * fine, "{off} off at {x} {y}, {fine}");
        }
    }

    #[test]
    fn of_a_part_of_it_nothing_in_the_view_is_missing() {
        let samples = spiral(60_000);
        let t = track(&samples);
        let view = [5.0, 12.0, -3.0, 4.0];
        let (xs, ys) = t.drawn([0.0, 1e9], view, 0.0);
        assert!(xs.len() < 40_000, "{}", xs.len());
        let mut inside = 0;
        for &(_, x, y) in &samples {
            if x >= view[0] && x <= view[1] && y >= view[2] && y <= view[3] {
                inside += 1;
                if inside % 29 == 0 {
                    assert!(off(x, y, &xs, &ys) < 1e-9, "{x} {y}");
                }
            }
        }
        assert!(inside > 1000);
    }
}
