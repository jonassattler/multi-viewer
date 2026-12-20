//! The time series on the map: each a band beside its path, in the colours its values have in its
//! colour map. The bands are to the right of the way it went, the first next to the line of the
//! path, so that the way there and the way back have theirs on either side.
//!
//! Where many samples are in one place -- it stood there, or all of it is seen from far off --
//! that place has the colour of the sample that is the farthest from the mean of the series: what
//! is out of the ordinary is seen however small it is. Where the path comes by a place again the
//! farther one of the two is on top, for the same reason.
//!
//! A bend that is tighter than a band is far from the path has no room for it at its inner side: the
//! band would go back there and around in a loop, which nothing ever drove. It goes from where it
//! would cross itself before the bend right on to after it, and what has no place of its own then is
//! in the nearest one that there is.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use egui::emath::Rot2;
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
/// How far around them, and around the line of a path, it goes on a map of any colour, for them
/// to be seen on it.
pub const CASING: f32 = 1.25;
/// A band has another colour every so many points.
const STEP: f64 = 3.0;
/// More pieces than this are not made of the paths: those that are are longer then.
const MOST: usize = 60_000;
/// A loop of a band is left out if it is no longer along the path than so many times as far as the
/// band is from that: a longer one is a way there and back, with a band on either side.
const REACH: f32 = 6.0;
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
    /// It is not to be seen on the map; its slider is there all the same.
    pub hidden: bool,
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
                scale: app.scale(key),
                lookup: self.lookups.get(&key).cloned(),
                shift: app.transform(key).shift,
                holds: app.style(key).line == Interp::Staircase,
                hidden: app.geo.is_hidden(key),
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
        let (soft, clear) = (0.5 / p.pixels_per_point(), Color32::TRANSPARENT);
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
            let bands = s.bands.iter().zip(way.values.iter().zip(&way.order));
            // What is not to be seen leaves no gap between the others.
            let bands: Vec<_> = bands.filter(|(band, _)| !band.hidden).collect();
            if bands.is_empty() {
                continue;
            }
            let walk = Walk::new(&at, &sides, visible);
            let mut strip = Strip::default();
            let outer = |i: usize| LINE_W / 2.0 + (APART + BAND_W) * (i + 1) as f32;
            if let Some(casing) = ground.casing {
                // Around the line and around each of them, which is around all of them.
                let around = bands.iter().enumerate().map(|(i, _)| [outer(i) - BAND_W, outer(i)]);
                let there = |k: usize| k < sides.len() && bright(k) && walk.has(k);
                for [from, to] in std::iter::once([-LINE_W / 2.0, LINE_W / 2.0]).chain(around) {
                    let (from, to) = (from - CASING, to + CASING);
                    let far = [from - soft, from + soft, to - soft, to + soft];
                    let inks = [clear, casing, casing, clear];
                    let rails = [0, 1, 2, 3].map(|i| (far[i], inks[i]));
                    walk.beside(far, &mut strip);
                    for k in (0..sides.len()).filter(|&k| there(k)) {
                        let Some(of) = sides[k] else { continue };
                        strip.paint(under, walk.of[k].clone(), inks);
                        if !k.checked_sub(1).is_some_and(there) {
                            end(under, at[k], (of[0], -1.0), soft, &rails);
                        }
                        if !there(k + 1) {
                            end(under, at[k + 1], (of[1], 1.0), soft, &rails);
                        }
                    }
                }
            }
            for (i, (band, (values, order))) in bands.into_iter().enumerate() {
                let (from, to) = (outer(i) - BAND_W, outer(i));
                walk.beside([from - soft, from + soft, to - soft, to + soft], &mut strip);
                for k in order.iter().map(|&k| k as usize) {
                    let Some((of, ink)) = strip.place(k).zip(band.colour(values[k])) else {
                        continue;
                    };
                    let (mesh, ink) =
                        if bright(k) { (&mut *over, ink) } else { (&mut *dim, faint(ink)) };
                    strip.paint(mesh, walk.of[of].clone(), [clear, ink, ink, clear]);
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

/// A step that is shorter does not say where it goes.
const SHORT: f32 = 0.5;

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
            far if far < SHORT => Some(right.last().copied().flatten().unwrap_or(Vec2::ZERO)),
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

/// The steps of a way, as lines beside it go along them: places of it, with what is a point to the
/// right of it there, and the pieces between them. At a corner that two steps do not meet in there
/// are several of these at one place, one after the other around it.
#[derive(Default)]
struct Walk {
    at: Vec<Pos2>,
    right: Vec<Vec2>,
    /// How far along the way each place is.
    along: Vec<f32>,
    /// Whether there is a piece from each place to the next.
    goes: Vec<bool>,
    /// The pieces of each step: those around the corner it begins at, and itself. None of one that
    /// is not to be seen.
    of: Vec<Range<usize>>,
}

impl Walk {
    /// Along those steps from place to place that are `seen`, with what is right of them.
    fn new(at: &[Pos2], sides: &[Option<[Vec2; 2]>], seen: impl Fn(usize) -> bool) -> Walk {
        /// A piece of a corner goes around by no more than this.
        const STEP: f32 = 0.35;
        let mut out = Walk::default();
        for (k, side) in sides.iter().enumerate() {
            let Some([from, to]) = side.filter(|_| seen(k)) else {
                out.of.push(0..0);
                continue;
            };
            let joins = k > 0 && out.has(k - 1);
            if !joins {
                out.put(at[k], from, false);
            }
            let first = out.at.len() - 1;
            let was = out.right[first];
            if was != from {
                let angle = (was.x * from.y - was.y * from.x).atan2(was.dot(from));
                let nowhere = was == Vec2::ZERO || from == Vec2::ZERO;
                let n = if nowhere { 1.0 } else { (angle.abs() / STEP).ceil().max(1.0) };
                for i in 1..n as usize {
                    out.put(at[k], Rot2::from_angle(angle * i as f32 / n) * was, true);
                }
                out.put(at[k], from, true);
            }
            out.put(at[k + 1], to, true);
            out.of.push(first..out.at.len() - 1);
        }
        out
    }

    /// Another place, with a piece `to` it from the last one.
    fn put(&mut self, at: Pos2, right: Vec2, to: bool) {
        let far = match (self.at.last(), self.along.last()) {
            (Some(last), Some(along)) if to => along + last.distance(at),
            _ => 0.0,
        };
        if let Some(goes) = self.goes.last_mut() {
            *goes = to;
        }
        self.at.push(at);
        self.right.push(right);
        self.along.push(far);
        self.goes.push(false);
    }

    /// Whether a step is there to be seen.
    fn has(&self, step: usize) -> bool {
        !self.of[step].is_empty()
    }

    /// What is beside it from so far to so far to its right, the first of `far` the least.
    fn beside(&self, far: [f32; 4], out: &mut Strip) {
        out.goes.clone_from(&self.goes);
        // The farthest line at each side has the largest loops: the others leave out theirs where it
        // does, or the two sides of a strip would go different ways.
        let mut folds = [Vec::new(), Vec::new()];
        let mut order = [0, 1, 2, 3];
        order.sort_by(|&a: &usize, &b| far[b].abs().total_cmp(&far[a].abs()));
        for i in order {
            let folds = &mut folds[usize::from(far[i] > 0.0)];
            self.line(far[i], folds, &mut out.rails[i], &mut out.goes);
        }
        out.places(&self.of);
    }

    /// A line so `far` to the right of it, at each of its places, without its loops. Where one can
    /// not be left out, and what is before it and after it is not next to one another, the line is
    /// broken: `goes` is told. `folds` are the loops of
    /// the line farther out, from where to where along the way and whether they were left out; if
    /// there are none, this is that line, and tells its own.
    fn line(&self, far: f32, folds: &mut Vec<Fold>, to: &mut Vec<Pos2>, goes: &mut [bool]) {
        to.clear();
        to.extend(self.at.iter().zip(&self.right).map(|(at, right)| *at + *right * far));
        let back = |i: usize| {
            let way = self.at[i + 1] - self.at[i];
            // Around a corner, and of a step too short to say it, it is where that goes halfway.
            let both = self.right[i] + self.right[i + 1];
            let way = if way.length() >= SHORT { way } else { Vec2::new(both.y, -both.x) };
            self.goes[i] && (to[i + 1] - to[i]).dot(way) < 0.0
        };
        let back: Vec<bool> = (0..to.len().saturating_sub(1)).map(back).collect();
        let first = folds.is_empty();
        let mut i = 0;
        while let Some(from) = back[i..].iter().position(|&back| back).map(|n| i + n) {
            let end = back[from..].iter().position(|&back| !back).map_or(back.len(), |n| from + n);
            let middle = (self.along[from] + self.along[end]) / 2.0;
            // Two ways have nothing to do with one another, wherever along them it is.
            let same = |f: &&Fold| f.pieces.start <= from && end <= f.pieces.end;
            let most = match folds.iter().find(same).filter(|_| !first) {
                Some(fold) if fold.out => fold.along[1] - fold.along[0] + 2.0 * far.abs(),
                Some(_) => 0.0,
                None => REACH * far.abs(),
            };
            let meets = self.meets(to, &back, from..end, most);
            if first {
                let pieces = meets.map_or(from..end, |(a, b, _)| a..b + 1);
                let along =
                    meets.map_or([middle; 2], |(a, b, _)| [self.along[a + 1], self.along[b]]);
                folds.push(Fold { pieces, along, out: meets.is_some() });
            }
            match meets {
                Some((a, b, at)) => {
                    to[a + 1..=b].fill(at);
                    i = b;
                }
                None => {
                    let half = (from + end) / 2;
                    let [before, after] = [to[from], to[end]];
                    to[from..=half].fill(before);
                    to[half + 1..=end].fill(after);
                    // Around a roundabout it goes on where it was, but for a step or two.
                    goes[half] &= before.distance(after) <= 2.0 * STEP as f32;
                    i = end;
                }
            }
        }
    }

    /// Where a line beside it, which goes back in the pieces `loops`, crosses itself before and
    /// after them, no farther than `most` along the way from one to the other: the pieces it does
    /// that in, and the place.
    fn meets(
        &self,
        to: &[Pos2],
        back: &[bool],
        loops: Range<usize>,
        most: f32,
    ) -> Option<(usize, usize, Pos2)> {
        /// Of so many pieces at either side it is asked.
        const MANY: usize = 96;
        let is = |i: &usize| !back[*i] && to[*i] != to[*i + 1];
        let before = (0..loops.start).rev().take(MANY);
        let before = before
            .take_while(|&i| self.goes[i] && self.along[loops.start] - self.along[i + 1] <= most);
        let before: Vec<usize> = before.filter(is).collect();
        let after = (loops.end..back.len()).take(MANY);
        let after =
            after.take_while(|&i| self.goes[i] && self.along[i] - self.along[loops.end] <= most);
        let after: Vec<usize> = after.filter(is).collect();
        // The nearest ones first.
        for sum in 0..(before.len() + after.len()).saturating_sub(1) {
            for n in (sum + 1).saturating_sub(after.len())..before.len().min(sum + 1) {
                let (a, b) = (before[n], after[sum - n]);
                if self.along[b] - self.along[a + 1] > most {
                    continue;
                }
                if let Some(at) = crossing([to[a], to[a + 1]], [to[b], to[b + 1]]) {
                    return Some((a, b, at));
                }
            }
        }
        None
    }
}

/// A loop of a line beside a way: its pieces, from where to where along that it is, and whether it
/// was left out.
struct Fold {
    pieces: Range<usize>,
    along: [f32; 2],
    out: bool,
}

/// Where two lines cross, if they do, or one ends right before the other.
fn crossing([a, b]: [Pos2; 2], [c, d]: [Pos2; 2]) -> Option<Pos2> {
    /// So many points before it.
    const HAIR: f32 = 0.1;
    let (one, other, from) = (b - a, d - c, c - a);
    let cross = |a: Vec2, b: Vec2| a.x * b.y - a.y * b.x;
    let turn = cross(one, other);
    if turn.abs() < 1e-6 {
        return None;
    }
    let on = [cross(from, other) / turn, cross(from, one) / turn];
    let ends = |on: f32, line: Vec2| {
        let hair = HAIR / line.length();
        (-hair..=1.0 + hair).contains(&on)
    };
    (ends(on[0], one) && ends(on[1], other)).then(|| a + one * on[0].clamp(0.0, 1.0))
}

/// What is painted beside a [`Walk`]: the four lines it is between, of which the outer two are where
/// it has gone out.
#[derive(Default)]
struct Strip {
    rails: [Vec<Pos2>; 4],
    goes: Vec<bool>,
    /// Of each step, the one that has a place in it: itself, or the nearest.
    places: Vec<Option<u32>>,
}

impl Strip {
    /// The step that another one is painted in the place of.
    fn place(&self, step: usize) -> Option<usize> {
        self.places[step].map(|k| k as usize)
    }

    /// Find that for each, given the pieces they have.
    fn places(&mut self, of: &[Range<usize>]) {
        let wide = |i: usize| {
            self.goes[i] && self.rails[1..3].iter().any(|r| r[i].distance_sq(r[i + 1]) > 0.04)
        };
        self.places.clear();
        self.places.resize(of.len(), None);
        let mut last: Option<u32> = None;
        // Those since the last that has a place.
        let mut none = 0..0;
        for k in 0..=of.len() {
            let ends = of.get(k).is_none_or(Range::is_empty);
            let has = !ends && of[k].clone().any(wide);
            if !ends && !has {
                none.end = k + 1;
                continue;
            }
            let next = has.then_some(k as u32);
            let half = match (last, next) {
                (Some(_), Some(_)) => (none.start + none.end) / 2,
                (Some(_), None) => none.end,
                _ => none.start,
            };
            self.places[none.start..half].fill(last);
            self.places[half..none.end].fill(next);
            if has {
                self.places[k] = next;
            }
            last = next;
            none = k + 1..k + 1;
        }
    }

    /// Paint some pieces of it, in a colour at each of its lines.
    fn paint(&self, mesh: &mut Mesh, pieces: Range<usize>, inks: [Color32; 4]) {
        for i in pieces.filter(|&i| self.goes[i]) {
            if self.rails.iter().all(|rail| rail[i] == rail[i + 1]) {
                continue;
            }
            let first = mesh.vertices.len() as u32;
            for (rail, ink) in self.rails.iter().zip(inks) {
                mesh.colored_vertex(rail[i], ink);
                mesh.colored_vertex(rail[i + 1], ink);
            }
            for k in [first + 2, first + 4, first + 6] {
                mesh.add_triangle(k - 2, k - 1, k);
                mesh.add_triangle(k - 1, k, k + 1);
            }
        }
    }
}

/// Go on past an end of a line, or with `way` -1 past where it begins, by as much as the casing is
/// wide, and go out there. `right` is what is right of the line.
fn end(mesh: &mut Mesh, at: Pos2, (right, way): (Vec2, f32), soft: f32, rails: &[(f32, Color32)]) {
    let way = Vec2::new(right.y, -right.x) * way;
    let [first, last] = [at + way * (CASING - soft), at + way * (CASING + soft)];
    piece(mesh, [at, first], [right; 2], rails);
    let start = mesh.vertices.len();
    piece(mesh, [first, last], [right; 2], rails);
    // Of a piece every second place is at its far side.
    for vertex in mesh.vertices[start..].iter_mut().skip(1).step_by(2) {
        vertex.color = Color32::TRANSPARENT;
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

    /// What a band from 2 to 6 points to the right of a way is painted as, if all of it is in view.
    fn beside(way: &[(f32, f32)]) -> (Walk, Strip) {
        let at: Vec<Pos2> = way.iter().map(|&(x, y)| Pos2::new(x, y)).collect();
        let walk = Walk::new(&at, &sides(&at), |_| true);
        let mut strip = Strip::default();
        walk.beside([1.5, 2.5, 5.5, 6.5], &mut strip);
        (walk, strip)
    }

    /// The way on from `at`, so far and around by so many degrees to the right, in pieces of 3
    /// points, as a way is in steps.
    fn on(way: &mut Vec<(f32, f32)>, head: &mut f32, far: f32, turn: f32) {
        let n = (far / 3.0).round().max(1.0);
        for _ in 0..n as usize {
            *head += (turn / n).to_radians();
            let (x, y) = way[way.len() - 1];
            way.push((x + head.cos() * far / n, y + head.sin() * far / n));
        }
    }

    /// How often the two sides of a strip cross themselves.
    fn loops(strip: &Strip) -> usize {
        let cross = |[a, b]: [Pos2; 2], [c, d]: [Pos2; 2]| {
            let side = |[a, b]: [Pos2; 2], p: Pos2| {
                let (way, to) = (b - a, p - a);
                (way.x * to.y - way.y * to.x) / way.length()
            };
            // Not where one begins at the other.
            let apart = |p: f32, q: f32| p.min(q) < -0.05 && p.max(q) > 0.05;
            apart(side([a, b], c), side([a, b], d)) && apart(side([c, d], a), side([c, d], b))
        };
        let of = |rail: &[Pos2]| {
            let pieces = (0..strip.goes.len()).filter(|&i| strip.goes[i]);
            let pieces: Vec<_> = pieces.map(|i| [rail[i], rail[i + 1]]).collect();
            let pieces: Vec<_> = pieces.into_iter().filter(|[a, b]| a != b).collect();
            let others =
                |i: usize| pieces[i + 1..].iter().filter(|p| cross(pieces[i], **p)).count();
            (0..pieces.len()).map(others).sum::<usize>()
        };
        strip.rails[1..3].iter().map(|rail| of(rail)).sum()
    }

    #[test]
    fn a_sharp_corner_is_round_on_its_outer_side() {
        // To the right, and back down to the left by 135 degrees, to either side.
        for (down, outer) in [(-1.0, true), (1.0, false)] {
            let (walk, strip) = beside(&[(-60.0, 0.0), (0.0, 0.0), (-40.0, 40.0 * down)]);
            // Around the corner there are places as far from it as those beside it.
            let around = walk.of[1].clone();
            assert!(around.len() > 5);
            let far = |i: usize| strip.rails[2][i].to_vec2().length();
            if outer {
                assert!(around.clone().skip(1).all(|i| (far(i) - 5.5).abs() < 0.2));
                let top = around.clone().map(|i| strip.rails[2][i].x).fold(0.0, f32::max);
                assert!((top - 5.5).abs() < 0.2, "{top}");
            }
            assert!(strip.goes[around].iter().all(|goes| *goes));
            assert_eq!(loops(&strip), 0);
        }
        // Where it goes straight on there is nothing to fill, and where it stood before there is
        // no knowing which way round.
        let (walk, _) = beside(&[(0.0, 0.0), (10.0, 0.0), (20.0, 0.0)]);
        assert!(walk.of.iter().all(|of| of.len() == 1));
        let (walk, strip) = beside(&[(0.0, 0.0), (0.1, 0.0), (20.0, 0.0)]);
        assert!(walk.of[1].len() <= 2 && strip.rails.iter().flatten().all(|p| !p.any_nan()));
    }

    #[test]
    fn at_the_inner_side_of_a_tight_bend_there_is_no_loop() {
        // Its radius is 1 point, or 3, and it turns by as much; and the same to the other side.
        for radius in [0.0, 1.0, 3.0] {
            for turn in [45.0f32, 90.0, 120.0, 135.0, -90.0, -135.0] {
                let (mut way, mut head) = (vec![(0.0, 0.0)], 0.0);
                on(&mut way, &mut head, 60.0, 0.0);
                on(&mut way, &mut head, (radius * turn.abs().to_radians()).max(0.01), turn);
                on(&mut way, &mut head, 60.0, 0.0);
                let (_, strip) = beside(&way);
                assert_eq!(loops(&strip), 0, "by {turn} around {radius}");
                // Nowhere is it nearer to the path than it is beside it.
                let at: Vec<Pos2> = way.iter().map(|&(x, y)| Pos2::new(x, y)).collect();
                let off = |p: Pos2| {
                    let near = |w: &[Pos2]| {
                        let (by, to) = (p - w[0], w[1] - w[0]);
                        let part = (by.dot(to) / to.length_sq().max(1e-9)).clamp(0.0, 1.0);
                        (by - to * part).length()
                    };
                    at.windows(2).map(near).fold(f32::INFINITY, f32::min)
                };
                let least = strip.rails[2].iter().map(|p| off(*p)).fold(f32::INFINITY, f32::min);
                assert!(least > 5.0, "by {turn} around {radius}: {least}");
            }
        }
    }

    #[test]
    fn a_bump_to_the_other_side_is_passed_by() {
        // There and back to the left, 6 points far, on the way to the right.
        let mut way: Vec<(f32, f32)> = (0..20).map(|i| (3.0 * i as f32 - 60.0, 0.0)).collect();
        way.extend([(0.0, 0.0), (0.0, -3.0), (0.0, -6.0), (0.5, -3.0), (0.5, 0.0)]);
        way.extend((1..20).map(|i| (3.0 * i as f32, 0.0)));
        let (walk, strip) = beside(&way);
        assert_eq!(loops(&strip), 0);
        let pieces = (0..strip.goes.len()).filter(|&i| strip.goes[i]);
        for i in pieces {
            assert!((strip.rails[2][i].y - 5.5).abs() < 0.6, "{:?}", strip.rails[2][i]);
        }
        // What was at its far end is not lost: it is painted at one end or the other of it.
        let places: Vec<usize> = (0..walk.of.len()).map(|k| strip.place(k).unwrap()).collect();
        assert!((21..=24).any(|k| places[k] != k), "{places:?}");
        assert!(places.iter().enumerate().all(|(k, &at)| places[at] == at && k.abs_diff(at) < 6));
        // One that is long is gone along, there and back.
        let mut way = vec![(-60.0, 0.0), (0.0, 0.0)];
        way.extend((1..20).map(|i| (0.0, -3.0 * i as f32)));
        way.extend((0..20).rev().map(|i| (0.5, -3.0 * i as f32)));
        way.push((60.0, 0.0));
        let (walk, strip) = beside(&way);
        assert!((0..walk.of.len()).filter(|&k| strip.place(k) == Some(k)).count() > 36);
    }

    #[test]
    fn nothing_goes_around_under_a_hairpin() {
        // Up, to the right around 3 points and down again: what is right of it up and what is
        // right of it down are at the other one's side, and nothing is between the two.
        let (mut way, mut head) = (vec![(0.0, 0.0)], -std::f32::consts::FRAC_PI_2);
        on(&mut way, &mut head, 60.0, 0.0);
        on(&mut way, &mut head, 3.0 * std::f32::consts::PI, 180.0);
        on(&mut way, &mut head, 60.0, 0.0);
        let (walk, strip) = beside(&way);
        assert!(strip.goes.iter().zip(&walk.goes).any(|(now, was)| was != now), "it ends there");
        for i in (0..strip.goes.len()).filter(|&i| strip.goes[i]) {
            let way = strip.rails[2][i + 1] - strip.rails[2][i];
            assert!(way.x.abs() < 0.5 || way.length() < 0.5 || strip.rails[2][i].y < -60.0);
        }
    }

    #[test]
    fn whatever_the_way_is_each_step_has_a_place() {
        // A receiver that is off by as much as it goes on.
        let mut seed = 1u32;
        let mut off = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed % 1000) as f32 / 125.0 - 4.0
        };
        let mut way: Vec<(f32, f32)> =
            (0..3000).map(|i| ((i % 400) as f32 + off(), i as f32 / 10.0 + off())).collect();
        way[700] = (f32::NAN, f32::NAN);
        let (walk, strip) = beside(&way);
        for k in 0..walk.of.len() {
            assert_eq!(strip.place(k).is_some(), !(699..=700).contains(&k), "{k}");
        }
        for rail in &strip.rails {
            assert!(rail.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
        }
    }

    #[test]
    fn what_is_around_a_line_goes_out_at_its_end() {
        let rails = [(-3.0, Color32::RED), (5.0, Color32::RED)];
        for (way, sign) in [(1.0, 1.0f32), (-1.0, -1.0)] {
            let mut mesh = Mesh::default();
            // It goes to the right, so what is right of it is below.
            end(&mut mesh, Pos2::ZERO, (Vec2::new(0.0, 1.0), way), 0.5, &rails);
            let far = |v: &egui::epaint::Vertex| v.pos.x * sign;
            assert!(mesh.vertices.iter().all(|v| far(v) >= 0.0 && far(v) <= CASING + 0.5));
            assert!(mesh.vertices.iter().all(|v| v.pos.y == -3.0 || v.pos.y == 5.0));
            for v in &mesh.vertices {
                assert_eq!(v.color == Color32::TRANSPARENT, far(v) > CASING, "{v:?}");
            }
        }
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
