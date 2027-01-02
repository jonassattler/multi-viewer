//! Type-ahead: what a search suggests while something is typed in it, each with a tag that says what
//! it is. Carbon has it for its search ("Type-ahead suggestions appear as soon as the user begins
//! typing") and its combo box: the arrows go through what there is, Enter takes one, and Escape
//! leaves it. Of tags among them it says nothing; these are its small ones.
//!
//! ```text
//! let mut keys = Keys::take(ui, id);              // before the field, which would have them too
//! keys.search(ui, &mut query, "salt", hint, 32.0);
//! let lit = keys.over(ui, &query, list.len(), Best::First, |_| true);
//! rows(ui, list.len(), &lit, |ui, i, lit| entry(ui, …));
//! if let Some(i) = lit.chosen { … }
//! ```

use std::ops::Range;

use egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use egui::text_edit::TextEditState;
use egui::{vec2, Color32, Id, Key, Modifiers, Rect, Response, Ui};

use crate::app::App;
use crate::carbon::{self, Extra, Tag, Tokens};
use crate::files::SeriesKey;
use crate::names::{Name, Named};
use crate::search::Pattern;
use crate::tr;

/// What a suggestion is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Series,
    /// A series, by what it is called besides its name.
    Alias,
    Group,
    File,
    Unit,
}

impl Kind {
    pub const ALL: [Kind; 5] = [Kind::Series, Kind::Alias, Kind::Group, Kind::File, Kind::Unit];

    pub fn says(self) -> &'static str {
        match self {
            Kind::Series => tr!("tree-suggest-series"),
            Kind::Alias => tr!("tree-suggest-alias"),
            Kind::Group => tr!("tree-suggest-group"),
            Kind::File => tr!("tree-suggest-file"),
            Kind::Unit => tr!("tree-suggest-unit"),
        }
    }

    pub fn tag(self, t: &Tokens) -> Tag {
        match self {
            Kind::Series => t.tag_blue,
            Kind::Alias => t.tag_purple,
            Kind::Group => t.tag_teal,
            Kind::File => t.tag_gray,
            Kind::Unit => t.tag_green,
        }
    }
}

/// What there is of a list from one frame to the next.
#[derive(Clone, Default)]
struct Kept {
    /// The field, and whether it had the keys.
    field: Option<Id>,
    had: bool,
    query: String,
    lit: Option<usize>,
}

/// Which entry is lit at first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Best {
    /// The first of what is found, for Enter to take it: in a list that is there to choose from.
    First,
    /// None: where Enter is not to take what nobody went to.
    None,
}

/// The keys that are for the list and not for the field it is searched by.
pub struct Keys {
    id: Id,
    kept: Kept,
    by: i32,
    enter: bool,
    /// Whether Escape was pressed in the field. It is still there for what the list is in.
    pub escape: bool,
}

/// Which entry the keys are at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lit {
    pub row: Option<usize>,
    /// It was gone to in this frame, and is to be in sight.
    moved: bool,
    /// The one that Enter took.
    pub chosen: Option<usize>,
}

impl Keys {
    /// Take them, before the field is drawn. `id` is what the list is known by.
    pub fn take(ui: &Ui, id: Id) -> Keys {
        let kept = ui.data(|d| d.get_temp::<Kept>(id)).unwrap_or_default();
        let here = kept.field.is_some_and(|field| ui.memory(|m| m.has_focus(field)));
        let pressed = |key| here && ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        let by = i32::from(pressed(Key::ArrowDown)) - i32::from(pressed(Key::ArrowUp));
        let enter = kept.lit.is_some() && pressed(Key::Enter);
        // By then egui has taken the focus from the field.
        let escape = (here || kept.had) && ui.input(|input| input.key_pressed(Key::Escape));
        Keys { id, kept, by, enter, escape }
    }

    /// Whether the arrow down was pressed, which opens a list that is closed.
    pub fn down(&self) -> bool {
        self.by > 0
    }

    /// The field: [`carbon::search`].
    pub fn search(
        &mut self,
        ui: &mut Ui,
        query: &mut String,
        salt: &str,
        hint: &str,
        height: f32,
    ) -> Response {
        let field = carbon::search(ui, query, salt, hint, height);
        (self.kept.field, self.kept.had) = (Some(field.id), field.has_focus());
        field
    }

    /// The field without Carbon's close, for a search that draws its own `×`.
    pub fn search_plain(
        &mut self,
        ui: &mut Ui,
        query: &mut String,
        salt: &str,
        hint: &str,
        height: f32,
    ) -> Response {
        let field = carbon::search_plain(ui, query, salt, hint, height);
        (self.kept.field, self.kept.had) = (Some(field.id), field.has_focus());
        field
    }

    /// Which of the `n` entries that `query` finds they are at now, of those that `can` be taken.
    pub fn over(
        mut self,
        ui: &Ui,
        query: &str,
        n: usize,
        best: Best,
        can: impl Fn(usize) -> bool,
    ) -> Lit {
        let next = |from: usize| (from..n).find(|&i| can(i));
        let before = |to: usize| (0..to.min(n)).rev().find(|&i| can(i));
        let mut moved = false;
        if self.kept.query != query {
            query.clone_into(&mut self.kept.query);
            let first = best == Best::First && !query.trim().is_empty();
            self.kept.lit = first.then(|| next(0)).flatten();
            (moved, self.enter) = (true, false);
        }
        let was = self.kept.lit.filter(|&i| i < n && can(i));
        // Past the last one there is the first again.
        let lit = match (was, self.by.signum()) {
            (Some(i), 1) => next(i + 1).or_else(|| next(0)),
            (Some(i), -1) => before(i).or_else(|| before(n)),
            (None, 1) => next(0),
            (None, -1) => before(n),
            (was, _) => was,
        };
        moved |= self.by != 0;
        self.kept.lit = lit;
        ui.data_mut(|d| d.insert_temp(self.id, self.kept));
        Lit { row: lit, moved, chosen: lit.filter(|_| self.enter) }
    }

    /// The same while the list is closed: none of it is lit.
    pub fn closed(mut self, ui: &Ui, query: &str) {
        (self.kept.lit, self.kept.query) = (None, query.to_owned());
        ui.data_mut(|d| d.insert_temp(self.id, self.kept));
    }
}

/// Forget which entry the keys were at, once a list is gone.
pub fn forget(ui: &Ui, id: Id) {
    ui.data_mut(|d| d.remove::<Kept>(id));
}

/// The entries, of which only those in sight are made ([`carbon::long_list`]); that which the keys
/// went to is brought there.
pub fn rows(ui: &mut Ui, n: usize, lit: &Lit, mut add: impl FnMut(&mut Ui, usize, bool)) {
    if let Some(i) = lit.row.filter(|_| lit.moved) {
        let height = ui.spacing().interact_size.y;
        let top = ui.cursor().min + vec2(0.0, i as f32 * height);
        ui.scroll_to_rect(Rect::from_min_size(top, vec2(1.0, height)), None);
    }
    carbon::long_list(ui, n, |ui, i| add(ui, i, lit.row == Some(i)));
}

/// A name with what the search found of it marked, `size` large.
pub fn job(ui: &Ui, name: &Name, marks: &[Range<usize>], size: f32) -> LayoutJob {
    let t = carbon::of(ui);
    let format = TextFormat::simple(carbon::sans(size), Color32::PLACEHOLDER);
    name.marked_on(marks, format, t.layer_01, |found| {
        (found.color, found.background) = (t.text_primary, t.highlight);
    })
}

/// An entry of a list: a name as [`job`] has set it, and a tag that says what it is. `lit`, whether
/// the keys are at it.
pub fn entry(
    ui: &mut Ui,
    job: LayoutJob,
    kind: Option<Kind>,
    [selected, lit]: [bool; 2],
) -> Response {
    let tag = kind.map(|kind| (kind.says(), kind.tag(carbon::of(ui))));
    carbon::option_with(ui, selected, job, Extra { lit, tag, plain: false })
}

/// The same in a list where nothing is ever selected: each does something.
pub fn suggestion(ui: &mut Ui, job: LayoutJob, kind: Option<Kind>, lit: bool) -> Response {
    let tag = kind.map(|kind| (kind.says(), kind.tag(carbon::of(ui))));
    carbon::option_with(ui, false, job, Extra { lit, tag, plain: true })
}

/// Set the caret of a field behind all of its text, which was written by something else.
pub fn to_the_end(ui: &Ui, field: Id, text: &str) {
    let mut state = TextEditState::load(ui.ctx(), field).unwrap_or_default();
    let end = CCursor::new(text.chars().count());
    state.cursor.set_char_range(Some(CCursorRange::one(end)));
    state.store(ui.ctx(), field);
}

impl App {
    /// What of `shown`, which begins with the name of a series after its alias, a search that found
    /// it found, and whether that was the series or its alias.
    pub fn found_as(
        &self,
        pattern: &Pattern,
        key: SeriesKey,
        shown: &Name,
    ) -> (Kind, Vec<Range<usize>>) {
        let alias = self.aliases.of(Named::Series(key));
        let own = self.info(key).map_or("", |s| s.name.as_str());
        found_as(pattern, alias, own, shown, self.settings.search_aliases)
    }
}

/// The same for a series that is called `own`, where `aliases` are looked at or not.
pub fn found_as(
    pattern: &Pattern,
    alias: Option<&str>,
    own: &str,
    shown: &Name,
    aliases: bool,
) -> (Kind, Vec<Range<usize>>) {
    if pattern.is_empty() {
        return (Kind::Series, Vec::new());
    }
    let from = match alias.filter(|_| !aliases) {
        Some(_) => shown.after_the_alias(),
        None => 0,
    };
    let marks = pattern.find(&shown.text()[from..]).unwrap_or_default();
    let marks = marks.into_iter().map(|r| r.start + from..r.end + from).collect();
    let by_alias = alias.is_some_and(|a| aliases && pattern.matches(a) && !pattern.matches(own));
    (if by_alias { Kind::Alias } else { Kind::Series }, marks)
}
