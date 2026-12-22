//! What is written in a cell of a text table: a number, a date, a time of the day, or text.

use std::borrow::Cow;

/// A cell without the spaces around it, and without the quotes it is in.
pub fn bare(cell: &[u8]) -> &[u8] {
    let cell = cell.trim_ascii();
    match cell {
        [b'"', inner @ .., b'"'] => inner.trim_ascii(),
        _ => cell,
    }
}

/// A cell as text: its quotes undone, and in Unicode. What is no UTF-8 is what Windows writes in
/// the west of Europe.
pub fn text(cell: &[u8]) -> Cow<'_, str> {
    let quoted = cell.trim_ascii().starts_with(b"\"");
    let cell = bare(cell);
    let text = match std::str::from_utf8(cell) {
        Ok(text) => Cow::Borrowed(text),
        Err(_) => encoding_rs::WINDOWS_1252.decode_without_bom_handling(cell).0,
    };
    match quoted && text.contains("\"\"") {
        true => Cow::Owned(text.replace("\"\"", "\"")),
        false => text,
    }
}

/// Whether a cell says that there is no value: by being empty, or in one of the ways programs
/// write that.
pub fn is_missing(bare: &[u8]) -> bool {
    const WORDS: &[&str] = &[
        "nan", "na", "n/a", "#n/a", "#nv", "null", "nil", "none", "-", "--", "---", "?", "1.#qnan",
        "-1.#qnan", "1.#ind", "-1.#ind", "-nan", "#div/0!", "#value!", "#wert!", "#ref!",
    ];
    // Nearly every cell begins with a digit, and then only two of them can be.
    match bare {
        [] => true,
        [b'0'..=b'9', rest @ ..] if !rest.starts_with(b".#") => false,
        _ => bare.len() <= 8 && WORDS.iter().any(|w| bare.eq_ignore_ascii_case(w.as_bytes())),
    }
}

pub fn truth(bare: &[u8]) -> Option<bool> {
    let is = |word: &[u8]| bare.eq_ignore_ascii_case(word);
    (is(b"true") || is(b"false")).then(|| is(b"true"))
}

pub fn whole(bare: &[u8]) -> Option<i64> {
    let (negative, digits) = match bare {
        [b'-', rest @ ..] => (true, rest),
        [b'+', rest @ ..] => (false, rest),
        _ => (false, bare),
    };
    if digits.is_empty() || digits.len() > 18 {
        return None;
    }
    let mut out = 0i64;
    for &d in digits {
        if !d.is_ascii_digit() {
            return None;
        }
        out = out * 10 + i64::from(d - b'0');
    }
    Some(if negative { -out } else { out })
}

/// The powers of ten that are f64s to the last bit.
const TENS: [f64; 23] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16,
    1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
];

/// A number, with a decimal comma where `comma` is set.
pub fn number(bare: &[u8], comma: bool) -> Option<f64> {
    plain(bare, if comma { b',' } else { b'.' }).or_else(|| other(bare, comma))
}

/// One of a few digits and no exponent, as nearly all are: two numbers that are exact, and one
/// division, which rounds as reading it digit by digit would.
fn plain(bare: &[u8], point: u8) -> Option<f64> {
    let (negative, digits) = match bare {
        [b'-', rest @ ..] => (true, rest),
        [b'+', rest @ ..] => (false, rest),
        _ => (false, bare),
    };
    if digits.len() > 19 {
        return None;
    }
    let (mut all, mut count, mut after) = (0u64, 0, None);
    for (i, &d) in digits.iter().enumerate() {
        if d.is_ascii_digit() {
            all = all * 10 + u64::from(d - b'0');
            count += 1;
        } else if d == point && after.is_none() {
            after = Some(digits.len() - i - 1);
        } else {
            return None;
        }
    }
    if count == 0 || all > 1 << 53 {
        return None;
    }
    let value = all as f64 / TENS[after.unwrap_or(0)];
    Some(if negative { -value } else { value })
}

/// Any other way a number is written: with an exponent, with more digits, without an end, and with
/// the digits in groups of three.
fn other(bare: &[u8], comma: bool) -> Option<f64> {
    if bare.len() > 400 {
        return None;
    }
    let (point, group) = if comma { (b',', b'.') } else { (b'.', b',') };
    let text = std::str::from_utf8(bare).ok()?;
    if !bare.contains(&group) {
        return match comma {
            true => text.replace(',', ".").parse().ok(),
            false if bare.starts_with(b"1.#INF") => Some(f64::INFINITY),
            false if bare.starts_with(b"-1.#INF") => Some(f64::NEG_INFINITY),
            false => text.parse().ok(),
        };
    }
    let from = usize::from(matches!(bare.first(), Some(b'-' | b'+')));
    let to = bare.iter().position(|&b| b == point).unwrap_or(bare.len());
    if is_grouped(bare.get(from..to)?, group) {
        let kept = bare.iter().filter(|&&b| b != group);
        let kept: String = kept.map(|&b| if b == point { '.' } else { char::from(b) }).collect();
        return kept.parse().ok();
    }
    // A decimal point where commas are usual.
    if comma && !bare.contains(&b',') {
        return text.parse().ok();
    }
    None
}

/// Whether these are digits in groups of three, as in 1,234,567.
pub fn is_grouped(digits: &[u8], group: u8) -> bool {
    let mut parts = digits.split(|&b| b == group);
    let first = parts.next().unwrap_or_default();
    let all = |part: &[u8]| part.iter().all(u8::is_ascii_digit);
    let mut any = false;
    (1..=3).contains(&first.len())
        && all(first)
        && parts.all(|part| {
            any = true;
            part.len() == 3 && all(part)
        })
        && any
}

// --- dates ----------------------------------------------------------------------------------

/// A date, and the time of that day if there is one with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    /// Nanoseconds since 1970, in UTC where the cell says how far it is from that.
    pub ns: i64,
    pub has_clock: bool,
}

const SECOND: i64 = 1_000_000_000;
const DAY: i64 = 86_400 * SECOND;

/// What is left of a cell to read.
struct Rest<'a>(&'a [u8]);

impl Rest<'_> {
    fn next(&self) -> Option<u8> {
        self.0.first().copied()
    }

    /// Go on after this byte, if it is the next one.
    fn skip(&mut self, byte: u8) -> bool {
        let is = self.next() == Some(byte);
        if is {
            self.0 = &self.0[1..];
        }
        is
    }

    /// Up to so many digits, and how many they were.
    fn digits(&mut self, most: usize) -> Option<(i64, usize)> {
        let n = self.0.iter().take(most).take_while(|b| b.is_ascii_digit()).count();
        let value = self.0[..n].iter().fold(0, |v, d| v * 10 + i64::from(d - b'0'));
        self.0 = &self.0[n..];
        (n > 0 && !self.next().is_some_and(|b| b.is_ascii_digit())).then_some((value, n))
    }

    fn word(&mut self) -> &[u8] {
        let n = self.0.iter().take_while(|b| b.is_ascii_alphabetic()).count();
        let (word, rest) = self.0.split_at(n);
        self.0 = rest;
        word
    }
}

/// A date, with a time or alone: 2024-01-31T12:30:00.5Z, 31.01.2024 12:30, 31/01/24, 01/31/2024
/// 12:30:00 PM, 31-Jan-2024. `month_first` says how to take one that could be either.
pub fn stamp(bare: &[u8], month_first: bool) -> Option<Stamp> {
    if bare.len() < 6 || !bare[0].is_ascii_digit() {
        return None;
    }
    let mut rest = Rest(bare);
    let (first, digits) = rest.digits(4)?;
    let between = rest.next().filter(|b| matches!(b, b'-' | b'/' | b'.' | b' '))?;
    rest.skip(between);
    let named = rest.next()?.is_ascii_alphabetic();
    let second = match named {
        true => month_of(rest.word())?,
        false if between == b' ' => return None,
        false => rest.digits(2)?.0,
    };
    // "31. Jan. 2024" has more between them than one.
    if !rest.skip(between) {
        return None;
    }
    let (third, of_third) = rest.digits(4)?;
    let (year, month, day, of_year) = match digits {
        4 => (first, second, third, 4),
        _ if named || between == b'.' || !month_first => (third, second, first, of_third),
        _ => (third, first, second, of_third),
    };
    let year = match of_year {
        4 => year,
        // As spreadsheets have it.
        2 if year < 70 => 2000 + year,
        2 => 1900 + year,
        _ => return None,
    };
    let days = days_since_1970(year, month, day)?;
    let midnight = days.checked_mul(DAY)?;
    if rest.0.is_empty() {
        return Some(Stamp { ns: midnight, has_clock: false });
    }
    let apart = rest.skip(b'T') || rest.skip(b't') || rest.skip(b'_') || rest.skip(b',');
    let mut spaces = false;
    while rest.skip(b' ') {
        spaces = true;
    }
    if !apart && !spaces {
        return None;
    }
    let since = clock_of(&mut rest)?;
    if since > DAY {
        return None;
    }
    let ns = midnight.checked_add(since)?.checked_sub(zone_of(&mut rest)?)?;
    rest.0.is_empty().then_some(Stamp { ns, has_clock: true })
}

/// A time of the day, or how long something took: 12:30, 12:30:15.250, 1:02:03 PM. In nanoseconds.
pub fn clock(bare: &[u8]) -> Option<i64> {
    if bare.len() < 4 || !bare[0].is_ascii_digit() {
        return None;
    }
    let mut rest = Rest(bare);
    let ns = clock_of(&mut rest)?;
    rest.0.is_empty().then_some(ns)
}

fn clock_of(rest: &mut Rest<'_>) -> Option<i64> {
    let (mut hours, _) = rest.digits(5)?;
    let two = |rest: &mut Rest<'_>| rest.digits(2).filter(|&(v, n)| n == 2 && v < 60);
    if !rest.skip(b':') {
        return None;
    }
    let (mut minutes, _) = two(rest)?;
    let mut seconds = 0;
    let has_seconds = rest.skip(b':');
    if has_seconds {
        // A leap second is the 60th.
        seconds = rest.digits(2).filter(|&(v, n)| n == 2 && v <= 60)?.0;
    }
    let mut part = 0;
    if rest.skip(b'.') || rest.skip(b',') || (has_seconds && rest.skip(b':')) {
        let n = rest.0.iter().take_while(|b| b.is_ascii_digit()).count();
        if n == 0 {
            return None;
        }
        let mut worth = SECOND / 10;
        for d in &rest.0[..n] {
            part += i64::from(d - b'0') * worth;
            worth /= 10;
        }
        rest.0 = &rest.0[n..];
        if !has_seconds {
            // 12:30.5 is minutes and seconds.
            (hours, minutes, seconds) = (0, hours, minutes);
        }
    }
    let after = rest.0.trim_ascii_start();
    let half = after.get(..2).unwrap_or_default();
    let (am, pm) = (half.eq_ignore_ascii_case(b"am"), half.eq_ignore_ascii_case(b"pm"));
    if am || pm {
        if !(1..=12).contains(&hours) {
            return None;
        }
        hours = hours % 12 + if pm { 12 } else { 0 };
        rest.0 = &after[2..];
    }
    Some((hours * 3600 + minutes * 60 + seconds) * SECOND + part)
}

/// How far a time is before UTC, as is said after it.
fn zone_of(rest: &mut Rest<'_>) -> Option<i64> {
    rest.0 = rest.0.trim_ascii_start();
    let sign = match rest.next() {
        None => return Some(0),
        Some(b'+') => 1,
        Some(b'-') => -1,
        Some(_) => {
            let word = rest.word();
            let is = |name: &[u8]| word.eq_ignore_ascii_case(name);
            return (is(b"z") || is(b"utc") || is(b"gmt")).then_some(0);
        }
    };
    rest.0 = &rest.0[1..];
    let (hours, minutes) = match rest.digits(4)? {
        (all, 4) => (all / 100, all % 100),
        (hours, 1 | 2) if rest.skip(b':') => (hours, rest.digits(2)?.0),
        (hours, 1 | 2) => (hours, 0),
        _ => return None,
    };
    (hours <= 14 && minutes < 60).then_some(sign * (hours * 3600 + minutes * 60) * SECOND)
}

/// A month by its name in English or in German, or by how that begins.
fn month_of(word: &[u8]) -> Option<i64> {
    const NAMES: [&[&str]; 12] = [
        &["jan", "jän"],
        &["feb"],
        &["mar", "mrz"],
        &["apr"],
        &["may", "mai"],
        &["jun"],
        &["jul"],
        &["aug"],
        &["sep"],
        &["oct", "okt"],
        &["nov"],
        &["dec", "dez"],
    ];
    let begins = word.get(..3)?;
    let is = |names: &&[&str]| names.iter().any(|n| begins.eq_ignore_ascii_case(n.as_bytes()));
    NAMES.iter().position(is).map(|i| i as i64 + 1)
}

/// The days from 1970-01-01 to a date of the Gregorian calendar, if there is that date.
fn days_since_1970(year: i64, month: i64, day: i64) -> Option<i64> {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let most = match month {
        2 => 28 + i64::from(leap),
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    if !(1..=most).contains(&day) {
        return None;
    }
    // With March as the first month the day that some years have more is the last one.
    let year = if month <= 2 { year - 1 } else { year };
    let (era, of_era) = (year.div_euclid(400), year.rem_euclid(400));
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    Some(era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_what_rust_makes_of_it() {
        let written = [
            "0",
            "-0",
            "+7",
            "1.5",
            ".5",
            "5.",
            "-12.0625",
            "0.1",
            "123456789012345678",
            "3.14e2",
            "1E-7",
            "9007199254740993",
            "0.000000000000000000001",
            "1e400",
            "00012.50",
            "179769313486231570000000000000000000000",
            "2.2250738585072011e-308",
            "inf",
            "-inf",
            "4503599627370497.5",
            "0.30000000000000004",
        ];
        for text in written {
            let want: f64 = text.parse().unwrap();
            assert_eq!(number(text.as_bytes(), false).map(f64::to_bits), Some(want.to_bits()));
            let comma = text.replace('.', ",");
            assert_eq!(number(comma.as_bytes(), true).map(f64::to_bits), Some(want.to_bits()));
        }
        for text in ["", ".", "-", "1.2.3", "12a", "1 2", "0x1F", "1,5", "e5", "--1", "1,2345"] {
            assert_eq!(number(text.as_bytes(), false), None, "{text}");
        }
    }

    #[test]
    fn digits_can_be_in_groups_of_three() {
        assert_eq!(number(b"1,234,567.5", false), Some(1_234_567.5));
        assert_eq!(number(b"-1.234.567,5", true), Some(-1_234_567.5));
        assert_eq!(number(b"1.234", true), Some(1234.0));
        // No groups of three: a point after all.
        assert_eq!(number(b"12.5", true), Some(12.5));
        assert_eq!(number(b"12.5,1", true), None);
        assert_eq!(number(b"1,23", false), None);
    }

    #[test]
    fn whole_numbers_and_truths() {
        assert_eq!(whole(b"-0042"), Some(-42));
        assert_eq!(whole(b"999999999999999999"), Some(999_999_999_999_999_999));
        for text in ["", "+", "1.0", "1e3", "9999999999999999999"] {
            assert_eq!(whole(text.as_bytes()), None, "{text}");
        }
        assert_eq!(
            [truth(b"TRUE"), truth(b"false"), truth(b"yes")],
            [Some(true), Some(false), None]
        );
    }

    #[test]
    fn what_programs_write_for_no_value() {
        for text in ["", "NaN", "n/a", "NULL", "-", "1.#QNAN", "-1.#IND", "#NV"] {
            assert!(is_missing(text.as_bytes()), "{text}");
        }
        for text in ["0", "-1", "1.5", "nano", "off", "1.#INF"] {
            assert!(!is_missing(text.as_bytes()), "{text}");
        }
    }

    #[test]
    fn cells_leave_their_quotes() {
        assert_eq!(bare(b"  \" 1.5 \"\t"), b"1.5");
        assert_eq!(text(b"\"3\"\" pipe\""), "3\" pipe");
        assert_eq!(text(b" a \"b\" "), "a \"b\"");
        assert_eq!(text(b"\""), "\"");
        assert_eq!(text("Öl".as_bytes()), "Öl");
        assert_eq!(text(b"\xB0C"), "°C");
    }

    /// 2024-01-31 12:30:15 UTC.
    const T: i64 = 1_706_704_215 * SECOND;

    #[test]
    fn dates_in_the_ways_they_are_written() {
        for text in [
            "2024-01-31T12:30:15Z",
            "2024-01-31 12:30:15",
            "2024/01/31 12:30:15.000",
            "2024-01-31T14:30:15+02:00",
            "2024-01-31 04:30:15 -0800",
            "2024-01-31T12:30:15 UTC",
            "31.01.2024 12:30:15",
            "31.1.24 12:30:15,0",
            "31-Jan-2024 12:30:15",
            "31 January 2024 12:30:15",
            "31-01-2024 12:30:15 PM",
        ] {
            let want = Some(Stamp { ns: T, has_clock: true });
            assert_eq!(stamp(text.as_bytes(), false), want, "{text}");
        }
        assert_eq!(stamp(b"01/31/2024 12:30:15", true).map(|s| s.ns), Some(T));
        assert_eq!(stamp(b"01/31/2024 12:30:15", false), None, "there is no month 31");
        let day = stamp(b"2024-01-31", false).unwrap();
        assert!(!day.has_clock && day.ns == T - (12 * 3600 + 30 * 60 + 15) * SECOND);
        assert_eq!(stamp(b"2024-01-31 12:30:15.123456789", false).unwrap().ns, T + 123_456_789);
        assert_eq!(stamp(b"1970-01-01 00:00:00", false).unwrap().ns, 0);
        assert_eq!(stamp(b"1969-12-31", false).unwrap().ns, -DAY);
        assert_eq!(stamp(b"2000-02-29", false).unwrap().ns, 951_782_400 * SECOND);
        for text in [
            "2024-02-30",
            "2023-02-29",
            "2024-13-01",
            "2024",
            "2024-01",
            "1.5.7",
            "192.168.1.10",
            "2024-01-31X12:30",
            "2024-01-31 12",
            "2024-01-31 25:00:00",
            "9999-01-01",
            "31.01.024",
            "2024-01-31 12:30:15 abc",
            "10 mm 2024",
        ] {
            assert_eq!(stamp(text.as_bytes(), false), None, "{text}");
        }
    }

    #[test]
    fn times_of_the_day() {
        let s = |text: &str| clock(text.as_bytes()).map(|ns| ns as f64 / SECOND as f64);
        assert_eq!(s("12:30"), Some(45_000.0));
        assert_eq!(s("12:30:15.25"), Some(45_015.25));
        assert_eq!(s("12:30:15,25"), Some(45_015.25));
        assert_eq!(s("12:30:15:250"), Some(45_015.25));
        assert_eq!(s("02:30.5"), Some(150.5), "minutes and seconds");
        assert_eq!(s("12:00:01 AM"), Some(1.0));
        assert_eq!(s("1:02:03 pm"), Some(46_923.0));
        assert_eq!(s("100:00:00"), Some(360_000.0), "it can also say how long something took");
        for text in ["12", "12:3", "12:60", "12:30:", "12:30:61", "12:30:15.", "13:00 PM", "a:30"] {
            assert_eq!(s(text), None, "{text}");
        }
    }
}
