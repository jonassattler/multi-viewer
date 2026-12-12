//! Deciding which column is time when a file does not say (Parquet, a CSV-like table, an
//! MDF group without master). Shared by all readers so they flag ambiguity the same way.

use crate::dataset::Confidence;

/// How strongly a column name suggests time: 0 not at all, 1 contains a time word,
/// 2 is exactly one of the usual names.
pub fn name_score(name: &str) -> u8 {
    let lower = name.trim().to_lowercase();
    // Drop a unit suffix: "time [s]", "Time(s)", "t_s".
    let base = lower
        .split(['[', '('])
        .next()
        .unwrap_or("")
        .trim()
        .trim_end_matches("_s")
        .trim_end_matches("_sec")
        .trim_end_matches("_ms")
        .trim_end_matches("_us")
        .trim_end_matches("_ns")
        .trim();
    const STRONG: &[&str] = &[
        "time",
        "t",
        "timestamp",
        "timestamps",
        "time_stamp",
        "zeit",
        "datetime",
        "date_time",
        "times",
        "ts",
        "sec",
        "seconds",
        "abs_time",
        "abstime",
        "rel_time",
        "reltime",
        "elapsed",
        "elapsed_time",
        "time_rel",
        "time_abs",
        "systime",
        "sample_time",
        "utc",
        "epoch",
        "x_time",
    ];
    if STRONG.contains(&base) {
        return 2;
    }
    let words: Vec<&str> =
        base.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    if words.iter().any(|w| matches!(*w, "time" | "zeit" | "timestamp" | "datetime")) {
        return 1;
    }
    0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Monotonic {
    /// Every value greater than the one before.
    Strict,
    /// Never decreasing, with repeats.
    NonDecreasing,
    No,
}

pub fn monotonic(values: &[f64]) -> Monotonic {
    let mut strict = true;
    for w in values.windows(2) {
        if w[1].partial_cmp(&w[0]).is_none_or(|o| o.is_lt()) {
            // Also catches NaN.
            return Monotonic::No;
        }
        if w[1] == w[0] {
            strict = false;
        }
    }
    if values.iter().any(|v| !v.is_finite()) {
        return Monotonic::No;
    }
    if strict {
        Monotonic::Strict
    } else {
        Monotonic::NonDecreasing
    }
}

/// If `values` are evenly spaced (to a relative tolerance), their start and step. Lets an
/// explicit time vector be drawn as an index axis, which costs plotcore nothing.
pub fn uniform_step(values: &[f64]) -> Option<(f64, f64)> {
    if values.len() < 2 {
        return None;
    }
    let n = values.len();
    let start = values[0];
    let step = (values[n - 1] - start) / (n - 1) as f64;
    if step.is_nan() || step <= 0.0 || !step.is_finite() {
        return None;
    }
    let tol = step * 1e-6 + start.abs().max(values[n - 1].abs()) * 1e-12;
    for (i, &v) in values.iter().enumerate() {
        if (v - (start + step * i as f64)).abs() > tol {
            return None;
        }
    }
    Some((start, step))
}

/// A candidate column for time: its name, whether its type is a timestamp, and (when
/// already known) a sample of its values.
pub struct Candidate<'a> {
    pub name: &'a str,
    pub is_timestamp_type: bool,
    pub is_numeric: bool,
}

/// Pick the column most likely to be time. Returns its index and how sure the pick is;
/// None when nothing qualifies (the caller then uses the sample index, `Unknown`).
///
/// The values are not looked at here -- a reader that can afford it should confirm a
/// `Guessed` pick with [`monotonic`] and drop it if it fails.
pub fn pick(candidates: &[Candidate<'_>]) -> Option<(usize, Confidence)> {
    if let Some(i) = candidates.iter().position(|c| c.is_timestamp_type) {
        return Some((i, Confidence::Certain));
    }
    let mut best: Option<(usize, u8)> = None;
    for (i, c) in candidates.iter().enumerate() {
        if !c.is_numeric {
            continue;
        }
        let score = name_score(c.name);
        if score > 0 && best.is_none_or(|(_, b)| score > b) {
            best = Some((i, score));
        }
    }
    best.map(|(i, _)| (i, Confidence::Guessed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for n in ["time", "Time", "TIME [s]", "t", "timestamp", "Zeit", "time_s", "t (s)", "ts"] {
            assert_eq!(name_score(n), 2, "{n}");
        }
        for n in ["engine_time", "Time of day", "gps time"] {
            assert_eq!(name_score(n), 1, "{n}");
        }
        for n in ["speed", "temperature", "times_square_rpm", "tick", "x", "timer_count"] {
            assert_eq!(name_score(n), 0, "{n}");
        }
    }

    #[test]
    fn monotonicity() {
        assert_eq!(monotonic(&[0.0, 1.0, 2.0]), Monotonic::Strict);
        assert_eq!(monotonic(&[0.0, 1.0, 1.0]), Monotonic::NonDecreasing);
        assert_eq!(monotonic(&[0.0, 2.0, 1.0]), Monotonic::No);
        assert_eq!(monotonic(&[0.0, f64::NAN]), Monotonic::No);
        assert_eq!(monotonic(&[f64::INFINITY]), Monotonic::No);
        assert_eq!(monotonic(&[]), Monotonic::Strict);
    }

    #[test]
    fn uniformity() {
        let v: Vec<f64> = (0..1000).map(|i| 5.0 + i as f64 * 0.001).collect();
        let (s, d) = uniform_step(&v).unwrap();
        assert!((s - 5.0).abs() < 1e-12 && (d - 0.001).abs() < 1e-12);
        let mut w = v.clone();
        w[500] += 0.0005;
        assert!(uniform_step(&w).is_none());
        assert!(uniform_step(&[1.0]).is_none());
        assert!(uniform_step(&[1.0, 1.0]).is_none());
        // Float rounding in a long, large-offset time stays uniform.
        let big: Vec<f64> = (0..100_000).map(|i| 1.7e9 + i as f64 * 0.01).collect();
        assert!(uniform_step(&big).is_some());
    }

    #[test]
    fn picking() {
        let c = |name, ts, num| Candidate { name, is_timestamp_type: ts, is_numeric: num };
        assert_eq!(
            pick(&[c("a", false, true), c("ts", true, false)]),
            Some((1, Confidence::Certain))
        );
        assert_eq!(
            pick(&[c("engine_time", false, true), c("time", false, true)]),
            Some((1, Confidence::Guessed))
        );
        assert_eq!(pick(&[c("time", false, false), c("speed", false, true)]), None);
    }
}
