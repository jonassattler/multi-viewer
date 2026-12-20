//! The time series on the map: each a band beside its path, in the colours its values have in its
//! colour map. The bands are to the right of the way it went, the first next to the line of the
//! path, so that the way there and the way back have theirs on either side.
//!
//! Where many samples are in one place -- it stood there, or all of it is seen from far off --
//! that place has the colour of the sample that is the farthest from the mean of the series: what
//! is out of the ordinary is seen however small it is. Where the path comes by a place again the
//! farther one of the two is on top, for the same reason.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use egui::{Color32, Mesh, Painter, Pos2, Shape, Vec2};
use tsmodel::Track;

use super::map::{track_id, Shown};
use super::PathKey;
use crate::app::App;
use crate::colourmap::Scale;
use crate::files::{Prepared, SeriesKey};
use crate::style::Interp;

/// How wide a band is, and the line of the path it is beside; and what is between one of them and
/// the next, which tells two of like colours apart.
pub const BAND_W: f32 = 4.0;
pub const LINE_W: f32 = 2.0;
const APART: f32 = 1.0;
/// How far around them it goes on a map of any colour, for them to be seen on it.
const CASING: f32 = 1.25;
/// A band has another colour every so many points.
const STEP: f64 = 3.0;
/// More pieces than this are not made of the paths: those that are are longer then.
const MOST: usize = 60_000;
/// What is left of the colours where the plots do not show it.
const FAINT: f32 = 0.35;

// --- values ---------------------------------------------------------------------------------

/// Of so many samples, and of so many of those, it is known which is the farthest.
const MANY: usize = 32;

/// The samples of a series, to be asked which of those of some time is the farthest from the mean
/// of all of them.
pub struct Lookup {
    samples: Arc<Prepared>,
    /// The samples in the order of their times, where they are not in that themselves.
    order: Option<Vec<u32>>,
    mean: f64,
    /// Of every [`MANY`] samples the farthest, of as many of these again, and so on. NaN where
    /// none has a value.
    levels: Vec<Vec<f64>>,
}

impl Lookup {
    fn new(samples: Arc<Prepared>) -> Lookup {
        let n = samples.len();
        let mean = samples.stats.filter(|s| s.valid > 0).map(|s| s.mean);
        let mean = mean.unwrap_or_else(|| {
            let values = (0..n).map(|i| samples.y_at(i)).filter(|v| v.is_finite());
            let (sum, count) = values.fold((0.0, 0.0), |(sum, n), v| (sum + v, n + 1.0));
            sum / f64::max(count, 1.0)
        });
        let order = (!samples.in_order()).then(|| {
            let mut order: Vec<u32> = (0..n as u32).collect();
            order.retain(|&i| samples.x_at(i as usize).is_finite());
            order.sort_by(|&a, &b| samples.x_at(a as usize).total_cmp(&samples.x_at(b as usize)));
            order
        });
        let mut out = Lookup { samples, order, mean, levels: Vec::new() };
        let mut below = out.len();
        while below > MANY {
            let level = (0..below.div_ceil(MANY)).map(|k| {
                let those = k * MANY..((k + 1) * MANY).min(below);
                those.fold(f64::NAN, |far, i| out.farther(far, out.of(out.levels.len(), i)))
            });
            let level: Vec<f64> = level.collect();
            below = level.len();
            out.levels.push(level);
        }
        out
    }

    fn len(&self) -> usize {
        self.order.as_ref().map_or(self.samples.len(), Vec::len)
    }

    fn sample(&self, i: usize) -> usize {
        self.order.as_ref().map_or(i, |order| order[i] as usize)
    }

    /// The value of entry `i` of a level, the samples themselves being the first.
    fn of(&self, level: usize, i: usize) -> f64 {
        match level.checked_sub(1) {
            Some(level) => self.levels[level][i],
            None => Some(self.samples.y_at(self.sample(i)))
                .filter(|v| v.is_finite())
                .unwrap_or(f64::NAN),
        }
    }

    /// Which of two values is the farther one from the mean. One that is none is no value.
    fn farther(&self, a: f64, b: f64) -> f64 {
        match (a - self.mean).abs() >= (b - self.mean).abs() || b.is_nan() {
            true => a,
            false => b,
        }
    }

    fn farthest_of(&self, those: Range<usize>) -> f64 {
        let (mut a, mut b) = (those.start, those.end);
        let mut far = f64::NAN;
        for level in 0..=self.levels.len() {
            if level == self.levels.len() || b - a <= 2 * MANY {
                return (a..b).fold(far, |far, i| self.farther(far, self.of(level, i)));
            }
            let (from, to) = (a.div_ceil(MANY), b / MANY);
            for i in (a..from * MANY).chain(to * MANY..b) {
                far = self.farther(far, self.of(level, i));
            }
            (a, b) = (from, to);
        }
        far
    }

    /// The samples from one time to another.
    fn within(&self, [a, b]: [f64; 2]) -> Range<usize> {
        let Some(order) = &self.order else { return self.samples.within(a, b).unwrap_or(0..0) };
        let x = |&i: &u32| self.samples.x_at(i as usize);
        let first = order.partition_point(|i| x(i) < a);
        first..order.partition_point(|i| x(i) <= b).max(first)
    }

    /// The value from one time to another that is the farthest from the mean; where there is no
    /// sample then, what the line between those around it is at in the middle of it, or the one
    /// before where that `holds`. NaN where there is none.
    pub fn farthest(&self, times: [f64; 2], holds: bool) -> f64 {
        let those = self.within(times);
        if !those.is_empty() {
            return self.farthest_of(those);
        }
        let next = those.start;
        if next == 0 || next >= self.len() {
            return f64::NAN;
        }
        let [before, after] = [next - 1, next].map(|i| self.of(0, i));
        if holds {
            return before;
        }
        let [from, to] = [next - 1, next].map(|i| self.samples.x_at(self.sample(i)));
        let part = ((times[0] + times[1]) / 2.0 - from) / (to - from);
        before + (after - before) * part
    }

    /// The value it was at at a time, that of the nearest sample that has one, if it was recorded
    /// then.
    pub fn at(&self, time: f64) -> Option<f64> {
        let [first, last] = self.samples.x_range?;
        let hair = 1e-9 * (last - first).max(first.abs()).max(last.abs());
        let then = time >= first - hair && time <= last + hair;
        self.samples.nearest(time).filter(|_| then).map(|i| self.samples.y_at(i))
    }
}

// --- the series on the map --------------------------------------------------------------------

/// A series on the map, beside its path.
pub struct Band {
    pub key: SeriesKey,
    /// The colours of its values, as the file has them, and those: once it has been read.
    pub scale: Option<Scale>,
    lookup: Option<Arc<Lookup>>,
    /// What a time of it is moved by to be one of its path: what it was shifted by.
    shift: f64,
    /// Each of its values holds until the next.
    holds: bool,
}

impl Band {
    /// What it is at from one time of the path to another, the farthest from its mean.
    pub fn farthest(&self, times: [f64; 2]) -> f64 {
        let times = times.map(|t| t - self.shift);
        self.lookup.as_ref().map_or(f64::NAN, |of| of.farthest(times, self.holds))
    }

    /// What it was at at a time of the path.
    pub fn at(&self, time: f64) -> Option<f64> {
        self.lookup.as_ref()?.at(time - self.shift)
    }

    /// The colour of one of its values.
    pub fn colour(&self, value: f64) -> Option<Color32> {
        self.scale.as_ref().filter(|_| value.is_finite()).map(|scale| scale.colour(value))
    }

    /// What it was at along its path, from the start of it to its end in `n` steps as long.
    pub fn along(&self, track: &Track, n: usize) -> Vec<f64> {
        let far = track.length();
        if far <= 0.0 {
            return vec![self.farthest(track.times()); n];
        }
        let at = |k: usize| far * k as f64 / n as f64;
        let step = |k: usize| {
            [
                track.time_at(at(k), tsmodel::Stay::Reached),
                track.time_at(at(k + 1), tsmodel::Stay::Left),
            ]
        };
        (0..n).map(|k| self.farthest(step(k))).collect()
    }

    /// What its pieces depend on.
    fn of(&self) -> BandOf {
        let lookup = self.lookup.as_ref().map_or(0, |l| Arc::as_ptr(l) as usize);
        (self.key, lookup, self.shift.to_bits(), self.holds)
    }
}

type BandOf = (SeriesKey, usize, u64, bool);

/// A path in steps, for its bands: where each begins and ends on the map it was made for, and
/// when; NaN where the path is broken.
struct Way {
    path: PathKey,
    at: Vec<[f64; 2]>,
    time: Vec<f64>,
    /// Of each band: what it is at in each step, and the steps, that nearest to the mean first.
    values: Vec<Vec<f64>>,
    order: Vec<Vec<u32>>,
}

struct Made {
    of: Vec<(usize, Vec<BandOf>)>,
    /// What of the paths it was made for, and how many points what they are given in was long.
    area: [f64; 4],
    per: f64,
    ways: Vec<Way>,
}

/// The series on the map, as they are drawn.
#[derive(Default)]
pub struct Bands {
    lookups: HashMap<SeriesKey, Arc<Lookup>>,
    made: Option<Made>,
}

/// The map the bands are painted on.
pub struct Ground {
    pub colour: Color32,
    /// What goes around them where there is a map under them that has colours of its own.
    pub casing: Option<Color32>,
}

impl Bands {
    /// Give each path the series on the map that were recorded on it.
    pub(super) fn put_on(&mut self, app: &App, shown: &mut [Shown]) {
        let on_map = app.geo.on_map();
        self.lookups.retain(|key, _| on_map.contains(key));
        for &key in on_map {
            let Some(path) = app.path_of(key) else { continue };
            let Some(shown) = shown.iter_mut().find(|s| s.key == path) else { continue };
            if let Some(samples) = app.samples_of(key) {
                let there = self.lookups.get(&key);
                if there.is_none_or(|is| !Arc::ptr_eq(&is.samples, samples)) {
                    self.lookups.insert(key, Arc::new(Lookup::new(samples.clone())));
                }
            }
            shown.bands.push(Band {
                key,
                scale: app.scale_in(key, app.dark),
                lookup: self.lookups.get(&key).cloned(),
                shift: app.transform(key).shift,
                holds: app.style(key).line == Interp::Staircase,
            });
        }
    }

    /// Have the steps made for what `sees` of the map, where what the paths are given in is `per`
    /// points long as `to_map` has it, unless those there are will do. `fine` is the distance on
    /// a path that cannot be told apart there.
    pub(super) fn make(
        &mut self,
        shown: &[Shown],
        sees: [f64; 4],
        per: f64,
        fine: impl Fn(&Shown, [f64; 4]) -> f64,
        to_map: impl Fn([f64; 2]) -> [f64; 2],
    ) {
        let with = || shown.iter().filter(|s| !s.bands.is_empty());
        let of: Vec<_> =
            with().map(|s| (track_id(s), s.bands.iter().map(Band::of).collect())).collect();
        if of.is_empty() {
            self.made = None;
            return;
        }
        let good = self.made.as_ref().is_some_and(|made| {
            let [x0, x1, y0, y1] = made.area;
            let there = sees[0] >= x0 && sees[1] <= x1 && sees[2] >= y0 && sees[3] <= y1;
            made.of == of && there && (0.6..=1.5).contains(&(per / made.per))
        });
        if good {
            return;
        }
        // Some way around what is shown, so that it can be moved a little without.
        let (w, h) = ((sees[1] - sees[0]) / 2.0, (sees[3] - sees[2]) / 2.0);
        let area = [sees[0] - w, sees[1] + w, sees[2] - h, sees[3] + h];
        let on_map = {
            let ([x0, y0], [x1, y1]) = (to_map([area[0], area[2]]), to_map([area[1], area[3]]));
            [x0.min(x1), x0.max(x1), y0.min(y1), y0.max(y1)]
        };
        let drawn: Vec<_> = with()
            .map(|s| (s, s.track.timed(s.track.times(), area, fine(s, area))))
            .map(|(s, d)| {
                let at: Vec<_> = d.x.iter().zip(&d.y).map(|(x, y)| to_map([*x, *y])).collect();
                (s, d.time, at)
            })
            .collect();
        let mut step = STEP / per;
        let ways = loop {
            let ways: Vec<_> =
                drawn.iter().map(|(s, time, at)| steps(&s.track, time, at, on_map, step)).collect();
            if ways.iter().map(|(at, _)| at.len()).sum::<usize>() <= MOST {
                break ways;
            }
            step *= 2.0;
        };
        let ways = ways.into_iter().zip(with()).map(|((at, time), s)| {
            let piece = |k: usize| [time[k], time[k + 1]];
            let there = |k: usize| !time[k].is_nan() && !time[k + 1].is_nan();
            let values = |band: &Band| -> Vec<f64> {
                let of = |k| if there(k) { band.farthest(piece(k)) } else { f64::NAN };
                (0..time.len().saturating_sub(1)).map(of).collect()
            };
            let values: Vec<Vec<f64>> = s.bands.iter().map(values).collect();
            let order = s.bands.iter().zip(&values).map(|(band, values)| {
                let mean = band.lookup.as_ref().map_or(0.0, |of| of.mean);
                let off = |k: &u32| (values[*k as usize] - mean).abs();
                let mut order: Vec<u32> = (0..values.len() as u32).collect();
                order.retain(|&k| !values[k as usize].is_nan());
                order.sort_by(|a, b| off(a).total_cmp(&off(b)));
                order
            });
            let order = order.collect();
            Way { path: s.key.clone(), at, time, values, order }
        });
        self.made = Some(Made { of, area, per, ways: ways.collect() });
    }

    /// Paint them: faint where the plots do not show it, and over those what is in the window of
    /// times `window` has for a path. `place` is where on the screen something on the map is.
    pub(super) fn paint(
        &self,
        p: &Painter,
        shown: &[Shown],
        ground: &Ground,
        window: impl Fn(&Shown) -> [f64; 2],
        place: impl Fn([f64; 2]) -> Pos2,
    ) {
        let Some(made) = &self.made else { return };
        let soft = 0.5 / p.pixels_per_point();
        let seen = p.clip_rect().expand(64.0);
        let faint = |c: Color32| match ground.casing {
            Some(_) => c.gamma_multiply(FAINT),
            None => ground.colour.lerp_to_gamma(c, FAINT),
        };
        let mut meshes = [Mesh::default(), Mesh::default(), Mesh::default()];
        for way in &made.ways {
            let Some(s) = shown.iter().find(|s| s.key == way.path) else { continue };
            let [a, b] = window(s);
            let at: Vec<Pos2> = way.at.iter().map(|&at| place(at)).collect();
            let sides = sides(&at);
            let bright = |k: usize| way.time[k] <= b && way.time[k + 1] >= a;
            let visible = |k: usize| seen.contains(at[k]) || seen.contains(at[k + 1]);
            let [under, dim, over] = &mut meshes;
            let outer = LINE_W / 2.0 + (APART + BAND_W) * s.bands.len() as f32;
            if let Some(casing) = ground.casing {
                for k in (0..sides.len()).filter(|&k| bright(k) && visible(k)) {
                    let Some(of) = sides[k] else { continue };
                    let (from, to) = (-LINE_W / 2.0 - CASING, outer + CASING);
                    let rails = [(from, casing), (to, casing)];
                    piece(under, [at[k], at[k + 1]], of, &rails);
                }
            }
            for (i, (band, (values, order))) in
                s.bands.iter().zip(way.values.iter().zip(&way.order)).enumerate()
            {
                let out = LINE_W / 2.0 + (APART + BAND_W) * (i + 1) as f32;
                let from = out - BAND_W;
                for k in order.iter().map(|&k| k as usize).filter(|&k| visible(k)) {
                    let Some((of, ink)) = sides[k].zip(band.colour(values[k])) else { continue };
                    let (mesh, ink) =
                        if bright(k) { (&mut *over, ink) } else { (&mut *dim, faint(ink)) };
                    let clear = Color32::TRANSPARENT;
                    let rails = [
                        (from - soft, clear),
                        (from + soft, ink),
                        (out - soft, ink),
                        (out + soft, clear),
                    ];
                    piece(mesh, [at[k], at[k + 1]], of, &rails);
                }
            }
        }
        let [under, dim, over] = meshes;
        p.extend([dim, under, over].into_iter().filter(|m| !m.is_empty()).map(Shape::mesh));
    }

    /// Every step of a band: where it is on the map, and what the series is at there, the one on
    /// top last. For the tests.
    pub fn steps(&self, key: SeriesKey) -> Vec<([f64; 2], f64)> {
        let Some(made) = &self.made else { return Vec::new() };
        let of = made.of.iter().zip(&made.ways).find_map(|((_, bands), way)| {
            Some((way, bands.iter().position(|(of, ..)| *of == key)?))
        });
        let Some((way, i)) = of else { return Vec::new() };
        let middle = |k: usize| {
            let ([x0, y0], [x1, y1]) = (way.at[k], way.at[k + 1]);
            [(x0 + x1) / 2.0, (y0 + y1) / 2.0]
        };
        let order = way.order[i].iter().map(|&k| k as usize);
        order.map(|k| (middle(k), way.values[i][k])).collect()
    }
}

/// The line through these places at those times in steps of `step`, the same of both: none of it
/// is shorter unless all of it is, and what is longer is in as many as that takes as far as it is
/// in `area`. A step lasts until the next begins, however long it stood before that went on.
fn steps(
    track: &Track,
    time: &[f64],
    at: &[[f64; 2]],
    area: [f64; 4],
    step: f64,
) -> (Vec<[f64; 2]>, Vec<f64>) {
    const NONE: [f64; 2] = [f64::NAN; 2];
    let (mut out, mut times) = (Vec::new(), Vec::new());
    let mut put = |at: [f64; 2], t: f64| {
        out.push(at);
        times.push(t);
    };
    // The end of the last step, how many there are since the line began, and a later place that
    // is not far enough from it to be another.
    let mut last: Option<([f64; 2], f64)> = None;
    let mut near: Option<([f64; 2], f64)> = None;
    let broken = ([NONE], [f64::NAN]);
    let ends = std::iter::once((&broken.0[0], &broken.1[0]));
    for (&to, &t) in at.iter().zip(time).chain(ends) {
        if t.is_nan() {
            if let Some((at, t)) = near.take() {
                put(at, t);
            }
            if last.take().is_some() {
                put(NONE, t);
            }
            continue;
        }
        let Some((from, since)) = last else {
            put(to, t);
            last = Some((to, t));
            continue;
        };
        let way = [to[0] - from[0], to[1] - from[1]];
        let far = way[0].hypot(way[1]);
        if far < step {
            near = Some((to, t));
            continue;
        }
        near = None;
        last = Some((to, t));
        if far < 2.0 * step {
            put(to, t);
            continue;
        }
        // It may have stood for long before it went on.
        let left = track.sample_before(t).map_or(since, |at| at.max(since));
        let on = |part: f64| {
            ([from[0] + way[0] * part, from[1] + way[1] * part], left + (t - left) * part)
        };
        let Some([a, b]) = inside(from, way, area) else {
            put(NONE, f64::NAN);
            put(to, t);
            continue;
        };
        if a > 0.0 {
            put(NONE, f64::NAN);
            let (at, t) = on(a);
            put(at, t);
        }
        let n = ((b - a) * far / step).floor().max(1.0);
        for k in 1..=n as usize {
            let (at, t) = on(a + (b - a) * k as f64 / n);
            put(at, t);
        }
        if b < 1.0 {
            put(NONE, f64::NAN);
            put(to, t);
        }
    }
    (out, times)
}

/// From which part of the way from a place to which other it is in `area`, if it is.
fn inside(from: [f64; 2], way: [f64; 2], area: [f64; 4]) -> Option<[f64; 2]> {
    let (mut a, mut b) = (0.0f64, 1.0f64);
    for axis in 0..2 {
        let [lo, hi] = [area[2 * axis], area[2 * axis + 1]].map(|edge| edge - from[axis]);
        if way[axis] == 0.0 {
            if lo > 0.0 || hi < 0.0 {
                return None;
            }
            continue;
        }
        let (p, q) = (lo / way[axis], hi / way[axis]);
        (a, b) = (a.max(p.min(q)), b.min(p.max(q)));
    }
    (a < b).then_some([a, b])
}

/// What is a point to the right of each step of a line, at its beginning and at its end: straight
/// to the side of it, and at a corner where those of the two steps there meet. None where there
/// is no step.
fn sides(at: &[Pos2]) -> Vec<Option<[Vec2; 2]>> {
    let n = at.len().saturating_sub(1);
    // Where a step goes, of one too short to say that where the one before did.
    let mut right: Vec<Option<Vec2>> = Vec::with_capacity(n);
    for k in 0..n {
        let way = at[k + 1] - at[k];
        right.push(match way.length() {
            far if far.is_nan() => None,
            far if far < 0.5 => Some(right.last().copied().flatten().unwrap_or(Vec2::ZERO)),
            far => Some(Vec2::new(-way.y, way.x) / far),
        });
    }
    let corner = |own: Vec2, other: Option<Vec2>| {
        let Some(both) = other.map(|other| own + other) else { return own };
        // Where it turns back, what is right of it is on the other side of it from there on.
        let long = both.length_sq();
        if long > 1.6 {
            both * (2.0 / long)
        } else {
            own
        }
    };
    (0..n)
        .map(|k| {
            let own = right[k]?;
            let before = k.checked_sub(1).and_then(|k| right[k]);
            Some([corner(own, before), corner(own, right.get(k + 1).copied().flatten())])
        })
        .collect()
}

/// Paint a step of a band, from side to side: a colour so many points to the right of it at each
/// of `rails`, and in between what is between these.
fn piece(mesh: &mut Mesh, [from, to]: [Pos2; 2], [a, b]: [Vec2; 2], rails: &[(f32, Color32)]) {
    let first = mesh.vertices.len() as u32;
    for (i, &(far, ink)) in rails.iter().enumerate() {
        mesh.colored_vertex(from + a * far, ink);
        mesh.colored_vertex(to + b * far, ink);
        if i > 0 {
            let k = first + 2 * i as u32;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k, k + 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsmodel::{Data, TimeData, Values};

    const ALL: [f64; 4] = [f64::MIN, f64::MAX, f64::MIN, f64::MAX];

    fn samples(x: Vec<f64>, y: Vec<f64>) -> Arc<Prepared> {
        let values = Values { data: Data::F64(y), validity: None };
        Arc::new(Prepared::new(Arc::new(values), TimeData::Explicit(x.into())))
    }

    #[test]
    fn the_sample_farthest_from_the_mean_is_found_among_many() {
        let n = 10_000;
        // Around 0, but for one sample above it and one farther below.
        let y = |i: usize| match i {
            1234 => 50.0,
            7000 => -80.0,
            5000..=5100 => f64::NAN,
            i => (i as f64 * 0.7).sin(),
        };
        let x = |i: usize| i as f64 * 0.5;
        let of = Lookup::new(samples((0..n).map(x).collect(), (0..n).map(y).collect()));
        assert!(of.mean.abs() < 0.1);
        assert_eq!(of.farthest([0.0, 1e9], false), -80.0);
        assert_eq!(of.farthest([0.0, x(6999)], false), 50.0);
        assert!(of.farthest([x(5000), x(5100)], false).is_nan());
        // As one sample after the other has it.
        for (a, b) in [(0, 1), (3, 40), (31, 33), (1000, 1233), (1235, 4096), (4990, 9999)] {
            let far = |far: f64, i: usize| of.farther(far, y(i));
            let one = (a..=b).fold(f64::NAN, far);
            assert_eq!(of.farthest([x(a), x(b)], false), one, "{a} to {b}");
        }
        assert_eq!(of.at(x(1234) + 0.1), Some(50.0));
        assert_eq!((of.at(-1.0), of.at(x(n))), (None, None));
    }

    #[test]
    fn between_two_samples_it_is_what_the_line_is_at() {
        let of = Lookup::new(samples(vec![0.0, 10.0, 20.0], vec![0.0, 10.0, f64::NAN]));
        assert_eq!(of.farthest([2.0, 4.0], false), 3.0);
        assert_eq!(of.farthest([2.0, 4.0], true), 0.0);
        assert!(of.farthest([12.0, 14.0], false).is_nan());
        assert!(
            of.farthest([-4.0, -2.0], false).is_nan() && of.farthest([21.0, 22.0], true).is_nan()
        );
    }

    #[test]
    fn samples_out_of_order_are_found_by_their_times() {
        let of = Lookup::new(samples(vec![3.0, 1.0, 2.0, 0.0], vec![30.0, 1.0, 2.0, 0.0]));
        assert_eq!(of.farthest([0.0, 2.5], false), 0.0);
        assert_eq!(of.farthest([1.5, 2.5], false), 2.0);
        assert_eq!(of.farthest([2.25, 2.75], false), 16.0);
        assert_eq!(of.farthest([0.0, 3.0], false), 30.0);
    }

    fn track(samples: &[(f64, f64, f64)]) -> Track {
        Track::new(samples.iter().copied(), |_| [1.0, 1.0]).unwrap()
    }

    fn in_steps(t: &Track, area: [f64; 4], step: f64) -> Vec<(f64, f64)> {
        let drawn = t.timed(t.times(), ALL, 0.0);
        let at: Vec<[f64; 2]> = drawn.x.iter().zip(&drawn.y).map(|(x, y)| [*x, *y]).collect();
        let (at, time) = steps(t, &drawn.time, &at, area, step);
        assert_eq!(at.len(), time.len());
        time.iter().zip(at).map(|(t, at)| (*t, at[0])).collect()
    }

    #[test]
    fn a_path_is_in_steps_as_long_as_one_another() {
        let t = track(&[(0., 0., 0.), (1., 1., 0.), (2., 2., 0.), (3., 3., 0.), (4., 13., 0.)]);
        let of = in_steps(&t, ALL, 2.0);
        // Two of the short ones together, and the long one in as many as it has room for.
        assert_eq!(of[..2], [(0.0, 0.0), (2.0, 2.0)]);
        assert_eq!(of.len(), 2 + 5 + 1);
        assert!(of[2..7].windows(2).all(|w| (w[1].1 - w[0].1 - 2.2).abs() < 1e-9), "{of:?}");
        assert!((of[6].0, of[6].1) == (4.0, 13.0) && of[7].0.is_nan());
        // Only what is in view of it.
        let of = in_steps(&t, [5.0, 9.0, -1.0, 1.0], 2.0);
        let seen: Vec<f64> = of.iter().map(|(_, x)| *x).filter(|x| *x > 2.0).collect();
        assert_eq!(seen, [5.0, 7.0, 9.0, 13.0], "{of:?}");
        assert_eq!(of.iter().filter(|(t, _)| t.is_nan()).count(), 3);
    }

    #[test]
    fn where_it_stood_is_a_step_that_lasts_as_long() {
        let mut samples = vec![(0., 0., 0.), (1., 10., 0.)];
        samples.extend((2..100).map(|t| (f64::from(t), 10.0, 0.0)));
        samples.extend([(100., 20., 0.), (101., 20., 0.), (102., 20.1, 0.)]);
        let t = track(&samples);
        let of = in_steps(&t, ALL, 2.0);
        // The step that leaves it begins when it got there.
        let at = of.iter().position(|(_, x)| *x == 10.0).unwrap();
        assert_eq!(of[at].0, 1.0);
        assert!((of[at + 1].0 - 99.2).abs() < 1e-9 && (of[at + 1].1 - 12.0).abs() < 1e-9);
        // And the last goes on until the end of it.
        assert_eq!(of[of.len() - 2], (102.0, 20.1));
        // What never went anywhere has no step.
        let stood = track(&[(0., 5., 0.), (1., 5., 0.), (2., 5., 0.)]);
        assert!(in_steps(&stood, ALL, 2.0).windows(2).all(|w| w[1].1.is_nan() || w[0].1 == w[1].1));
    }

    #[test]
    fn a_band_is_to_the_right_of_the_way() {
        let p = |x: f32, y: f32| Pos2::new(x, y);
        // To the right, down, and back up.
        let of = sides(&[p(0., 0.), p(10., 0.), p(10., 10.), p(10., 0.), p(f32::NAN, 0.)]);
        let of: Vec<[Vec2; 2]> = of.into_iter().flatten().collect();
        assert_eq!(of.len(), 3);
        // Below what goes to the right, and where it turns down the two meet in the corner.
        assert_eq!(of[0], [Vec2::new(0.0, 1.0), Vec2::new(-1.0, 1.0)]);
        assert_eq!(of[1][0], Vec2::new(-1.0, 1.0));
        // Down it is to the left on the screen, and back up to the right.
        assert_eq!((of[1][1], of[2][0]), (Vec2::new(-1.0, 0.0), Vec2::new(1.0, 0.0)));
    }

    #[test]
    fn what_is_in_an_area_is_found_on_a_line() {
        let area = [0.0, 10.0, 0.0, 10.0];
        assert_eq!(inside([-10.0, 5.0], [40.0, 0.0], area), Some([0.25, 0.5]));
        assert_eq!(inside([1.0, 1.0], [2.0, 2.0], area), Some([0.0, 1.0]));
        assert_eq!(inside([-1.0, 5.0], [0.0, 3.0], area), None);
        assert_eq!(inside([-5.0, 8.0], [10.0, 10.0], area), None);
    }
}
