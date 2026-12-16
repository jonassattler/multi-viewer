//! Small text helpers for labels.

use std::ops::Range;

/// `text` shortened in the middle to fit `width`, keeping its beginning and its end:
/// `measurement_run_2024…_0003.mf4`. `measure` gives a string's width.
pub fn ellipsize_middle(text: &str, width: f32, measure: impl FnMut(&str) -> f32) -> String {
    ellipsize_marked(text, &[], width, measure).0
}

/// What [`ellipsize_middle`] makes of `text`, and where in it the `marks` are: ranges of its
/// bytes, in order. One that reaches into what was left out takes in the ellipsis.
pub fn ellipsize_marked(
    text: &str,
    marks: &[Range<usize>],
    width: f32,
    mut measure: impl FnMut(&str) -> f32,
) -> (String, Vec<Range<usize>>) {
    if measure(text) <= width {
        return (text.to_owned(), marks.to_vec());
    }
    const DOTS: &str = "…";
    // Where each character begins, and the end.
    let at: Vec<usize> = text.char_indices().map(|(i, _)| i).chain([text.len()]).collect();
    let count = at.len() - 1;
    let gap = |keep: usize| -> Range<usize> {
        // The end usually tells files apart (a counter, an extension): give it the larger half.
        let head = keep / 2;
        at[head]..at[count - (keep - head)]
    };
    let cut = |gap: &Range<usize>| [&text[..gap.start], DOTS, &text[gap.end..]].concat();
    // The most characters that still fit; fewer always fit at least as well.
    let (mut lo, mut hi) = (0usize, count.saturating_sub(1));
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if measure(&cut(&gap(mid))) <= width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let gap = gap(lo);
    let dots = gap.start..gap.start + DOTS.len();
    let mut moved: Vec<Range<usize>> = Vec::with_capacity(marks.len());
    for m in marks {
        let start = match m.start {
            s if s < gap.start => s,
            s if s < gap.end => dots.start,
            s => s - gap.end + dots.end,
        };
        let end = match m.end {
            e if e <= gap.start => e,
            e if e <= gap.end => dots.end,
            e => e - gap.end + dots.end,
        };
        // Two can both reach into the gap: the ellipsis is the first one's.
        let start = moved.last().map_or(start, |last| start.max(last.end));
        if start < end {
            moved.push(start..end);
        }
    }
    (cut(&gap), moved)
}

/// A byte count for people: `12.3 MiB`.
pub fn bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = n as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{n} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// A number short enough for a label, without losing what matters: 0.001, 12.5, 1.25e6.
pub fn number(x: f64) -> String {
    if !x.is_finite() {
        return format!("{x}");
    }
    if x == 0.0 {
        return "0".to_owned();
    }
    let a = x.abs();
    if (1e-3..1e6).contains(&a) {
        let s = format!("{x:.6}");
        let s = s.trim_end_matches('0').trim_end_matches('.');
        s.to_owned()
    } else {
        format!("{x:.4e}")
    }
}

/// A value read off a plot, to six digits: more of them are the noise of a sample kept as a
/// 32-bit float.
pub fn reading(x: f64) -> String {
    let a = x.abs();
    if !(1e-3..1e6).contains(&a) {
        return number(x);
    }
    let decimals = (5 - a.log10().floor() as i32).max(0) as usize;
    trimmed(&format!("{x:.decimals$}")).to_owned()
}

/// A time in seconds as the app writes times: as a clock, `1:02:05.5`, which under a minute is
/// seconds with their unit, `5.25 s`; or, with `only_seconds`, as such seconds however many.
/// plotcore numbers the time axes by the same rule (its `clockText`).
pub fn time(seconds: f64, only_seconds: bool) -> String {
    if only_seconds || !seconds.is_finite() {
        return format!("{} s", number(seconds));
    }
    clock(seconds, 6, true)
}

/// [`time`], to the decimals that tell times `apart` seconds apart from one another; `trim`
/// leaves out those that are zero, for a time that does not change while it is looked at.
pub fn time_about(seconds: f64, only_seconds: bool, apart: f64, trim: bool) -> String {
    let decimals = if apart > 0.0 { (-apart.log10()).ceil().clamp(0.0, 9.0) as usize } else { 9 };
    if !seconds.is_finite() {
        return format!("{seconds}");
    }
    if !only_seconds {
        return clock(seconds, decimals, trim);
    }
    let text = format!("{seconds:.decimals$}");
    let text = if trim { trimmed(&text) } else { &text };
    // Nothing is ever written as minus nothing.
    let nothing = text.starts_with('-') && !text.contains(|c: char| ('1'..='9').contains(&c));
    format!("{} s", if nothing { &text[1..] } else { text })
}

/// Some names in a line, the first `most` of them and how many there are besides.
pub fn list_of(names: &[String], most: usize) -> String {
    let shown = names[..names.len().min(most)].join(", ");
    match names.len().saturating_sub(most) {
        0 => shown,
        more => format!("{shown} +{more}"),
    }
}

/// A note of a reader's with what it has in backticks, as code is quoted, in quotation
/// marks: in Plex a backtick after a letter reads as its accent.
pub fn quoted(text: &str) -> String {
    let mut open = false;
    text.chars()
        .map(|c| match c {
            '`' => {
                open = !open;
                if open {
                    '“'
                } else {
                    '”'
                }
            }
            c => c,
        })
        .collect()
}

/// A decimal without the zeros it ends in, nor the point before them.
fn trimmed(text: &str) -> &str {
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        text
    }
}

/// Seconds as `h:mm:ss` and `decimals` of a second, and as `s` with that unit under a minute.
fn clock(seconds: f64, decimals: usize, trim: bool) -> String {
    // Rounded before it is taken apart: 59.9999999 is a minute, not 60 seconds.
    let scale = 10f64.powi(decimals as i32);
    let parts = (seconds.abs() * scale).round();
    let whole = (parts / scale).floor();
    let (h, m, s) = ((whole / 3600.0).floor(), (whole / 60.0).floor() % 60.0, whole % 60.0);
    let mut text = if seconds < 0.0 && parts > 0.0 { "-".to_owned() } else { String::new() };
    // Two digits of what has something before it; no nought in front of the first.
    match (h > 0.0, m > 0.0) {
        (true, _) => text.push_str(&format!("{h}:{m:02}:{s:02}")),
        (false, true) => text.push_str(&format!("{m}:{s:02}")),
        (false, false) => text.push_str(&s.to_string()),
    }
    if decimals > 0 {
        text.push_str(&format!(".{:0decimals$}", (parts - whole * scale).max(0.0)));
    }
    if trim {
        text.truncate(trimmed(&text).len());
    }
    if h == 0.0 && m == 0.0 {
        text.push_str(" s");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn width(s: &str) -> f32 {
        s.chars().count() as f32
    }

    #[test]
    fn short_names_are_kept() {
        assert_eq!(ellipsize_middle("a.mf4", 10.0, width), "a.mf4");
    }

    #[test]
    fn long_names_keep_both_ends() {
        let s = ellipsize_middle("measurement_run_0003.mf4", 11.0, width);
        assert_eq!(s.chars().count(), 11);
        assert!(s.starts_with("meas"), "{s}");
        assert!(s.ends_with(".mf4"), "{s}");
        assert!(s.contains('…'));
    }

    #[test]
    fn nothing_fits_leaves_the_ellipsis() {
        assert_eq!(ellipsize_middle("abcdef", 0.5, width), "…");
    }

    #[test]
    fn times_are_a_clock_or_seconds() {
        assert_eq!(time(0.0, false), "0 s");
        assert_eq!(time(0.123, false), "0.123 s");
        assert_eq!(time(5.25, false), "5.25 s");
        assert_eq!(time(-0.5, false), "-0.5 s");
        assert_eq!(time(65.0, false), "1:05");
        assert_eq!(time(600.0, false), "10:00");
        assert_eq!(time(3725.5, false), "1:02:05.5");
        assert_eq!(time(3600.0, false), "1:00:00");
        assert_eq!(time(59.999_999_9, false), "1:00");
        assert_eq!(time(-65.5, false), "-1:05.5");
        assert_eq!(time(1.5e6, false), "416:40:00");
        assert_eq!(time(3725.5, true), "3725.5 s");
    }

    #[test]
    fn marks_follow_a_name_cut_in_the_middle() {
        let chars = |s: &str| s.chars().count() as f32;
        let name = "wheel_speed_front_left";
        let (short, marks) = ellipsize_marked(name, &[6..11, 18..22], 30.0, chars);
        assert_eq!((short.as_str(), &marks[..]), (name, &[6..11, 18..22][..]));
        // "whee…_left": the first is in what was left out, the second whole behind it.
        let (short, marks) = ellipsize_marked(name, &[6..11, 18..22], 10.0, chars);
        assert_eq!(short, "whee…_left");
        let marked: Vec<&str> = marks.iter().map(|r| &short[r.clone()]).collect();
        assert_eq!(marked, ["…", "left"]);
        // One over the whole of it, one that begins before the gap, and two in it.
        let marked = |marks: &[(usize, usize)]| {
            let marks: Vec<Range<usize>> = marks.iter().map(|&(a, b)| a..b).collect();
            let (short, marks) = ellipsize_marked(name, &marks, 10.0, chars);
            marks.into_iter().map(|r| short[r].to_owned()).collect::<Vec<_>>()
        };
        assert_eq!(marked(&[(0, 22)]), ["whee…_left"]);
        assert_eq!(marked(&[(2, 8)]), ["ee…"]);
        assert_eq!(marked(&[(12, 19)]), ["…_l"]);
        assert_eq!(marked(&[(5, 7), (9, 11)]), ["…"]);
        // Characters of more than a byte are not cut in two.
        assert_eq!(ellipsize_middle("Überdrückung", 6.0, chars), "Üb…ung");
    }

    #[test]
    fn a_reading_has_six_digits() {
        for (x, text) in [
            (-1_277.038_086, "-1277.04"),
            (-0.847_643_4, "-0.847643"),
            (0.001_234_567_8, "0.00123457"),
            (23236.0, "23236"),
            (999_999.9, "1000000"),
            (0.0, "0"),
            (2.5e9, "2.5000e9"),
            (f64::NAN, "NaN"),
        ] {
            assert_eq!(reading(x), text);
        }
    }

    #[test]
    fn code_in_a_note_is_quoted() {
        assert_eq!(quoted("`time` holds timestamps"), "“time” holds timestamps");
        assert_eq!(quoted("no code"), "no code");
    }

    #[test]
    fn a_time_has_the_decimals_its_window_asks_for() {
        assert_eq!(time_about(15.552, false, 0.0155, true), "15.55 s");
        assert_eq!(time_about(10.0, false, 0.0155, true), "10 s");
        assert_eq!(time_about(10.0, false, 0.0155, false), "10.00 s");
        assert_eq!(time_about(3725.5, false, 3.6, false), "1:02:06");
        assert_eq!(time_about(59.999, false, 0.1, false), "1:00.0");
        assert_eq!(time_about(60.0, false, 10.0, true), "1:00");
        assert_eq!(time_about(15.552, true, 0.0155, true), "15.55 s");
        assert_eq!(time_about(100.0, true, 1.0, true), "100 s");
        assert_eq!(time_about(-0.001, true, 0.1, false), "0.0 s");
    }

    #[test]
    fn numbers_and_bytes() {
        assert_eq!(number(12.5), "12.5");
        assert_eq!(number(0.001), "0.001");
        assert_eq!(number(-3.0), "-3");
        assert_eq!(number(1.25e7), "1.2500e7");
        assert_eq!(bytes(512), "512 B");
        assert_eq!(bytes(3 * 1024 * 1024 / 2), "1.5 MiB");
    }
}
