//! What a script says in other languages: its `TRANSLATIONS`, which `host.py` has checked. It is
//! known and set by what it says itself; what it says in the language of the viewer is only shown.

use std::sync::Arc;

use serde_json::Value;

use crate::i18n::{Lang, Spoken};
use crate::text::quoted;

/// The `TRANSLATIONS` of a script, by the languages the viewer has.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Translations(Arc<Vec<(Lang, Value)>>);

impl Translations {
    pub fn from_json(value: Option<&Value>) -> Translations {
        let given = value.and_then(Value::as_object).into_iter().flatten();
        let mut all: Vec<(Lang, &String, &Value)> =
            given.filter_map(|(code, says)| Some((Lang::of(code)?, code, says))).collect();
        // Of `de` and `de-CH` it is the one that is called as the viewer's own.
        all.sort_by_key(|(lang, code, _)| (lang.is().code, code.as_str() != lang.is().code));
        all.dedup_by_key(|(lang, ..)| *lang);
        Translations(Arc::new(
            all.into_iter().map(|(lang, _, says)| (lang, says.clone())).collect(),
        ))
    }

    /// A text of the script with what is there in the other languages, which `at` leads to.
    pub fn of(&self, original: String, at: &[&str]) -> Spoken {
        let there = |(lang, says): &(Lang, Value)| {
            let found = at.iter().try_fold(says, |says, key| says.get(key))?;
            Some((*lang, quoted(found.as_str()?)))
        };
        Spoken::new(original, self.0.iter().filter_map(there).collect())
    }

    /// A text of what the script returned. One of `results` with `{}` in it is for all texts that
    /// have something there, which is put in its place.
    pub fn result(&self, original: String) -> Spoken {
        let there = |(lang, says): &(Lang, Value)| {
            let texts = says.get("results")?.as_object()?;
            let text = match texts.get(&original) {
                Some(text) => text.as_str()?.to_owned(),
                None => texts.iter().find_map(|(of, is)| fits(of, is.as_str()?, &original))?,
            };
            Some((*lang, quoted(text)))
        };
        let others = self.0.iter().filter_map(there).collect();
        Spoken::new(original, others)
    }
}

/// What is between the texts of a pattern.
const ANY: &str = "{}";

/// `is` with what `text` has in the places of the `{}` of `pattern`; None if it is not like that.
fn fits(pattern: &str, is: &str, text: &str) -> Option<String> {
    let mut parts = pattern.split(ANY);
    let mut rest = text.strip_prefix(parts.next()?)?;
    let mut parts: Vec<&str> = parts.collect();
    // The last one is where the text ends, and not where it is there first.
    let last = parts.pop()?;
    let mut found = Vec::with_capacity(parts.len() + 1);
    for part in parts {
        // Two of them with nothing between them: the first has all of it.
        let at = if part.is_empty() { rest.len() } else { rest.find(part)? };
        found.push(&rest[..at]);
        rest = &rest[at + part.len()..];
    }
    found.push(rest.strip_suffix(last)?);
    let mut found = found.into_iter();
    let mut out = String::new();
    for (i, part) in is.split(ANY).enumerate() {
        if i > 0 {
            out.push_str(found.next()?);
        }
        out.push_str(part);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{self, Locale};
    use serde_json::json;

    const GERMAN: Locale = Locale { lang: Lang::GERMAN, ..Locale::ENGLISH };

    #[test]
    fn a_text_is_the_one_in_the_language_that_is_spoken() {
        let all = Translations::from_json(Some(&json!({
            "de-CH": {"name": "Mittel"},
            "de": {"name": "Mittelwert", "settings": {"window": {"name": "Fenster"}}},
            "tlh": {"name": "?"},
        })));
        let name = all.of("Mean".into(), &["name"]);
        let window = all.of("Window".into(), &["settings", "window", "name"]);
        let other = all.of("Other".into(), &["settings", "other", "name"]);
        assert_eq!((name.as_str(), window.as_str(), other.as_str()), ("Mean", "Window", "Other"));
        assert_eq!(name.translated(), None);
        i18n::with(GERMAN, || {
            assert_eq!((&*name, &*window, &*other), ("Mittelwert", "Fenster", "Other"));
            assert_eq!((name.original(), name.to_string().as_str()), ("Mean", "Mittelwert"));
            assert_eq!(other.translated(), None);
        });
        // English may have better words, too.
        let all = Translations::from_json(Some(&json!({"en": {"name": "Mean value"}})));
        assert_eq!(all.of("Mittel".into(), &["name"]).as_str(), "Mean value");
        assert_eq!(Translations::from_json(None).of("Mean".into(), &["name"]), "Mean".into());
    }

    #[test]
    fn what_a_script_returned_is_translated_with_the_numbers_in_it() {
        let all = Translations::from_json(Some(&json!({"de": {"results": {
            "Frequency": "Frequenz",
            "Below {}": "Unter {}",
            "From {} to {}": "Von {} bis {}",
            "{} of {} samples": "{} von {} Abtastwerten",
            "{} (mean)": "{} (Mittelwert)",
        }}})));
        let said = |text: &str| {
            let text = all.result(text.to_owned());
            assert_eq!(text.as_str(), text.original());
            i18n::with(GERMAN, || text.to_string())
        };
        assert_eq!(said("Frequency"), "Frequenz");
        assert_eq!(said("Below 20.5 km/h"), "Unter 20.5 km/h");
        assert_eq!(said("From 1 to 2 to 3"), "Von 1 bis 2 to 3");
        assert_eq!(said("3 of 7 samples"), "3 von 7 Abtastwerten");
        assert_eq!(said("speed (mean)"), "speed (Mittelwert)");
        for none in ["frequency", "It is Below 3", "3 of 7", "", "(mean)"] {
            assert_eq!(said(none), none);
        }
    }
}
