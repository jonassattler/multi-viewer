//! How numbers are written and read. A number is made by Rust with a decimal point, and
//! [`localised`] writes it as the user has it. Read is either, whatever that is.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

/// What is before the decimals.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Decimal {
    #[default]
    Point,
    Comma,
}

impl Decimal {
    pub const ALL: [Decimal; 2] = [Decimal::Point, Decimal::Comma];

    pub fn sign(self) -> char {
        match self {
            Decimal::Point => '.',
            Decimal::Comma => ',',
        }
    }
}

/// How a table is written for a spreadsheet: as a CSV file, and on the clipboard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Sheet {
    /// `1234.5` with commas between the cells.
    #[default]
    Point,
    /// `1234,5` with semicolons, as one in German reads it.
    Comma,
}

impl Sheet {
    pub const ALL: [Sheet; 2] = [Sheet::Point, Sheet::Comma];

    pub fn decimal(self) -> Decimal {
        match self {
            Sheet::Point => Decimal::Point,
            Sheet::Comma => Decimal::Comma,
        }
    }

    /// What is between two cells of a CSV file.
    pub fn between(self) -> char {
        match self {
            Sheet::Point => ',',
            Sheet::Comma => ';',
        }
    }
}

/// What is between numbers that are listed: a comma, where that is not in them.
pub fn between() -> &'static str {
    match super::current().decimal {
        Decimal::Point => ", ",
        Decimal::Comma => "; ",
    }
}

/// A number as Rust writes it, as it is shown.
pub fn localised(number: String) -> String {
    match super::current().decimal {
        Decimal::Point => number,
        Decimal::Comma => number.replace('.', ","),
    }
}

/// A text that somebody else wrote numbers into, such as a script, as it is shown: those that stand
/// on their own have the sign that is set. What is a part of a name, or a version, is none.
pub fn in_text(text: &str) -> Cow<'_, str> {
    if super::current().decimal == Decimal::Point || !text.contains('.') {
        return Cow::Borrowed(text);
    }
    let shown = |word: &str| {
        let bare = word.trim_matches(['(', ')', ',', ';', ':', '%']);
        let digits = bare.trim_start_matches(['-', '−', '+']);
        let number = digits.starts_with(|c: char| c.is_ascii_digit())
            && digits.contains('.')
            && !digits.ends_with('.')
            && digits.parse::<f64>().is_ok();
        if number {
            word.replacen('.', ",", 1)
        } else {
            word.to_owned()
        }
    };
    Cow::Owned(text.split(' ').map(shown).collect::<Vec<_>>().join(" "))
}

/// A number as somebody types it, as Rust reads it: with a point or a comma, a minus from a text, and
/// spaces between the thousands. Where there are both, the last one is before the decimals.
pub fn plain(typed: &str) -> Cow<'_, str> {
    let odd = |c: char| c == ',' || c == '−' || c.is_whitespace() || c == '\'' || c == '’';
    if !typed.contains(odd) {
        return Cow::Borrowed(typed);
    }
    let last = typed.rfind(['.', ',']);
    let one = |(i, c): (usize, char)| match c {
        '.' | ',' => (Some(i) == last).then_some('.'),
        '−' => Some('-'),
        c => (!odd(c)).then_some(c),
    };
    // 1,234,567 is a million: a sign that is there twice is not before decimals.
    let twice = last.is_some_and(|at| typed[..at].contains(&typed[at..=at]));
    let read = typed.char_indices().filter(|(i, _)| !twice || Some(*i) != last);
    Cow::Owned(read.filter_map(one).collect())
}

/// A number to `decimals`, as it is shown.
pub fn to_decimals(x: f64, decimals: usize) -> String {
    localised(format!("{x:.decimals$}"))
}

/// A number as somebody types it.
pub fn parse_number(typed: &str) -> Option<f64> {
    plain(typed.trim()).parse().ok()
}

#[cfg(test)]
mod tests {
    use super::super::{with, Lang, Locale};
    use super::*;

    #[test]
    fn numbers_are_read_either_way() {
        for (typed, is) in [
            ("1.5", 1.5),
            ("1,5", 1.5),
            (" -0,25 ", -0.25),
            ("−3", -3.0),
            ("1e-3", 1e-3),
            ("1,5e3", 1500.0),
            ("1.234,5", 1234.5),
            ("1,234.5", 1234.5),
            ("1 234,5", 1234.5),
            ("1’234.5", 1234.5),
            ("1,234,567", 1234567.0),
            ("1.234.567,8", 1234567.8),
            (",5", 0.5),
        ] {
            assert_eq!(parse_number(typed), Some(is), "{typed}");
        }
        for wrong in ["", "a", "1;5", "1,5 m", ","] {
            assert_eq!(parse_number(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn numbers_in_the_text_of_a_script_are_written_as_is_set() {
        let text = "Max -4.2 m/s2 (1.5e-3), at 3.0: v1.2 of run.2.1 1.2.3 and 7. a.b 12";
        assert_eq!(in_text(text), text);
        let locale = Locale { decimal: Decimal::Comma, ..Locale::ENGLISH };
        let shown = "Max -4,2 m/s2 (1,5e-3), at 3,0: v1.2 of run.2.1 1.2.3 and 7. a.b 12";
        with(locale, || assert_eq!(in_text(text), shown));
    }

    #[test]
    fn numbers_are_written_as_is_set() {
        let written = |decimal| {
            let locale = Locale { lang: Lang::GERMAN, decimal };
            with(locale, || localised("-1234.5e-3".into()))
        };
        assert_eq!(written(Decimal::Point), "-1234.5e-3");
        assert_eq!(written(Decimal::Comma), "-1234,5e-3");
    }
}
