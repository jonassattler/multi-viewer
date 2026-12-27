//! What the app says, in the languages it has: [Fluent](https://projectfluent.org) messages, in
//! `i18n/<language>/*.ftl`, which are in the executable.
//!
//! [`tr!`](crate::tr) is how all of it is said. `tr!("open")` is a text as it is, and
//! `tr!("files-open", count = 3)` one with something in it, which its language puts where it belongs,
//! with the plural that it needs. `tr!("open.hint")` is an attribute of a message.
//!
//! egui draws everything anew in every frame, so another language is there with the next one. Which it
//! is, and how numbers are written, is known to the thread that asks ([`Locale`]): the app says it at
//! the beginning of a frame, and hands it on to the threads it starts. So tests in one process can each
//! have their own.
//!
//! What a language does not have is said in English. How one is added is in `i18n/README.md`.

mod numbers;
mod system;

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use fluent_bundle::concurrent::FluentBundle;
use fluent_bundle::{FluentArgs, FluentResource, FluentValue};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub use numbers::{between, in_text, localised, parse_number, plain, to_decimals, Decimal, Sheet};
pub use system::{set_system, system};

/// A language the app has.
pub struct Language {
    /// As the system and settings have it, and what `lang` its texts are in.
    pub code: &'static str,
    /// What it calls itself.
    pub name: &'static str,
    /// What an AI is told that it is.
    pub english: &'static str,
    files: &'static [(&'static str, &'static str)],
}

macro_rules! language {
    ($code:literal, $name:literal, $english:literal) => {
        Language {
            code: $code,
            name: $name,
            english: $english,
            files: language!(@files $code,
                "ai", "analysis", "chrome", "common", "export", "info", "kpi", "map", "options",
                "plots", "post", "toast", "tree", "units"
            ),
        }
    };
    (@files $code:literal, $($area:literal),+) => {
        &[$((
            concat!($code, "/", $area, ".ftl"),
            include_str!(concat!("../../i18n/", $code, "/", $area, ".ftl")),
        )),+]
    };
}

/// All of them, the first being the one that has every text.
pub static LANGUAGES: [Language; 2] =
    [language!("en", "English", "English"), language!("de", "Deutsch", "German")];

/// One of [`LANGUAGES`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Lang(usize);

impl Lang {
    pub const ENGLISH: Lang = Lang(0);
    pub const GERMAN: Lang = Lang(1);

    pub fn all() -> impl Iterator<Item = Lang> {
        (0..LANGUAGES.len()).map(Lang)
    }

    pub fn is(self) -> &'static Language {
        &LANGUAGES[self.0]
    }

    /// The one that `code` is of, as `de-AT` and `de_CH.UTF-8` are of `de`.
    pub fn of(code: &str) -> Option<Lang> {
        let whole = code.split(['.', '@']).next().unwrap_or_default().replace('_', "-");
        let language = whole.split('-').next().unwrap_or_default();
        let find = |code: &str| Lang::all().find(|l| l.is().code.eq_ignore_ascii_case(code));
        find(&whole).or_else(|| find(language))
    }
}

/// The language that is picked: one of them, or the one of the system.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Pick {
    #[default]
    System,
    Of(Lang),
}

impl Pick {
    pub fn lang(self) -> Lang {
        match self {
            Pick::System => system(),
            Pick::Of(lang) => lang,
        }
    }
}

/// As its code, and as a text without one for that of the system. One that this version does not have
/// is the system's, too.
impl Serialize for Pick {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(match self {
            Pick::System => "",
            Pick::Of(lang) => lang.is().code,
        })
    }
}

impl<'de> Deserialize<'de> for Pick {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Pick, D::Error> {
        Ok(Lang::of(&String::deserialize(d)?).map_or(Pick::System, Pick::Of))
    }
}

/// What is kept of all this between runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocaleSettings {
    pub language: Pick,
    /// What is before the decimals of a number that is shown.
    pub decimal: Decimal,
    /// How tables are written for a spreadsheet.
    pub sheet: Sheet,
}

/// The language, and how numbers are written in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Locale {
    pub lang: Lang,
    pub decimal: Decimal,
}

impl Locale {
    pub const ENGLISH: Locale = Locale { lang: Lang::ENGLISH, decimal: Decimal::Point };
}

impl From<LocaleSettings> for Locale {
    fn from(s: LocaleSettings) -> Locale {
        Locale { lang: s.language.lang(), decimal: s.decimal }
    }
}

thread_local! {
    static CURRENT: Cell<Locale> = const { Cell::new(Locale::ENGLISH) };
}

/// The one that this thread speaks.
pub fn current() -> Locale {
    CURRENT.get()
}

/// Have this thread speak `locale` from now on.
pub fn set(locale: Locale) {
    CURRENT.set(locale);
}

/// `what` with this thread speaking `locale` meanwhile.
pub fn with<T>(locale: Locale, what: impl FnOnce() -> T) -> T {
    struct Back(Locale);
    impl Drop for Back {
        fn drop(&mut self) {
            CURRENT.set(self.0);
        }
    }
    let _back = Back(CURRENT.replace(locale));
    what()
}

/// `what` in English and with decimal points, whatever the user has: for what a program reads, as the
/// model of the AI is one.
pub fn in_english<T>(what: impl FnOnce() -> T) -> T {
    with(Locale::ENGLISH, what)
}

// --- the texts -------------------------------------------------------------------------------------

struct Texts {
    bundle: FluentBundle<FluentResource>,
    /// Those with nothing to be filled in, made once and for all.
    fixed: HashMap<String, &'static str>,
}

impl Texts {
    fn of(language: &Language) -> Texts {
        let id = language.code.parse().expect("a language has a valid code");
        let mut bundle = FluentBundle::new_concurrent(vec![id]);
        // Marks around what is filled in, for writing in two directions, which egui has no letters for.
        bundle.set_use_isolating(false);
        let added = bundle.add_function("LOWER", lower);
        debug_assert!(added.is_ok(), "{added:?}");
        let mut found = Vec::new();
        for (name, text) in language.files {
            // What can be read of a file is there; a test says that all of it can.
            let file =
                FluentResource::try_new((*text).to_owned()).unwrap_or_else(|(file, wrong)| {
                    debug_assert!(false, "{name}: {wrong:?}");
                    file
                });
            for entry in file.entries() {
                let fluent_syntax::ast::Entry::Message(m) = entry else { continue };
                if let Some(value) = &m.value {
                    found.extend(is_fixed(value).then(|| m.id.name.to_owned()));
                }
                let fixed = m.attributes.iter().filter(|a| is_fixed(&a.value));
                found.extend(fixed.map(|a| format!("{}.{}", m.id.name, a.id.name)));
            }
            bundle.add_resource_overriding(file);
        }
        let mut texts = Texts { bundle, fixed: HashMap::new() };
        let leaked = |id: String| {
            let text = texts.format(&id, None)?;
            Some((id, &*Box::leak(text.into_boxed_str())))
        };
        texts.fixed = found.into_iter().filter_map(leaked).collect();
        texts
    }

    /// A message, or `message.attribute`, with `args` in it.
    fn format(&self, id: &str, args: Option<&FluentArgs<'_>>) -> Option<String> {
        let (name, attribute) = id.split_once('.').map_or((id, None), |(m, a)| (m, Some(a)));
        let message = self.bundle.get_message(name)?;
        let pattern = match attribute {
            Some(attribute) => message.get_attribute(attribute)?.value(),
            None => message.value()?,
        };
        let mut wrong = Vec::new();
        let text = self.bundle.format_pattern(pattern, args, &mut wrong);
        debug_assert!(wrong.is_empty(), "{id}: {wrong:?}");
        Some(text.into_owned())
    }
}

/// For languages that write in small letters in a sentence what they capitalise as a label.
fn lower<'a>(given: &[FluentValue<'a>], _: &FluentArgs<'_>) -> FluentValue<'a> {
    match given {
        [FluentValue::String(text)] => FluentValue::String(text.to_lowercase().into()),
        _ => FluentValue::Error,
    }
}

/// Whether nothing is filled into a text.
fn is_fixed(pattern: &fluent_syntax::ast::Pattern<&str>) -> bool {
    use fluent_syntax::ast::{Expression, InlineExpression, PatternElement};
    pattern.elements.iter().all(|element| match element {
        PatternElement::TextElement { .. } => true,
        PatternElement::Placeable { expression: Expression::Inline(inline) } => {
            matches!(inline, InlineExpression::StringLiteral { .. })
        }
        PatternElement::Placeable { .. } => false,
    })
}

/// The texts of a language, read when it is first spoken.
fn texts(lang: Lang) -> &'static Texts {
    static ALL: [OnceLock<Texts>; LANGUAGES.len()] = [const { OnceLock::new() }; LANGUAGES.len()];
    ALL[lang.0].get_or_init(|| Texts::of(lang.is()))
}

/// The languages to look in, the one that is spoken first.
fn looked_in() -> impl Iterator<Item = &'static Texts> {
    let lang = current().lang;
    std::iter::once(lang).chain((lang != Lang::ENGLISH).then_some(Lang::ENGLISH)).map(texts)
}

/// All texts in the language that is spoken that have nothing to be filled in.
pub(crate) fn own() -> std::collections::BTreeSet<&'static str> {
    looked_in().next().into_iter().flat_map(|t| t.fixed.values().copied()).collect()
}

/// A text that has nothing to be filled in; [`tr!`](crate::tr) is how it is asked for.
pub fn text(id: &'static str) -> &'static str {
    let found = looked_in().find_map(|t| t.fixed.get(id).copied());
    debug_assert!(found.is_some(), "there is no text {id}");
    found.unwrap_or(id)
}

/// A text with `args` in it.
pub fn text_with(id: &str, args: &FluentArgs<'_>) -> String {
    let found = looked_in().find_map(|t| t.format(id, Some(args)));
    debug_assert!(found.is_some(), "there is no text {id}");
    found.unwrap_or_else(|| id.to_owned())
}

/// What can be filled into a text: a text, or a whole number, which also says which plural it is.
/// Others are written by [`crate::text`] first, so that they are written as everywhere.
pub trait Fill {
    fn fill(&self) -> FluentValue<'static>;
}

impl<T: Fill + ?Sized> Fill for &T {
    fn fill(&self) -> FluentValue<'static> {
        (**self).fill()
    }
}

macro_rules! fill {
    (texts: $($text:ty),+; numbers: $($number:ty),+) => {
        $(impl Fill for $text {
            fn fill(&self) -> FluentValue<'static> {
                FluentValue::String(self.to_string().into())
            }
        })+
        $(impl Fill for $number {
            fn fill(&self) -> FluentValue<'static> {
                FluentValue::from(*self)
            }
        })+
    };
}
fill! {
    texts: str, String, Spoken, Cow<'_, str>, char, std::path::Display<'_>, std::io::Error;
    numbers: u8, i32, i64, u16, u32, u64, usize
}

/// A text in the language that is spoken, by the id of its message. With nothing to fill in it is a
/// `&'static str`, and else a `String`: `tr!("copied", name = name, of = count)`. What is filled in is
/// only looked at, as by `format!`.
#[macro_export]
macro_rules! tr {
    ($id:literal) => {
        $crate::i18n::text($id)
    };
    ($id:literal, $($name:ident = $value:expr),+ $(,)?) => {{
        let mut args = $crate::i18n::Args::new();
        $(args.set(stringify!($name), $crate::i18n::Fill::fill(&$value));)+
        $crate::i18n::text_with($id, &args)
    }};
}

/// For [`tr!`](crate::tr).
pub use fluent_bundle::FluentArgs as Args;

/// A part of a text that is taken apart: what it says itself, or one of the places in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    Place(usize),
}

/// A text with places in it, taken apart at them, for names in it that are drawn in a way of their
/// own. Each language has them in the order it needs.
pub fn around<'a>(id: &str, places: impl Iterator<Item = &'a str>) -> Vec<Piece> {
    /// Letters nobody writes stand for the places, from this one on.
    const FIRST: u32 = 0xe000;
    let mut args = FluentArgs::new();
    let mut many = 0;
    for (letter, place) in (FIRST..).zip(places) {
        args.set(place.to_owned(), char::from_u32(letter).map_or(String::new(), String::from));
        many += 1;
    }
    let mut pieces = Vec::new();
    let mut text = String::new();
    for c in text_with(id, &args).chars() {
        match u32::from(c).checked_sub(FIRST).filter(|&i| i < many) {
            Some(i) => {
                if !text.is_empty() {
                    pieces.push(Piece::Text(std::mem::take(&mut text)));
                }
                pieces.push(Piece::Place(i as usize));
            }
            None => text.push(c),
        }
    }
    if !text.is_empty() {
        pieces.push(Piece::Text(text));
    }
    pieces
}

// --- texts that are not the app's ------------------------------------------------------------------

/// A text of a script with those it has for it in other languages: it reads as the one in the
/// language that is spoken, or else as it was written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spoken {
    original: Arc<str>,
    others: Option<Arc<[(Lang, String)]>>,
}

impl Spoken {
    pub fn new(original: impl Into<Arc<str>>, others: Vec<(Lang, String)>) -> Spoken {
        let others = Some(others).filter(|others| !others.is_empty()).map(Arc::from);
        Spoken { original: original.into(), others }
    }

    /// One of the app's own texts, to go with those of scripts.
    pub fn ours(id: &'static str) -> Spoken {
        let others = Lang::all().filter(|&lang| lang != Lang::ENGLISH);
        let in_it = |lang| with(Locale { lang, ..Locale::ENGLISH }, || text(id).to_owned());
        Spoken::new(in_it(Lang::ENGLISH), others.map(|lang| (lang, in_it(lang))).collect())
    }

    /// As it was written: what it is known by, whatever is spoken.
    pub fn original(&self) -> &str {
        &self.original
    }

    /// In the language that is spoken, if it was translated to that.
    pub fn translated(&self) -> Option<&str> {
        self.of(current().lang)
    }

    fn of(&self, lang: Lang) -> Option<&str> {
        let mut others = self.others.iter().flat_map(|others| others.iter());
        others.find(|(of, _)| *of == lang).map(|(_, text)| text.as_str())
    }

    pub fn as_str(&self) -> &str {
        self.in_language(current().lang)
    }

    pub fn in_language(&self, lang: Lang) -> &str {
        self.of(lang).unwrap_or(&self.original)
    }

    /// All of them, the original first.
    pub fn every(&self) -> impl Iterator<Item = &str> {
        let others = self.others.iter().flat_map(|others| others.iter());
        std::iter::once(self.original()).chain(others.map(|(_, text)| text.as_str()))
    }
}

impl std::ops::Deref for Spoken {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl std::fmt::Display for Spoken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.pad(self.as_str())
    }
}

impl From<&str> for Spoken {
    fn from(original: &str) -> Spoken {
        Spoken::new(original, Vec::new())
    }
}

impl From<String> for Spoken {
    fn from(original: String) -> Spoken {
        Spoken::new(original, Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;

    use fluent_syntax::ast::{Entry, Expression, InlineExpression, Pattern, PatternElement};
    use fluent_syntax::ast::{Variant, VariantKey};

    use super::*;

    /// What a text needs: what is filled into it, and what it tells apart by that.
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    struct Needs {
        given: BTreeSet<String>,
        /// The words that a text is chosen by, but for the one that stands for all others.
        cases: BTreeMap<String, BTreeSet<String>>,
    }

    impl Needs {
        fn read(&mut self, pattern: &Pattern<String>) {
            for element in &pattern.elements {
                if let PatternElement::Placeable { expression } = element {
                    self.expression(expression);
                }
            }
        }

        fn expression(&mut self, of: &Expression<String>) {
            match of {
                Expression::Inline(inline) => self.inline(inline),
                Expression::Select { selector, variants } => {
                    self.inline(selector);
                    if let InlineExpression::VariableReference { id } = selector {
                        let words = variants.iter().filter_map(word);
                        self.cases.entry(id.name.clone()).or_default().extend(words);
                    }
                    variants.iter().for_each(|v| self.read(&v.value));
                }
            }
        }

        fn inline(&mut self, of: &InlineExpression<String>) {
            match of {
                InlineExpression::VariableReference { id } => {
                    _ = self.given.insert(id.name.clone())
                }
                InlineExpression::Placeable { expression } => self.expression(expression),
                InlineExpression::FunctionReference { arguments, .. } => {
                    arguments.positional.iter().for_each(|a| self.inline(a));
                }
                _ => {}
            }
        }
    }

    /// The word a variant is for. Languages differ in their plurals, which are none.
    fn word(of: &Variant<String>) -> Option<String> {
        const PLURALS: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];
        match &of.key {
            VariantKey::Identifier { name } if !PLURALS.contains(&name.as_str()) => {
                Some(name.clone())
            }
            _ => None,
        }
    }

    /// The texts of a language, those of attributes too, by the area they are in.
    fn read(language: &Language) -> BTreeMap<String, Needs> {
        let mut all = BTreeMap::new();
        for (file, text) in language.files {
            let area = file.split(['/', '.']).nth(1).unwrap();
            let file = fluent_syntax::parser::parse((*text).to_owned())
                .unwrap_or_else(|(_, wrong)| panic!("{} {area}: {wrong:?}", language.code));
            for entry in file.body {
                let message = match entry {
                    Entry::Message(message) => message,
                    Entry::Comment(_) | Entry::GroupComment(_) | Entry::ResourceComment(_) => {
                        continue
                    }
                    other => panic!("{} {area}: {other:?}", language.code),
                };
                let id = message.id.name;
                assert!(
                    id.split('-').next() == Some(area),
                    "{} {area}: {id} is of another file",
                    language.code
                );
                let own = message.value.map(|value| (id.clone(), value));
                let attributes = message
                    .attributes
                    .into_iter()
                    .map(|a| (format!("{id}.{}", a.id.name), a.value));
                for (id, value) in own.into_iter().chain(attributes) {
                    let mut needs = Needs::default();
                    needs.read(&value);
                    needs.cases.retain(|_, words| !words.is_empty());
                    assert!(
                        all.insert(id.clone(), needs).is_none(),
                        "{}: {id} is there twice",
                        language.code
                    );
                }
            }
        }
        all
    }

    /// The sources of the viewer, those of its tests left out.
    fn sources() -> Vec<(String, String)> {
        fn look(folder: &Path, out: &mut Vec<(String, String)>) {
            for entry in std::fs::read_dir(folder).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    look(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    out.push((path.display().to_string(), std::fs::read_to_string(&path).unwrap()));
                }
            }
        }
        let mut out = Vec::new();
        look(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut out);
        out
    }

    /// Where the text literal ends that begins at `at`, after its quote.
    fn end_of_text(source: &[u8], mut at: usize) -> usize {
        at += 1;
        while source[at] != b'"' {
            at += if source[at] == b'\\' { 2 } else { 1 };
        }
        at + 1
    }

    /// The calls of `tr!` with a text in them: the id, and what is filled in.
    fn calls(source: &str) -> Vec<(String, BTreeSet<String>)> {
        let bytes = source.as_bytes();
        let mut out = Vec::new();
        for (at, _) in source.match_indices("tr!(") {
            // It is the end of `include_str!` as well.
            if at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_') {
                continue;
            }
            let mut at = at + 4;
            while bytes[at].is_ascii_whitespace() {
                at += 1;
            }
            if bytes[at] != b'"' {
                continue;
            }
            let end = end_of_text(bytes, at);
            let id = source[at + 1..end - 1].to_owned();
            let (mut depth, mut names, mut begins) = (0, BTreeSet::new(), None);
            at = end;
            loop {
                match bytes[at] {
                    b'"' => {
                        at = end_of_text(bytes, at);
                        continue;
                    }
                    // A letter, and not a lifetime.
                    b'\'' if bytes[at + 1] == b'\\' || bytes[at + 2] == b'\'' => {
                        at += 2;
                        while bytes[at] != b'\'' {
                            at += 1;
                        }
                    }
                    b'(' | b'[' | b'{' => depth += 1,
                    b')' | b']' | b'}' if depth == 0 => break,
                    b')' | b']' | b'}' => depth -= 1,
                    b',' if depth == 0 => begins = Some(at + 1),
                    b'=' if depth == 0 => {
                        if let Some(from) = begins.take() {
                            names.insert(source[from..at].trim().to_owned());
                        }
                    }
                    _ => {}
                }
                at += 1;
            }
            out.push((id, names));
        }
        out
    }

    #[test]
    fn every_language_has_every_text_with_the_same_in_it() {
        let english = read(Lang::ENGLISH.is());
        let mut wrong = Vec::new();
        for lang in Lang::all().filter(|&lang| lang != Lang::ENGLISH) {
            let code = lang.is().code;
            let other = read(lang.is());
            for (id, needs) in &english {
                match other.get(id) {
                    None => wrong.push(format!("{code} has no {id}")),
                    Some(has) if has != needs => {
                        wrong.push(format!("{code}: {id} needs {has:?}, in English {needs:?}"));
                    }
                    Some(_) => {}
                }
            }
            let more = other.keys().filter(|id| !english.contains_key(*id));
            wrong.extend(more.map(|id| format!("English has no {id}, which {code} has")));
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn every_text_that_is_asked_for_is_there_and_every_one_there_is_asked_for() {
        let english = read(Lang::ENGLISH.is());
        let sources = sources();
        let mut wrong = Vec::new();
        for (path, source) in sources.iter().filter(|(path, _)| !path.contains("i18n")) {
            for (id, given) in calls(source) {
                match english.get(&id) {
                    None => wrong.push(format!("{path}: there is no {id}")),
                    Some(needs) if needs.given != given => {
                        wrong.push(format!(
                            "{path}: {id} is given {given:?}, needs {:?}",
                            needs.given
                        ));
                    }
                    Some(_) => {}
                }
            }
        }
        let written = |id: &str| {
            let quoted = format!("\"{id}\"");
            sources.iter().any(|(_, source)| source.contains(&quoted))
        };
        let unused = english.keys().filter(|id| !written(id));
        wrong.extend(unused.map(|id| format!("nothing asks for {id}")));
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn no_text_has_a_letter_that_the_fonts_have_not() {
        let ctx = egui::Context::default();
        crate::carbon::install(&ctx);
        let mut out = String::new();
        let drawn = ctx.run_ui(egui::RawInput::default(), |ui| {
            let font = crate::carbon::sans(crate::carbon::BODY);
            for language in &LANGUAGES {
                for (area, text) in language.files {
                    for c in text.chars().filter(|c| !c.is_control()) {
                        if !ui.fonts_mut(|f| f.has_glyph(&font, c)) {
                            out.push_str(&format!("{} {area}: {c:?}\n", language.code));
                        }
                    }
                }
            }
        });
        drawn.drop_without_applying_deltas();
        assert!(out.is_empty(), "{out}");
    }

    #[test]
    fn a_language_is_spoken_while_it_is_set_and_only_there() {
        let german = Lang::of("de-CH").unwrap();
        let discard = || crate::tr!("common-discard");
        assert_eq!(discard(), "Discard");
        with(Locale { lang: german, ..current() }, || {
            assert_eq!(discard(), "Verwerfen");
            assert_eq!(in_english(discard), "Discard");
            assert_eq!(std::thread::spawn(discard).join().unwrap(), "Discard");
        });
        assert_eq!(discard(), "Discard");
    }

    #[test]
    fn numbers_have_their_plural() {
        let german = Locale { lang: Lang::of("de").unwrap(), ..Locale::default() };
        let more = |n: usize| crate::tr!("map-others", n = n);
        assert_eq!(more(1), "Also for 1 other time of the file");
        assert_eq!(more(0), "Also for 0 other times of the file");
        assert_eq!(more(1200), "Also for 1200 other times of the file");
        with(german, || {
            assert_eq!(more(1), "Auch für 1 weitere Zeitachse der Datei");
            assert_eq!(more(2), "Auch für 2 weitere Zeitachsen der Datei");
        });
    }

    #[test]
    fn names_are_where_a_language_has_their_place() {
        let pieces = || around("kpi-value-of", ["kpi", "it"].into_iter());
        let text = |text: &str| Piece::Text(text.to_owned());
        assert_eq!(pieces(), [Piece::Place(0), text(" of "), Piece::Place(1)]);
        let german = Locale { lang: Lang::of("de").unwrap(), ..Locale::default() };
        with(german, || assert!(pieces().contains(&Piece::Place(1))));
    }
}
