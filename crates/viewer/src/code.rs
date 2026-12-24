//! Python in colours: the source of scripts, and what the AI writes. What a word is, `syntect` tells
//! by the syntax in `assets/syntax`; the colours are [`Syntax`] of Carbon's tokens.
//!
//! A long file takes longer than a frame has. It is gone through for a few milliseconds in each, and
//! what was not reached yet is in the colour of any text until then.

use std::ops::Range;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use egui::text::{LayoutJob, LayoutSection, TextFormat};
use egui::{Color32, FontId, Id, Ui};
use syntect::parsing::{
    ParseState, Scope, ScopeStack, SyntaxDefinition, SyntaxReference, SyntaxSet, SyntaxSetBuilder,
};

use crate::carbon::{self, Tokens};

const PYTHON: &str = include_str!("../assets/syntax/Python.sublime-syntax");

/// How long a frame may take over it.
const PATIENCE: Duration = Duration::from_millis(4);

/// What a piece of a program is, as far as it has a colour of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    /// What decides where it goes on: `if`, `return`, `import`.
    Control,
    /// `def`, `class`, `and`, `None`.
    Keyword,
    /// What is called, and what a function is called where it is made.
    Function,
    /// A type, a class, a decorator, and `self`.
    Type,
    Text,
    /// What in a text stands for something else: `\n`, `%s`, `{x:.3f}`.
    Escape,
    Number,
    Comment,
    Operator,
}

impl Role {
    pub const ALL: [Role; 9] = [
        Role::Control,
        Role::Keyword,
        Role::Function,
        Role::Type,
        Role::Text,
        Role::Escape,
        Role::Number,
        Role::Comment,
        Role::Operator,
    ];

    pub fn colour(self, t: &Tokens) -> Color32 {
        let s = &t.syntax;
        match self {
            Role::Control => s.control_keyword,
            Role::Keyword => s.keyword,
            Role::Function => s.function,
            Role::Type => s.type_name,
            Role::Text => s.string,
            Role::Escape => s.escape,
            Role::Number => s.number,
            Role::Comment => s.comment,
            Role::Operator => s.operator,
        }
    }
}

/// What the scopes of the syntax are, the first that fits counting. Without a role what is around it
/// decides: a quotation mark is of its text.
const ROLES: [(&str, Option<Role>); 38] = [
    ("comment", Some(Role::Comment)),
    ("punctuation.definition.comment", Some(Role::Comment)),
    ("punctuation.definition.string", Some(Role::Text)),
    ("punctuation.definition.annotation", Some(Role::Type)),
    ("punctuation.definition.numeric", Some(Role::Number)),
    ("punctuation.definition.integer", Some(Role::Number)),
    ("punctuation.separator.decimal", Some(Role::Number)),
    ("punctuation.definition.placeholder", Some(Role::Escape)),
    ("punctuation.section.interpolation", Some(Role::Escape)),
    ("punctuation", Some(Role::Operator)),
    ("storage.type.string", Some(Role::Keyword)),
    ("storage.type.numeric", Some(Role::Number)),
    ("storage.modifier.conversion", Some(Role::Escape)),
    ("storage", Some(Role::Keyword)),
    ("constant.character.escape", Some(Role::Escape)),
    ("constant.other", Some(Role::Escape)),
    ("variable.other.placeholder", Some(Role::Escape)),
    ("constant.numeric", Some(Role::Number)),
    ("constant.language", Some(Role::Keyword)),
    ("keyword.control", Some(Role::Control)),
    ("keyword.other", Some(Role::Control)),
    ("keyword.operator.logical", Some(Role::Keyword)),
    ("keyword.operator", Some(Role::Operator)),
    ("entity.name.function", Some(Role::Function)),
    ("variable.function", Some(Role::Function)),
    ("support.function", Some(Role::Function)),
    ("entity.name.class", Some(Role::Type)),
    ("entity.other.inherited-class", Some(Role::Type)),
    ("support.type", Some(Role::Type)),
    ("support.variable", Some(Role::Type)),
    ("variable.annotation", Some(Role::Type)),
    ("variable.language", Some(Role::Type)),
    // A keyword where the syntax does not expect one: it is one all the same.
    ("invalid.illegal.name", Some(Role::Control)),
    // Nothing is said to be wrong: Python does that, and what an AI is writing is not whole yet.
    ("invalid", None),
    ("meta", None),
    ("source", None),
    ("text", None),
    ("string", Some(Role::Text)),
];

struct Python {
    set: SyntaxSet,
    roles: Vec<(Scope, Option<Role>)>,
}

impl Python {
    fn syntax(&self) -> &SyntaxReference {
        self.set.find_syntax_by_name("Python").expect("it is the one there is")
    }

    /// What something is with these scopes, the innermost of them last.
    fn role(&self, scopes: &[Scope]) -> Option<Role> {
        let of = |scope: &Scope| self.roles.iter().find(|(of, _)| of.is_prefix_of(*scope))?.1;
        scopes.iter().rev().find_map(of)
    }
}

/// Read when there is something to colour, and not at the start.
static SYNTAX: LazyLock<Python> = LazyLock::new(|| {
    let python = SyntaxDefinition::load_from_str(PYTHON, true, None);
    let mut all = SyntaxSetBuilder::new();
    all.add_plain_text_syntax();
    all.add(python.expect("the syntax of Python can be read"));
    let roles = ROLES.map(|(scope, role)| (Scope::new(scope).expect("a scope"), role));
    Python { set: all.build(), roles: roles.into() }
});

/// Whether what a block of code says it is in is Python.
pub fn is_python(language: &str) -> bool {
    let name = language.split([' ', ',', '{']).next().unwrap_or_default();
    ["python", "py", "python3", "py3"].iter().any(|of| name.eq_ignore_ascii_case(of))
}

/// A program, as far as it was gone through.
struct Gone {
    text: String,
    /// What was gone through: whole lines from the beginning.
    done: usize,
    state: ParseState,
    scopes: ScopeStack,
    /// What there is in that, one after the other without gaps.
    pieces: Vec<(Range<usize>, Option<Role>)>,
}

impl Gone {
    fn new() -> Gone {
        let state = ParseState::new(SYNTAX.syntax());
        let scopes = ScopeStack::new();
        Gone { text: String::new(), done: 0, state, scopes, pieces: Vec::new() }
    }

    /// Have it be of `text`. What it begins with as before is not gone through again: an answer of
    /// the AI grows with every frame.
    fn be_of(&mut self, text: &str) {
        if self.text == text {
            return;
        }
        let kept = self.text.as_bytes().get(..self.done).unwrap_or_default();
        // The last line may go on.
        if !text.as_bytes().starts_with(kept) || (!kept.is_empty() && !kept.ends_with(b"\n")) {
            *self = Gone::new();
        }
        text.clone_into(&mut self.text);
    }

    /// Go on for as long as there is `patience`. Whether that was all of it.
    fn go_on(&mut self, patience: Duration) -> bool {
        let began = Instant::now();
        while self.done < self.text.len() {
            let rest = &self.text[self.done..];
            let line = rest.split_inclusive('\n').next().unwrap_or(rest);
            // What cannot be told has the colour of any text.
            let found = self.state.parse_line(line, &SYNTAX.set).unwrap_or_default();
            let mut at = 0;
            for (to, change) in found {
                let to = to.min(line.len());
                push(&mut self.pieces, self.done + at..self.done + to, &self.scopes);
                at = to;
                let _ = self.scopes.apply(&change);
            }
            push(&mut self.pieces, self.done + at..self.done + line.len(), &self.scopes);
            self.done += line.len();
            if began.elapsed() > patience {
                break;
            }
        }
        self.done == self.text.len()
    }

    fn job(&self, t: &Tokens, font: &FontId) -> LayoutJob {
        let section = |range: Range<usize>, role: Option<Role>| {
            let colour = role.map_or(t.text_primary, |role| role.colour(t));
            let format = TextFormat::simple(font.clone(), colour);
            let byte_range = egui::text::ByteIndex(range.start)..egui::text::ByteIndex(range.end);
            LayoutSection { leading_space: 0.0, byte_range, format }
        };
        let mut sections: Vec<LayoutSection> =
            self.pieces.iter().map(|(range, role)| section(range.clone(), *role)).collect();
        if self.done < self.text.len() || sections.is_empty() {
            sections.push(section(self.done..self.text.len(), None));
        }
        LayoutJob { text: self.text.clone(), sections, ..LayoutJob::default() }
    }
}

/// Another piece, or more of the last one.
fn push(pieces: &mut Vec<(Range<usize>, Option<Role>)>, range: Range<usize>, scopes: &ScopeStack) {
    if range.is_empty() {
        return;
    }
    let role = SYNTAX.role(scopes.as_slice());
    match pieces.last_mut() {
        Some((last, of)) if *of == role && last.end == range.start => last.end = range.end,
        _ => pieces.push((range, role)),
    }
}

/// Python as it is laid out in `font`. What is known of it is kept for the next frame under `id`.
pub fn python(ui: &Ui, id: Id, text: &str, font: &FontId) -> LayoutJob {
    type Kept = Arc<Mutex<Option<Gone>>>;
    let kept = ui.data_mut(|d| d.get_temp_mut_or_default::<Kept>(id.with("python")).clone());
    let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
    let gone = kept.get_or_insert_with(Gone::new);
    gone.be_of(text);
    if !gone.go_on(PATIENCE) {
        ui.ctx().request_repaint();
    }
    gone.job(carbon::of(ui), font)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colourmap::contrast;

    fn gone(text: &str) -> Gone {
        let mut gone = Gone::new();
        gone.be_of(text);
        assert!(gone.go_on(Duration::MAX));
        gone
    }

    /// The words of a program that are in the colour of `role`.
    fn words(text: &str, role: Role) -> Vec<String> {
        let gone = gone(text);
        let of = gone.pieces.iter().filter(|(_, is)| *is == Some(role));
        of.flat_map(|(range, _)| text[range.clone()].split_whitespace().map(str::to_owned))
            .collect()
    }

    #[test]
    fn a_script_is_taken_apart() {
        let text = r##""""What it does."""

import numpy as np

NAME = "Mean"


def process(series, window=21, ends=None):
    # A comment.
    if window == 1 and not ends:
        return np.mean(series.values)
    return "%.3f\n" % 0.5
"##;
        assert_eq!(words(text, Role::Control), ["import", "as", "if", "return", "return"]);
        assert_eq!(words(text, Role::Keyword), ["def", "None", "and", "not"]);
        assert_eq!(words(text, Role::Function), ["process", "mean"]);
        assert_eq!(words(text, Role::Number), ["21", "1", "0.5"]);
        assert_eq!(words(text, Role::Escape), ["%.3f\\n"]);
        assert_eq!(words(text, Role::Text), ["\"Mean\"", "\"", "\""]);
        let said = ["\"\"\"What", "it", "does.\"\"\"", "#", "A", "comment."];
        assert_eq!(words(text, Role::Comment), said);
    }

    #[test]
    fn what_python_has_gained_is_known() {
        let control = |text: &str| words(text, Role::Control);
        let matches = r#"match given.kind:
    case "line" | "bar" as kind if kind:
        pass
    case _:
        pass
    case (1, 2):
        pass
"#;
        let is = ["match", "case", "as", "if", "pass", "case", "pass", "case", "pass"];
        assert_eq!(control(matches), is);
        // They are names like any other elsewhere.
        for names in ["match = re.match(a)\n", "case.x = 1\n", "match(a, b)\n", "x = match\n"] {
            assert_eq!(control(names), Vec::<String>::new(), "{names}");
        }
        assert_eq!(words("type Pair = tuple[int, int]\n", Role::Keyword), ["type"]);
        assert_eq!(words("print(type(a))\n", Role::Function), ["print", "type"]);
        assert_eq!(control("try:\n    a()\nexcept* ValueError:\n    pass\n")[1], "except*");
        // An assignment in a condition does not end it.
        let walrus = "if n := len(a):\n    pass\nwhile (b := f(n)) > 3:\n    pass\n";
        assert_eq!(control(walrus), ["if", "pass", "while", "pass"]);
        assert_eq!(words(walrus, Role::Function), ["len", "f"]);
        let typed = "def first[T](of: list[T]) -> T:\n    return of[0]\n";
        assert_eq!(words(typed, Role::Function), ["first"]);
        assert_eq!(control(typed), ["return"]);
    }

    #[test]
    fn a_text_ends_where_it_does() {
        // Whatever is in it: what comes after is known for what it is.
        for text in [
            r#"f"{d["a"]:>8.3f} {x!r}""#,
            r#"f"{{no}} {f"{1 + 1}"}""#,
            r#"r"\"x\d+""#,
            r"rb'\x00'",
            r##"r"(?x) # not a comment""##,
            "'''a\nb'''",
            r#"u"\u00b5""#,
            r#""SELECT 'a'""#,
            r#"t"{a}""#,
            "\"a\\\nb\"",
        ] {
            let text = format!("x = {text}\nreturn 7\n");
            assert_eq!(words(&text, Role::Control), ["return"], "{text}");
            assert_eq!(words(&text, Role::Comment), Vec::<String>::new(), "{text}");
            assert_eq!(words(&text, Role::Number).last().unwrap(), "7", "{text}");
        }
    }

    #[test]
    fn nothing_of_a_text_is_lost() {
        let examples = crate::post::EXAMPLES.iter().filter(|(name, _)| name.ends_with(".py"));
        let host = ("host.py", include_str!("post/host.py"));
        let odd = ("odd", "a = \"\u{b5}\n)]} \\ x\r\n\tif");
        for (name, text) in examples.copied().chain([host, odd, ("empty", "")]) {
            let gone = gone(text);
            let mut at = 0;
            for (range, _) in &gone.pieces {
                assert_eq!(range.start, at, "{name}");
                assert!(text.is_char_boundary(range.end), "{name}");
                at = range.end;
            }
            assert_eq!(at, text.len(), "{name}");
            let job = gone.job(carbon::tokens(false), &carbon::mono(12.0));
            assert_eq!(job.text, *text);
            assert_eq!(job.sections.last().unwrap().byte_range.end.0, text.len(), "{name}");
        }
    }

    #[test]
    fn a_text_that_grows_is_gone_on_with() {
        let text = include_str!("post/host.py");
        let whole = gone(text).pieces;
        let mut grows = Gone::new();
        let mut to = 0;
        while to < text.len() {
            to = (to + 997).min(text.len());
            grows.be_of(&text[..text.floor_char_boundary(to)]);
            // Not all of it is reached each time.
            grows.go_on(Duration::ZERO);
        }
        assert!(grows.done < text.len());
        while !grows.go_on(Duration::ZERO) {}
        assert_eq!(grows.pieces, whole);
        // Another one, and a last line that went on.
        grows.be_of("x = 1");
        grows.go_on(Duration::MAX);
        grows.be_of("x = 12\n");
        grows.go_on(Duration::MAX);
        assert_eq!(grows.pieces, gone("x = 12\n").pieces);
    }

    #[test]
    fn every_colour_can_be_read() {
        for dark in [false, true] {
            let t = carbon::tokens(dark);
            for ground in [t.field_01, t.field_02] {
                // Lit from below, as what an AI wrote is, at its brightest.
                let lit = ground.blend(t.ai_aura_start_sm);
                for role in Role::ALL {
                    for ground in [ground, lit] {
                        let reads = contrast(role.colour(t), ground);
                        assert!(reads >= 4.5, "{role:?}, dark {dark}: {reads} on {ground:?}");
                    }
                }
            }
            let all: std::collections::HashSet<_> =
                Role::ALL.iter().map(|role| role.colour(t)).collect();
            assert_eq!(all.len(), Role::ALL.len(), "each has one of its own");
        }
    }

    #[test]
    fn a_block_says_what_it_is_in() {
        assert!(is_python("python") && is_python("Py") && is_python("python title=x.py"));
        assert!(!is_python("") && !is_python("json") && !is_python("pytb"));
    }
}
