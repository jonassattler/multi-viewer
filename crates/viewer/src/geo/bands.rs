//! The time series on the map: each a band beside its path, in the colours its values have in its
//! colour map. The bands are to the right of the way it went, the first next to the line of the
//! path, so that the way there and the way back have theirs on either side. Of those who go on the
//! left side of the road they are to the left, where the outer sides are.
//!
//! Where many samples are in one place -- it stood there, or all of it is seen from far off --
//! that place has the colour of the sample that is the farthest from the mean of the series: what
//! is out of the ordinary is seen however small it is.
//!
//! A path and its bands are one ribbon, painted in the order it was driven. Where it comes by a
//! place again it goes over itself with all of its lines at once, and with something around them
//! that sets them off from what is under them, as one road goes over another on a printed map:
//! none of the way there is on top of any of the way back. Where it goes along itself, or along
//! another, so near that nobody could tell the two apart, they are one line: see
//! [`aside`](super::aside).
//!
//! A bend that is tighter than a band is far from the path has no room for it at its inner side: the
//! band would go back there and around in a loop, which nothing ever drove. It goes from where it
//! would cross itself before the bend right on to after it, and what has no place of its own then is
//! in the nearest one that there is.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use egui::emath::Rot2;
use egui::epaint::{PathShape, PathStroke};
use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, Theme, Vec2};
use tsmodel::Track;

use super::aside::{self, Roads};
use super::highlights::spans;
use super::line::OnMap;
use super::map::{track_id, Shown};
use super::PathKey;
use crate::app::App;
use crate::carbon;
use crate::colourmap::Scale;
use crate::files::{Prepared, SeriesKey};
use crate::same::Same;
use crate::settings::Settings;
use crate::style::Interp;

/// How wide a band is, and the line of the path it is beside; and what is between one of them and
/// the next, which tells two of like colours apart.
pub const BAND_W: f32 = 4.0;
pub const LINE_W: f32 = 2.0;
const APART: f32 = 1.0;
/// How far around them, and around the line of a path, nothing else is seen: neither a map of any
/// colour, nor what they go over.
pub const CASING: f32 = 1.25;
/// A band has another colour every so many points.
const STEP: f64 = 3.0;
/// More pieces than about this are not made of the paths: those that are are longer then. With a
/// band or two so many cover a whole map more than once.
const MOST: usize = 30_000;
/// How far around what is seen of a map they are painted, for it to be moved as far without.
const AROUND: f32 = 48.0;
/// A loop of a band is left out if it is no longer along the path than so many times as far as the
/// band is from that: a longer one is a way there and back, with a band on either side.
const REACH: f32 = 6.0;
/// What is left of the colours where the plots do not show it.
pub(super) const FAINT: f32 = 0.35;
/// How wide the frame around what is highlighted is, and how wide at the side of the line where no
/// bands are: there those of the way back can be.
const FRAME: f32 = 3.0;
const FRAME_BESIDE: f32 = 1.5;
/// All of a map.
const EVERYWHERE: [f64; 4] = [f64::MIN, f64::MAX, f64::MIN, f64::MAX];
/// What is around a ribbon is painted before its lines, so many times as far ahead of them as it is
/// wide: at a bend it would be over those of the steps before it. What is farther along than that is
/// the ribbon come by once more.
const AHEAD: f32 = 3.0;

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
#[derive(Clone)]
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
        (self.key, self.lookup.as_ref().map(Same::of), self.shift.to_bits(), self.holds)
    }
}

type BandOf = (SeriesKey, Option<Same<Lookup>>, u64, bool);

/// A path in steps, for its bands: where each begins and ends on the map it was made for, and
/// when; NaN where the path is broken.
struct Way {
    path: PathKey,
    at: Vec<[f64; 2]>,
    time: Vec<f64>,
    /// Of each band: what it is at in each step.
    values: Vec<Vec<f64>>,
}

struct Made {
    /// Tells it from those there were before.
    round: u64,
    of: Vec<(Same<Track>, Vec<BandOf>)>,
    /// What of the paths it was made for, and how many points what they are given in was long.
    area: [f64; 4],
    per: f64,
    ways: Vec<Way>,
}

impl Made {
    /// Three places that say where the map is.
    fn places(&self) -> [[f64; 2]; 3] {
        let [x0, x1, y0, y1] = self.area;
        [[x0, y0], [x1, y0], [x0, y1]]
    }
}

/// Some paths, and the track that each of them had.
type Paths = Vec<(PathKey, Same<Track>)>;

/// The series on the map, as they are drawn.
#[derive(Default)]
pub struct Bands {
    lookups: HashMap<SeriesKey, Arc<Lookup>>,
    made: Option<Made>,
    round: u64,
    painted: Option<Painted>,
    /// The frames around what is highlighted of them.
    framed: Option<Painted>,
    /// The roads that were driven more than once, by these paths.
    roads: Option<(Paths, Roads)>,
    /// How many points long is what the paths are given in on the map.
    per: f64,
    /// Where on the screen what is moved on the map by one of that goes, along the x of the map and
    /// along its y, as far as it is moved at all.
    moves: [Vec2; 2],
    /// Whether the bands are to the left of the way.
    left: bool,
}

/// By how much three places were moved, if all of them were by the same.
fn by_as_much(from: [Pos2; 3], to: [Pos2; 3]) -> Option<Vec2> {
    /// Nobody sees that something is so much off.
    const HAIR: f32 = 0.01;
    let by = to[0] - from[0];
    (1..3).all(|i| (to[i] - from[i] - by).length() < HAIR).then_some(by)
}

/// What all of them are painted with on the screen, for as long as nothing about it is other than
/// it was, but for where the map is.
struct Painted {
    look: Painting,
    /// Where three places of the map were, and how far it was moved since they were painted.
    places: [Pos2; 3],
    moved: Vec2,
    mesh: Arc<Mesh>,
}

/// What the ribbons are painted like: of each path its colour, what the plots show of it, and the
/// colours of its bands. And the frames around some of them: of each path from when to when, and in
/// what colour.
#[derive(PartialEq)]
struct Painting {
    round: u64,
    clip: Rect,
    ground: Ground,
    soft: f32,
    paths: Vec<(Color32, [f64; 2], Vec<Option<Scale>>)>,
    framed: Vec<Vec<([f64; 2], Color32)>>,
}

impl Painted {
    /// The same where three places of the map are now. None if that has done more than move, or has
    /// moved farther than there is something around what was seen of it.
    fn at(&mut self, places: [Pos2; 3]) -> Option<Arc<Mesh>> {
        let by = by_as_much(self.places, places)?;
        if (self.moved + by).abs().max_elem() > AROUND {
            return None;
        }
        if by != Vec2::ZERO {
            Arc::make_mut(&mut self.mesh).translate(by);
            self.moved += by;
            self.places = places;
        }
        Some(self.mesh.clone())
    }
}

/// What of how the paths are drawn is set in the Geospatial Settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Manner {
    /// Whether a road that was driven more than once is one line, where nobody can tell.
    pub merge: bool,
    /// Whether what the plots show of a path is over all the rest of it.
    pub on_top: bool,
}

impl Manner {
    pub fn of(settings: &Settings) -> Manner {
        Manner { merge: settings.merge_roads, on_top: settings.selected_on_top }
    }
}

/// A part of a path, by when it was there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Part {
    /// Before what the plots show of it, that, and after it.
    Before,
    Shown,
    After,
}

impl Part {
    /// The parts of so many paths in the order in which they are painted, each with which path it
    /// is of. What the plots show is over all others if it is to be `on_top`. If not, all of a path
    /// is in the order in which it was driven, as it is where the plots show all of it.
    pub(super) fn order(paths: usize, on_top: bool) -> Vec<(usize, Part)> {
        let each = |parts: &'static [Part]| {
            (0..paths).flat_map(move |n| parts.iter().map(move |part| (n, *part)))
        };
        match on_top {
            true => each(&[Part::Before, Part::After]).chain(each(&[Part::Shown])).collect(),
            false => each(&[Part::Before, Part::Shown, Part::After]).collect(),
        }
    }

    /// From when to when that is of a path. None if there is nothing before what the plots show, or
    /// nothing after it: not even the place where it begins or ends is to be drawn again.
    pub(super) fn times(self, s: &Shown) -> Option<[f64; 2]> {
        let ([from, to], [begins, ends]) = (s.window, s.track.times());
        match self {
            Part::Before => (begins < from).then_some([f64::NEG_INFINITY, from]),
            Part::Shown => Some([from, to]),
            Part::After => (to < ends).then_some([to, f64::INFINITY]),
        }
    }
}

/// The map the bands are painted on, and how.
#[derive(Clone, Copy, PartialEq)]
pub struct Ground {
    pub colour: Color32,
    /// What the colours of all that is faint are mixed with: a map can be light where the viewer is
    /// dark. Nothing is seen through what is faint: where there are many laps, those below would
    /// add up to more than what the plots show.
    pub pale: Color32,
    /// What is around the bands and between them: neither the darkest of their colours is like it
    /// nor the lightest, as either is like the ground of a theme.
    pub edge: Color32,
    /// Which of its colours what is highlighted has.
    pub dark: bool,
    /// What is around those that are faint.
    pub pale_edge: Color32,
    /// There is a map under them that has colours of its own.
    pub on_map: bool,
    /// As how many times as wide as on the screen everything is.
    pub wider: f32,
    pub manner: Manner,
    /// They are for a picture: as outlines, each of one colour, and not as what a graphics card
    /// makes soft edges of.
    pub outlines: bool,
}

impl Ground {
    /// On a map that is light or dark, or on none.
    pub fn on_screen(t: &carbon::Tokens, map: Option<Theme>, manner: Manner) -> Ground {
        let of = map.map_or(t, |theme| carbon::tokens(theme == Theme::Dark));
        Ground {
            colour: t.background,
            pale: of.background,
            edge: t.border_subtle_01,
            dark: t.dark,
            pale_edge: of.background.lerp_to_gamma(of.border_subtle_01, FAINT),
            on_map: map.is_some(),
            manner,
            wider: 1.0,
            outlines: false,
        }
    }

    /// The colour of what is around a stretch that is highlighted in `ink`: faint where the plots do
    /// not show it.
    pub fn highlight_where(&self, ink: Color32, shows: bool) -> Color32 {
        match shows {
            true => ink,
            false => self.pale.lerp_to_gamma(ink, FAINT),
        }
    }
}

/// What is highlighted of a path from one time to another, in up to three parts: before what the
/// plots show, that, and after it. Of each whether it begins and ends there, or goes on in another
/// part, and whether the plots show it.
pub(super) fn parts(
    [a, b]: [f64; 2],
    [from, to]: [f64; 2],
) -> impl Iterator<Item = ([f64; 2], [bool; 2], bool)> {
    let all =
        [([a, b.min(from)], false), ([a.max(from), b.min(to)], true), ([a.max(to), b], false)];
    // One that is but a moment is one all the same.
    let is = move |[start, end]: [f64; 2]| start < end || (a == b && start == end);
    let mut had = false;
    let all = all.into_iter().filter(move |(times, _)| is(*times)).filter(move |_| {
        let first = !(a == b && had);
        had = true;
        first
    });
    all.map(move |([start, end], shows)| ([start, end], [start == a, end == b], shows))
}

impl Bands {
    /// Give each path the series on the map that were recorded on it.
    pub(super) fn put_on(&mut self, app: &App, shown: &mut [Shown]) {
        let on_map = app.geo.on_map();
        self.lookups.retain(|key, _| on_map.contains(key));
        for &key in on_map {
            let path = app.path_of(key);
            let Some(samples) = app.samples_of(key) else { continue };
            let there = self.lookups.get(&key);
            let new = there.is_none_or(|is| !Arc::ptr_eq(&is.samples, samples));
            if new && shown.iter().any(|s| Some(&s.key) == path.as_ref()) {
                self.lookups.insert(key, Arc::new(Lookup::new(samples.clone())));
            }
        }
        self.beside(app, shown);
    }

    /// The same with what is known of the series since they were drawn last.
    pub(super) fn beside(&self, app: &App, shown: &mut [Shown]) {
        for &key in app.geo.on_map() {
            let Some(path) = app.path_of(key) else { continue };
            let Some(shown) = shown.iter_mut().find(|s| s.key == path) else { continue };
            shown.bands.push(Band {
                key,
                scale: app.scale(key),
                lookup: self.lookups.get(&key).cloned(),
                shift: app.transform(key).shift,
                holds: app.style(key).line == Interp::Staircase,
            });
        }
    }

    /// Have the steps made for what `sees` of the map, where what the paths are given in is `per`
    /// points long as `to_map` has it, unless those there are will do. `fine` is the distance on
    /// a path that cannot be told apart there, and `large` how many points an x and a y of it are
    /// at the most. `road` is how wide a road is, as a distance on a path and on the map there.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn make(
        &mut self,
        shown: &[Shown],
        sees: [f64; 4],
        per: f64,
        fine: impl Fn(&Shown, [f64; 4]) -> f64,
        large: impl Fn(&Shown, [f64; 4]) -> [f64; 2],
        road: impl Fn(&Shown) -> [f64; 2],
        to_map: impl Fn([f64; 2]) -> [f64; 2],
    ) {
        self.per = per;
        let with = || shown.iter().filter(|s| !s.bands.is_empty());
        let of: Vec<_> =
            with().map(|s| (track_id(s), s.bands.iter().map(Band::of).collect())).collect();
        if of.is_empty() {
            (self.made, self.painted) = (None, None);
            (self.roads, self.framed) = (None, None);
            return;
        }
        let paths: Vec<_> = with().map(|s| (s.key.clone(), track_id(s))).collect();
        if self.roads.as_ref().is_none_or(|(of, _)| *of != paths) {
            // Wherever the map is and however near: it is the same for all of them.
            let long: f64 = with().map(|s| s.track.length() / road(s)[0]).sum();
            let step = aside::STEP.max(long / aside::MANY as f64);
            let ways: Vec<aside::Way> = with()
                .map(|s| {
                    let ([on_path, road], bounds) = (road(s), s.track.bounds());
                    let drawn = s.track.timed(s.track.times(), bounds, on_path * step / 8.0);
                    let scale = large(s, bounds).map(|by| by / per);
                    let map = OnMap { scale, place: &to_map };
                    let (at, time) = steps(&s.track, &drawn, &map, EVERYWHERE, road * step);
                    aside::Way { at, time, road }
                })
                .collect();
            self.roads = Some((paths, Roads::new(&ways)));
            (self.painted, self.framed) = (None, None);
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
            .map(|s| (s, s.track.timed(s.track.times(), area, fine(s, area)), large(s, area)))
            .collect();
        let mut step = STEP / per;
        let ways = loop {
            let ways: Vec<_> = drawn
                .iter()
                .map(|(s, drawn, large)| {
                    let map = OnMap { scale: large.map(|by| by / per), place: &to_map };
                    steps(&s.track, drawn, &map, on_map, step)
                })
                .collect();
            let many = ways.iter().map(|(at, _)| at.len()).sum::<usize>();
            if many <= MOST {
                break ways;
            }
            // As much longer as that takes, and a little: each turn goes along all of the way.
            step *= (many as f64 / MOST as f64 * 1.05).max(1.1);
        };
        let ways = ways.into_iter().zip(with()).map(|((at, time), s)| {
            let piece = |k: usize| [time[k], time[k + 1]];
            let there = |k: usize| !time[k].is_nan() && !time[k + 1].is_nan();
            let values = |band: &Band| -> Vec<f64> {
                let of = |k| if there(k) { band.farthest(piece(k)) } else { f64::NAN };
                (0..time.len().saturating_sub(1)).map(of).collect()
            };
            let values = s.bands.iter().map(values).collect();
            Way { path: s.key.clone(), at, time, values }
        });
        self.round += 1;
        self.made = Some(Made { round: self.round, of, area, per, ways: ways.collect() });
    }

    /// Paint them, and the lines of their paths: faint where the plots do not show it, and over
    /// those what they do. `place` is where on the screen something on the map is, and `to_map`
    /// where on that a place is.
    pub(super) fn paint(
        &mut self,
        p: &Painter,
        shown: &[Shown],
        ground: &Ground,
        place: impl Fn([f64; 2]) -> Pos2,
        to_map: impl Fn([f64; 2]) -> [f64; 2],
    ) {
        let Some(made) = &self.made else { return };
        let soft = if ground.outlines { 0.0 } else { 0.5 / p.pixels_per_point() };
        let look = Painting {
            round: made.round,
            clip: p.clip_rect(),
            ground: *ground,
            soft,
            paths: (shown.iter().filter(|s| s.is_banded()))
                .map(|s| (s.colour, s.window, s.bands.iter().map(|b| b.scale.clone()).collect()))
                .collect(),
            framed: Vec::new(),
        };
        let places = made.places().map(|at| place(to_map(at)));
        let share = match &self.roads {
            Some((_, roads)) if ground.manner.merge => {
                roads.share(self.per, f64::from(ground.wider))
            }
            _ => 0.0,
        };
        // The second is only to the side of the first, and the third only farther up.
        let [from, beside, above] = made.places().map(&to_map);
        self.moves = [(1, beside[0] - from[0]), (2, above[1] - from[1])]
            .map(|(i, far)| (places[i] - places[0]) * (share / far) as f32)
            .map(|by| if by.is_finite() { by } else { Vec2::ZERO });
        let up = above[1] > from[1];
        self.left = self.roads.as_ref().is_some_and(|(_, roads)| roads.left(up));
        if let Some(there) = self.painted.as_mut().filter(|there| there.look == look) {
            if let Some(mesh) = there.at(places) {
                p.add(Shape::Mesh(mesh));
                return;
            }
        }
        // The bands of a path that is itself out of sight can still be seen.
        let most = shown.iter().map(|s| s.bands.len()).max().unwrap_or(0);
        let wide = (right_of_line(most) + CASING) * ground.wider;
        let seen = p.clip_rect().expand(AROUND + wide);
        let ways = || {
            let of = |way: &Way| shown.iter().find(|s| s.key == way.path);
            made.ways.iter().filter_map(move |way| Some((of(way)?, way)))
        };
        let ribbons: Vec<Ribbon> = ways()
            .map(|(s, way)| {
                let cut = way.cut(s.window, |t| s.track.at(t).map(&to_map));
                let at = cut.on_screen(&place, |time| self.moved(&way.path, time));
                Ribbon::new(s, way, cut, at, seen, [soft, ground.wider], self.left)
            })
            .collect();
        let faint = |c: Color32| ground.pale.lerp_to_gamma(c, FAINT);
        let parts = Part::order(ribbons.len(), ground.manner.on_top);
        let parts = parts.into_iter().map(|(n, part)| (&ribbons[n], part));
        if ground.outlines {
            let mut shapes = Vec::new();
            for (ribbon, part) in parts {
                let steps = ribbon.steps(part);
                match part {
                    Part::Shown => ribbon.outline(&mut shapes, steps, ground.edge, |c| c),
                    _ => ribbon.outline(&mut shapes, steps, ground.pale_edge, faint),
                }
            }
            p.extend(shapes);
            return;
        }
        let mut mesh = Mesh::default();
        let [corners, triangles] =
            ribbons.iter().map(Ribbon::size).fold([0; 2], |a, b| [a[0] + b[0], a[1] + b[1]]);
        mesh.reserve_vertices(corners);
        mesh.reserve_triangles(triangles);
        for (ribbon, part) in parts {
            let steps = ribbon.steps(part);
            match part {
                Part::Shown => ribbon.paint(&mut mesh, steps, ground.edge, soft, |c| c),
                _ => ribbon.paint(&mut mesh, steps, ground.pale_edge, soft, faint),
            }
        }
        let mesh = Arc::new(mesh);
        p.add(Shape::Mesh(mesh.clone()));
        self.painted = Some(Painted { look, places, moved: Vec2::ZERO, mesh });
    }

    /// Paint a frame around what is highlighted of them, over all there is: each around the line and
    /// the bands of its own way, so that it is on the side of the road that these are on. Where the
    /// plots do not show it, it is faint as they are, and under the others. It is where they were
    /// painted last.
    pub(super) fn frame(
        &mut self,
        p: &Painter,
        shown: &[Shown],
        ground: &Ground,
        place: impl Fn([f64; 2]) -> Pos2,
        to_map: impl Fn([f64; 2]) -> [f64; 2],
    ) {
        let Some(made) = &self.made else { return };
        let with = || shown.iter().filter(|s| s.is_banded());
        let framed: Vec<Vec<_>> = with().map(|s| spans(s, ground.dark).collect()).collect();
        if framed.iter().all(Vec::is_empty) {
            self.framed = None;
            return;
        }
        let soft = if ground.outlines { 0.0 } else { 0.5 / p.pixels_per_point() };
        let paths = with().map(|s| (s.colour, s.window, vec![None; s.bands.len()])).collect();
        let (round, clip) = (made.round, p.clip_rect());
        let look = Painting { round, clip, ground: *ground, soft, paths, framed };
        let places = made.places().map(|at| place(to_map(at)));
        if let Some(there) = self.framed.as_mut().filter(|there| there.look == look) {
            if let Some(mesh) = there.at(places) {
                p.add(Shape::Mesh(mesh));
                return;
            }
        }
        let seen = p.clip_rect().expand(AROUND);
        let mut frames = Vec::new();
        for way in &made.ways {
            let Some(s) = shown.iter().find(|s| s.key == way.path) else { continue };
            for (span, ink) in spans(s, ground.dark) {
                for (times, ends, shows) in parts(span, s.window) {
                    let cut = way.cut(times, |t| s.track.at(t).map(&to_map));
                    let at = cut.on_screen(&place, |time| self.moved(&way.path, time));
                    let look = [soft, ground.wider];
                    let lanes = (s.bands.len(), self.left);
                    let frame = Frame::new(&at, cut.shows, ends, lanes, seen, look);
                    frames.extend(frame.map(|frame| (shows, ink, frame)));
                }
            }
        }
        // What the plots show is over the others.
        frames.sort_by_key(|(shows, ..)| *shows);
        let mut mesh = Mesh::default();
        let mut shapes = Vec::new();
        for (shows, ink, frame) in frames {
            let ink = ground.highlight_where(ink, shows);
            match ground.outlines {
                true => frame.outline(&mut shapes, ink),
                false => frame.paint(&mut mesh, soft, ink),
            }
        }
        if ground.outlines {
            p.extend(shapes);
            return;
        }
        let mesh = Arc::new(mesh);
        p.add(Shape::Mesh(mesh.clone()));
        self.framed = Some(Painted { look, places, moved: Vec2::ZERO, mesh });
    }

    /// By how much a path is moved on the screen at a time of it, as it was painted last: what is
    /// at that place of it is to be moved as well. Never by more than [`aside::UNSEEN`].
    pub(super) fn moved(&self, path: &PathKey, time: f64) -> Vec2 {
        let Some((paths, roads)) = self.roads.as_ref().filter(|_| self.moves != [Vec2::ZERO; 2])
        else {
            return Vec2::ZERO;
        };
        let Some(n) = paths.iter().position(|(of, _)| of == path) else { return Vec2::ZERO };
        let ([x, y], by) = (roads.moved(n, time), self.moves);
        by[0] * x as f32 + by[1] * y as f32
    }

    /// Whether the bands are to the left of the way the paths went, as they were painted last.
    pub(super) fn left(&self) -> bool {
        self.left
    }

    /// Every step of a band: where it is on the map, and what the series is at there. For the
    /// tests.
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
        let values = way.values[i].iter().enumerate().filter(|(_, v)| !v.is_nan());
        values.map(|(k, v)| (middle(k), *v)).collect()
    }
}

/// How much there is beside the way of a path with so many bands, on their side of it.
pub(super) fn right_of_line(bands: usize) -> f32 {
    LINE_W / 2.0 + (APART + BAND_W) * bands as f32
}

/// A way with one more place at each end of the plots' window: it begins and ends right there, and
/// not with a step.
struct Cut {
    at: Vec<[f64; 2]>,
    time: Vec<f64>,
    /// The step of the way that each of its own is, or is a part of.
    of: Vec<usize>,
    /// Those that the plots show.
    shows: Range<usize>,
}

impl Cut {
    /// Where its places are on the screen, each moved by as much as `moved` says of its time.
    fn on_screen(
        &self,
        place: impl Fn([f64; 2]) -> Pos2,
        moved: impl Fn(f64) -> Vec2,
    ) -> Vec<Pos2> {
        self.at.iter().zip(&self.time).map(|(at, time)| place(*at) + moved(*time)).collect()
    }
}

impl Way {
    fn cut(&self, window: [f64; 2], place: impl Fn(f64) -> Option<[f64; 2]>) -> Cut {
        let n = self.at.len();
        let (mut at, mut of) = (Vec::with_capacity(n + 2), Vec::with_capacity(n + 2));
        let mut times = Vec::with_capacity(n + 2);
        for k in 0..n {
            at.push(self.at[k]);
            of.push(k);
            times.push(self.time[k]);
            let Some(next) = self.time.get(k + 1) else { break };
            for edge in window.into_iter().filter(|edge| self.time[k] < *edge && edge < next) {
                if let Some(place) = place(edge) {
                    at.push(place);
                    of.push(k);
                    times.push(edge);
                }
            }
        }
        // Nothing ends at the last place.
        of.pop();
        let shown = |t: &[f64]| (window[0]..=window[1]).contains(&((t[0] + t[1]) / 2.0));
        let first = times.windows(2).position(shown).unwrap_or(0);
        let end = times.windows(2).rposition(shown).map_or(first, |last| last + 1);
        Cut { at, time: times, of, shows: first..end }
    }
}

/// A path and its bands on the screen: lines beside one another that go the same way.
struct Ribbon {
    /// The places its steps begin and end at, what is right of each step, and how far along each
    /// begins; one after a gap is far from the one before that.
    at: Vec<Pos2>,
    sides: Vec<Option<[Vec2; 2]>>,
    along: Vec<f32>,
    walk: Walk,
    /// The line of the path, and the bands from there on.
    lanes: Vec<Lane>,
    /// What is around all of them.
    around: Strip,
    /// The steps that the plots show.
    shows: Range<usize>,
    /// How far around its lines nothing else is seen.
    casing: f32,
}

/// One of the lines of a ribbon.
struct Lane {
    /// From how far to how far right of the way it is.
    from: f32,
    to: f32,
    strip: Strip,
    /// The colour of each step; none where it has none, or no place.
    inks: Vec<Option<Color32>>,
}

impl Ribbon {
    fn new(
        s: &Shown,
        way: &Way,
        Cut { of, shows, .. }: Cut,
        at: Vec<Pos2>,
        seen: Rect,
        [soft, wider]: [f32; 2],
        left: bool,
    ) -> Ribbon {
        let casing = CASING * wider;
        let sides = sides(&at);
        let walk = Walk::new(&at, &sides, |k| seen.contains(at[k]) || seen.contains(at[k + 1]));
        let mut far = 0.0;
        let along = (0..sides.len()).map(|k| {
            let from = far;
            let long = at[k].distance(at[k + 1]);
            far += if long.is_nan() { f32::from(u16::MAX) } else { long };
            from
        });
        let along = along.collect();
        let lane = |from: f32, to: f32| {
            let mut strip = Strip::default();
            walk.beside([from - soft, from + soft, to - soft, to + soft], &mut strip);
            Lane { from, to, strip, inks: vec![None; sides.len()] }
        };
        let line = LINE_W * wider;
        let mut lanes = vec![lane(-line / 2.0, line / 2.0)];
        lanes[0].inks.fill(Some(s.colour));
        for (i, (band, values)) in s.bands.iter().zip(&way.values).enumerate() {
            let to = line / 2.0 + (APART + BAND_W) * wider * (i + 1) as f32;
            let from = to - BAND_W * wider;
            let mut lane = if left { lane(-to, -from) } else { lane(from, to) };
            lane.strip.find_places(&walk.of);
            // Of all that are in one place the farthest is seen there, but nothing of what the
            // plots show where they do not, or the other way round.
            let mean = band.lookup.as_ref().map_or(0.0, |of| of.mean);
            let mut there = vec![(-1.0, f64::NAN); sides.len()];
            for (k, &step) in of.iter().enumerate() {
                let value = values[step];
                let Some(place) = lane.strip.place(k).filter(|_| !value.is_nan()) else { continue };
                let off = (value - mean).abs();
                if off > there[place].0 && shows.contains(&k) == shows.contains(&place) {
                    there[place] = (off, value);
                }
            }
            for (ink, (_, value)) in lane.inks.iter_mut().zip(there) {
                *ink = band.colour(value);
            }
            lanes.push(lane);
        }
        let mut around = Strip::default();
        walk.beside(rails(across(&lanes, casing), soft), &mut around);
        Ribbon { at, sides, along, walk, lanes, around, shows, casing }
    }

    /// The steps of a part of it.
    fn steps(&self, part: Part) -> Range<usize> {
        match part {
            Part::Before => 0..self.shows.start,
            Part::Shown => self.shows.clone(),
            Part::After => self.shows.end..self.sides.len(),
        }
    }

    /// How far along from a step what is around it is painted before it is.
    fn ahead(&self) -> f32 {
        AHEAD * self.lanes.last().map_or(0.0, |lane| lane.to.abs().max(lane.from.abs()))
    }

    /// Paint some of its steps, with what is around them in a colour.
    fn paint(
        &self,
        mesh: &mut Mesh,
        those: Range<usize>,
        around: Color32,
        soft: f32,
        ink: impl Fn(Color32) -> Color32,
    ) {
        let there = |k: usize| those.contains(&k) && self.walk.has(k);
        let mut next = those.start;
        let mut beside = Joint::default();
        let mut joints = vec![Joint::default(); self.lanes.len()];
        for k in those.clone().filter(|&k| there(k)) {
            let ahead = self.along[k] + self.ahead();
            while next < those.end && self.along[next] <= ahead {
                if there(next) {
                    let ends = [!(next > 0 && there(next - 1)), !there(next + 1)];
                    self.surround(mesh, &mut beside, next, ends, soft, around);
                }
                next += 1;
            }
            for (lane, joint) in self.lanes.iter().zip(&mut joints) {
                let Some(ink) = lane.inks[k].map(&ink) else { continue };
                lane.strip.paint(mesh, joint, self.walk.of[k].clone(), softly(ink));
            }
        }
    }

    /// Paint what is around a step, and past its `ends`, where nothing goes on there.
    fn surround(
        &self,
        mesh: &mut Mesh,
        joint: &mut Joint,
        k: usize,
        ends: [bool; 2],
        soft: f32,
        ink: Color32,
    ) {
        let inks = softly(ink);
        let Some(of) = self.sides[k] else { return };
        self.around.paint(mesh, joint, self.walk.of[k].clone(), inks);
        let coloured = |far: [f32; 4]| [0, 1, 2, 3].map(|i| (far[i], inks[i]));
        for (i, far) in self.alone(self.walk.of[k].clone()) {
            let ([from, to], [a, b]) = self.walk.piece(i);
            piece(mesh, [from, to], [a, b], &coloured(rails(far, soft)));
        }
        let all = coloured(rails(across(&self.lanes, self.casing), soft));
        let far = [self.casing - soft, self.casing + soft];
        if ends[0] {
            end(mesh, self.at[k], (of[0], -1.0), far, &all);
        }
        if ends[1] {
            end(mesh, self.at[k + 1], (of[1], 1.0), far, &all);
        }
    }

    /// Those of some pieces where what is around all lines is broken, at the inner side of a bend that
    /// has no room for the farthest: the lines that go on there, each with how far to the right what
    /// is around it is from and to.
    fn alone(&self, pieces: Range<usize>) -> impl Iterator<Item = (usize, [f32; 2])> + '_ {
        let broken = pieces.filter(|&i| self.walk.goes[i] && !self.around.goes[i]);
        broken.flat_map(move |i| {
            let on = self.lanes.iter().filter(move |lane| lane.strip.goes[i]);
            on.map(move |lane| (i, [lane.from - self.casing, lane.to + self.casing]))
        })
    }

    /// How many corners and triangles it is painted with, at the most and but for its ends.
    fn size(&self) -> [usize; 2] {
        let pieces = self.walk.at.len();
        [pieces * 8 * (1 + self.lanes.len()), pieces * 6 * (1 + self.lanes.len())]
    }

    /// The same as outlines, each of as many steps as go on in one colour. Where two of them meet
    /// the first goes on for a little under the next: whatever draws them makes the edges of each
    /// soft on its own, and there would be a line between them.
    fn outline(
        &self,
        out: &mut Vec<Shape>,
        those: Range<usize>,
        around: Color32,
        ink: impl Fn(Color32) -> Color32,
    ) {
        /// How far that is.
        const UNDER: f32 = 0.5;
        let there = |k: usize| those.contains(&k) && self.walk.has(k);
        let until = |first: usize, far: f32| {
            (first..those.end).find(|&k| self.along[k] > far).unwrap_or(those.end)
        };
        // Those that go on one after the other, for as long as `same` says that they are alike.
        let runs = |steps: Range<usize>, same: &dyn Fn(usize, usize) -> bool| {
            let mut runs: Vec<Range<usize>> = Vec::new();
            for k in steps.filter(|&k| there(k)) {
                match runs.last_mut() {
                    Some(run) if run.end == k && same(k - 1, k) => run.end = k + 1,
                    _ => runs.push(k..k + 1),
                }
            }
            runs
        };
        let pieces =
            |run: &Range<usize>| self.walk.of[run.start].start..self.walk.of[run.end - 1].end;
        let (mut next, mut k) = (those.start, those.start);
        while k < those.end {
            // As much of it at once as is painted ahead of it: see `AHEAD`.
            let end = until(k + 1, self.along[k] + self.ahead());
            let far = until(next, self.along[end - 1] + self.ahead());
            for run in runs(next..far, &|_, _| true) {
                let starts = !(run.start > 0 && there(run.start - 1));
                let ends = !there(run.end);
                let more = [
                    if starts { self.casing } else { 0.0 },
                    if ends { self.casing } else { UNDER },
                ];
                self.around.outline(out, &self.walk, pieces(&run), more, around);
                for (i, [a, b]) in self.alone(pieces(&run)) {
                    let ([from, to], [right, after]) = self.walk.piece(i);
                    let corners =
                        [from + right * a, to + after * a, to + after * b, from + right * b];
                    out.push(Shape::convex_polygon(corners.to_vec(), around, Stroke::NONE));
                }
            }
            next = far;
            for lane in &self.lanes {
                for run in runs(k..end, &|a, b| lane.inks[a] == lane.inks[b]) {
                    let Some(ink) = lane.inks[run.start].map(&ink) else { continue };
                    let more = [0.0, if there(run.end) { UNDER } else { 0.0 }];
                    lane.strip.outline(out, &self.walk, pieces(&run), more, ink);
                }
            }
            k = end;
        }
    }
}

/// What is around the line and the bands of a stretch of a path: a line at each side of them, and
/// one across at each end.
struct Frame {
    walk: Walk,
    /// Left of all of its lines, and right of them.
    sides: [Strip; 2],
    /// Where the lines across are: a place, what is right of it, and whether that is forward (1) or
    /// back (-1) from it.
    ends: Vec<(Pos2, Vec2, f32)>,
    /// From how far to how far right of the way these are.
    across: [f32; 2],
    wide: f32,
}

impl Frame {
    /// Around those steps of a path with so many bands, which are to the left of it or not.
    fn new(
        at: &[Pos2],
        steps: Range<usize>,
        ends: [bool; 2],
        (bands, left): (usize, bool),
        seen: Rect,
        [soft, wider]: [f32; 2],
    ) -> Option<Frame> {
        if steps.is_empty() {
            return None;
        }
        let of = sides(at);
        let is_seen = |k: usize| seen.contains(at[k]) || seen.contains(at[k + 1]);
        let walk = Walk::new(at, &of, |k| steps.contains(&k) && is_seen(k));
        let [thin, wide] = [FRAME_BESIDE, FRAME].map(|w| w * wider);
        let [line, last] = [LINE_W / 2.0, right_of_line(bands)].map(|far| far * wider);
        let ([from, to], [before, after]) = match left {
            true => ([-last, line], [wide, thin]),
            false => ([-line, last], [thin, wide]),
        };
        let side = |far: [f32; 2]| {
            let mut strip = Strip::default();
            walk.beside(rails(far, soft), &mut strip);
            strip
        };
        let both = [side([from - before, from]), side([to, to + after])];
        // Where it stood when it began, it is as wide as where it goes on from there.
        let sideways = |k: usize, i: usize| {
            let own = of[k].map(|of| of[i]).filter(|right| *right != Vec2::ZERO);
            let next = || of[k..].iter().flatten().map(|of| of[0]).find(|r| *r != Vec2::ZERO);
            own.or_else(next).unwrap_or(Vec2::DOWN)
        };
        let first = steps.clone().find(|&k| of[k].is_some());
        let last = steps.clone().rfind(|&k| of[k].is_some());
        let start = first.filter(|_| ends[0]).map(|k| (at[k], sideways(k, 0), -1.0));
        let end = last.filter(|_| ends[1]).map(|k| (at[k + 1], sideways(k, 1), 1.0));
        let ends = start.into_iter().chain(end).filter(|(at, ..)| seen.contains(*at)).collect();
        Some(Frame { walk, sides: both, ends, across: [from - before, to + after], wide })
    }

    fn paint(&self, mesh: &mut Mesh, soft: f32, ink: Color32) {
        for strip in &self.sides {
            let pieces = 0..self.walk.at.len().saturating_sub(1);
            strip.paint(mesh, &mut Joint::default(), pieces, softly(ink));
        }
        let (far, inks) = (rails(self.across, soft), softly(ink));
        let across = [0, 1, 2, 3].map(|i| (far[i], inks[i]));
        for &(at, right, way) in &self.ends {
            end(mesh, at, (right, way), [self.wide - soft, self.wide + soft], &across);
        }
    }

    /// The same as outlines.
    fn outline(&self, out: &mut Vec<Shape>, ink: Color32) {
        for strip in &self.sides {
            let pieces = 0..self.walk.at.len().saturating_sub(1);
            strip.outline(out, &self.walk, pieces, [0.0; 2], ink);
        }
        for &(at, right, way) in &self.ends {
            let on = Vec2::new(right.y, -right.x) * way * self.wide;
            let [a, b] = self.across.map(|far| at + right * far);
            out.push(Shape::convex_polygon(vec![a, b, b + on, a + on], ink, Stroke::NONE));
        }
    }
}

/// From how far to how far to the right what is around some lines is.
fn across(lanes: &[Lane], casing: f32) -> [f32; 2] {
    let from = lanes.iter().map(|lane| lane.from).fold(0.0, f32::min);
    let to = lanes.iter().map(|lane| lane.to).fold(0.0, f32::max);
    [from - casing, to + casing]
}

/// Where a line from so far to so far begins to go out at both sides, and has gone out.
fn rails([from, to]: [f32; 2], soft: f32) -> [f32; 4] {
    [from - soft, from + soft, to - soft, to + soft]
}

/// The colours of a line at these.
fn softly(ink: Color32) -> [Color32; 4] {
    [Color32::TRANSPARENT, ink, ink, Color32::TRANSPARENT]
}

/// The line through what is drawn of a path in steps of `step`, the same of both, on a map: none of
/// it is shorter unless all of it is, and what is longer is in as many as that takes as far as it
/// is in `area` of that map. A step lasts until the next begins, however long it stood before that
/// went on.
fn steps(
    track: &Track,
    drawn: &tsmodel::Drawn,
    map: &OnMap<impl Fn([f64; 2]) -> [f64; 2]>,
    area: [f64; 4],
    step: f64,
) -> (Vec<[f64; 2]>, Vec<f64>) {
    const NONE: [f64; 2] = [f64::NAN; 2];
    let (mut out, mut times) = (Vec::new(), Vec::new());
    let mut put = |at: [f64; 2], t: f64| {
        out.push(at);
        times.push(t);
    };
    let given = |i: usize| [drawn.x[i], drawn.y[i]];
    // The end of the last step, which that is and where on the map; and a later place that is not
    // far enough from it to be another.
    let mut last: Option<(usize, [f64; 2])> = None;
    let mut near: Option<usize> = None;
    let n = drawn.time.len();
    for i in 0..=n {
        let t = drawn.time.get(i).copied().unwrap_or(f64::NAN);
        if t.is_nan() {
            if let Some(i) = near.take() {
                put((map.place)(given(i)), drawn.time[i]);
            }
            if last.take().is_some() {
                put(NONE, t);
            }
            continue;
        }
        let Some((since, from)) = last else {
            let to = (map.place)(given(i));
            put(to, t);
            last = Some((i, to));
            continue;
        };
        // Most of them are nearer than that even where the map is the largest: where exactly on it
        // they are need not be known, which would take the longest of all.
        let ([x0, y0], [x1, y1]) = (given(since), given(i));
        let most = ((x1 - x0) * map.scale[0]).hypot((y1 - y0) * map.scale[1]);
        if most < step {
            near = Some(i);
            continue;
        }
        let to = (map.place)([x1, y1]);
        let way = [to[0] - from[0], to[1] - from[1]];
        let far = way[0].hypot(way[1]);
        if far < step {
            near = Some(i);
            continue;
        }
        near = None;
        last = Some((i, to));
        if far < 2.0 * step {
            put(to, t);
            continue;
        }
        // It may have stood for long before it went on.
        let since = drawn.time[since];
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
/// to the side of it, and where it hardly turns where those of the two steps there meet. At any
/// other corner they do not: what is beside the line goes around that. None where there is no step.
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
        /// Up to about 14° between two steps no corner is seen.
        const ROUND: f32 = 3.94;
        let Some(both) = other.map(|other| own + other) else { return own };
        let long = both.length_sq();
        if long > ROUND {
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

    /// Where a piece is from and to, and what is right of it there.
    fn piece(&self, i: usize) -> ([Pos2; 2], [Vec2; 2]) {
        ([self.at[i], self.at[i + 1]], [self.right[i], self.right[i + 1]])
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
            // They are one after the other: that is the last that begins before it, if it is one.
            let before = folds.partition_point(|f| f.pieces.start <= from);
            let fold = before.checked_sub(1).map(|i| &folds[i]).filter(same);
            let most = match fold.filter(|_| !first) {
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
    fn find_places(&mut self, of: &[Range<usize>]) {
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

    /// Paint some pieces of it, in a colour at each of its lines. `joint` is where the last ones
    /// ended: what goes on from there in the same colours has its corners in common with them.
    fn paint(&self, mesh: &mut Mesh, joint: &mut Joint, pieces: Range<usize>, inks: [Color32; 4]) {
        let corners = |mesh: &mut Mesh, i: usize| {
            let first = mesh.vertices.len() as u32;
            for (rail, ink) in self.rails.iter().zip(inks) {
                mesh.colored_vertex(rail[i], ink);
            }
            first
        };
        for i in pieces.filter(|&i| self.goes[i]) {
            let from = match *joint {
                Joint(Some((at, first)), was) if at == i && was == inks => first,
                _ => corners(mesh, i),
            };
            let is_none = self.rails.iter().all(|rail| rail[i] == rail[i + 1]);
            let to = if is_none { from } else { corners(mesh, i + 1) };
            *joint = Joint(Some((i + 1, to)), inks);
            if is_none {
                continue;
            }
            for k in 0..3 {
                mesh.add_triangle(from + k, to + k, from + k + 1);
                mesh.add_triangle(to + k, from + k + 1, to + k + 1);
            }
        }
    }

    /// What is around some pieces of it, in one colour: along its left side and back along its
    /// right one, and before the first and past the last of them so much `more`. Where it is broken
    /// there are several of these.
    fn outline(
        &self,
        out: &mut Vec<Shape>,
        walk: &Walk,
        pieces: Range<usize>,
        more: [f32; 2],
        ink: Color32,
    ) {
        let mut i = pieces.start;
        while i < pieces.end {
            if !self.goes[i] {
                i += 1;
                continue;
            }
            let end = (i..pieces.end).find(|&i| !self.goes[i]).unwrap_or(pieces.end);
            let side = |rail: &[Pos2]| {
                let mut line = rail[i..=end].to_vec();
                let on = |k: usize| Vec2::new(walk.right[k].y, -walk.right[k].x);
                if i == pieces.start && more[0] > 0.0 {
                    line.insert(0, line[0] - on(i) * more[0]);
                }
                if end == pieces.end && more[1] > 0.0 {
                    line.push(line[line.len() - 1] + on(end) * more[1]);
                }
                line.dedup();
                line
            };
            let mut around = side(&self.rails[1]);
            around.extend(side(&self.rails[2]).into_iter().rev());
            let [first, last] = [around[0], around[around.len() - 1]];
            if around.iter().any(|at| *at != first && *at != last) {
                out.push(Shape::Path(PathShape {
                    points: around,
                    closed: true,
                    fill: ink,
                    stroke: PathStroke::NONE,
                }));
            }
            i = end;
        }
    }
}

/// Where a line that is painted piece by piece has got to: the place, which the first of its corners
/// there is, and the colours these have.
#[derive(Clone, Copy, Default)]
struct Joint(Option<(usize, u32)>, [Color32; 4]);

/// Go on past an end of a line, or with `way` -1 past where it begins, as `far` as the first of
/// these, and go out from there to the second. `right` is what is right of the line.
fn end(
    mesh: &mut Mesh,
    at: Pos2,
    (right, way): (Vec2, f32),
    far: [f32; 2],
    rails: &[(f32, Color32)],
) {
    let way = Vec2::new(right.y, -right.x) * way;
    let [first, last] = far.map(|far| at + way * far);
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
    use crate::files::FileId;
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
        let map = OnMap { scale: [1.0; 2], place: |at| at };
        let (at, time) = steps(t, &drawn, &map, area, step);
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
        // Below what goes to the right, and to the left of what goes down: around the corner it is
        // neither, and only where it hardly turns the two meet.
        assert_eq!((of[0], of[1][0]), ([Vec2::new(0.0, 1.0); 2], Vec2::new(-1.0, 0.0)));
        let bend = sides(&[p(0., 0.), p(10., 0.), p(20., 1.)]);
        let [before, after] = [bend[0].unwrap()[1], bend[1].unwrap()[0]];
        assert!(before == after && before.x < 0.0, "{before} {after}");
        // Down it is to the left on the screen, and back up to the right.
        assert_eq!((of[1][1], of[2][0]), (Vec2::new(-1.0, 0.0), Vec2::new(1.0, 0.0)));
    }

    /// What a band from 2 to 6 points to the right of a way is painted as, if all of it is in view.
    fn beside(way: &[(f32, f32)]) -> (Walk, Strip) {
        let at: Vec<Pos2> = way.iter().map(|&(x, y)| Pos2::new(x, y)).collect();
        let walk = Walk::new(&at, &sides(&at), |_| true);
        let mut strip = Strip::default();
        walk.beside([1.5, 2.5, 5.5, 6.5], &mut strip);
        strip.find_places(&walk.of);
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
            let far = [CASING - 0.5, CASING + 0.5];
            end(&mut mesh, Pos2::ZERO, (Vec2::new(0.0, 1.0), way), far, &rails);
            let far = |v: &egui::epaint::Vertex| v.pos.x * sign;
            assert!(mesh.vertices.iter().all(|v| far(v) >= 0.0 && far(v) <= CASING + 0.5));
            assert!(mesh.vertices.iter().all(|v| v.pos.y == -3.0 || v.pos.y == 5.0));
            for v in &mesh.vertices {
                assert_eq!(v.color == Color32::TRANSPARENT, far(v) > CASING, "{v:?}");
            }
        }
    }

    /// A ribbon of a path and `n` bands over the places of `way`, 3 points apart or less, of which
    /// the plots show `shows`. Its line is white, and each step of a band says in red which band it
    /// is of, and in green and blue which step.
    fn ribbon(way: &[(f32, f32)], n: usize, shows: Range<usize>) -> Ribbon {
        let at: Vec<Pos2> = way.iter().map(|&(x, y)| Pos2::new(x, y)).collect();
        let sides = sides(&at);
        let walk = Walk::new(&at, &sides, |_| true);
        let mut along = vec![0.0];
        for k in 1..sides.len() {
            let long = at[k - 1].distance(at[k]);
            along.push(along[k - 1] + if long.is_nan() { f32::from(u16::MAX) } else { long });
        }
        let lane = |i: usize| {
            let to = LINE_W / 2.0 + (APART + BAND_W) * i as f32;
            let from = if i == 0 { -to } else { to - BAND_W };
            let mut strip = Strip::default();
            walk.beside(rails([from, to], 0.01), &mut strip);
            let ink = |k: usize| match i {
                0 => Color32::WHITE,
                i => Color32::from_rgb(i as u8, (k / 256) as u8, (k % 256) as u8),
            };
            let inks = (0..sides.len()).map(|k| Some(ink(k))).collect();
            Lane { from, to, strip, inks }
        };
        let lanes: Vec<Lane> = (0..=n).map(lane).collect();
        let mut around = Strip::default();
        walk.beside(rails(across(&lanes, CASING), 0.01), &mut around);
        Ribbon { at, sides, along, walk, lanes, around, shows, casing: CASING }
    }

    /// The colour that is the last to be painted over a place.
    fn on_top(mesh: &Mesh, at: Pos2) -> Option<Color32> {
        let triangles = mesh.indices.chunks_exact(3).rev();
        let mut those = triangles.map(|t| [0, 1, 2].map(|i| mesh.vertices[t[i] as usize]));
        let over = |t: &[egui::epaint::Vertex; 3]| {
            let side = |a: usize, b: usize| {
                let (way, to) = (t[b].pos - t[a].pos, at - t[a].pos);
                way.x * to.y - way.y * to.x
            };
            let of = [side(0, 1), side(1, 2), side(2, 0)];
            let clear = t.iter().any(|v| v.color == Color32::TRANSPARENT);
            !clear && (of.iter().all(|s| *s > 0.0) || of.iter().all(|s| *s < 0.0))
        };
        those.find(over).map(|t| t[0].color)
    }

    #[test]
    fn where_a_path_crosses_itself_all_of_it_goes_over_all_of_it() {
        const AROUND: Color32 = Color32::BLACK;
        // To the right, around to the left, and down across where it was: steps 0 to 39 are the
        // first of the two, and 100 and later the other.
        let mut way: Vec<(f32, f32)> = (0..=60).map(|i| (3.0 * i as f32, 0.0)).collect();
        let mut head = 0.0;
        on(&mut way, &mut head, 180.0, -180.0);
        while way[way.len() - 1].0 > 60.0 {
            on(&mut way, &mut head, 3.0, 0.0);
        }
        on(&mut way, &mut head, 60.0, -90.0);
        on(&mut way, &mut head, 240.0, 0.0);
        let (_, last) = way[way.len() - 1];
        assert!(last > 60.0, "it does cross: {last}");
        let ribbon = ribbon(&way, 3, 0..way.len() - 1);
        let mut mesh = Mesh::default();
        ribbon.paint(&mut mesh, 0..way.len() - 1, AROUND, 0.01, |c| c);
        // What is over what, at every place of where the two cross.
        let across = (0..ribbon.sides.len()).rev().find(|&k| ribbon.at[k].y < 0.0).unwrap();
        let x = ribbon.at[across].x;
        let [from, to] = [ribbon.lanes[3].to, LINE_W / 2.0].map(|far| far + CASING);
        let (mut line, mut bands, mut around) = (0, [0; 3], 0);
        for i in 1..200 {
            for j in -40..80 {
                // It goes down: what is right of it is to the left on the screen.
                let part = i as f32 / 200.0;
                let at = Pos2::new(x - from + (from + to) * part + 1e-3, j as f32 * 0.25 + 0.07);
                match on_top(&mesh, at).unwrap_or_else(|| panic!("nothing at {at:?}")) {
                    Color32::WHITE => line += 1,
                    AROUND => around += 1,
                    c => {
                        let step = usize::from(c.g()) * 256 + usize::from(c.b());
                        assert!(step > 100, "the one from before is over it at {at:?}: {step}");
                        bands[usize::from(c.r()) - 1] += 1;
                    }
                }
            }
        }
        assert!(line > 0 && around > 0 && bands.iter().all(|n| *n > 0), "{line} {bands:?}");
        // The lines of what is under it end at it, and not before that.
        let near = Pos2::new(x + to + 1.0, 0.5);
        assert_eq!(on_top(&mesh, near), Some(Color32::WHITE));
        let near = Pos2::new(x - from - 1.0, 8.0);
        assert_eq!(on_top(&mesh, near).map(|c| c.r()), Some(2));
    }

    /// What is seen at places all over `room`, so far `apart`, once these were painted, one after
    /// the other: what is inside of their corners, as a picture has it, whichever way around.
    fn laid(room: Rect, apart: f32, those: &[(Vec<Pos2>, Color32)]) -> Vec<Option<Color32>> {
        let [wide, high] = [room.width(), room.height()].map(|side| (side / apart) as usize);
        let mut out = vec![None; wide * high];
        let from = room.min + Vec2::new(0.011, 0.017) * apart;
        for (corners, ink) in those {
            let around = Rect::from_points(corners);
            let within = |[a, b]: [f32; 2], from: f32, most: usize| {
                let cell = |v: f32| ((v - from) / apart).clamp(0.0, most as f32) as usize;
                cell(a)..(cell(b) + 1).min(most)
            };
            let columns = within([around.left(), around.right()], from.x, wide);
            for j in within([around.top(), around.bottom()], from.y, high) {
                for i in columns.clone() {
                    let at = from + Vec2::new(i as f32, j as f32) * apart;
                    let next = corners.iter().cycle().skip(1);
                    let turns = corners.iter().zip(next).map(|(a, b)| {
                        let left = (b.x - a.x) * (at.y - a.y) - (b.y - a.y) * (at.x - a.x);
                        match (a.y <= at.y, b.y <= at.y) {
                            (true, false) if left > 0.0 => 1,
                            (false, true) if left < 0.0 => -1,
                            _ => 0,
                        }
                    });
                    if turns.sum::<i32>() != 0 {
                        out[j * wide + i] = Some(*ink);
                    }
                }
            }
        }
        out
    }

    #[test]
    fn the_outlines_of_a_ribbon_show_what_the_screen_does() {
        let there_and_back = {
            let mut way: Vec<(f32, f32)> = (0..=60).map(|i| (3.0 * i as f32, 0.0)).collect();
            let mut head = 0.0;
            on(&mut way, &mut head, 180.0, -180.0);
            on(&mut way, &mut head, 120.0, 0.0);
            on(&mut way, &mut head, 60.0, -90.0);
            on(&mut way, &mut head, 240.0, 0.0);
            way
        };
        let bend = |turn: f32| {
            let (mut way, mut head) = (vec![(0.0, 0.0)], 0.0);
            on(&mut way, &mut head, 90.0, 0.0);
            on(&mut way, &mut head, 30.0, turn);
            on(&mut way, &mut head, 90.0, 0.0);
            way
        };
        // Two parts, with nowhere between them.
        let mut broken = bend(20.0);
        broken[25] = (f32::NAN, f32::NAN);
        for (n, way) in [there_and_back, bend(70.0), bend(-110.0), broken].iter().enumerate() {
            let ribbon = ribbon(way, 3, 0..way.len() - 1);
            let mut mesh = Mesh::default();
            ribbon.paint(&mut mesh, 0..way.len() - 1, Color32::BLACK, 0.0, |c| c);
            let mut shapes = Vec::new();
            ribbon.outline(&mut shapes, 0..way.len() - 1, Color32::BLACK, |c| c);
            let there = way.iter().filter(|(x, _)| !x.is_nan());
            let room = there.fold(Rect::NOTHING, |r, &(x, y)| r | Rect::from_pos(Pos2::new(x, y)));
            let room = room.expand(24.0);
            // What goes out at the edges is nothing here: they are as sharp as those of the outlines.
            let triangles = mesh.indices.chunks_exact(3).filter_map(|t| {
                let of = [0, 1, 2].map(|i| mesh.vertices[t[i] as usize]);
                let clear = of.iter().any(|v| v.color == Color32::TRANSPARENT);
                (!clear).then(|| (of.map(|v| v.pos).to_vec(), of[0].color))
            });
            let outlines = shapes.iter().map(|shape| match shape {
                Shape::Path(path) => (path.points.clone(), path.fill),
                other => panic!("{other:?}"),
            });
            let was = laid(room, 0.7, &triangles.collect::<Vec<_>>());
            let is = laid(room, 0.7, &outlines.collect::<Vec<_>>());
            let seen = was.iter().flatten().count();
            let odd = is.iter().zip(&was).filter(|(is, was)| is != was).count();
            // At the very edge of two colours it can be the one or the other.
            assert!(seen > 2000 && odd * 100 < seen, "{n}: {odd} of {seen}");
            // Alike ones are one outline: of the line there are far fewer than steps.
            let lines =
                shapes.iter().filter(|s| matches!(s, Shape::Path(p) if p.fill == Color32::WHITE));
            assert!(lines.count() * 3 < way.len());
        }
    }

    #[test]
    fn nothing_of_a_ribbon_is_over_itself_at_a_bend() {
        // However sharply it turns: what is around the steps after it would be over its lines.
        for turn in [30.0f32, 90.0, 120.0, -90.0, -120.0] {
            let (mut way, mut head) = (vec![(0.0, 0.0)], 0.0);
            on(&mut way, &mut head, 90.0, 0.0);
            on(&mut way, &mut head, 3.0, turn);
            on(&mut way, &mut head, 90.0, 0.0);
            let ribbon = ribbon(&way, 3, 0..way.len() - 1);
            let mut mesh = Mesh::default();
            ribbon.paint(&mut mesh, 0..way.len() - 1, Color32::BLACK, 0.01, |c| c);
            // In the middle of a band there is that band, all the way.
            for lane in &ribbon.lanes[1..] {
                let [_, inner, outer, _] = &lane.strip.rails;
                for i in 0..inner.len() - 1 {
                    let four = [inner[i], inner[i + 1], outer[i], outer[i + 1]];
                    // Not right on the line between two triangles.
                    let middle = four.iter().fold(Vec2::ZERO, |sum, p| sum + p.to_vec2()) / 4.0;
                    let middle = middle + (inner[i + 1] - inner[i]) * 0.01;
                    let flat = (inner[i] - outer[i]).length() < 1.0
                        || (inner[i] - inner[i + 1]).length() < 0.1
                        || (outer[i] - outer[i + 1]).length() < 0.1;
                    if flat || !lane.strip.goes[i] {
                        continue;
                    }
                    let top = on_top(&mesh, middle.to_pos2()).unwrap();
                    assert_ne!(top, Color32::BLACK, "turned by {turn} at {middle:?}");
                }
            }
        }
    }

    #[test]
    fn a_ribbon_begins_and_ends_with_the_window_and_not_with_a_step() {
        let nan = f64::NAN;
        let time = vec![0.0, 10.0, 20.0, nan, 30.0, 40.0];
        let at = time.iter().map(|t| [*t, 0.0]).collect();
        let path = PathKey {
            file: 1,
            channels: Arc::new(super::super::Channels {
                kind: super::super::Kind::Plane,
                x: vec![],
                y: vec![],
            }),
        };
        let way = Way { path, at, time, values: Vec::new() };
        let of = |a: f64, b: f64| {
            let cut = way.cut([a, b], |t| Some([t, 0.0]));
            let x: Vec<f64> = cut.at.iter().map(|at| at[0]).filter(|x| !x.is_nan()).collect();
            assert_eq!(cut.of.len() + 1, cut.at.len());
            (x, cut.of.clone(), cut.shows)
        };
        assert_eq!(
            of(4.0, 13.0),
            (vec![0., 4., 10., 13., 20., 30., 40.], vec![0, 0, 1, 1, 2, 3, 4], 1..3)
        );
        // Both in one step, and right at the ends of one.
        assert_eq!(of(4.0, 6.0).2, 1..2);
        assert_eq!(of(10.0, 20.0), (vec![0., 10., 20., 30., 40.], vec![0, 1, 2, 3, 4], 1..2));
        // Over the gap, and past the ends.
        assert_eq!(of(15.0, 35.0).2, 2..6);
        assert_eq!(of(-5.0, 99.0).2, 0..5);
        assert_eq!(of(50.0, 60.0).2, 0..0);
        assert_eq!(of(22.0, 28.0).2, 0..0);
    }

    #[test]
    fn what_is_in_an_area_is_found_on_a_line() {
        let area = [0.0, 10.0, 0.0, 10.0];
        assert_eq!(inside([-10.0, 5.0], [40.0, 0.0], area), Some([0.25, 0.5]));
        assert_eq!(inside([1.0, 1.0], [2.0, 2.0], area), Some([0.0, 1.0]));
        assert_eq!(inside([-1.0, 5.0], [0.0, 3.0], area), None);
        assert_eq!(inside([-5.0, 8.0], [10.0, 10.0], area), None);
    }

    /// A path on a plane, with a series beside it that is from -1 to 1.
    fn with_band(track: Track, samples: Arc<Prepared>, window: [f64; 2]) -> Shown {
        let file: FileId = 1;
        let band = Band {
            key: SeriesKey { file, series: tsmodel::SeriesId(0) },
            scale: Some(Scale::new([-1.0, 1.0], &crate::colourmap::ColourMap::default().ramp())),
            lookup: Some(Arc::new(Lookup::new(samples))),
            shift: 0.0,
            holds: false,
        };
        let kind = crate::geo::Kind::Plane;
        let channels = Arc::new(crate::geo::Channels { kind, x: vec![], y: vec![] });
        Shown {
            key: PathKey { file, channels },
            track: Arc::new(track),
            colour: Color32::RED,
            offset: 0.0,
            window,
            groups: Vec::new(),
            bands: vec![band],
        }
    }

    #[test]
    fn what_the_plots_show_is_on_top_if_it_is_to_be_and_the_rest_is_in_order() {
        // Three rounds of a square, one right over the other, each with a value of its own. The
        // plots show the first half of the second: its upper side, and that at the right.
        const ROUND: usize = 140;
        let at = |i: usize| {
            let along = (i % 35) as f64 * 4.0;
            let (x, y) = match i % ROUND / 35 {
                0 => (20.0 + along, 20.0),
                1 => (160.0, 20.0 + along),
                2 => (160.0 - along, 160.0),
                _ => (20.0, 160.0 - along),
            };
            (i as f64, x, y)
        };
        let n = 3 * ROUND;
        let track = Track::new((0..n).map(at), |_| [1.0, 1.0]).unwrap();
        let values = (0..n).map(|i| [-1.0, 0.0, 1.0][i / ROUND]).collect();
        let samples = samples((0..n).map(|i| i as f64).collect(), values);
        let shown = [with_band(track, samples, [140.0, 210.0])];
        let scale = shown[0].bands[0].scale.clone().unwrap();
        let of = [-1.0, 0.0, 1.0].map(|value| scale.colour(value));
        // On a map that is light, though the viewer is dark.
        let pale = carbon::tokens(false).background;
        let faint = |c: Color32| pale.lerp_to_gamma(c, FAINT);
        let clip = Rect::from_min_size(Pos2::ZERO, Vec2::splat(200.0));
        // All there is to be seen on a way down across that side of it.
        let across = |on_top_of_all: bool, y: f32| {
            let mut seen = Vec::new();
            let ctx = egui::Context::default();
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let p = ui.painter().with_clip_rect(clip);
                let manner = Manner { merge: false, on_top: on_top_of_all };
                let ground = Ground::on_screen(carbon::tokens(true), Some(Theme::Light), manner);
                let mut bands = Bands::default();
                let all = [0.0, 200.0, 0.0, 200.0];
                bands.make(&shown, all, 1.0, |_, _| 0.1, |_, _| [1.0; 2], |_| [1.0; 2], |at| at);
                let place = |[x, y]: [f64; 2]| Pos2::new(x as f32, y as f32);
                bands.paint(&p, &shown, &ground, place, |at| at);
                let mesh = &bands.painted.as_ref().unwrap().mesh;
                let down = (-40..=40).map(|i| Pos2::new(90.3, y + i as f32 * 0.21));
                seen.extend(down.filter_map(|at| on_top(mesh, at)));
            });
            out.textures_delta.clear();
            seen
        };
        // A series has no more than so many colours: one of them is next to that of a value.
        let has = |seen: &[Color32], c: Color32| {
            let near = |(a, b): (&u8, &u8)| a.abs_diff(*b) < 4;
            seen.iter().any(|s| s.to_array().iter().zip(&c.to_array()).all(near))
        };
        for is_on_top in [true, false] {
            // Where the plots show it: that, or what came later.
            let seen = across(is_on_top, 20.0);
            let there = [shown[0].colour, of[1]].map(|c| has(&seen, c));
            assert_eq!(there, [is_on_top; 2], "{seen:?}");
            let later = [faint(shown[0].colour), faint(of[2])].map(|c| has(&seen, c));
            assert_eq!(later, [!is_on_top; 2], "{seen:?}");
            assert!(!has(&seen, faint(of[0])), "{seen:?}");
            // Where they do not, it is what was the last to come by in either case.
            let seen = across(is_on_top, 160.0);
            let there = of.map(|c| has(&seen, faint(c)));
            assert_eq!(there, [false, false, true], "{seen:?}");
            assert!(of.iter().all(|c| !has(&seen, *c)), "{seen:?}");
        }
        // Of two paths what the plots show is over all else of both, or each is in its order.
        use Part::{After, Before, Shown};
        let parts = [(0, Before), (0, After), (1, Before), (1, After), (0, Shown), (1, Shown)];
        assert_eq!(Part::order(2, true), parts);
        let parts = [(0, Before), (0, Shown), (0, After), (1, Before), (1, Shown), (1, After)];
        assert_eq!(Part::order(2, false), parts);
    }

    #[test]
    fn a_map_that_is_moved_has_the_bands_it_would_have_been_painted_with() {
        // Rounds of 90 points, which cross one another.
        let at = |i: usize| {
            let a = i as f64 * 0.05;
            (i as f64, 100.0 + 90.0 * a.sin() + 0.2 * i as f64, 100.0 + 90.0 * a.cos())
        };
        let n = 600;
        let track = Track::new((0..n).map(at), |_| [1.0, 1.0]).unwrap();
        let x: Vec<f64> = (0..n).map(|i| i as f64).collect();
        let samples = samples(x, (0..n).map(|i| (i as f64 * 0.1).sin()).collect());
        let shown = [with_band(track, samples, [100.0, 400.0])];
        let clip = Rect::from_min_size(Pos2::ZERO, Vec2::splat(200.0));
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let p = ui.painter().with_clip_rect(clip);
            let ground = Ground::on_screen(
                carbon::tokens(true),
                Some(Theme::Dark),
                Manner { merge: true, on_top: true },
            );
            let mesh = |bands: &mut Bands, by: Vec2, zoom: f32| {
                let all = [0.0, 200.0, 0.0, 200.0];
                bands.make(&shown, all, 1.0, |_, _| 0.1, |_, _| [1.0; 2], |_| [1.0; 2], |at| at);
                let place =
                    |[x, y]: [f64; 2]| (Pos2::new(x as f32, y as f32) + by).to_vec2() * zoom;
                bands.paint(&p, &shown, &ground, |at| place(at).to_pos2(), |at| at);
                bands.painted.as_ref().map(|there| there.mesh.clone()).unwrap()
            };
            let mut bands = Bands::default();
            let first = mesh(&mut bands, Vec2::ZERO, 1.0);
            assert!(Arc::ptr_eq(&first, &mesh(&mut bands, Vec2::ZERO, 1.0)), "nothing changed");
            drop(first);
            for by in [Vec2::new(17.0, -9.5), Vec2::new(-20.0, 30.0), Vec2::new(90.0, 4.0)] {
                let (moved, anew) =
                    (mesh(&mut bands, by, 1.0), mesh(&mut Bands::default(), by, 1.0));
                let at = |i: i32| Pos2::new((i % 40) as f32, (i / 40) as f32) * 5.0;
                let same = |i: &i32| on_top(&moved, at(*i)) == on_top(&anew, at(*i));
                let other = (0..40 * 40).filter(|i| !same(i)).count();
                assert!(other <= 12, "{other} of 1600 by {by}");
                let some = (0..40 * 40).filter(|i| on_top(&anew, at(*i)).is_some()).count();
                assert!(some > 200, "{some}");
            }
            // Not of one that is larger.
            let large = mesh(&mut bands, Vec2::ZERO, 1.2);
            assert_ne!(large.calc_bounds(), mesh(&mut bands, Vec2::ZERO, 1.0).calc_bounds());
        });
        out.textures_delta.clear();
    }
}
