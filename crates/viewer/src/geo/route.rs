//! What is seen of a path: found once for all of it, for what is asked of each of the many highlights
//! that can be on it to be looked up and not gone along again. How long that takes does not depend
//! on how many samples the path has.

use egui::{Pos2, Rect, Vec2};
use tsmodel::{Stay, Track};

use super::labels::Spot;
use super::line::Line;

/// How far apart the places along a stretch are that its label can be at.
const STEP: f64 = 24.0;
/// Which way it goes is seen by where it was so many points before and after.
const ON: f32 = 4.0;

/// A path on the screen. `place` is where it was at a time there.
pub(super) struct Route<'a, F> {
    track: &'a Track,
    line: &'a Line,
    pane: Rect,
    place: F,
    /// Where the places of its line are on the screen, but for by how much roads are moved.
    at: Vec<Pos2>,
    /// How much of the way to each of them is in the pane, and how many before each are.
    far: Vec<f64>,
    within: Vec<u32>,
}

/// What of a stretch of time is seen on a path.
pub(super) struct Seen {
    /// The places of the line in that time.
    from: usize,
    to: usize,
    /// What is before the first of them and after the last, if the line goes on there.
    start: Option<Step>,
    end: Option<Step>,
    /// How much of all that is in the pane.
    pub long: f32,
}

/// The line from a place to the next, or what of it is in a stretch: where that is from and to and
/// when, and which part of it is in the pane.
#[derive(Clone, Copy)]
struct Step {
    ends: [(Pos2, f64); 2],
    part: [f32; 2],
}

impl Step {
    fn new(pane: Rect, ends: [(Pos2, f64); 2]) -> Option<Step> {
        Some(Step { ends, part: clipped(pane, ends.map(|(at, _)| at))? })
    }

    fn long(&self) -> f64 {
        let [(a, _), (b, _)] = self.ends;
        f64::from(a.distance(b) * (self.part[1] - self.part[0]))
    }
}

impl<'a, F: Fn(f64) -> Option<Pos2>> Route<'a, F> {
    pub fn new(
        (track, line): (&'a Track, &'a Line),
        pane: Rect,
        on_screen: impl Fn([f64; 2]) -> Pos2,
        place: F,
    ) -> Self {
        let n = line.at.len();
        let at: Vec<Pos2> = line.at.iter().map(|at| on_screen(*at)).collect();
        let (mut far, mut within) = (Vec::with_capacity(n), Vec::with_capacity(n + 1));
        let (mut long, mut many) = (0.0f64, 0);
        for (k, is) in at.iter().enumerate() {
            if let Some(was) = k.checked_sub(1).map(|k| at[k]) {
                // One that is not a number is in no pane.
                if let Some([a, b]) = clipped(pane, [was, *is]) {
                    long += f64::from(was.distance(*is) * (b - a));
                }
            }
            far.push(long);
            within.push(many);
            many += u32::from(pane.contains(*is));
        }
        within.push(many);
        Route { track, line, pane, place, at, far, within }
    }

    /// Where it was at a time, if that is in the pane.
    pub fn at(&self, time: f64) -> Option<Pos2> {
        (self.place)(time).filter(|at| self.pane.contains(*at))
    }

    /// What of a stretch is in the pane, and the best place for its label. None if nothing of it is.
    pub fn seen(&self, [a, b]: [f64; 2]) -> Option<(Seen, Spot)> {
        let (from, to) = self.line.places([a, b]);
        let last = |k: usize| (self.at[k], self.line.times()[k]);
        let ends = [a, b].map(|time| Some(((self.place)(time)?, time)));
        let step = |a: Option<_>, b: Option<_>| Step::new(self.pane, [a?, b?]);
        let (start, end) = if from == to {
            (step(ends[0], ends[1]).filter(|_| self.line.goes(from)), None)
        } else {
            let start = self.line.goes(from).then(|| step(ends[0], Some(last(from))));
            let end = self.line.goes(to).then(|| step(Some(last(to - 1)), ends[1]));
            (start.flatten(), end.flatten())
        };
        let long = |step: &Option<Step>| step.as_ref().map_or(0.0, Step::long);
        let long = long(&start) + self.between(from, to) + long(&end);
        let seen = Seen { from, to, start, end, long: long as f32 };
        // Where half of its way was gone, if that is in view: there it stays while the map is moved.
        let half = middle(self.track, [a, b]).and_then(|time| Some((self.at(time)?, time)));
        let first = half.or_else(|| {
            if long > 0.0 {
                return Some(self.along(&seen, long / 2.0));
            }
            // It stood there; or there is nothing of it, as in a gap: then where that began.
            let there = |time: f64| Some((self.at(time)?, time));
            let stood = || {
                let is = |k: &usize| self.pane.contains(self.at[*k]);
                let any = self.within[to] > self.within[from];
                (from..to).find(is).filter(|_| any).map(last)
            };
            let before = || there(self.track.sample_before(a)?);
            there(a).or_else(stood).or_else(before)
        });
        let (at, time) = first?;
        Some((seen, Spot { at, way: self.way(time), time }))
    }

    /// The other places along it that its label can be at: to both sides of its middle, the nearest
    /// first, as far as it goes.
    pub fn spots(&self, seen: &Seen) -> Vec<Spot> {
        let half = f64::from(seen.long) / 2.0;
        let steps = ((half / STEP) as usize).min(8);
        let apart = half / (steps as f64 + 0.5);
        let both = (1..=steps).flat_map(|i| [-1.0, 1.0].map(|to| half + to * apart * i as f64));
        both.map(|far| {
            let (at, time) = self.along(seen, far);
            Spot { at, way: self.way(time), time }
        })
        .collect()
    }

    /// How much is seen from one place of the line to another, the last not among them.
    fn between(&self, from: usize, to: usize) -> f64 {
        if to > from {
            self.far[to - 1] - self.far[from]
        } else {
            0.0
        }
    }

    /// Where it is so far along what is seen of a stretch, and when that was.
    fn along(&self, seen: &Seen, far: f64) -> (Pos2, f64) {
        let start = seen.start.as_ref().map_or(0.0, Step::long);
        let between = self.between(seen.from, seen.to);
        let (step, left) = if far <= start || (between <= 0.0 && seen.end.is_none()) {
            (seen.start, far)
        } else if far - start <= between || seen.end.is_none() {
            let to = self.far[seen.from] + far - start;
            let those = &self.far[seen.from + 1..seen.to];
            let k = seen.from + 1 + those.partition_point(|&f| f < to).min(those.len() - 1);
            let ends = [k - 1, k].map(|k| (self.at[k], self.line.times()[k]));
            (Step::new(self.pane, ends), to - self.far[k - 1])
        } else {
            (seen.end, far - start - between)
        };
        let Some(step) = step else { return (self.pane.center(), f64::NAN) };
        let long = step.long();
        let part = if long > 0.0 { (left / long).clamp(0.0, 1.0) as f32 } else { 0.0 };
        let part = step.part[0] + (step.part[1] - step.part[0]) * part;
        let [(from, a), (to, b)] = step.ends;
        // It need not have gone as fast all along a straight line, which is seen of a long one.
        const SEEN: f32 = 4.0;
        let [had, has] = match from.distance(to) > SEEN {
            true => [a, b].map(|time| self.track.distance_at(time)),
            false => [0.0; 2],
        };
        let time = if has > had {
            let far = had + (has - had) * f64::from(part);
            self.track.time_at(far, Stay::Reached).clamp(a, b)
        } else {
            a + (b - a) * f64::from(part)
        };
        // On the very edge it can be a hair past that.
        let at = (self.place)(time).unwrap_or_else(|| from.lerp(to, part));
        (at.clamp(self.pane.min, self.pane.max), time)
    }

    /// Which way it goes on the screen at a time: from a little before to a little after.
    pub fn way(&self, time: f64) -> Vec2 {
        /// No more places than so many are looked at.
        const MANY: usize = 256;
        let times = self.line.times();
        let next = times.partition_point(|&t| t <= time);
        let Some(last) = next.checked_sub(1) else { return Vec2::RIGHT };
        // Where it is between two places that are near one another does not matter.
        let long = self.line.goes(next) && self.at[last].distance(self.at[next]) > ON / 2.0;
        let here = match long {
            true => {
                let [had, is, has] =
                    [times[last], time, times[next]].map(|t| self.track.distance_at(t));
                let part = if has > had { (is - had) / (has - had) } else { 0.0 };
                self.at[last].lerp(self.at[next], part.clamp(0.0, 1.0) as f32)
            }
            false => self.at[last],
        };
        // The first that is some way off, or else the farthest there is.
        let goes = |places: &mut dyn Iterator<Item = usize>| {
            let mut best = Vec2::ZERO;
            for k in places.take(MANY) {
                let to = self.at[k] - here;
                if to.x.is_nan() {
                    break;
                }
                best = if to == Vec2::ZERO { best } else { to };
                if best.length() >= ON {
                    break;
                }
            }
            best.normalized()
        };
        let before = goes(&mut (0..next).rev());
        let after = match self.line.goes(next) {
            true => goes(&mut (next..self.at.len())),
            false => Vec2::ZERO,
        };
        // Where it turned right back, it is the way it went on.
        let both = (after - before).normalized();
        let way = if both == Vec2::ZERO { after } else { both };
        if way == Vec2::ZERO {
            Vec2::RIGHT
        } else {
            way
        }
    }
}

/// From which part to which of a line from a place to another it is in `pane`, if any of it is.
fn clipped(pane: Rect, [a, b]: [Pos2; 2]) -> Option<[f32; 2]> {
    let by = b - a;
    if by.x.is_nan() || by.y.is_nan() {
        return None;
    }
    let (mut from, mut to) = (0.0f32, 1.0f32);
    for (start, by, low, high) in
        [(a.x, by.x, pane.left(), pane.right()), (a.y, by.y, pane.top(), pane.bottom())]
    {
        if by == 0.0 {
            if start < low || start > high {
                return None;
            }
            continue;
        }
        let (first, last) = ((low - start) / by, (high - start) / by);
        from = from.max(first.min(last));
        to = to.min(first.max(last));
    }
    (from <= to).then_some([from, to])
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

#[cfg(test)]
mod tests {
    use super::*;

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
