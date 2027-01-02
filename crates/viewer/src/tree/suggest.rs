//! What the search over the list suggests while something is typed in it ([`crate::typeahead`]): the
//! series, aliases, groups and files whose names match, each with a tag that says which it is. A
//! series or an alias completes what is typed. A group or a file is what the list is limited to
//! then, which a tag under the search says until it is taken off.

use std::ops::Range;

use egui::{Id, Popup, PopupAnchor, PopupCloseBehavior, PopupKind, Rect, RectAlign, Ui, Vec2};
use tsmodel::{Dataset, GroupId};

use super::{TreeState, MARGIN};
use crate::app::App;
use crate::carbon::{self, Hint};
use crate::files::{FileId, OpenFile};
use crate::names::{Aliases, Name, Named, WITHIN};
use crate::search::{self, Pattern};
use crate::tr;
use crate::typeahead::{self, Best, Kind, Lit};

pub use crate::typeahead::Keys;

/// No more than this many are suggested: what can be seen at a glance.
pub const MOST: usize = 10;

/// What choosing a suggestion does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Does {
    /// Search for this.
    Search(String),
    /// List only what is in this group.
    Group(FileId, GroupId),
    /// Or in this file.
    File(FileId),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub kind: Kind,
    pub name: Name,
    /// What of the name matches.
    pub marks: Vec<Range<usize>>,
    pub does: Does,
}

/// The suggestions there are, and whether they are shown.
#[derive(Default)]
pub struct Suggest {
    pub open: bool,
    pub list: Vec<Suggestion>,
}

/// How good a match is, the best first: where in the name it is ([`Pattern::place`]), and how long
/// that is.
type Rank = (u8, usize);

/// The best matches among names that are offered one after the other, each name once.
pub(super) struct Found<T> {
    pub(super) kept: Vec<(Rank, String, T)>,
}

impl<T> Default for Found<T> {
    fn default() -> Found<T> {
        Found { kept: Vec::new() }
    }
}

impl<T> Found<T> {
    /// A `name` that matches. There can be hundreds of thousands: most are passed over by their
    /// length alone. `again` is told of another one of that name.
    pub fn offer(
        &mut self,
        pattern: &Pattern,
        name: &str,
        make: impl FnOnce() -> T,
        again: impl FnOnce(&mut T),
    ) {
        let worst = self.kept.last().filter(|_| self.kept.len() == MOST).map(|k| k.0);
        if worst.is_some_and(|worst| (0, name.len()) > worst) {
            return;
        }
        if let Some((.., same)) = self.kept.iter_mut().find(|(_, is, _)| is == name) {
            again(same);
            return;
        }
        let rank = (pattern.place(name), name.len());
        if worst.is_none_or(|worst| rank <= worst) {
            self.put(rank, name.to_owned(), make());
        }
    }

    /// Those of another part of the names, that came after these.
    pub fn and(&mut self, other: Found<T>, again: impl Fn(&mut T, T)) {
        for (rank, name, of) in other.kept {
            match self.kept.iter_mut().find(|(_, is, _)| *is == name) {
                Some((.., same)) => again(same, of),
                None => self.put(rank, name, of),
            }
        }
    }

    fn put(&mut self, rank: Rank, name: String, of: T) {
        let at = self.kept.partition_point(|(r, n, _)| (r, n) < (&rank, &name));
        self.kept.insert(at, (rank, name, of));
        self.kept.truncate(MOST);
    }
}

/// What an alias is of: the name of the first series that has it, unless others that have it are
/// called something else.
pub(super) type Of = Option<String>;

/// The series and the aliases that match in a part of a file, or in all of them.
#[derive(Default)]
pub(super) struct Matches {
    /// The series by name, each with the alias it has.
    series: Found<Option<String>>,
    aliases: Found<Of>,
}

impl Matches {
    /// A series that the search finds by its name and its alias, where it looks at that.
    pub fn offer(&mut self, pattern: &Pattern, alias: Option<&str>, name: &str) {
        let by_alias = alias.filter(|alias| pattern.matches(alias));
        if let Some(alias) = by_alias {
            let again = |of: &mut Of| *of = of.take().filter(|of| of == name);
            self.aliases.offer(pattern, alias, || Some(name.to_owned()), again);
        }
        // One without an alias was found by its name, there is nothing else.
        if alias.is_none() || pattern.matches(name) {
            self.series.offer(pattern, name, || alias.map(str::to_owned), |_| {});
        }
    }

    pub fn and(&mut self, other: Matches) {
        self.series.and(other.series, |_, _| {});
        self.aliases
            .and(other.aliases, |of, too| *of = of.take().filter(|of| Some(of) == too.as_ref()));
    }

    /// The best of these and of the `files` and their groups. Each kind that there is any of has a
    /// place among them, and the others go by how good they are. Of the files it is said whether their
    /// groups can be suggested, and whether they can. `within` are the groups the list is limited to,
    /// and nothing is suggested that `typed` says already.
    pub fn best(
        self,
        pattern: &Pattern,
        typed: &str,
        (files, [by_group, by_file]): (&[&OpenFile], [bool; 2]),
        within: Option<&std::collections::HashSet<GroupId>>,
        aliases: Option<&Aliases>,
    ) -> Vec<Suggestion> {
        let mut all: Vec<(Rank, Suggestion)> = Vec::new();
        let mut add =
            |kind, found: Vec<(Rank, Name, Vec<Range<usize>>, Does)>| {
                let found = found.into_iter().filter(|(.., does)| match does {
                    Does::Search(text) => text != typed.trim(),
                    Does::Group(..) | Does::File(_) => true,
                });
                all.extend(found.map(|(rank, name, marks, does)| {
                    (rank, Suggestion { kind, name, marks, does })
                }));
            };
        let marks_of = |name: &str| pattern.find(name).unwrap_or_default();
        let after = |marks: Vec<Range<usize>>, by: usize| -> Vec<Range<usize>> {
            marks.into_iter().map(|r| r.start + by..r.end + by).collect()
        };

        let of_series = self.series.kept.into_iter().map(|(rank, name, alias)| {
            let shown = Name::after(alias.as_deref(), &name);
            let marks = after(marks_of(&name), shown.after_the_alias());
            (rank, shown, marks, Does::Search(search::quoted(&name)))
        });
        add(Kind::Series, of_series.collect());
        let of_aliases = self.aliases.kept.into_iter().map(|(rank, alias, of)| {
            let marks = marks_of(&alias);
            let shown = match of {
                Some(name) => Name::after(Some(&alias), &name),
                None => Name::alias(alias.as_str()),
            };
            (rank, shown, marks, Does::Search(search::quoted(&alias)))
        });
        add(Kind::Alias, of_aliases.collect());

        // A group is said with those it is in, and with its file where there are several.
        let mut groups: Found<Vec<(FileId, GroupId)>> = Found::default();
        for file in files.iter().filter(|_| by_group) {
            let Some(ds) = file.dataset.as_ref().filter(|ds| ds.is_hierarchical()) else {
                continue;
            };
            let there = |id: &GroupId| within.is_none_or(|within| within.contains(id));
            for g in ds.groups.iter().filter(|g| there(&g.id) && pattern.matches(&g.name)) {
                let one = (file.id, g.id);
                groups.offer(
                    pattern,
                    &g.name,
                    || vec![one],
                    |all| {
                        if all.len() < MOST {
                            all.push(one);
                        }
                    },
                );
            }
        }
        let of_groups = groups.kept.into_iter().flat_map(|(rank, name, all)| {
            all.into_iter().map(move |one| (rank, name.clone(), one))
        });
        let of_groups = of_groups.filter_map(|(rank, name, (id, group))| {
            let file = files.iter().find(|f| f.id == id)?;
            let mut path = path_of(file.dataset.as_ref()?, group);
            if files.len() > 1 {
                path = format!("{}{WITHIN}{path}", file.name());
            }
            let marks = after(marks_of(&name), path.len() - name.len());
            Some((rank, Name::plain(path), marks, Does::Group(id, group)))
        });
        add(Kind::Group, of_groups.collect());

        // Of one file there is nothing to choose.
        let mut of_files: Vec<_> = files
            .iter()
            .filter(|_| by_file && files.len() > 1)
            .filter_map(|file| {
                let alias = aliases.and_then(|aliases| aliases.of(Named::File(file.id)));
                let shown = Name::after(alias, &file.name());
                let marks = pattern.find(shown.text())?;
                let rank = (pattern.place(shown.text()), shown.text().len());
                Some((rank, shown, marks, Does::File(file.id)))
            })
            .collect();
        of_files.sort_by_key(|(rank, ..)| *rank);
        add(Kind::File, of_files);

        // Within a kind they are in order already.
        let mut taken: Vec<usize> = Kind::ALL
            .iter()
            .filter_map(|kind| all.iter().position(|(_, one)| one.kind == *kind))
            .collect();
        let mut rest: Vec<usize> = (0..all.len()).filter(|i| !taken.contains(i)).collect();
        rest.sort_by_key(|&i| (all[i].0, i));
        taken.extend(rest.into_iter().take(MOST - taken.len()));
        taken.sort_by_key(|&i| (all[i].0, i));
        let mut all: Vec<Option<Suggestion>> = all.into_iter().map(|(_, one)| Some(one)).collect();
        taken.into_iter().filter_map(|i| all[i].take()).collect()
    }
}

/// A group with those it is in, the outermost first.
pub fn path_of(ds: &Dataset, group: GroupId) -> String {
    let above = |g: &GroupId| ds.group(*g).and_then(|g| g.parent);
    let ways = std::iter::successors(Some(group), above).take(ds.groups.len());
    let mut names: Vec<&str> = ways.filter_map(|g| Some(ds.group(g)?.name.as_str())).collect();
    names.reverse();
    names.join(WITHIN)
}

impl TreeState {
    /// Search for a suggestion, or limit the list to it.
    pub fn take(&mut self, does: Does) {
        self.suggest.open = false;
        // What was typed was to find the group or the file, and not what is in it.
        match does {
            Does::Search(text) => self.search = text,
            Does::Group(file, group) => {
                self.search.clear();
                (self.filters.file, self.filters.group) = (None, Some((file, group)));
            }
            Does::File(file) => {
                self.search.clear();
                (self.filters.file, self.filters.group) = (Some(file), None);
            }
        }
    }
}

fn id() -> Id {
    Id::unique("tree suggestions")
}

/// The search field and what it is over: where that is, and the keys for the suggestions below it.
pub(super) fn field(ui: &mut Ui, app: &mut App, height: f32) -> Keys {
    let tree = &mut app.tree;
    let mut keys = Keys::take(ui, id());
    // The first Escape is for the suggestions, and the next one clears the field.
    let escaped = keys.escape && tree.suggest.open && !tree.suggest.list.is_empty();
    if escaped {
        tree.suggest.open = false;
        ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    }
    // Enter is for the search while that has the keys: of what it found nothing is plotted by it, or
    // taken out. It only closes what is suggested.
    let mut entered = false;
    if tree.drawn_search.is_some_and(|field| ui.memory(|m| m.has_focus(field))) {
        ui.input_mut(|input| {
            let pressed = |event: &egui::Event| {
                matches!(event, egui::Event::Key { key: egui::Key::Enter, pressed: true, .. })
            };
            entered = input.events.iter().any(pressed);
            input.events.retain(|event| !pressed(event));
        });
    }
    let field = keys.search(ui, &mut tree.search, "tree search", tr!("tree-search"), height);
    if escaped {
        field.request_focus();
    }
    let any = !tree.search.trim().is_empty();
    tree.suggest.open = any && (tree.suggest.open && !entered || field.changed() || keys.down());
    (tree.drawn.search, tree.drawn_search) = (Some(field.id), Some(field.id));
    // It would be over what it suggests.
    if !tree.suggest.open {
        field.hint(tr!("tree-search.hint"));
    }
    keys
}

/// The suggestions, below `head`, which the search is in.
pub(super) fn menu(ui: &mut Ui, app: &mut App, head: Rect, keys: Keys) {
    if !app.tree.suggest.open {
        keys.closed(ui, &app.tree.search);
        return;
    }
    let list = std::mem::take(&mut app.tree.suggest.list);
    let lit = keys.over(ui, &app.tree.search, list.len(), Best::None, |_| true);
    let mut taken = lit.chosen;
    let mut over = false;
    if !list.is_empty() {
        let shown = popup(ui, head, &list, &lit, &mut app.tree.drawn.suggested);
        taken = taken.or(shown.0);
        over = shown.1;
    }
    let field = app.tree.drawn.search;
    if let Some(i) = taken {
        app.tree.take(list[i].does.clone());
        if let Some(field) = field {
            ui.memory_mut(|m| m.request_focus(field));
            typeahead::to_the_end(ui, field, &app.tree.search);
        }
        ui.ctx().request_repaint();
    } else if !over && !field.is_some_and(|field| ui.memory(|m| m.has_focus(field))) {
        // It is let go of when the button goes down on one of them, which is taken when that is up.
        app.tree.suggest.open = false;
    }
    app.tree.suggest.list = list;
}

/// Which one was clicked, and whether the pointer is over them.
fn popup(
    ui: &Ui,
    head: Rect,
    list: &[Suggestion],
    lit: &Lit,
    drawn: &mut Vec<(Kind, String, Rect)>,
) -> (Option<usize>, bool) {
    let t = carbon::of(ui);
    let frame = egui::Frame::new().fill(t.layer_01).shadow(ui.visuals().popup_shadow);
    let popup =
        Popup::new(id().with("menu"), ui.ctx().clone(), PopupAnchor::from(head), ui.layer_id())
            .kind(PopupKind::Popup)
            .open(true)
            .close_behavior(PopupCloseBehavior::IgnoreClicks)
            .align(RectAlign::BOTTOM_START)
            .align_alternatives(&[])
            .gap(0.0)
            .width(head.width())
            .frame(frame);
    let mut taken = None;
    let shown = popup.show(|ui| {
        ui.set_width(head.width());
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ui.spacing_mut().button_padding.x = MARGIN;
        ui.spacing_mut().interact_size.y = super::ROW_H;
        typeahead::rows(ui, list.len(), lit, |ui, i, lit| {
            let one = &list[i];
            let font = carbon::sans(carbon::BODY);
            let room = head.width() - 2.0 * MARGIN - carbon::beside_tag(ui, one.kind.says());
            let (name, marks) = one.name.fitted_marked(ui.ctx(), &one.marks, &font, room);
            let job = typeahead::job(ui, &name, &marks, carbon::BODY);
            let entry = typeahead::suggestion(ui, job, Some(one.kind), lit);
            drawn.push((one.kind, one.name.text().to_owned(), entry.rect));
            if entry.clicked() {
                taken = Some(i);
            }
            if name != one.name {
                entry.hint(one.name.clone());
            }
        });
    });
    (taken, shown.is_some_and(|shown| shown.response.contains_pointer()))
}

/// Below the search, what the list is limited to: a tag for it, whose × takes it off.
pub(super) fn limits(ui: &mut Ui, app: &mut App) {
    let f = &app.tree.filters;
    let group = f.group.and_then(|(file, group)| {
        let name = Name::plain(path_of(app.dataset(file)?, group));
        Some((Kind::Group, Name::around("tree-only-group", &name), tr!("tree-only-group-hint")))
    });
    let file = f.file.and_then(|id| {
        let name = app.name_of(app.file(id)?);
        Some((Kind::File, Name::around("tree-only-file", &name), tr!("tree-only-file-hint")))
    });
    let all: Vec<_> = group.into_iter().chain(file).collect();
    if all.is_empty() {
        return;
    }
    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(8.0);
        for (kind, says, hint) in all {
            let look = kind.tag(carbon::of(ui));
            let id = id().with(("limit", kind));
            let hints = [hint, tr!("tree-only-take-off")];
            let room = ui.max_rect().width();
            let (close, off) = carbon::dismissible_tag(ui, id, look, &says, room, hints);
            app.tree.drawn.limits.push((kind, close));
            if off && kind == Kind::Group {
                app.tree.filters.group = None;
            } else if off {
                app.tree.filters.file = None;
            }
        }
    });
    ui.add_space(4.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_best_are_kept_and_each_name_once() {
        let pattern = Pattern::new("speed", false);
        let mut found: Found<usize> = Found::default();
        for i in 0..5000 {
            found.offer(&pattern, &format!("airspeed number {i}"), || 1, |n| *n += 1);
        }
        for name in ["VehicleSpeed", "Speed", "SpeedLimit", "Speed", "Speed", "Speedy"] {
            found.offer(&pattern, name, || 1, |n| *n += 1);
        }
        let names: Vec<(&str, usize)> = found.kept.iter().map(|k| (k.1.as_str(), k.2)).collect();
        assert_eq!(names.len(), MOST);
        let first = [("Speed", 3), ("Speedy", 1), ("SpeedLimit", 1), ("VehicleSpeed", 1)];
        assert_eq!(names[..4], first);
        assert_eq!(names[4].0, "airspeed number 0");
    }

    #[test]
    fn every_kind_that_matches_has_a_place() {
        let pattern = Pattern::new("s", false);
        let mut all = Matches::default();
        for i in 0..100 {
            all.offer(&pattern, None, &format!("s{i}"));
        }
        all.offer(&pattern, Some("a very long alias of something"), "Torque");
        let best = all.best(&pattern, "s", (&[], [true; 2]), None, None);
        assert_eq!(best.len(), MOST);
        let of_alias: Vec<&Suggestion> = best.iter().filter(|s| s.kind == Kind::Alias).collect();
        let [one] = of_alias[..] else { panic!("{best:?}") };
        assert_eq!(one.name, "a very long alias of something • Torque");
        assert_eq!(one.does, Does::Search("\"a very long alias of something\"".into()));
    }

    #[test]
    fn what_is_typed_already_is_not_suggested() {
        let pattern = Pattern::new("speed", false);
        let mut all = Matches::default();
        all.offer(&pattern, None, "speed");
        assert!(all.best(&pattern, " speed ", (&[], [true; 2]), None, None).is_empty());
    }

    #[test]
    fn an_alias_of_series_with_other_names_says_none_of_them() {
        let pattern = Pattern::new("v", false);
        let mut all = Matches::default();
        all.offer(&pattern, Some("v"), "Speed");
        all.offer(&pattern, Some("v"), "Torque");
        all.offer(&pattern, Some("v0"), "Force");
        all.offer(&pattern, Some("v0"), "Force");
        let best = all.best(&pattern, "", (&[], [true; 2]), None, None);
        let names: Vec<&str> = best.iter().map(|s| s.name.text()).collect();
        assert_eq!(names, ["v", "v0 • Force"]);
    }
}
