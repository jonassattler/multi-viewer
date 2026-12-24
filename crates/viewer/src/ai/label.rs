//! What an AI had a part in, and how that is said: by a line in the script that it wrote
//! ([`written_by`]), and by Carbon's AI label wherever what the script makes is shown.
//!
//! The line is the viewer's to write, not the AI's, and a person's to take away: once they have
//! checked the script, or whenever they want. What is made from something that an AI had a part in
//! is marked as well, whoever wrote the script that makes it: its values are no better than those.

use egui::{Response, RichText, Ui};

use crate::app::{Action, App, Selection};
use crate::carbon::{self, Hint};
use crate::files::{FileId, SeriesKey};
use crate::post::{MadeOf, Order, DRAFT};
use crate::text::quoted;

/// What the line begins with. `host.py` looks for the same.
const LINE: &str = "AI_GENERATED";

/// The place of the line in a script: which of its bytes, and what it is set to.
fn line_in(text: &str) -> Option<(std::ops::Range<usize>, &str)> {
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let place = at..at + line.len();
        at = place.end;
        let rest = line.strip_prefix(LINE).map(|rest| rest.trim_start_matches([' ', '\t']));
        if let Some(value) = rest.and_then(|rest| rest.strip_prefix('=')) {
            return Some((place, value.trim()));
        }
    }
    None
}

/// What a script says of the AI it is by: which, and when. None if it is by none, or if a person
/// said that they checked it.
pub fn written_by(text: &str) -> Option<String> {
    let (_, value) = line_in(text)?;
    let inside = |quote: char| value.strip_prefix(quote)?.split(quote).next();
    match inside('"').or_else(|| inside('\'')) {
        Some("") => None,
        Some(by) => Some(quoted(by)),
        None => (!matches!(value, "None" | "False" | "0")).then(String::new),
    }
}

/// The script without the line.
pub fn checked(text: &str) -> String {
    let Some((mut line, _)) = line_in(text) else { return text.to_owned() };
    // With the empty line that was put after it.
    let rest = &text[line.end..];
    line.end +=
        rest.len() - rest.strip_prefix("\r\n").or(rest.strip_prefix('\n')).unwrap_or(rest).len();
    checked(&format!("{}{}", &text[..line.start], &text[line.end..]))
}

/// The script with the line, and with no other than that: after its docstring and what it imports
/// from the future, which have to come first.
pub fn marked(text: &str, by: &str) -> String {
    let text = checked(text);
    let by: String = by.chars().filter(|c| !c.is_control() && !matches!(c, '"' | '\\')).collect();
    let mut at = after_the_first(&text);
    // After the empty line there is, if there is one. Nothing else is changed: taking it away
    // leaves the script as it was, and what it made is still its own.
    if at > 0 {
        at += text[at..].len() - text[at..].strip_prefix('\n').unwrap_or(&text[at..]).len();
    }
    let (before, after) = text.split_at(at);
    let gap = if before.is_empty() || before.ends_with('\n') { "" } else { "\n" };
    format!("{before}{gap}{LINE} = \"{by}\"\n\n{after}")
}

/// Where in a script something can stand that is no docstring.
fn after_the_first(text: &str) -> usize {
    let line_end = |from: usize| text[from..].find('\n').map_or(text.len(), |n| from + n + 1);
    let mut at = 0;
    // Its comments, and what says how it is encoded.
    loop {
        let line = &text[at..line_end(at)];
        if at < text.len() && (line.trim().is_empty() || line.starts_with(['#', '\u{feff}'])) {
            at = line_end(at);
        } else {
            break;
        }
    }
    let first = at;
    let body = text[at..].trim_start_matches(['r', 'R', 'u', 'U']);
    let from = text.len() - body.len();
    let quote = ["\"\"\"", "'''", "\"", "'"].into_iter().find(|q| body.starts_with(q));
    let mut end = 0;
    if let Some(quote) = quote {
        let mut look = from + quote.len();
        while let Some(found) = text[look..].find(quote) {
            let close = look + found;
            let escaped = text[..close].chars().rev().take_while(|c| *c == '\\').count() % 2 == 1;
            look = close + quote.len();
            if !escaped {
                end = line_end(look);
                break;
            }
        }
    }
    let mut at = if end == 0 { first } else { end };
    // `from __future__ import` may stand further down only behind these.
    let mut look = at;
    while look < text.len() {
        let line = &text[look..line_end(look)];
        look = line_end(look);
        if line.starts_with("from __future__") {
            at = look;
        } else if !(line.trim().is_empty() || line.starts_with('#')) {
            break;
        }
    }
    // Nothing but comments: at its end.
    if end == 0 && at == first && first == text.len() {
        return text.len();
    }
    // Comments that are right over what follows stay there.
    if end == 0 && at == first {
        return text[..first].rfind("\n\n").map_or(0, |n| n + 2);
    }
    at
}

/// Why something is marked.
#[derive(Clone, Debug, PartialEq)]
pub struct AiMark {
    /// Which AI it was, and when, as the script says.
    pub by: String,
    /// The script, and its key.
    pub name: String,
    pub script: String,
    /// The result that script made, where what is marked was only made from that.
    pub through: Option<FileId>,
}

impl App {
    /// Whether an AI had a part in what a script made.
    pub fn is_by_ai(&self, id: FileId) -> bool {
        self.ai_mark(id).is_some()
    }

    /// Which part an AI had in what a script made: its script is by one, or that of what it was
    /// made from is.
    pub fn ai_mark(&self, id: FileId) -> Option<AiMark> {
        let mut at = id;
        // Each was made from one that was there before it: this ends.
        while let Some(d) = self.result(at) {
            if let Some(by) = &d.ai {
                return Some(AiMark {
                    by: by.clone(),
                    name: d.name.clone(),
                    script: d.script.clone(),
                    through: (at != id).then_some(at),
                });
            }
            at = d.source.file();
        }
        None
    }

    /// The same of what is to be made.
    pub fn would_be_by_ai(&self, order: &Order) -> bool {
        let script = self.post.script(&order.script).is_some_and(|s| s.ai.is_some());
        script || self.is_by_ai(order.source.file())
    }
}

/// What the popover of the label says of a result.
pub fn about(ui: &mut Ui, app: &App, id: FileId, acts: &mut Vec<Action>) {
    let Some(mark) = app.ai_mark(id) else { return };
    let from = mark.through.and_then(|through| {
        let key = app.result(through)?.key();
        Some((key, app.series_name(key).without_ai().to_string()))
    });
    let what = match &from {
        None => format!("The script \"{}\", which made this, was written by an AI.", mark.name),
        Some((_, name)) => format!(
            "This was made from \"{name}\", and the script \"{}\" that made that was written by \
             an AI.",
            mark.name
        ),
    };
    explain(ui, &what, &mark.by);
    ui.add_space(16.0);
    ui.horizontal(|ui| {
        let key = from.map(|(key, _)| key).or_else(|| app.result(id).map(|d| d.key()));
        // One that nobody saved is no file of the user's yet: it stays the AI's.
        let saved = !mark.script.starts_with(DRAFT);
        let (name, hint) = match saved {
            true => ("Review Script…", "Read it, and take the label away once you have checked it"),
            false => ("Show Script", "In the panel at the right, with what it made"),
        };
        if ui.add(carbon::Button::ghost(name).size(carbon::Size::Sm)).hint(hint).clicked() {
            match saved {
                true => acts.push(Action::ReviewScript(mark.script.clone())),
                false => acts.extend(key.map(|key| Action::Select(Selection::Series(key)))),
            }
            ui.close();
        }
    });
}

/// Carbon's explanation of what an AI made: that it is, what it is, and by which.
pub fn explain(ui: &mut Ui, what: &str, by: &str) {
    let t = carbon::of(ui);
    ui.spacing_mut().item_spacing.y = 4.0;
    ui.label(RichText::new("AI Explained").size(carbon::LABEL).color(t.text_secondary));
    ui.label(RichText::new("AI-Generated").font(carbon::sans(carbon::HEADING)));
    ui.add_space(8.0);
    ui.label(what);
    ui.label("Check what it does before you rely on what it says.");
    if !by.is_empty() {
        ui.add_space(12.0);
        ui.label(RichText::new("Written by").size(carbon::LABEL).color(t.text_secondary));
        ui.label(RichText::new(by).font(carbon::semibold(carbon::BODY)));
    }
}

/// What a file, a series or what a script made of it is marked with, if it is; `rect` is where.
pub fn label_of(
    ui: &Ui,
    app: &App,
    key: SeriesKey,
    rect: egui::Rect,
    acts: &mut Vec<Action>,
) -> Response {
    let id = ui.scope_id().with(("ai label", key.file));
    let response = carbon::ai_label_at(ui, rect, id, |ui| about(ui, app, key.file, acts));
    response.hint("An AI had a part in this: click to see which")
}

/// Whether something is a result that an AI had a part in.
pub fn is_marked(app: &App, of: MadeOf) -> bool {
    app.is_by_ai(of.file())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: &str = "\"\"\"What it does.\"\"\"\n\nimport numpy as np\n\nNAME = \"A\"\n";

    #[test]
    fn a_script_is_marked_and_the_mark_is_taken_away() {
        assert_eq!(written_by(PLAIN), None);
        let text = marked(PLAIN, "qwen, 2026-12-23");
        assert_eq!(
            text,
            "\"\"\"What it does.\"\"\"\n\nAI_GENERATED = \"qwen, 2026-12-23\"\n\n\
             import numpy as np\n\nNAME = \"A\"\n"
        );
        assert_eq!(written_by(&text).as_deref(), Some("qwen, 2026-12-23"));
        assert_eq!(checked(&text), PLAIN);
        // One line of it, whatever was there and whatever it is called.
        let again = marked(&text, "a \"b\\\n c");
        assert_eq!(written_by(&again).as_deref(), Some("a b c"));
        assert_eq!(again.matches(LINE).count(), 1);
    }

    #[test]
    fn the_mark_is_where_python_allows_it() {
        let place = |text: &str| {
            let out = marked(text, "x");
            out.lines().position(|l| l.starts_with(LINE)).unwrap()
        };
        assert_eq!(place("NAME = 'A'\n"), 0);
        assert_eq!(place(""), 0);
        assert_eq!(place("# How it works.\nNAME = 'A'\n"), 0);
        assert_eq!(place("#!/usr/bin/env python\n\nNAME = 'A'\n"), 2);
        assert_eq!(place("'''One\ntwo\n'''\nNAME = 'A'\n"), 3);
        assert_eq!(place("r\"\"\"a \\\"\"\" b\"\"\"\nNAME = 1\n"), 1);
        let future = "\"\"\"Doc\"\"\"\nfrom __future__ import annotations\nimport os\n";
        assert_eq!(place(future), 2);
    }

    #[test]
    fn a_mark_that_is_set_to_nothing_is_none() {
        for (value, by) in [
            ("\"m\"", Some("m")),
            ("'m' # so", Some("m")),
            ("True", Some("")),
            ("\"\"", None),
            ("None", None),
            ("False", None),
        ] {
            let text = format!("NAME = 'A'\nAI_GENERATED = {value}\n");
            assert_eq!(written_by(&text).as_deref(), by, "{value}");
        }
        assert_eq!(written_by("    AI_GENERATED = 'm'\n"), None);
        assert_eq!(written_by("AI_GENERATED_BY = 'm'\n"), None);
    }
}
