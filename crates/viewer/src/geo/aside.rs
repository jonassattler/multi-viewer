//! Where a ribbon goes on the screen that comes by another, or by itself once more: a road that is
//! driven there and back, or a lap after the other.
//!
//! No receiver says twice that it is at quite the same place. Two times along a road are a few metres
//! apart, now to one side and now to the other, and what is painted later covers a part of what is
//! under it, here one band and there two of them, without anything having happened there. As it is on
//! a printed map, what is closer together than it is wide has its place beside one another:
//!
//! - There and back share one line, with the bands of the one on its right side and those of the
//!   other on its left. Where they are too far apart for that they are beside one another, with
//!   their bands between the two lines.
//! - The same way once more is right on top of the last time: of a lap there is all to be seen, or
//!   nothing. That of another path is beside it, for the two to be compared.
//!
//! It is always the later one that moves, and to the nearest place that will do: by less than about
//! as much as the ribbon is wide. The nearer the map the less of the road that is, and nothing is
//! moved where there is room for both.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use egui::{Pos2, Vec2};

/// Two ways go along one another if there is less than about 15° between them, on the whole over so
/// many times as far as they are wide to either side: what only crosses at a slant does not.
const ALONG: f32 = 0.965;
const WHOLE: f32 = 1.5;
/// Along itself, so many times as far as it is wide does not count as coming by once more: that is a
/// bend, or where it turned round.
const OWN: f32 = 5.0;
/// It gets there and back again over so many times as far as it is wide, to either side.
const EASES: f32 = 2.25;
/// What is this close to where both could be one line is, by such a part of how wide it is.
const NEARLY: f32 = 0.35;
/// To go over to the other side of the other one, or off its line, is worth as much as to be off by
/// as much as it is wide for so many times that.
const CROSSES: f32 = 8.0;
/// So many times as far as it is wide it is looked ahead for that.
const LOOKS: f32 = 40.0;
/// It is still beside the same one where there was none for so many times as far as it is wide.
const PAUSES: f32 = 2.0;
/// So many steps are looked at in each square, the last ones: with more than that all of it is full
/// of lines, and nobody sees which of them is where.
const MANY: usize = 24;
/// What is this close to where another one is needs not be known as well.
const ON_IT: f32 = 0.5;

/// A step of a ribbon where it was put.
#[derive(Clone, Copy)]
struct Step {
    from: Pos2,
    to: Pos2,
    /// What is to the right of it, and which way the ribbon goes there on the whole.
    right: Vec2,
    way: Vec2,
    /// Which ribbon it is of, how far along that, and how much is to the right of its line.
    of: u32,
    along: f32,
    wide: f32,
}

/// Where it is beside another one: on the same line, or to the right of it, by the way that the other
/// goes, or to the left.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Side {
    On,
    Right,
    Left,
}

const SIDES: [Side; 3] = [Side::On, Side::Right, Side::Left];

/// The one a place of a ribbon is the nearest to.
struct Beside<'a> {
    step: &'a Step,
    foot: Pos2,
    /// How far to the right of the other one it is, by the way that goes, and whether both go the
    /// same way.
    right: f32,
    same_way: bool,
}

/// A place of a ribbon: where, which way it goes there, of which ribbon it is and how far along that,
/// and how much is to the right of its line.
#[derive(Clone, Copy)]
struct Place {
    at: Pos2,
    way: Vec2,
    of: u32,
    along: f32,
    wide: f32,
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

/// The ribbons that have their place, by the squares their steps are in.
pub struct Aside {
    squares: HashMap<(i32, i32), Vec<Step>, BuildHasherDefault<Quick>>,
    size: f32,
    /// How far to the left of the way its line goes, and what is between two ribbons.
    line: f32,
    apart: f32,
    ribbons: u32,
}

/// A place that it should be at, which is so far from where it is, and whether that is right on
/// another one that goes the same way.
#[derive(Clone, Copy, Default)]
struct Wanted {
    by: Vec2,
    covers: bool,
}

impl Aside {
    /// For ribbons that are no wider to the right of their lines than `widest`. Of a line is so much
    /// to its left, and between two ribbons there is to be so much.
    pub fn new(widest: f32, line: f32, apart: f32) -> Aside {
        let size = (2.0 * widest + apart).max(1.0);
        Aside { squares: HashMap::default(), size, line, apart, ribbons: 0 }
    }

    /// Put a ribbon beside those there are. `at` are the places its steps begin and end at, broken
    /// where one is not a number, and `wide` how much is to the right of them. What each was moved
    /// by.
    pub fn put(&mut self, at: &mut [Pos2], wide: f32) -> Vec<Vec2> {
        let of = self.ribbons;
        self.ribbons += 1;
        let n = at.len();
        let mut along = vec![0.0; n];
        for i in 1..n {
            let far = at[i - 1].distance(at[i]);
            // What comes after a break has nothing to do with what was before it.
            along[i] = along[i - 1] + if far.is_nan() { 2.0 * OWN * wide } else { far };
        }
        let eases = EASES * wide;
        let whole = WHOLE * wide;
        let way = |i: usize| {
            let near = |k: &usize| (along[*k] - along[i]).abs() <= whole && !at[*k].any_nan();
            let from = (0..i).rev().take_while(near).last().unwrap_or(i);
            let to = (i + 1..n).take_while(near).last().unwrap_or(i);
            (at[to] - at[from]).normalized()
        };
        let ways: Vec<Vec2> = (0..n).map(way).collect();
        let mut wanted = vec![Wanted::default(); n];
        let mut moved = vec![Vec2::ZERO; n];
        let place = |i: usize| Place { at: at[i], way: ways[i], of, along: along[i], wide };
        // The sides that are known, from the first of them on.
        let mut sides: (usize, Vec<Side>) = (0, Vec::new());
        let mut last: Option<(Side, f32)> = None;
        let mut once: Vec<Vec2> = Vec::with_capacity(n);
        let mut placed = 0;
        for i in 0..=n {
            // Those that all is known around have their place then, and what comes by later can be
            // put beside them.
            while placed < n && (i == n || along[placed] + 2.0 * eases < along[i]) {
                while once.len() < n && along[once.len()] <= along[placed] + eases {
                    once.push(eased(|k| wanted[k].by, &along, once.len(), eases));
                }
                // What that takes off where they bend is given back in the same way.
                let by =
                    once[placed] + eased(|k| wanted[k].by - once[k], &along, placed, 0.999 * eases);
                let covers = wanted[placed].covers && (by - wanted[placed].by).length() < ON_IT;
                moved[placed] = by;
                if placed > 0 && !covers {
                    let ends = [placed - 1, placed].map(|k| at[k] + moved[k]);
                    self.keep(ends, ways[placed], (of, along[placed], wide));
                }
                placed += 1;
            }
            if i == n || at[i].any_nan() {
                continue;
            }
            let Some(beside) = self.beside(&place(i)) else { continue };
            if i >= sides.0 + sides.1.len() {
                let was = last.filter(|(_, till)| along[i] - till <= PAUSES * wide);
                sides = (i, self.sides((i..n).map(place), was.map(|(side, _)| side)));
            }
            let side = sides.1[i - sides.0];
            last = Some((side, along[i]));
            wanted[i] = self.to_side(&place(i), &beside, side);
        }
        for (at, by) in at.iter_mut().zip(&moved) {
            *at += *by;
        }
        moved
    }

    fn square(&self, at: Pos2) -> (i32, i32) {
        ((at.x / self.size).floor() as i32, (at.y / self.size).floor() as i32)
    }

    fn keep(&mut self, [from, to]: [Pos2; 2], way: Vec2, (of, along, wide): (u32, f32, f32)) {
        let long = to - from;
        let far = long.length();
        // A step is not longer than some points, but where there are too many of them.
        if far.is_nan() || far < 1e-3 {
            return;
        }
        let right = Vec2::new(-long.y, long.x) / far;
        let parts = (far / self.size).ceil().clamp(1.0, 64.0) as usize;
        let on = |part: usize| from.lerp(to, part as f32 / parts as f32);
        for part in 0..parts {
            let step = Step { from: on(part), to: on(part + 1), right, way, of, along, wide };
            let square = self.square(step.from.lerp(step.to, 0.5));
            let those = self.squares.entry(square).or_default();
            if those.len() == MANY {
                those.remove(0);
            }
            those.push(step);
        }
    }

    /// The one that a place of a ribbon is the nearest to, of those that go along it.
    fn beside(&self, place: &Place) -> Option<Beside<'_>> {
        let (x, y) = self.square(place.at);
        let squares = (-1..=1).flat_map(|i| (-1..=1).map(move |j| (x + i, y + j)));
        let steps = squares.filter_map(|square| self.squares.get(&square)).flatten();
        let own = |s: &Step| s.of == place.of && place.along - s.along < OWN * place.wide;
        let mut nearest: Option<(f32, Pos2, &Step)> = None;
        let with = |step: &Step| step.way.dot(place.way).abs() > ALONG;
        for step in steps.filter(|step| with(step) && !own(step)) {
            let (long, since) = (step.to - step.from, place.at - step.from);
            let part = (since.dot(long) / long.length_sq()).clamp(0.0, 1.0);
            let foot = step.from + long * part;
            let far = place.at.distance_sq(foot);
            let nearer = nearest.is_none_or(|(least, ..)| far < least);
            if nearer {
                nearest = Some((far, foot, step));
            }
        }
        let (far, foot, step) = nearest?;
        let right = (place.at - foot).dot(step.right);
        // Past an end of the other one it is not beside that.
        let is = far.sqrt() <= right.abs() + 2.0 * self.apart;
        is.then_some(Beside { step, foot, right, same_way: step.way.dot(place.way) > 0.0 })
    }

    /// How far to the right of another one it is at each side of that, where nothing of the one is
    /// over anything of the other but for a line that both have. None where that is no place for it.
    fn places(&self, place: &Place, by: &Beside) -> [Option<f32>; 3] {
        if !by.same_way {
            // There and back: to the right of the other one the bands of both are between the lines,
            // and to the left there is nothing in the way.
            return [Some(0.0), Some(by.step.wide + place.wide + self.apart), None];
        }
        let between = self.line + self.apart;
        // Right on it nothing is left to be seen of the other: of another path that is not to be.
        let on = (by.step.of == place.of).then_some(0.0);
        [on, Some(by.step.wide + between), Some(-place.wide - between)]
    }

    /// How far it would have to be moved to be at a side.
    fn off(&self, by: &Beside, side: Side, to: f32) -> f32 {
        match side {
            Side::On if by.same_way => -by.right,
            Side::On => (to - by.right).min(0.0),
            Side::Right => (to - by.right).max(0.0),
            Side::Left => (to - by.right).min(0.0),
        }
    }

    /// What it is to be moved by for it to be at a side.
    fn to_side(&self, place: &Place, by: &Beside, side: Side) -> Wanted {
        let places = self.places(place, by);
        let Some(to) = places[side as usize] else { return Wanted::default() };
        let mut off = self.off(by, side, to);
        if side == Side::On {
            // Where there is hardly anything between the lines of there and back they are to be one,
            // too: they would go apart and together again.
            let nearly = 2.0 * self.line + NEARLY * place.wide.min(by.step.wide);
            if !by.same_way && by.right > -nearly {
                off = -by.right;
            }
            // Far enough to either side it is in nobody's way.
            let [_, right, left] = places;
            if right.is_some_and(|to| by.right >= to) || left.is_some_and(|to| by.right <= to) {
                off = 0.0;
            }
        }
        if off == 0.0 {
            return Wanted::default();
        }
        let covers = by.same_way && side == Side::On;
        Wanted { by: by.foot + by.step.right * (by.right + off) - place.at, covers }
    }

    /// At which side of others each of some places of a ribbon is to be, for as long as it is beside
    /// one: what is the least to be moved on the whole, and does not go from one side to another for
    /// nothing. `was` is where it was right before that.
    fn sides(&self, places: impl Iterator<Item = Place>, was: Option<Side>) -> Vec<Side> {
        // What it costs up to each of them to be there at each side, and at which it was before.
        let mut costs = SIDES.map(|side| match was {
            Some(was) if was != side => CROSSES,
            _ => 0.0,
        });
        let mut from: Vec<[usize; 3]> = Vec::new();
        let (mut start, mut last) = (None, 0.0);
        for place in places {
            let start = *start.get_or_insert(place.along);
            let Some(by) = self.beside(&place) else { break };
            if place.along - start > LOOKS * place.wide {
                break;
            }
            let long = if from.is_empty() { 0.0 } else { (place.along - last) / place.wide };
            last = place.along;
            let to = self.places(&place, &by);
            let mut before = [0, 1, 2];
            let least: [f32; 3] = std::array::from_fn(|i| {
                let from = (0..3).min_by(|&a, &b| {
                    let cost = |k: usize| costs[k] + if k == i { 0.0 } else { CROSSES };
                    cost(a).total_cmp(&cost(b))
                });
                before[i] = from.unwrap_or(i);
                costs[before[i]] + if before[i] == i { 0.0 } else { CROSSES }
            });
            costs = std::array::from_fn(|i| {
                // Where it cannot be it would be as if it were as far off as both are wide.
                let off = to[i].map_or(2.0 * place.wide, |to| self.off(&by, SIDES[i], to));
                // Not nothing for the first, by which alone it may be to be told.
                least[i] + (off / place.wide).powi(2) * long.max(0.01)
            });
            from.push(before);
        }
        let mut is = (0..3).min_by(|&a, &b| costs[a].total_cmp(&costs[b])).unwrap_or(0);
        let mut out = vec![Side::On; from.len()];
        for (out, before) in out.iter_mut().zip(&from).rev() {
            *out = SIDES[is];
            is = before[is];
        }
        out
    }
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

    const WIDE: f32 = 16.0;

    fn aside() -> Aside {
        Aside::new(WIDE, 1.0, 1.0)
    }

    /// Steps of 3 points to the right, or back, so far down as `y` has it.
    fn line(back: bool, y: impl Fn(f32) -> f32) -> Vec<Pos2> {
        let at = |i: i32| Pos2::new(i as f32 * 3.0, y(i as f32 * 3.0));
        let there = (0..200).map(at);
        if back {
            there.rev().collect()
        } else {
            there.collect()
        }
    }

    /// The same as it is somewhere in the middle.
    fn middle(at: &[Pos2]) -> Vec<f32> {
        at.iter().filter(|at| (100.0..500.0).contains(&at.x)).map(|at| at.y).collect()
    }

    /// What a receiver has for noise: some points, slowly to and fro.
    fn noise(x: f32) -> f32 {
        3.0 * (x / 40.0).sin() + 2.0 * (x / 17.0).cos()
    }

    #[test]
    fn there_and_back_share_a_line() {
        let mut aside = aside();
        let mut there = line(false, |_| 0.0);
        assert!(aside.put(&mut there, WIDE).iter().all(|by| *by == Vec2::ZERO));
        let mut back = line(true, noise);
        let moved = aside.put(&mut back, WIDE);
        for y in middle(&back) {
            assert!(y.abs() < 1.0, "{y}");
        }
        assert!(moved.iter().all(|by| by.length() < 5.5));
    }

    #[test]
    fn ways_that_face_one_another_with_too_little_between_them_make_room() {
        let mut aside = aside();
        aside.put(&mut line(false, |_| 0.0), WIDE);
        // Back so far down that both bands would be between the lines, but for a third of one.
        let mut back = line(true, |x| 27.0 + noise(x) / 4.0);
        aside.put(&mut back, WIDE);
        assert!(middle(&back).iter().all(|y| (y - 33.0).abs() < 0.3), "{:?}", middle(&back));
        // With as much as that there is nothing to do, nor is there where they face away.
        for y in [33.5, 60.0, -9.0] {
            let mut back = line(true, |_| y);
            let moved = Aside::put(&mut { aside_with(line(false, |_| 0.0)) }, &mut back, WIDE);
            assert!(moved.iter().all(|by| *by == Vec2::ZERO), "{y}");
        }
    }

    fn aside_with(mut there: Vec<Pos2>) -> Aside {
        let mut out = aside();
        out.put(&mut there, WIDE);
        out
    }

    #[test]
    fn it_does_not_go_over_to_the_other_side_for_a_moment() {
        // Mostly it is nearer to where it faces the other one, but for a stretch in the middle.
        let near = |x: f32| 22.0 - 12.0 * (-((x - 300.0) / 40.0).powi(2)).exp();
        let mut back = line(true, near);
        aside_with(line(false, |_| 0.0)).put(&mut back, WIDE);
        assert!(middle(&back).iter().all(|y| (y - 33.0).abs() < 1.5), "{:?}", middle(&back));
        // Where that is long it does, once there and once back.
        let near = |x: f32| if (150.0..450.0).contains(&x) { 5.0 } else { 28.0 };
        let mut back = line(true, near);
        aside_with(line(false, |_| 0.0)).put(&mut back, WIDE);
        let on = |from: f32, to: f32| {
            let those = back.iter().filter(move |at| (from..to).contains(&at.x));
            those.map(|at| at.y).fold((f32::MAX, f32::MIN), |a, y| (a.0.min(y), a.1.max(y)))
        };
        assert!(on(200.0, 400.0).0 > -0.5 && on(200.0, 400.0).1 < 0.5, "{:?}", on(200.0, 400.0));
        assert!(on(0.0, 100.0).0 > 32.9 && on(500.0, 600.0).0 > 32.9);
    }

    #[test]
    fn a_lap_is_right_on_the_last_one_and_that_of_another_path_beside_it() {
        // Around and around, each lap a little off, and then past there.
        let lap = |i: i32| {
            let a = i as f32 * 0.03;
            let r = 100.0 + 3.0 * (a / 6.4).sin() + (a * 1.7).sin();
            Pos2::new(r * a.cos(), r * a.sin())
        };
        let mut laps: Vec<Pos2> = (0..840).map(lap).collect();
        let mut aside = aside();
        aside.put(&mut laps, WIDE);
        let far = |at: &Pos2| at.to_vec2().length();
        let round = std::f32::consts::TAU / 0.03;
        for (i, at) in laps.iter().enumerate().skip(230).take(580) {
            let first = &laps[(i as f32 % round) as usize];
            assert!((far(at) - far(first)).abs() < 1.0, "{i}: {} {}", far(at), far(first));
        }
        // What is right on another is not kept again.
        let kept: usize = aside.squares.values().map(Vec::len).sum();
        assert!(kept < 300, "{kept}");

        let mut there = aside_with(line(false, |_| 0.0));
        let mut other = line(false, |x| 2.0 + noise(x) / 5.0);
        there.put(&mut other, WIDE);
        assert!(middle(&other).iter().all(|y| (y - 18.0).abs() < 0.3), "{:?}", middle(&other));
    }

    #[test]
    fn what_goes_across_or_is_only_a_bend_stays_where_it_is() {
        let mut aside = aside_with(line(false, |_| 0.0));
        let mut across: Vec<Pos2> = (-60..60).map(|i| Pos2::new(300.0, i as f32 * 3.0)).collect();
        assert!(aside.put(&mut across, WIDE).iter().all(|by| *by == Vec2::ZERO));
        // Nor is it pulled along where it crosses at a slant.
        for slope in [0.4, -0.3] {
            let mut slant = line(slope < 0.0, |x| (x - 300.0) * slope);
            assert!(aside.put(&mut slant, WIDE).iter().all(|by| *by == Vec2::ZERO), "{slope}");
        }
        // A roundabout so small that its other side is nearer than two ribbons are wide.
        let around = |i: i32| {
            let a = i as f32 * 0.25;
            Pos2::new(12.0 * a.cos(), 1000.0 + 12.0 * a.sin())
        };
        let mut around: Vec<Pos2> = (0..20).map(around).collect();
        assert!(aside.put(&mut around, WIDE).iter().all(|by| *by == Vec2::ZERO));
    }

    #[test]
    fn it_gets_there_little_by_little() {
        let mut aside = aside_with(line(false, |_| 0.0));
        // Back, from far off to next to it and away again.
        let mut back = line(true, |x| 5.0 + ((x - 300.0) / 40.0).powi(2));
        let was = back.clone();
        let moved = aside.put(&mut back, WIDE);
        assert!(moved.iter().any(|by| by.y < -4.5) && moved.iter().any(|by| by.y > 2.0));
        for i in 1..back.len() {
            let (is, was) = (back[i] - back[i - 1], was[i] - was[i - 1]);
            assert!(is.dot(was) > 0.0 && (is - was).length() < 1.5 * was.length(), "{i}: {is:?}");
        }
        // A break in it changes nothing.
        let mut broken = line(true, |_| 5.0);
        broken[80] = Pos2::new(f32::NAN, f32::NAN);
        let mut there = aside_with(line(false, |_| 0.0));
        there.put(&mut broken, WIDE);
        let but = middle(&broken).into_iter().filter(|y| !y.is_nan());
        assert!(but.clone().count() > 100 && but.into_iter().all(|y| y.abs() < 1e-3));
    }
}
