//! Where the labels of highlights go on a map ([`super::highlights`]): every one is there, and none
//! is on another for as long as the map has room for them all.
//!
//! What is short has the fewest places its label can be at, and is placed first: of an interval
//! inside of another both are seen. A label is beside its mark, off the way the path goes there; a
//! stretch can have it anywhere along what is seen of it. Where all of that is taken it is as near
//! as there is room, with a line to what it is of. And where there is no room on the map at all, it
//! is where it hides the least of the others.
//!
//! One that has a place keeps it while the map is moved, as long as that is free.

use std::f32::consts::TAU;

use egui::{pos2, Pos2, Rect, Vec2};

/// From the middle of a mark to its label.
const AWAY: f32 = 11.0;
/// What is between two labels at the least.
const BETWEEN: f32 = 2.0;
/// How far from its mark a label is looked for, one ring after the other, before all of the map is.
const RINGS: [f32; 8] = [26.0, 42.0, 60.0, 80.0, 104.0, 132.0, 166.0, 206.0];
/// How many ways there are from a mark to the places on a ring.
const WAYS: usize = 16;

/// A place a label can point to: where, which way the path goes there, and when that was.
#[derive(Clone, Copy, Debug)]
pub(super) struct Spot {
    pub at: Pos2,
    pub way: Vec2,
    pub time: f64,
}

/// A label that is to be placed.
#[derive(Clone, Debug)]
pub(super) struct Wanted {
    /// How large it is.
    pub size: Vec2,
    /// What it is beside if it can be.
    pub spot: Spot,
    /// How much is seen of what it is of.
    pub long: f32,
    /// Where it was, if that is still there: beside what, and how far its middle is from that.
    pub was: Option<(Spot, Kept)>,
}

/// Where a label is, to be there in the next frame too.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Kept {
    pub time: f64,
    pub off: Vec2,
    /// Whether it is so far off that it has a line to what it is of.
    pub far: bool,
}

/// Where a label went.
#[derive(Clone, Copy, Debug)]
pub(super) struct Placed {
    pub rect: Rect,
    pub spot: Spot,
    pub far: bool,
}

impl Placed {
    pub fn kept(&self) -> Kept {
        Kept { time: self.spot.time, off: self.rect.center() - self.spot.at, far: self.far }
    }
}

/// Rectangles by where they are, so that not each of them is asked whether it is in the way.
struct Taken {
    pane: Rect,
    across: usize,
    cells: Vec<Vec<u32>>,
    all: Vec<Rect>,
}

impl Taken {
    const CELL: f32 = 48.0;

    fn new(pane: Rect) -> Taken {
        let [across, down] = [pane.width(), pane.height()]
            .map(|side| (side / Self::CELL).ceil().clamp(1.0, 1024.0) as usize);
        Taken { pane, across, cells: vec![Vec::new(); across * down], all: Vec::new() }
    }

    fn cells_of(&self, r: Rect) -> impl Iterator<Item = usize> {
        let down = self.cells.len() / self.across;
        let cell = |v: f32, from: f32, most: usize| {
            ((v - from) / Self::CELL).floor().clamp(0.0, (most - 1) as f32) as usize
        };
        let (x0, x1) = (r.left(), r.right());
        let xs = cell(x0, self.pane.left(), self.across)..=cell(x1, self.pane.left(), self.across);
        let ys = cell(r.top(), self.pane.top(), down)..=cell(r.bottom(), self.pane.top(), down);
        let across = self.across;
        ys.flat_map(move |y| xs.clone().map(move |x| y * across + x))
    }

    fn add(&mut self, r: Rect) {
        let n = self.all.len() as u32;
        self.all.push(r);
        for cell in self.cells_of(r) {
            self.cells[cell].push(n);
        }
    }

    /// Whether one of them is on `r`.
    fn on(&self, r: Rect) -> bool {
        self.cells_of(r).any(|c| self.cells[c].iter().any(|n| self.all[*n as usize].intersects(r)))
    }

    /// How much of `r` and of them is on one another.
    fn hides(&self, r: Rect) -> f32 {
        // One that is in several squares counts in the one that the corner of what both have in
        // common is in.
        let own = |c: usize, both: Rect| {
            self.cells_of(Rect::from_min_size(both.min, Vec2::ZERO)).next() == Some(c)
        };
        let mut out = 0.0;
        for c in self.cells_of(r) {
            for &n in &self.cells[c] {
                let both = self.all[n as usize].intersect(r);
                if both.is_positive() && own(c, both) {
                    out += both.area();
                }
            }
        }
        out
    }
}

/// Place them all in `pane`, off `marks` too if that can be: first `fixed` of what else there is to
/// be read on the map, and then the marks of points, of which a label may be on its own. `more` is
/// what else one of them can be beside, the best first: it is asked only where that is needed.
pub(super) fn place(
    pane: Rect,
    wanted: &[Wanted],
    (marks, fixed): (&[Rect], usize),
    more: impl Fn(usize) -> Vec<Spot>,
) -> Vec<Placed> {
    let mut order: Vec<usize> = (0..wanted.len()).collect();
    order.sort_by(|&a, &b| wanted[a].long.total_cmp(&wanted[b].long));
    let (mut labels, mut others) = (Taken::new(pane), Taken::new(pane));
    let (fixed, marks) = marks.split_at(fixed);
    let seen = |r: &&Rect| r.intersects(pane);
    fixed.iter().filter(seen).for_each(|r| others.add(*r));
    let fixed = others.all.len();
    marks.iter().filter(seen).for_each(|r| others.add(*r));
    // The smallest there was no room for on all of the map: nothing larger has any.
    let mut full: Option<Vec2> = None;
    let mut out: Vec<Option<Placed>> = vec![None; wanted.len()];
    for i in order {
        let more = || more(i);
        let placed = one(pane, &wanted[i], &more, &labels, (&others, fixed), &mut full);
        labels.add(placed.rect);
        out[i] = Some(placed);
    }
    out.into_iter().flatten().collect()
}

fn one(
    pane: Rect,
    wanted: &Wanted,
    more: &dyn Fn() -> Vec<Spot>,
    labels: &Taken,
    (others, fixed): (&Taken, usize),
    full: &mut Option<Vec2>,
) -> Placed {
    let size = wanted.size;
    let free = |r: Rect| pane.contains_rect(r) && !labels.on(r.expand(BETWEEN));
    // The mark that it is of may be nearer to it than those of others.
    let clear = |spot: &Spot, r: Rect| {
        let own = |n: &u32| *n as usize >= fixed && others.all[*n as usize].contains(spot.at);
        let on = |n: &u32| others.all[*n as usize].intersects(r.expand(BETWEEN));
        free(r) && !others.cells_of(r).any(|c| others.cells[c].iter().any(|n| on(n) && !own(n)))
    };
    let near = |spot: Spot, rect: Rect| Placed { rect, spot, far: false };
    let far = |spot: Spot, rect: Rect| Placed { rect, spot, far: true };

    // Where it was.
    let was = wanted.was.map(|(spot, kept)| {
        let rect = Rect::from_center_size(spot.at + kept.off, size);
        // On whole pixels, as it is wherever it is put.
        (spot, Rect::from_min_size(rect.min.round(), size), kept.far)
    });
    if let Some((spot, rect, _)) = was.filter(|(spot, rect, far)| !far && clear(spot, *rect)) {
        return near(spot, rect);
    }
    // Beside it.
    let first = wanted.spot;
    let is_beside = |spot: Spot| {
        let rect = beside(spot.at, spot.way, size).into_iter().find(|r| clear(&spot, *r));
        rect.map(|rect| near(spot, rect))
    };
    if let Some(placed) = is_beside(first) {
        return placed;
    }
    let more = more();
    if let Some(placed) = more.iter().find_map(|spot| is_beside(*spot)) {
        return placed;
    }
    if let Some((spot, rect, _)) = was.filter(|(spot, rect, far)| *far && clear(spot, *rect)) {
        return far(spot, rect);
    }
    // Around it, ever farther off: first where it is on no mark, then on one but on no label.
    let has_room = !full.is_some_and(|least| size.x >= least.x && size.y >= least.y);
    if has_room {
        for alone in [true, false] {
            for ring in RINGS {
                let there = |r: &Rect| if alone { clear(&first, *r) } else { free(*r) };
                if let Some(rect) = around(first.at, size, ring).find(there) {
                    return far(first, rect);
                }
            }
        }
        // Anywhere, as near as there is room.
        if let Some(rect) = nearest(pane, first.at, size, free) {
            return far(first, rect);
        }
        *full = Some(full.map_or(size, |least| least.min(size)));
    }
    // There is none. Beside it all the same, where the least of the others is under it.
    let inside = |r: Rect| {
        let most = (pane.max - size).max(pane.min);
        Rect::from_min_size(r.min.clamp(pane.min, most), size)
    };
    let places = [first]
        .into_iter()
        .chain(more.into_iter().take(2))
        .flat_map(|spot| beside(spot.at, spot.way, size).map(|rect| (spot, inside(rect), false)));
    let rings = RINGS.into_iter().take(3);
    let farther =
        rings.flat_map(|ring| around(first.at, size, ring).map(|r| (first, inside(r), true)));
    let hidden = |(spot, rect, far): (Spot, Rect, bool)| (labels.hides(rect), spot, rect, far);
    let best = places.chain(farther).map(hidden).min_by(|a, b| a.0.total_cmp(&b.0));
    let (_, spot, rect, far) = best.expect("a label has places");
    Placed { rect, spot, far }
}

/// Where the label of a mark can be: around it, first where the path does not go.
fn beside(at: Pos2, way: Vec2, size: Vec2) -> [Rect; 8] {
    let step = TAU / 8.0;
    // From the top on, clockwise: of two that are as good it is the upper one, and the right one.
    let mut to = [0, 1, 7, 2, 6, 3, 5, 4].map(|i| Vec2::angled(i as f32 * step - step * 2.0));
    let along = |to: &Vec2| (to.dot(way).abs() * 100.0).round() as i32;
    to.sort_by_key(along);
    to.map(|to| off(at, to, AWAY, size))
}

/// The places whose nearest side is `ring` away from `at`.
fn around(at: Pos2, size: Vec2, ring: f32) -> impl Iterator<Item = Rect> {
    let step = TAU / WAYS as f32;
    // From the top on, and to both sides of that: a label is looked for above what it is of.
    let ways = (0..WAYS).map(|i| if i % 2 == 0 { i / 2 } else { WAYS - i.div_ceil(2) });
    ways.map(move |i| off(at, Vec2::angled(i as f32 * step - TAU / 4.0), ring, size))
}

/// The one that way, whose nearest side is so far away and not its middle.
fn off(at: Pos2, to: Vec2, away: f32, size: Vec2) -> Rect {
    let middle = at + to * away + to * size / 2.0;
    Rect::from_min_size((middle - size / 2.0).round(), size)
}

/// The nearest free place on all of `pane`.
fn nearest(pane: Rect, at: Pos2, size: Vec2, free: impl Fn(Rect) -> bool) -> Option<Rect> {
    let step = pos2((size.x / 3.0).max(6.0), (size.y / 2.0).max(6.0));
    let room = pane.size() - size;
    if room.min_elem() < 0.0 {
        return None;
    }
    let (columns, rows) = ((room.x / step.x) as usize, (room.y / step.y) as usize);
    let mut best: Option<(f32, Rect)> = None;
    for row in 0..=rows {
        for column in 0..=columns {
            let min = pane.min + Vec2::new(column as f32 * step.x, row as f32 * step.y);
            let rect = Rect::from_min_size(min.ceil(), size);
            let far = rect.distance_sq_to_pos(at);
            if best.is_none_or(|(best, _)| far < best) && free(rect) {
                best = Some((far, rect));
            }
        }
    }
    best.map(|(_, rect)| rect)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANE: Rect = Rect { min: Pos2::new(20.0, 10.0), max: Pos2::new(820.0, 610.0) };
    const SIZE: Vec2 = Vec2::new(70.0, 19.0);

    fn spot(x: f32, y: f32) -> Spot {
        Spot { at: pos2(x, y), way: Vec2::RIGHT, time: f64::from(x) }
    }

    /// A label with what else it can be beside.
    type With = (Wanted, Vec<Spot>);

    fn wanted(spots: Vec<Spot>, long: f32) -> With {
        (Wanted { size: SIZE, spot: spots[0], long, was: None }, spots[1..].to_vec())
    }

    fn put(pane: Rect, all: &[With], marks: &[Rect], fixed: usize) -> Vec<Placed> {
        let wanted: Vec<Wanted> = all.iter().map(|(wanted, _)| wanted.clone()).collect();
        place(pane, &wanted, (marks, fixed), |i| all[i].1.clone())
    }

    fn apart(placed: &[Placed]) {
        for (i, a) in placed.iter().enumerate() {
            assert!(PANE.contains_rect(a.rect), "{i}: {:?} is out of the map", a.rect);
            for (k, b) in placed.iter().enumerate().skip(i + 1) {
                assert!(!a.rect.intersects(b.rect), "{i} is on {k}: {:?}, {:?}", a.rect, b.rect);
            }
        }
    }

    #[test]
    fn a_label_is_beside_the_path_and_not_on_it() {
        let (at, size) = (Pos2::new(100.0, 100.0), Vec2::new(60.0, 18.0));
        for way in [Vec2::RIGHT, Vec2::DOWN, Vec2::new(0.6, 0.8), Vec2::new(0.6, -0.8)] {
            let first = beside(at, way, size)[0];
            for k in -200..=200 {
                assert!(!first.contains(at + way * k as f32), "{way:?}: {first:?}");
            }
        }
        // Above a path that goes to the right, and at the right of one that goes down.
        assert!(beside(at, Vec2::RIGHT, size)[0].bottom() < at.y);
        assert!(beside(at, Vec2::DOWN, size)[0].left() > at.x);
    }

    #[test]
    fn intervals_that_are_inside_of_one_another_have_a_label_each() {
        // All with the same middle, as nested ones have.
        let one = |long: f32| wanted(vec![spot(400.0, 300.0)], long);
        for n in [2, 9, 30, 120] {
            let all: Vec<With> = (0..n).map(|i| one(i as f32 * 10.0)).collect();
            let placed = put(PANE, &all, &[], 0);
            assert_eq!(placed.len(), n);
            apart(&placed);
            // The shortest is the nearest to what it is of.
            assert!(!placed[0].far && placed[0].rect.distance_to_pos(all[0].0.spot.at) < 16.0);
        }
    }

    #[test]
    fn what_is_long_makes_way_for_what_is_short() {
        let long: Vec<Spot> = [400.0, 300.0, 500.0].map(|x| spot(x, 300.0)).to_vec();
        let short = wanted(vec![spot(400.0, 300.0)], 5.0);
        // Whichever is first in the list.
        for (i, all) in [[wanted(long.clone(), 300.0), short.clone()], [short, wanted(long, 300.0)]]
            .iter()
            .enumerate()
        {
            let placed = put(PANE, all, &[], 0);
            let short = &placed[1 - i];
            assert!((short.rect.center().x - 400.0).abs() < 1.0 && short.rect.bottom() < 300.0);
            assert!(!placed[i].far);
            apart(&placed);
        }
    }

    #[test]
    fn a_label_is_on_no_mark_while_there_is_room() {
        let mark = |x: f32| Rect::from_center_size(pos2(x, 300.0), Vec2::splat(11.0));
        let marks: Vec<Rect> = (0..60).map(|i| mark(110.0 + i as f32 * 10.0)).collect();
        let all: Vec<With> =
            marks.iter().map(|r| wanted(vec![spot(r.center().x, 300.0)], 0.0)).collect();
        let placed = put(PANE, &all, &marks, 0);
        apart(&placed);
        assert!(placed.iter().all(|p| !marks.iter().any(|mark| mark.intersects(p.rect))));
    }

    #[test]
    fn a_label_is_not_on_what_else_there_is_to_read_even_where_its_mark_is_under_that() {
        let rose = Rect::from_center_size(pos2(400.0, 300.0), Vec2::splat(84.0));
        // One that has nowhere else to be beside, and one that has.
        let under = wanted(vec![spot(400.0, 300.0)], 0.0);
        let along = wanted(vec![spot(400.0, 300.0), spot(500.0, 300.0)], 90.0);
        let placed = put(PANE, &[under, along], &[rose], 1);
        assert!(placed.iter().all(|p| !p.rect.intersects(rose)), "{placed:?}");
        assert!(placed[0].far && !placed[1].far);
    }

    #[test]
    fn a_label_stays_where_it_was_while_that_is_free() {
        let mut all: Vec<With> =
            (0..12).map(|i| wanted(vec![spot(400.0 + i as f32, 300.0)], i as f32)).collect();
        let before = put(PANE, &all, &[], 0);
        for ((w, _), was) in all.iter_mut().zip(&before) {
            // The map was moved by so much, and what was the best place of them is another.
            let by = Vec2::new(-60.0, 40.0);
            let there = Spot { at: was.spot.at + by, ..was.spot };
            w.was = Some((there, was.kept()));
            w.spot = Spot { at: there.at + Vec2::new(3.0, 0.0), ..there };
        }
        let after = put(PANE, &all, &[], 0);
        apart(&after);
        for (a, b) in before.iter().zip(&after).filter(|(a, _)| !a.far) {
            let moved = b.rect.min - a.rect.min;
            assert!((moved - Vec2::new(-60.0, 40.0)).length() < 1.0, "{moved:?}");
        }
    }

    #[test]
    fn with_no_room_for_all_of_them_they_are_there_all_the_same() {
        let start = std::time::Instant::now();
        let at = |i: i32| spot(30.0 + ((i * 37) % 780) as f32, 20.0 + ((i * 91) % 580) as f32);
        let all: Vec<With> = (0..4000).map(|i| wanted(vec![at(i)], 0.0)).collect();
        let placed = put(PANE, &all, &[], 0);
        assert_eq!(placed.len(), all.len());
        assert!(placed.iter().all(|p| PANE.contains_rect(p.rect)));
        assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
        // On a map that is smaller than the label, too.
        let small = Rect::from_min_size(Pos2::ZERO, Vec2::splat(12.0));
        assert_eq!(put(small, &[wanted(vec![spot(5.0, 5.0)], 0.0)], &[], 0).len(), 1);
    }
}
