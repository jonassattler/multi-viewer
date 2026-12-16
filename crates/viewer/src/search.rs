//! The search field of the left panel: wildcards, and where a name matched.
//!
//! The text is split at whitespace into terms, and a name matches when every term does. A
//! term is a glob -- `*` any run of characters, `?` any one -- that may match anywhere in the
//! name, so `speed` finds `VehicleSpeed` and `eng*temp` finds `EngineOilTemp`. The parts of
//! the name the terms' characters matched are returned for highlighting; what a `*` spanned
//! is not highlighted.

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Token {
    Char(char),
    Any,
    Star,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pattern {
    terms: Vec<Vec<Token>>,
    case_sensitive: bool,
}

fn fold(c: char, case_sensitive: bool) -> char {
    if case_sensitive {
        c
    } else {
        c.to_lowercase().next().unwrap_or(c)
    }
}

impl Pattern {
    pub fn new(text: &str, case_sensitive: bool) -> Pattern {
        let terms = text
            .split_whitespace()
            .map(|term| {
                let mut tokens: Vec<Token> = Vec::new();
                for c in term.chars() {
                    let token = match c {
                        '*' => Token::Star,
                        '?' => Token::Any,
                        c => Token::Char(fold(c, case_sensitive)),
                    };
                    // `**` is `*`.
                    if !(token == Token::Star && tokens.last() == Some(&Token::Star)) {
                        tokens.push(token);
                    }
                }
                tokens
            })
            // A term of stars alone matches everything and highlights nothing.
            .filter(|t| t.iter().any(|&k| k != Token::Star))
            .collect();
        Pattern { terms, case_sensitive }
    }

    /// Matches everything.
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    /// Whether `text` matches, and if so the byte ranges of it to highlight, in order and
    /// merged.
    pub fn find(&self, text: &str) -> Option<Vec<Range<usize>>> {
        if self.terms.is_empty() {
            return Some(Vec::new());
        }
        let chars: Vec<(usize, char)> =
            text.char_indices().map(|(i, c)| (i, fold(c, self.case_sensitive))).collect();
        let mut hits: Vec<usize> = Vec::new();
        for term in &self.terms {
            if !match_term(term, chars.len(), &|i| chars[i].1, &mut hits) {
                return None;
            }
        }
        hits.sort_unstable();
        hits.dedup();
        let mut ranges: Vec<Range<usize>> = Vec::new();
        for i in hits {
            let (start, c) = chars[i];
            let end = start + text[start..].chars().next().map_or(c.len_utf8(), char::len_utf8);
            match ranges.last_mut() {
                Some(r) if r.end == start => r.end = end,
                _ => ranges.push(start..end),
            }
        }
        Some(ranges)
    }

    /// Whether `text` matches; without its parts, several times as fast as [`Pattern::find`].
    pub fn matches(&self, text: &str) -> bool {
        if !text.is_ascii() {
            return self.find(text).is_some();
        }
        let bytes = text.as_bytes();
        let at = |i: usize| match self.case_sensitive {
            true => char::from(bytes[i]),
            false => char::from(bytes[i].to_ascii_lowercase()),
        };
        self.terms.iter().all(|term| match_term(term, bytes.len(), &at, &mut ()))
    }
}

/// What keeps the characters a term took, or, where only whether it matches is asked, nothing.
trait Taken {
    fn take(&mut self, index: usize);
    fn count(&self) -> usize;
    fn back_to(&mut self, count: usize);
}

impl Taken for Vec<usize> {
    fn take(&mut self, index: usize) {
        self.push(index);
    }
    fn count(&self) -> usize {
        self.len()
    }
    fn back_to(&mut self, count: usize) {
        self.truncate(count);
    }
}

impl Taken for () {
    fn take(&mut self, _: usize) {}
    fn count(&self) -> usize {
        0
    }
    fn back_to(&mut self, _: usize) {}
}

/// The leftmost match of one term anywhere in a text of `len` characters, `at` each of them:
/// whether there is one; `taken` is given the indices of the characters its literal and `?`
/// tokens took. The term is matched as `*term*` with lazy stars, the classic two-pointer
/// wildcard match with one backtracking point.
fn match_term(
    term: &[Token],
    len: usize,
    at: &impl Fn(usize) -> char,
    taken: &mut impl Taken,
) -> bool {
    let before = taken.count();
    // Leading implicit star: try each start, leftmost first. Within a start, the
    // two-pointer algorithm handles the term's own stars.
    for start in 0..=len {
        if match_from(term, len, at, start, taken) {
            return true;
        }
        taken.back_to(before);
        // Without a leading literal the first start is as good as any.
        if matches!(term.first(), Some(Token::Star)) {
            break;
        }
    }
    false
}

fn match_from(
    term: &[Token],
    len: usize,
    at: &impl Fn(usize) -> char,
    start: usize,
    taken: &mut impl Taken,
) -> bool {
    let (mut p, mut t) = (0, start);
    // (token after the star, text position it is tried at, characters taken then)
    let mut star: Option<(usize, usize, usize)> = None;
    loop {
        if p == term.len() {
            // A trailing implicit star takes the rest of the text.
            return true;
        }
        match term[p] {
            Token::Star => {
                star = Some((p + 1, t, taken.count()));
                p += 1;
                continue;
            }
            Token::Any if t < len => {
                taken.take(t);
                p += 1;
                t += 1;
                continue;
            }
            Token::Char(c) if t < len && at(t) == c => {
                taken.take(t);
                p += 1;
                t += 1;
                continue;
            }
            _ => {}
        }
        // Mismatch: let the last star take one more character, or give up on this start.
        let Some((after, tried, kept)) = star else { return false };
        if tried >= len {
            return false;
        }
        taken.back_to(kept);
        p = after;
        t = tried + 1;
        star = Some((after, t, kept));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans(pattern: &str, text: &str) -> Option<Vec<&'static str>> {
        let p = Pattern::new(pattern, false);
        let text: &'static str = Box::leak(text.to_owned().into_boxed_str());
        let found = p.find(text);
        assert_eq!(p.matches(text), found.is_some(), "{pattern} in {text}");
        found.map(|r| r.into_iter().map(|r| &text[r]).collect())
    }

    #[test]
    fn plain_text_matches_anywhere_ignoring_case() {
        assert_eq!(spans("speed", "VehicleSpeed"), Some(vec!["Speed"]));
        assert_eq!(spans("SPEED", "vehicle_speed_kmh"), Some(vec!["speed"]));
        assert_eq!(spans("rpm", "VehicleSpeed"), None);
        assert!(!Pattern::new("Speed", true).matches("vehiclespeed"));
        assert!(Pattern::new("Speed", true).matches("VehicleSpeed"));
    }

    #[test]
    fn stars_and_question_marks() {
        assert_eq!(spans("eng*temp", "EngineOilTemp"), Some(vec!["Eng", "Temp"]));
        assert_eq!(spans("t?mp", "OilTemp"), Some(vec!["Temp"]));
        assert_eq!(spans("a*c", "xxabxbcxx"), Some(vec!["a", "c"]));
        assert_eq!(spans("^", "a^b"), Some(vec!["^"]));
        assert_eq!(spans("s*d*", "Speed"), Some(vec!["S", "d"]));
        assert_eq!(spans("*", "anything"), Some(vec![]));
        assert_eq!(spans("**x", "abx"), Some(vec!["x"]));
        assert_eq!(spans("a?", "a"), None);
        assert_eq!(spans("ch*1", "Channel 10"), Some(vec!["Ch", "1"]));
    }

    #[test]
    fn every_term_must_match() {
        assert_eq!(spans("oil temp", "EngineOilTemp"), Some(vec!["OilTemp"]));
        assert_eq!(spans("oil fuel", "EngineOilTemp"), None);
        assert_eq!(spans("  ", "x"), Some(vec![]));
        assert!(Pattern::new(" \t", false).is_empty());
    }

    #[test]
    fn backtracking_finds_a_later_match() {
        // The first `ab` cannot be followed by `c` before the end; a later one can.
        assert_eq!(spans("ab?c", "abxxabyc"), Some(vec!["abyc"]));
        assert_eq!(spans("a*bc", "abxbc"), Some(vec!["a", "bc"]));
        assert_eq!(spans("a*b*c", "a_b_b_c"), Some(vec!["a", "b", "c"]));
    }

    #[test]
    fn multibyte_names() {
        assert_eq!(spans("temp", "Öl-Temperatur °C"), Some(vec!["Temp"]));
        assert_eq!(spans("öl", "ÖL-Druck"), Some(vec!["ÖL"]));
        assert_eq!(spans("°c", "T [°C]"), Some(vec!["°C"]));
        assert_eq!(spans("µ?", "1 µs"), Some(vec!["µs"]));
    }
}
