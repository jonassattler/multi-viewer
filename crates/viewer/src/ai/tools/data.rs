//! What the tools reckon of samples, all of it on another thread than the UI's.

use std::sync::Arc;

use serde_json::{json, Map, Value};
use tsmodel::{DatasetHandle, F64s, SeriesId, TimeData, Track, ValueTable};

use super::{time, value};
use crate::geo::{Kind, Where};
use crate::text::quoted;

/// The samples of a series and their times.
pub struct Samples {
    pub y: F64s,
    pub x: TimeData,
}

impl Samples {
    pub fn read(handle: &DatasetHandle, id: SeriesId) -> Result<Samples, String> {
        let values = handle.series(id).map_err(quoted)?;
        let y = F64s::of(&values);
        let y = y.ok_or_else(|| format!("Its values are {}, and no numbers", values.dtype()))?;
        Ok(Samples { y, x: handle.time_of(id).map_err(quoted)? })
    }

    pub fn len(&self) -> usize {
        match &self.x {
            TimeData::Uniform { .. } => self.y.len(),
            TimeData::Explicit(x) => x.len().min(self.y.len()),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn x(&self, i: usize) -> f64 {
        match &self.x {
            TimeData::Uniform { start, step, .. } => start + step * i as f64,
            TimeData::Explicit(x) => x[i],
        }
    }

    fn in_order(&self) -> bool {
        match &self.x {
            TimeData::Uniform { step, .. } => *step > 0.0,
            TimeData::Explicit(x) => x.windows(2).all(|w| w[0] <= w[1]),
        }
    }

    /// Those between two times.
    pub fn within(&self, from: Option<f64>, to: Option<f64>) -> Vec<usize> {
        let n = self.len();
        if from.is_none() && to.is_none() {
            return (0..n).collect();
        }
        let (from, to) = (from.unwrap_or(f64::NEG_INFINITY), to.unwrap_or(f64::INFINITY));
        if self.in_order() {
            let first = first_where(n, |i| self.x(i) >= from);
            let end = first_where(n, |i| self.x(i) > to);
            return (first..end.max(first)).collect();
        }
        (0..n).filter(|&i| (from..=to).contains(&self.x(i))).collect()
    }

    /// The samples with the lowest and the highest value between two times, for each of `stretches`.
    /// Of none where the times are not in order, as each would have to be looked for among all.
    pub fn ends_of(&self, stretches: &[(f64, f64)]) -> Vec<Option<(usize, usize)>> {
        if stretches.is_empty() || !self.in_order() {
            return vec![None; stretches.len()];
        }
        // That many stretches, each as long as the whole, are not worth to be waited for.
        let mut left = 200_000_000_usize;
        let ends = |&(from, to): &(f64, f64)| {
            let first = first_where(self.len(), |i| self.x(i) >= from);
            let end = first_where(self.len(), |i| self.x(i) > to).max(first);
            left = left.checked_sub(end - first)?;
            let valid = || (first..end).filter(|&i| self.y[i].is_finite());
            let by = |a: &usize, b: &usize| self.y[*a].total_cmp(&self.y[*b]);
            // Of several that are as large, the first.
            Some((valid().min_by(by)?, valid().rev().max_by(by)?))
        };
        stretches.iter().map(ends).collect()
    }

    /// The sample whose time is nearest to one, of those that have a value.
    pub fn nearest(&self, t: f64) -> Option<usize> {
        let near = |a: &usize, b: &usize| (self.x(*a) - t).abs().total_cmp(&(self.x(*b) - t).abs());
        let has = |i: &usize| self.y[*i].is_finite() && self.x(*i).is_finite();
        if !self.in_order() {
            return (0..self.len()).filter(has).min_by(near);
        }
        let at = first_where(self.len(), |i| self.x(i) >= t);
        let before = (0..at).rev().find(has);
        let after = (at..self.len()).find(has);
        before.into_iter().chain(after).min_by(near)
    }
}

/// The first of `n` for which something is so that is so for all after it.
fn first_where(n: usize, is: impl Fn(usize) -> bool) -> usize {
    let (mut lo, mut hi) = (0, n);
    while lo < hi {
        let middle = lo + (hi - lo) / 2;
        if is(middle) {
            hi = middle;
        } else {
            lo = middle + 1;
        }
    }
    lo
}

/// So many values are sorted for the percentiles; of more, only every so many.
const SORTED_MOST: usize = 4_000_000;

/// The key figures of some samples.
pub fn statistics(s: &Samples, which: &[usize]) -> Value {
    let valid = || which.iter().copied().filter(|&i| s.y[i].is_finite());
    let count = valid().count();
    let mut out = Map::new();
    let mut put = |name: &str, v: Value| out.insert(name.to_owned(), v);
    put("samples", json!(which.len()));
    if count < which.len() {
        put("samples_without_value", json!(which.len() - count));
    }
    if let (Some(&first), Some(&last)) = (which.first(), which.last()) {
        put("from", time(s.x(first)));
        put("to", time(s.x(last)));
    }
    if count == 0 {
        return Value::Object(out);
    }
    let by = |a: &usize, b: &usize| s.y[*a].total_cmp(&s.y[*b]);
    // Of several that are as large, the first.
    let least = valid().min_by(by).unwrap_or_default();
    let most = valid().rev().max_by(by).unwrap_or_default();
    let mean = valid().map(|i| s.y[i]).sum::<f64>() / count as f64;
    let spread = valid().map(|i| (s.y[i] - mean).powi(2)).sum::<f64>() / count as f64;
    let square = valid().map(|i| s.y[i].powi(2)).sum::<f64>() / count as f64;
    put("min", value(s.y[least]));
    put("min_at", time(s.x(least)));
    put("max", value(s.y[most]));
    put("max_at", time(s.x(most)));
    put("mean", value(mean));
    put("std", value(spread.sqrt()));
    put("rms", value(square.sqrt()));
    let every = count.div_ceil(SORTED_MOST).max(1);
    let mut sorted: Vec<f64> = valid().step_by(every).map(|i| s.y[i]).collect();
    sorted.sort_unstable_by(f64::total_cmp);
    let share = |p: f64| sorted[((sorted.len() - 1) as f64 * p).round() as usize];
    let shares = [("p1", 0.01), ("p5", 0.05), ("p25", 0.25), ("median", 0.5)];
    for (name, p) in shares.into_iter().chain([("p75", 0.75), ("p95", 0.95), ("p99", 0.99)]) {
        put(name, value(share(p)));
    }
    if let (Some(first), Some(last)) = (valid().next(), valid().next_back()) {
        put("first", value(s.y[first]));
        put("last", value(s.y[last]));
    }
    sorted.dedup();
    if every == 1 && sorted.len() <= 12 {
        put("values_there_are", sorted.iter().map(|&v| value(v)).collect());
    }
    sampling(s, which, &mut put);
    Value::Object(out)
}

/// How often it was sampled, and where it was not.
fn sampling(s: &Samples, which: &[usize], put: &mut dyn FnMut(&str, Value) -> Option<Value>) {
    if let TimeData::Uniform { step, .. } = &s.x {
        put("sampled_every", time(*step));
        return;
    }
    let every = which.len().div_ceil(SORTED_MOST).max(1);
    let steps = || which.windows(2).map(|w| (w[0], s.x(w[1]) - s.x(w[0])));
    let mut sorted: Vec<f64> =
        steps().step_by(every).map(|(_, d)| d).filter(|d| d.is_finite()).collect();
    if sorted.is_empty() {
        return;
    }
    sorted.sort_unstable_by(f64::total_cmp);
    let usual = sorted[sorted.len() / 2];
    put("sampled_every", time(usual));
    if usual <= 0.0 {
        return;
    }
    let gaps: Vec<Value> = steps()
        .filter(|(_, d)| *d > 5.0 * usual)
        .take(20)
        .map(|(i, d)| json!([time(s.x(i)), time(s.x(i) + d)]))
        .collect();
    if !gaps.is_empty() {
        put("gaps_longer_than_5_samples", json!(gaps));
    }
}

/// Some samples as rows: each of them where there are no more than `points`, and else the least,
/// the most and the mean of as many as it takes for there to be no more rows than that.
pub fn rows(s: &Samples, which: &[usize], points: usize) -> Map<String, Value> {
    let points = points.max(1);
    let mut out = Map::new();
    if which.len() <= points {
        let row = |&i: &usize| json!([time(s.x(i)), value(s.y[i])]);
        out.insert("columns".into(), json!(["time", "value"]));
        out.insert("rows".into(), which.iter().map(row).collect());
        return out;
    }
    let each = which.len().div_ceil(points);
    let row = |some: &[usize]| {
        let all = || some.iter().map(|&i| s.y[i]).filter(|v| v.is_finite());
        let n = all().count();
        let of = |v: f64| if n == 0 { Value::Null } else { value(v) };
        json!([
            time(s.x(some[0])),
            time(s.x(some[some.len() - 1])),
            of(all().fold(f64::INFINITY, f64::min)),
            of(all().fold(f64::NEG_INFINITY, f64::max)),
            of(all().sum::<f64>() / n.max(1) as f64),
        ])
    };
    out.insert("columns".into(), json!(["from", "to", "min", "max", "mean"]));
    out.insert("samples_in_each_row".into(), json!(each));
    out.insert("rows".into(), which.chunks(each).map(row).collect());
    out
}

/// The texts that the values of a series stand for, as far as there are not too many.
pub fn texts(table: &ValueTable) -> Value {
    let one = |(low, high, text): &(f64, f64, String)| match low == high {
        true => json!([value(*low), text]),
        false => json!([value(*low), value(*high), text]),
    };
    let mut all: Vec<Value> = table.entries.iter().take(100).map(one).collect();
    if table.entries.len() > all.len() {
        all.push(json!(format!("… {} more", table.entries.len() - all.len())));
    }
    json!(all)
}

/// Where a series was recorded, for what happened at some of its times.
pub struct Places {
    track: Arc<Track>,
    kind: Kind,
    metres: bool,
}

impl Places {
    /// Those of a series, or why there are none.
    pub fn of(at: &Where) -> Result<Places, String> {
        Ok(Places { track: at.track()?, kind: at.kind(), metres: at.metres() })
    }

    /// Where it was at a time, and how far it had come from where the recording began.
    pub fn at(&self, t: f64) -> Value {
        let mut out = Map::new();
        if let Some([x, y]) = self.track.at(t) {
            let (x_name, y_name) = match self.kind {
                Kind::LatLon => ("lon", "lat"),
                Kind::Plane => ("x", "y"),
            };
            // A centimetre on the Earth is 1e-7 degrees.
            let place = |v: f64| match self.kind {
                Kind::LatLon => json!((v * 1e7).round() / 1e7),
                Kind::Plane => value(v),
            };
            out.insert(y_name.into(), place(y));
            out.insert(x_name.into(), place(x));
        }
        out.insert(self.far().into(), value(self.track.distance_at(t)));
        Value::Object(out)
    }

    fn far(&self) -> &'static str {
        if self.metres {
            "metres_from_start"
        } else {
            "distance_from_start"
        }
    }

    pub fn time_at(&self, far: f64) -> f64 {
        self.track.time_at(far, tsmodel::Stay::Reached)
    }

    /// The whole way, in short.
    pub fn whole(&self) -> Value {
        let [from, to] = self.track.times();
        json!({
            "from": self.at(from),
            "to": self.at(to),
            "length": value(self.track.length()),
            "length_unit": if self.metres { "m" } else { "unknown" },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(x: Vec<f64>, y: Vec<f64>) -> Samples {
        Samples { y: F64s::from(y), x: TimeData::Explicit(F64s::from(x)) }
    }

    #[test]
    fn statistics_say_when_and_leave_out_what_is_no_number() {
        let s = of(vec![0.0, 1.0, 2.0, 3.0, 20.0, 21.0], vec![1.0, -4.0, f64::NAN, 5.0, 5.0, 1.0]);
        let all = statistics(&s, &s.within(None, None));
        assert_eq!((&all["samples"], &all["samples_without_value"]), (&json!(6), &json!(1)));
        assert_eq!((&all["min"], &all["min_at"]), (&json!(-4), &json!(1)));
        assert_eq!((&all["max"], &all["max_at"]), (&json!(5), &json!(3)), "the first of two");
        assert_eq!(all["mean"], json!(1.6));
        assert_eq!(all["values_there_are"], json!([-4, 1, 5]));
        assert_eq!(all["gaps_longer_than_5_samples"], json!([[3, 20]]));
        let some = statistics(&s, &s.within(Some(19.0), None));
        assert_eq!((&some["samples"], &some["min"]), (&json!(2), &json!(1)));
        let none = statistics(&s, &s.within(Some(5.0), Some(6.0)));
        assert_eq!(none, json!({"samples": 0}));
    }

    #[test]
    fn rows_are_the_samples_or_what_is_between_two_of_them() {
        let s = Samples {
            y: F64s::from((0..10).map(f64::from).collect::<Vec<_>>()),
            x: TimeData::Uniform { start: 1.0, step: 0.5, len: 10 },
        };
        let few = rows(&s, &s.within(Some(1.5), Some(2.0)), 5);
        assert_eq!(few["rows"], json!([[1.5, 1], [2, 2]]));
        let many = rows(&s, &s.within(None, None), 4);
        assert_eq!(many["samples_in_each_row"], json!(3));
        assert_eq!(many["rows"][0], json!([1, 2, 0, 2, 1]));
        assert_eq!(many["rows"].as_array().unwrap().len(), 4);
        assert_eq!(s.nearest(2.2), Some(2));
        assert_eq!(s.nearest(-9.0), Some(0));
    }

    #[test]
    fn the_ends_of_a_stretch_are_those_within_it() {
        let y = vec![9.0, 2.0, f64::NAN, 7.0, 7.0, 1.0];
        let s = of(vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0], y);
        let ends = s.ends_of(&[(1.0, 4.0), (0.0, 9.0), (2.0, 2.0), (6.0, 7.0), (4.0, 1.0)]);
        assert_eq!(ends, [Some((1, 3)), Some((5, 0)), None, None, None]);
    }

    #[test]
    fn times_out_of_order_are_found_as_well() {
        let s = of(vec![5.0, 1.0, 3.0], vec![1.0, 2.0, 3.0]);
        assert_eq!(s.ends_of(&[(1.0, 5.0)]), [None]);
        assert_eq!(s.within(Some(2.0), Some(9.0)), [0, 2]);
        assert_eq!(s.nearest(1.2), Some(1));
    }
}
