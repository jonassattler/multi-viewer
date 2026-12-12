//! Small text helpers for labels.

/// `text` shortened in the middle to fit `width`, keeping its beginning and its end:
/// `measurement_run_2024…_0003.mf4`. `measure` gives a string's width.
pub fn ellipsize_middle(text: &str, width: f32, mut measure: impl FnMut(&str) -> f32) -> String {
    if measure(text) <= width {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let cut = |keep: usize| -> String {
        // The end usually tells files apart (a counter, an extension): give it the larger half.
        let head = keep / 2;
        let tail = keep - head;
        let mut s: String = chars[..head].iter().collect();
        s.push('…');
        s.extend(&chars[chars.len() - tail..]);
        s
    };
    // The most characters that still fit; fewer always fit at least as well.
    let (mut lo, mut hi) = (0usize, chars.len().saturating_sub(1));
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if measure(&cut(mid)) <= width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    cut(lo)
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
    fn numbers_and_bytes() {
        assert_eq!(number(12.5), "12.5");
        assert_eq!(number(0.001), "0.001");
        assert_eq!(number(-3.0), "-3");
        assert_eq!(number(1.25e7), "1.2500e7");
        assert_eq!(bytes(512), "512 B");
        assert_eq!(bytes(3 * 1024 * 1024 / 2), "1.5 MiB");
    }
}
