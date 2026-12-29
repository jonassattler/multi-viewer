//! Where something was at each time: the way it took, how far along that it was, and when it was
//! there. Times say where; the other way round one place can have many times, as anything that
//! stands still has.

use std::ops::Range;

/// Samples without a position between two that have one are a gap, across which nobody knows
/// where it was, once the two are this many times as far apart as two usually are. A position in
/// every hundredth row of a table, which has rows for other things too, is no gap. Nor is it where
/// one, two or three of them are missing: a receiver leaves one out now and then, and it was about on
/// the line between those around it.
const GAP: f64 = 4.5;

/// The times of the two ends of a stay: a distance is reached at the first and left at the last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stay {
    Reached,
    Left,
}

/// Once that a track comes by a place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pass {
    /// When it is the nearest to the place, the first time if it stays there, and how near.
    pub time: f64,
    pub off: f64,
    /// From when to when it is where it is then, or so close to that that nobody can tell.
    pub stay: [f64; 2],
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
    /// How long it usually is from one sample to the next.
    usual: f64,
    /// The samples before which there is a gap, ascending.
    gaps: Vec<usize>,
    /// What an x and a y are multiplied by to be a distance.
    scale: [f64; 2],
    bounds: [f64; 4],
    /// Fewer and fewer of the samples, for drawing: see [`Track::drawn`].
    levels: Vec<Level>,
}

/// The way between two times, to be drawn: a time, an x and a y for each point, with NaN in all
/// three where the line is broken.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawn {
    pub time: Vec<f64>,
    pub x: Vec<f64>,
    pub y: Vec<f64>,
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
        let mut each: Vec<f64> = time.windows(2).map(|w| w[1] - w[0]).collect();
        let middle = each.len() / 2;
        let usual = match each.is_empty() {
            true => 0.0,
            false => *each.select_nth_unstable_by(middle, f64::total_cmp).1,
        };
        after_none.retain(|&i| time[i] - time[i - 1] > GAP * usual);
        let scale = scale(bounds);
        let mut far = 0.0;
        let mut along = Vec::with_capacity(time.len());
        along.push(0.0);
        for i in 1..time.len() {
            let step = apart(scale, [x[i - 1], y[i - 1]], [x[i], y[i]]);
            // One that is too far for a number to say is none: nothing could be found after it.
            if (far + step).is_finite() {
                far += step;
            }
            along.push(far);
        }
        let mut track =
            Track { time, x, y, along, usual, gaps: after_none, scale, bounds, levels: Vec::new() };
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

    /// How long it usually is from one position to the next: between them it is on the straight
    /// line from one to the other. 0 if there is only one.
    pub fn usual(&self) -> f64 {
        self.usual
    }

    /// The same, where whoever made it knows better how often it was measured: a sample at which
    /// only one of x and y was is one more here.
    pub fn measured_every(self, usual: f64) -> Track {
        Track { usual, ..self }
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

    /// The time of the last sample before `t`, if there is one.
    pub fn sample_before(&self, t: f64) -> Option<f64> {
        self.time.partition_point(|&s| s < t).checked_sub(1).map(|i| self.time[i])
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
        // All of the way is not rounded to a moment after it has got there.
        (self.time[before] + (self.time[i] - self.time[before]) * part).min(self.time[i])
    }

    /// Every time it comes by a place, no farther from it than `reach`, in the order they come.
    /// `scale` is what an x and a y are multiplied by for what `reach` is in, around there; what is
    /// closer than `same` in that cannot be told apart.
    pub fn passes(&self, place: [f64; 2], scale: [f64; 2], reach: f64, same: f64) -> Vec<Pass> {
        // All of it is around the place from here on.
        let from =
            |i: usize| [(self.x[i] - place[0]) * scale[0], (self.y[i] - place[1]) * scale[1]];
        let fine = same / 4.0 * (self.scale[0] / scale[0]).abs();
        let level = self.levels.iter().rev().find(|l| l.apart <= fine).unwrap_or(&self.levels[0]);
        let near = |&[x0, x1, y0, y1]: &[f64; 4]| {
            let off = |v: f64, [a, b]: [f64; 2], by: f64| (a - v).max(v - b).max(0.0) * by.abs();
            off(place[0], [x0, x1], scale[0]).hypot(off(place[1], [y0, y1], scale[1])) <= reach
        };
        // The line from each sample that is kept to the next: the nearest one of each time.
        let mut found: Vec<(f64, usize)> = Vec::new();
        let mut by = false;
        for (chunk, seen) in level.boxes.iter().map(near).enumerate() {
            if !seen {
                by = false;
                continue;
            }
            for k in chunk * CHUNK..((chunk + 1) * CHUNK).min(level.kept.len()) {
                let i = level.kept[k] as usize;
                let next = level.kept.get(k + 1).map(|&j| j as usize);
                let next = next.filter(|j| self.gaps.binary_search(j).is_err());
                let (off, _) = nearest(from(i), from(next.unwrap_or(i)));
                match found.last_mut() {
                    _ if off > reach => by = false,
                    Some(best) if by => *best = if off < best.0 { (off, k) } else { *best },
                    _ => {
                        found.push((off, k));
                        by = true;
                    }
                }
                by &= next.is_some();
            }
        }
        let of = |(_, k): (f64, usize)| {
            // Among those that were left out between the two, too.
            let first = level.kept[k] as usize;
            let last = level.kept.get(k + 1).map_or(first, |&j| j as usize);
            let last = if self.gaps.binary_search(&last).is_ok() { first } else { last };
            let (mut off, mut part) = nearest(from(first), from(first));
            let mut at = first;
            for i in first..last {
                let (o, p) = nearest(from(i), from(i + 1));
                if o < off {
                    (off, part, at) = (o, p, i);
                }
            }
            let time = match self.time.get(at + 1) {
                Some(next) if part > 0.0 => self.time[at] + (next - self.time[at]) * part,
                _ => self.time[at],
            };
            Pass { time, off, stay: self.stay(at, part, scale, same) }
        };
        found.into_iter().map(of).collect()
    }

    /// From when to when it is no farther than `same` from where it is `part` of the way from a
    /// sample to the next.
    fn stay(&self, at: usize, part: f64, scale: [f64; 2], same: f64) -> [f64; 2] {
        let there = |i: usize| [self.x[i] * scale[0], self.y[i] * scale[1]];
        let a = there(at);
        let b = if part > 0.0 { there(at + 1) } else { a };
        let is = [a[0] + (b[0] - a[0]) * part, a[1] + (b[1] - a[1]) * part];
        let from = |i: usize| {
            let [x, y] = there(i);
            [x - is[0], y - is[1]]
        };
        let time = |i: usize| self.time[i];
        let now = match part > 0.0 {
            true => time(at) + (time(at + 1) - time(at)) * part,
            false => time(at),
        };
        // From a place and a time in reach to the samples one after the other, as long as they are
        // in reach too, and to where the line to the first that is not leaves it.
        let gone = |those: &mut dyn Iterator<Item = (usize, bool)>| {
            let (mut last, mut when) = ([0.0, 0.0], now);
            for (i, gap) in those {
                if gap {
                    break;
                }
                let to = from(i);
                if to[0].hypot(to[1]) > same {
                    return when + (time(i) - when) * leaves(last, to, same);
                }
                (last, when) = (to, time(i));
            }
            when
        };
        let is_gap = |i: usize| self.gaps.binary_search(&i).is_ok();
        let before = if part > 0.0 { at + 1 } else { at };
        let start = gone(&mut (0..before).rev().map(|i| (i, is_gap(i + 1))));
        let end = gone(&mut (at + 1..self.len()).map(|i| (i, is_gap(i))));
        [start, end]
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
        // From finer than anyone zooms to what a small picture of all of it shows. The one that is
        // drawn has no more than about twice as many as are needed.
        for step in 0..=10 {
            let apart = across * 2f64.powi(step - 18);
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
    pub fn drawn(&self, times: [f64; 2], view: [f64; 4], fine: f64) -> (Vec<f64>, Vec<f64>) {
        let drawn = self.timed(times, view, fine);
        (drawn.x, drawn.y)
    }

    /// The same with the time of each point. What was left out after one was near it: until the
    /// time of the next.
    pub fn timed(&self, [t0, t1]: [f64; 2], view: [f64; 4], fine: f64) -> Drawn {
        let mut out = Drawn::default();
        let [first, last] = self.times();
        if t0.is_nan() || t1.is_nan() || t0 > t1 || t1 < first || t0 > last {
            return out;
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
        let mut pen = Pen { out: &mut out, gaps: &self.gaps, last: None };
        // A place between two samples is after the first of them; it is in no gap.
        if t0 > first {
            if let Some([x, y]) = self.at(t0) {
                pen.to(self.find(t0).0, [t0, x, y]);
            }
        }
        // The samples the level leaves out at both ends are there: else the ends would jump
        // from one kept sample to the next as the times move.
        let point = |i: usize| [self.time[i], self.x[i], self.y[i]];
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
                    pen.to(i, point(i));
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
                    pen.to(i as usize, point(i as usize));
                }
            } else {
                pen.lift();
            }
            k = end;
        }
        fill(&mut pen, b..inside.end);
        if t1 < last {
            if let Some([x, y]) = self.at(t1) {
                pen.to(self.find(t1).0, [t1, x, y]);
            }
        }
        out
    }
}

/// What draws a line from sample to sample, and lifts off at the gaps.
struct Pen<'a> {
    out: &'a mut Drawn,
    gaps: &'a [usize],
    /// The sample it is at, or after.
    last: Option<usize>,
}

impl Pen<'_> {
    fn to(&mut self, i: usize, at: [f64; 3]) {
        if let Some(last) = self.last {
            // It is there already: the first of a chunk, which the one before went on to.
            if last == i && self.out.x.last() == Some(&at[1]) && self.out.y.last() == Some(&at[2]) {
                return;
            }
            let next = self.gaps.partition_point(|&g| g <= last);
            if self.gaps.get(next).is_some_and(|&g| g <= i) {
                self.lift();
            }
        }
        self.put(at);
        self.last = Some(i);
    }

    fn lift(&mut self) {
        if self.last.take().is_some() {
            self.put([f64::NAN; 3]);
        }
    }

    fn put(&mut self, [t, x, y]: [f64; 3]) {
        self.out.time.push(t);
        self.out.x.push(x);
        self.out.y.push(y);
    }
}

/// How far from nowhere the line from `a` to `b` is, and how much of the way along it that is.
fn nearest(a: [f64; 2], b: [f64; 2]) -> (f64, f64) {
    let d = [b[0] - a[0], b[1] - a[1]];
    let long = d[0] * d[0] + d[1] * d[1];
    let part = if long > 0.0 { -(a[0] * d[0] + a[1] * d[1]) / long } else { 0.0 };
    let part = part.clamp(0.0, 1.0);
    ((a[0] + d[0] * part).hypot(a[1] + d[1] * part), part)
}

/// How much of the way from `a`, which is in `reach` of nowhere, to `b`, which is not, is in it.
fn leaves(a: [f64; 2], b: [f64; 2], reach: f64) -> f64 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let long = d[0] * d[0] + d[1] * d[1];
    let half = a[0] * d[0] + a[1] * d[1];
    let inside = a[0] * a[0] + a[1] * a[1] - reach * reach;
    let part = ((half * half - long * inside).max(0.0).sqrt() - half) / long;
    if part.is_finite() {
        part.clamp(0.0, 1.0)
    } else {
        0.0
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

    /// A broken channel: a step from one end of what a number can be to the other has no length.
    #[test]
    fn positions_as_far_apart_as_numbers_go_are_a_track_too() {
        for scale in [[1.0, 1.0], [0.0, 1.0], [1e300, 1.0]] {
            let samples = [(0., 1e308, 0.), (1., -1e308, 0.), (2., 1e308, 5.), (3., 1e308, 9.)];
            let track = Track::new(samples, |_| scale).unwrap();
            assert!(track.length().is_finite());
            for far in [0.0, 1.0, 1e308, f64::INFINITY, -1.0] {
                let times = [Stay::Reached, Stay::Left].map(|stay| track.time_at(far, stay));
                assert!(times.iter().all(|t| (0.0..=3.0).contains(t)), "{scale:?} {far} {times:?}");
            }
        }
    }

    #[test]
    fn it_has_got_there_no_later_than_it_left() {
        let start = 1.4525955251912377;
        let end =
            start + 1.9777080738511361 + 2.64880980548878 + 2.0708018567420714 + 2.296169034455909;
        let track = Track::new([(start, 0.0, 0.0), (end, 0.0, -1.0)], |_| [1.0, 1.0]).unwrap();
        let far = track.length();
        assert_eq!([Stay::Reached, Stay::Left].map(|stay| track.time_at(far, stay)), [end, end]);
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

    fn close(a: &[f64], b: &[f64]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9)
    }

    #[test]
    fn it_comes_by_a_place_at_a_time_or_stays_there_for_some() {
        let t = stop();
        let by = |x: f64, y: f64| t.passes([x, y], [1.0, 1.0], 0.5, 0.1);
        // On its way east at 2 m a second, it is for a tenth of one where it is.
        let one = by(1.0, 0.3);
        assert_eq!(one.len(), 1);
        assert!(close(&[one[0].time, one[0].off], &[0.5, 0.3]), "{one:?}");
        assert!(close(&one[0].stay, &[0.45, 0.55]), "{one:?}");
        // Where it stood, for as long as it did, and the last and the first of the way there.
        let stood = by(4.1, 0.0);
        assert_eq!(stood.len(), 1);
        assert_eq!(stood[0].time, 2.0);
        assert!(close(&stood[0].stay, &[1.95, 5.0 + 0.1 / 3.0]), "{stood:?}");
        // At its ends there is no more of it.
        assert!(close(&by(0.0, 0.0)[0].stay, &[0.0, 0.05]));
        assert!(close(&by(4.0, 3.2)[0].stay, &[6.0 - 0.1 / 3.0, 6.0]));
        assert!(by(1.0, 0.6).is_empty() && by(-0.6, 0.0).is_empty());
        // What is near is in what `scale` makes of an x and a y.
        assert_eq!(t.passes([1.0, 0.6], [1.0, 0.5], 0.5, 0.1).len(), 1);
        let far = t.passes([2.0, 0.0], [0.01, 0.01], 0.5, 0.1);
        assert_eq!(far.iter().map(|p| p.stay).collect::<Vec<_>>(), [[0.0, 6.0]]);
    }

    #[test]
    fn where_it_crosses_itself_it_comes_by_twice() {
        // East, around and back over where it was; and a gap, beyond which it is there again.
        let t = track(&[
            (0., 0., 0.),
            (10., 10., 0.),
            (20., 10., 10.),
            (30., 5., 10.),
            (40., 5., -10.),
            (41., NAN, NAN),
            (90., 5., 0.2),
            (100., 5., 9.),
        ]);
        assert_eq!(t.gaps(), 1);
        let times = |x, y| -> Vec<f64> {
            t.passes([x, y], [1.0, 1.0], 0.5, 0.1).iter().map(|p| p.time).collect()
        };
        assert!(close(&times(5.0, 0.0), &[5.0, 35.0, 90.0]), "{:?}", times(5.0, 0.0));
        assert!(close(&times(8.0, 0.0), &[8.0]));
        // Nobody knows that it was on the line across the gap.
        assert!(close(&times(5.0, -5.0), &[37.5]));
        let stay = t.passes([5.0, 0.2], [1.0, 1.0], 0.1, 0.1);
        assert!(stay.iter().any(|p| p.stay[0] == 90.0), "{stay:?}");
        // One that is nowhere but at one place is there.
        let dot = track(&[(3., 1., 1.)]);
        let there = dot.passes([1.2, 1.0], [1.0, 1.0], 0.5, 0.1);
        assert_eq!(there.iter().map(|p| (p.time, p.stay)).collect::<Vec<_>>(), [(3.0, [3.0, 3.0])]);
    }

    #[test]
    fn thinned_out_it_comes_by_when_it_did() {
        let samples = spiral(60_000);
        let t = track(&samples);
        let across = t.bounds().iter().fold(0.0f64, |a, b| a.max(b.abs()));
        // All of it on some hundred points: what is kept of it is few.
        let per = 400.0 / across;
        let known: Vec<_> = samples.iter().filter(|s| !s.1.is_nan()).collect();
        for &&(time, x, y) in known.iter().step_by(997) {
            let passes = t.passes([x, y], [per, per], 6.0, 1.5);
            let of = passes.iter().find(|p| p.stay[0] <= time && time <= p.stay[1]);
            let of = of.unwrap_or_else(|| panic!("{time}: {passes:?}"));
            assert!(of.off < 0.5, "{of:?}");
            assert!(passes.is_sorted_by(|a, b| a.stay[1] <= b.stay[0]), "{passes:?}");
            // As good as there, all that while.
            let [a, b] = of.stay;
            let Some([px, py]) = t.at(of.time) else { panic!("{of:?}") };
            for &&(_, x, y) in known.iter().filter(|s| s.0 >= a && s.0 <= b) {
                assert!(((x - px) * per).hypot((y - py) * per) <= 1.5 + 1e-6);
            }
        }
    }

    #[test]
    fn nobody_knows_where_it_is_in_a_gap() {
        let lost = |from: i32, to: i32| {
            let at = |t| (f64::from(t), if t > from && t < to { NAN } else { f64::from(t) }, 0.0);
            track(&(0..=to + 1).map(at).collect::<Vec<_>>())
        };
        let t = lost(1, 6);
        assert_eq!(t.gaps(), 1);
        assert_eq!((t.at(1.0), t.at(2.0), t.at(6.0)), (Some([1., 0.]), None, Some([6., 0.])));
        // But it got on meanwhile.
        assert_eq!((t.distance_at(2.0), t.length()), (2.0, 7.0));
        // Where hardly anything is missing it was on its way.
        for to in 3..=5 {
            let t = lost(1, to);
            assert_eq!((t.gaps(), t.at(2.0)), (0, Some([2., 0.])), "to {to}");
        }
        let t = lost(1, 6);
        let (x, _) = t.drawn([0.0, 7.0], ALL, 0.0);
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
        assert_eq!(
            [0.0, 0.5, 1.0, 9.0].map(|at| t.sample_before(at)),
            [None, Some(0.0), Some(0.0), Some(1.0),]
        );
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
        let timed = t.timed([0.5, 2.25], ALL, 0.0);
        assert_eq!((timed.time.len(), timed.y.len()), (timed.x.len(), timed.x.len()));
        for (at, x) in timed.time.iter().zip(&timed.x) {
            assert_eq!(t.at(*at).unwrap()[0], *x);
        }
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
