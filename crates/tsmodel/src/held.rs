//! Positions that are written down more often than they are known. A receiver says once a second
//! where it is, and a logger writes that into every one of a thousand rows a second: the same place
//! a thousand times, and then another. Nothing jumped there. It was on its way all the time, and
//! only the first of those rows is a measurement. All that happened within that second would be at
//! one place, where most of it did not happen: it is put on the straight line to the next place, by
//! when it was. That is not quite the way it took, but nothing on it is farther off than the way
//! itself is from that line.
//!
//! What stands still has the same position for long too, and is to stay where it stood. So has what
//! the receiver lost, in a tunnel, while it went on. The next position tells one from the other: what
//! stood is still about there when it is measured again, and what did not is much farther away than
//! it gets from one measurement to the next.

/// A value that is held for so many times as long as is usual was measured more than once, or was
/// not when it should have been.
const LONGER: f64 = 1.5;
/// It was not, and went on in the meantime, if it is so many times as far away after that as it got
/// from one measurement to the next right before it or after it.
const FARTHER: f64 = 1.5;
/// Of fewer changes nobody can say what is usual.
const FEW: usize = 3;

/// Samples of the same value one after the other: from the first to before the end, and whether
/// there is another value right after them.
struct Run {
    first: usize,
    end: usize,
    changes: bool,
}

/// Those there are of `values`. What is not a number is in none of them.
fn runs(values: &[f64]) -> impl Iterator<Item = Run> + '_ {
    let mut at = 0;
    std::iter::from_fn(move || {
        at += values[at..].iter().position(|v| v.is_finite())?;
        let first = at;
        at += values[first..].iter().position(|v| *v != values[first]).unwrap_or(values.len() - at);
        Some(Run { first, end: at, changes: values.get(at).is_some_and(|v| v.is_finite()) })
    })
}

/// How long it is from one measurement to the next, as it usually is, and how many samples that are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Usual {
    pub time: f64,
    pub samples: usize,
}

impl Usual {
    /// What `values` have by themselves. None if they hardly ever change, or if their times are out
    /// of order.
    fn of(time: &[f64], values: &[f64]) -> Option<Usual> {
        if time.len() != values.len() || !time.is_sorted() {
            return None;
        }
        let mut held: Vec<(usize, f64)> = runs(values)
            .filter(|run| run.changes)
            .map(|run| (run.end - run.first, time[run.end] - time[run.first]))
            .collect();
        if held.len() < FEW {
            return None;
        }
        let middle = held.len() / 2;
        let samples = held.select_nth_unstable_by_key(middle, |(samples, _)| *samples).1 .0;
        let long = held.select_nth_unstable_by(middle, |a, b| a.1.total_cmp(&b.1)).1 .1;
        (long > 0.0).then_some(Usual { time: long, samples })
    }

    /// Whether what is held from one time to another, over so many samples, is so for no longer than
    /// it takes until the next measurement. One sample more may be there by when the two happen to
    /// be taken.
    fn is(&self, long: f64, samples: usize) -> bool {
        long <= LONGER * self.time || samples <= self.samples + 1
    }
}

/// Have a position go on evenly from one measurement to the next where it was held in between.
/// `values` are its coordinates, one or both of them, at the same times; both are of one receiver,
/// even if they are not new in the same samples. `kept` is told of those samples that say all of it:
/// between two of them there is nothing but the way from one to the other.
///
/// How often it is measured. None, and nothing is done, if nobody can tell; all are kept then.
pub fn release(time: &[f64], values: &mut [&mut [f64]], kept: &mut [bool]) -> Option<Usual> {
    // One of the two may hardly ever change.
    let usual = values.iter().filter_map(|v| Usual::of(time, v));
    let Some(usual) = usual.min_by(|a, b| a.time.total_cmp(&b.time)) else {
        kept.fill(true);
        return None;
    };
    // Where each held value was last measured, all found before any of them is another.
    let left: Vec<Vec<(usize, usize)>> = {
        let values: Vec<&[f64]> = values.iter().map(|v| &**v).collect();
        let long = |run: &Run| !usual.is(time[run.end] - time[run.first], run.end - run.first);
        let of = |v: &[f64]| {
            let long = runs(v).filter(|run| run.changes && long(run));
            long.map(|run| (run.first, last_there(time, &values, usual.time, &run))).collect()
        };
        values.iter().map(|v| of(v)).collect()
    };
    for (values, left) in values.iter_mut().zip(left) {
        spread(time, values, left, kept);
    }
    Some(usual)
}

/// The last sample of a value held for longer than usual that it is known to have been there at: the
/// first, if it went on right after that and only nobody measured it.
fn last_there(time: &[f64], values: &[&[f64]], usual: f64, run: &Run) -> usize {
    let there = time[run.end];
    // Where it was said to be at a time, half way between two measurements: by then both of the
    // coordinates are new, if they are not at the same time.
    let at = |t: f64| time.partition_point(|&s| s <= t).checked_sub(1);
    let far = |from: f64, to: f64| {
        let (Some(a), Some(b)) = (at(from), at(to)) else { return f64::NAN };
        values.iter().map(|v| (v[b] - v[a]).powi(2)).sum::<f64>().sqrt()
    };
    let half = usual / 2.0;
    let since = time[run.first];
    let jump = far(since + half, there + half);
    // `max` leaves out what is not known.
    let step = far(since - half, since + half).max(far(there + half, there + usual + half));
    // The other coordinate was measured in the meantime: so was this one, and was the same.
    let new = far(since + half, there - half) > 0.0;
    if !new && jump > FARTHER * step {
        return run.first;
    }
    let before = time[run.first..run.end].partition_point(|t| *t <= there - usual);
    run.first + before.saturating_sub(1)
}

/// Have each value that is held go to the next one evenly: from where it is first, or, of those that
/// `left` has, from another sample on.
fn spread(time: &[f64], values: &mut [f64], left: Vec<(usize, usize)>, kept: &mut [bool]) {
    let mut left = left.into_iter().peekable();
    let mut at = 0;
    while let Some(first) = values[at..].iter().position(|v| v.is_finite()).map(|n| at + n) {
        kept[at..first].fill(true);
        let from = values[first];
        let end =
            values[first..].iter().position(|v| *v != from).map_or(values.len(), |n| first + n);
        at = end;
        kept[first] = true;
        let Some(to) = values.get(end).copied().filter(|v| v.is_finite()) else {
            // Nobody knows what came after the last of them.
            kept[end - 1] = true;
            continue;
        };
        let left = left.next_if(|(of, _)| *of == first).map_or(first, |(_, left)| left);
        kept[left] = true;
        let (since, there) = (time[left], time[end]);
        if there > since {
            for i in left + 1..end {
                values[i] = from + (to - from) * ((time[i] - since) / (there - since));
            }
        }
    }
    kept[at..].fill(true);
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAN: f64 = f64::NAN;

    /// What is made of values at 0, 1, 2, …, and which of them are kept.
    fn of(values: &[f64]) -> (Vec<f64>, Vec<usize>) {
        let ([out], kept) = both([values]);
        (out, kept)
    }

    fn both<const N: usize>(values: [&[f64]; N]) -> ([Vec<f64>; N], Vec<usize>) {
        let n = values[0].len();
        let time: Vec<f64> = (0..n).map(|i| i as f64).collect();
        let (mut out, mut kept) = (values.map(<[f64]>::to_vec), vec![false; n]);
        let mut those: Vec<&mut [f64]> = out.iter_mut().map(|v| &mut v[..]).collect();
        release(&time, &mut those, &mut kept).expect("it is known how often it is new");
        (out, (0..n).filter(|&i| kept[i]).collect())
    }

    #[test]
    fn what_is_held_is_on_its_way_from_one_measurement_to_the_next() {
        let (values, kept) = of(&[0., 0., 4., 4., 8., 8., 6., 6.]);
        assert_eq!(values, [0., 2., 4., 6., 8., 7., 6., 6.]);
        assert_eq!(kept, [0, 2, 4, 6, 7]);
    }

    #[test]
    fn what_stood_did_so_until_it_was_last_measured_there() {
        // New every second sample; from the third to the ninth it is at 4, and goes on slowly.
        let (values, kept) = of(&[0., 0., 4., 4., 4., 4., 4., 4., 6., 6., 10., 10., 14.]);
        assert_eq!(values, [0., 2., 4., 4., 4., 4., 4., 5., 6., 8., 10., 12., 14.]);
        assert_eq!(kept, [0, 2, 6, 8, 10, 12]);
    }

    #[test]
    fn what_was_lost_for_a_while_went_on_in_the_meantime() {
        // Four with every second sample. Of the next three measurements there is none, and then it
        // is where it would be if it had gone on.
        let (values, kept) = of(&[0., 0., 4., 4., 8., 8., 8., 8., 8., 8., 20., 20., 24., 24., 28.]);
        let even: Vec<f64> = (0..15).map(|i| f64::from(i) * 2.0).collect();
        assert_eq!(values, even);
        assert_eq!(kept, [0, 2, 4, 10, 12, 14]);
        // So it is where every sample is new, but for some that are not.
        let (values, _) = of(&[0., 1., 2., 3., 3., 3., 3., 7., 8., 9.]);
        assert_eq!(values, [0., 1., 2., 3., 4., 5., 6., 7., 8., 9.]);
        let (values, _) = of(&[0., 1., 2., 3., 3., 3., 3., 4., 5., 6.]);
        assert_eq!(values, [0., 1., 2., 3., 3., 3., 3., 4., 5., 6.]);
    }

    #[test]
    fn both_coordinates_stand_or_go_on_together() {
        // It goes up the whole time, and to the right as slowly as it does: by itself that one would
        // have stood while it was lost, and the way would have a corner in it.
        let x = [0., 0., 1., 1., 2., 2., 2., 2., 2., 2., 3., 3., 4., 4., 5.];
        let y = [0., 0., 4., 4., 8., 8., 8., 8., 8., 8., 20., 20., 24., 24., 28.];
        let ([x, y], _) = both([&x, &y]);
        assert_eq!(
            x[4..=10],
            [2., 2. + 1. / 6., 2. + 2. / 6., 2.5, 2. + 4. / 6., 2. + 5. / 6., 3.]
        );
        assert_eq!(y[4..=10], [8., 10., 12., 14., 16., 18., 20.]);
        // Where only the other is new, this one was measured to be the same.
        let x = [0., 0., 4., 4., 8., 8., 8., 8., 8., 8., 20., 20., 24., 24., 28.];
        let y = [0., 0., 4., 4., 8., 8., 12., 12., 16., 16., 20., 20., 24., 24., 28.];
        let ([x, _], _) = both([&x, &y]);
        assert_eq!(x[4..=10], [8., 8., 8., 8., 8., 14., 20.]);
    }

    #[test]
    fn one_coordinate_may_be_new_a_little_after_the_other() {
        // Four samples to a measurement, the second one a sample late, and three are missing.
        let at = |i: usize| match i / 4 {
            3..=5 => 2.0,
            n => n as f64,
        };
        let x: Vec<f64> = (0..40).map(at).collect();
        let y: Vec<f64> = (0..40).map(|i: usize| at(i.saturating_sub(1))).collect();
        let ([x, y], _) = both([&x, &y]);
        // Of the first nobody can say that it was late.
        for i in 5..36 {
            assert!((x[i] - i as f64 / 4.0).abs() < 1e-9, "{i}: {}", x[i]);
            assert!((y[i] - (i as f64 - 1.0) / 4.0).abs() < 0.2, "{i}: {}", y[i]);
        }
    }

    #[test]
    fn rows_that_are_hardly_more_often_than_it_is_new_have_no_standstills() {
        // Five samples to four measurements: of every fifth nobody could tell which it is.
        let values: Vec<f64> = (0..40).map(|i| f64::from(i * 4 / 5)).collect();
        let (values, _) = of(&values);
        assert!(values.windows(2).all(|w| w[1] > w[0]), "{values:?}");
        assert!(values.iter().enumerate().all(|(i, v)| (v - i as f64 * 0.8).abs() < 1.0));
    }

    #[test]
    fn what_is_new_with_every_sample_stays_as_it_is_and_so_does_what_hardly_changes() {
        let time: Vec<f64> = (0..12).map(f64::from).collect();
        let of = |time: &[f64], values: [f64; 12]| {
            let (mut out, mut kept) = (values, [false; 12]);
            let usual = release(time, &mut [&mut out], &mut kept);
            (usual, out == values, kept.iter().filter(|k| **k).count())
        };
        let every = Some(Usual { time: 1.0, samples: 1 });
        assert_eq!(
            of(&time, [0., 1., 2., 3., 4., 5., 6., 7., 8., 9., 10., 11.]),
            (every, true, 12)
        );
        // It stood there: where it did is said by the first and the last of those.
        assert_eq!(of(&time, [0., 1., 2., 3., 3., 3., 3., 3., 3., 4., 5., 6.]), (every, true, 8));
        // It never moved, or only once: that says nothing.
        assert_eq!(of(&time, [5.; 12]), (None, true, 12));
        assert_eq!(of(&time, [1., 1., 1., 1., 1., 1., 2., 2., 2., 2., 2., 2.]), (None, true, 12));
        // Neither do times that are out of order, or none.
        let held = [0., 0., 0., 1., 1., 1., 2., 2., 2., 3., 3., 3.];
        let mut odd = time.clone();
        odd.swap(3, 4);
        assert_eq!(of(&odd, held), (None, true, 12));
        odd[3] = NAN;
        assert_eq!(of(&odd, held), (None, true, 12));
        assert_eq!(of(&time, held).0, Some(Usual { time: 3.0, samples: 3 }));
        assert_eq!(release(&[], &mut [&mut []], &mut []), None);
    }

    #[test]
    fn nothing_is_made_up_where_nobody_knows() {
        let (values, kept) = of(&[0., 0., 2., 2., 4., 4., NAN, NAN, 9., 9., 7., 7.]);
        assert_eq!(values[..6], [0., 1., 2., 3., 4., 4.]);
        assert!(values[6].is_nan() && values[7].is_nan());
        assert_eq!(values[8..], [9., 8., 7., 7.]);
        assert_eq!(kept, [0, 2, 4, 5, 6, 7, 8, 10, 11]);
    }

    #[test]
    fn samples_need_not_be_as_far_from_one_another() {
        // New every 10 s, in rows of whatever else there was.
        let time = [0., 1., 7., 10., 12., 20., 21., 22., 29., 30., 38., 40.];
        let mut values = [0., 0., 0., 10., 10., 20., 20., 20., 20., 30., 30., 40.];
        let mut kept = [false; 12];
        let usual = release(&time, &mut [&mut values], &mut kept);
        assert_eq!(usual.map(|usual| usual.time), Some(10.0));
        assert_eq!(values, time);
        assert_eq!(kept.iter().filter(|k| **k).count(), 5);
    }
}
